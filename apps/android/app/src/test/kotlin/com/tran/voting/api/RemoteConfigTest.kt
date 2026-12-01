// Verifies: REQ-CFG-002 REQ-CFG-005 REQ-CFG-006 REQ-CFG-007 REQ-CFG-008
package com.tran.voting.api

import androidx.compose.runtime.snapshots.Snapshot
import com.tran.voting.generated.ApiContract
import com.tran.voting.parity.VoteEligibilityParityTest
import com.tran.voting.testing.ConfigFixtures
import com.tran.voting.testing.ConfigFixtures.body
import com.tran.voting.testing.ConfigFixtures.record
import com.tran.voting.testing.FakeApis
import java.io.File
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.Buffer
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.BeforeClass
import org.junit.Test
import uniffi.tran_uniffi.tranStoredConfigSchema

/**
 * The real store against the JVM tests' fake transport (spec 029): defaults or the stored answer at
 * once, a background fetch with the bucket and a conditional `ETag`, and nothing shown on failure.
 */
class RemoteConfigTest {
    companion object {
        @BeforeClass
        @JvmStatic
        fun loadNativeLibrary() = VoteEligibilityParityTest.loadNativeLibrary()

        private const val CONFIG_PATH = ApiContract.basePath + "/config"
        private const val STORAGE_KEY = ConfigFixtures.STORAGE_KEY
        private const val ETAG_KEY = ConfigFixtures.ETAG_KEY
        private const val INSTALLATION_ID = "2f1c7a5e-8b0d-4c3e-9f6a-1d2e3f4a5b6c"

        private val repoRoot = File(System.getenv("REPO_ROOT") ?: error("REPO_ROOT not set (Gradle test task should provide it)"))
    }

    /** The store's flags are Compose state written outside any composition: apply them, so no later Compose test waits on them. */
    @After
    fun applySnapshotChanges() = Snapshot.sendApplyNotifications()

    /** Every request the fake API saw. */
    private val sent: MutableList<Request> = Collections.synchronizedList(mutableListOf())

    /** The config route answers [answer]; anything else an empty 200. */
    private fun api(answer: (Request) -> FakeApis.Answer?): TranApiClient = FakeApis.serving { request ->
        sent += request
        if (request.url.encodedPath == CONFIG_PATH) answer(request) else null
    }

    private fun ok(body: String, etag: String? = null) =
        FakeApis.Answer(200, body, etag?.let { mapOf("ETag" to it) } ?: emptyMap())

    private fun prefs(record: String? = null, etag: String? = null) = ConfigFixtures.preferences(record, etag)

    private fun configRequests() = sent.filter { it.url.encodedPath == CONFIG_PATH }

    @Test
    fun `REQ-CFG-005 starts with compiled defaults and asks nothing`() {
        val store = RemoteConfigStore(api = api { ok(body(true)) })
        assertFalse(store.flags.notifyMe)
        assertEquals(1, store.version)
        assertNull(store.minimumVersion)
        assertNull(store.recommendedVersion)
        assertTrue("constructing never fetches", sent.isEmpty())
    }

    @Test
    fun `REQ-CFG-005 starts with the stored configuration without waiting`() {
        val prefs = MemoryConfigPreferences()
        prefs.setString(
            STORAGE_KEY,
            """{"config_version": 4, "flags": {"notify_me": true}, "client": {"minimum_version": "0.0.1", "recommended_version": "0.0.2"}}""",
        )
        val store = RemoteConfigStore(preferences = prefs, api = api { null })
        assertTrue(store.flags.notifyMe)
        assertEquals(4, store.version)
        assertEquals("0.0.1", store.minimumVersion)
        assertEquals("0.0.2", store.recommendedVersion)
        assertTrue(sent.isEmpty())
    }

    @Test
    fun `REQ-CFG-005 a 200 is applied at once and stored with the schema stamp and ETag`() = runBlocking {
        val prefs = prefs()
        val store = RemoteConfigStore(prefs, api { ok(body(true, version = 7), etag = "\"e1\"") })
        assertTrue(store.refresh())
        assertTrue("the live flag changes at once", store.flags.notifyMe)
        assertEquals(7, store.version)
        val stored = JSONObject(prefs.getString(STORAGE_KEY)!!)
        assertEquals(tranStoredConfigSchema().toInt(), stored.getInt("schema"))
        assertEquals("\"e1\"", prefs.getString(ETAG_KEY))
        // The next launch starts from it.
        val next = RemoteConfigStore(prefs)
        assertTrue(next.flags.notifyMe)
        assertEquals(7, next.version)
    }

    @Test
    fun `REQ-CFG-005 If-None-Match only for a record loaded at launch or stored this run`() = runBlocking {
        val ifNoneMatch = { configRequests().last().header("If-None-Match") }
        // Nothing stored: no ETag, even a stray one.
        RemoteConfigStore(prefs(etag = "\"stray\""), api { ok(body(false), "\"e2\"") }).also { store ->
            store.refresh()
            assertNull(ifNoneMatch())
            // Stored this run: the next fetch revalidates it.
            store.refresh()
            assertEquals("\"e2\"", ifNoneMatch())
        }
        // Loaded at launch.
        RemoteConfigStore(prefs(record(true), "\"e1\""), api { FakeApis.Answer(304, "") }).refresh()
        assertEquals("\"e1\"", ifNoneMatch())
        // A record from a newer build is not in use: its ETag is never sent.
        val newer = JSONObject(record(true)).put("schema", tranStoredConfigSchema().toLong() + 1).toString()
        RemoteConfigStore(prefs(newer, "\"e9\""), api { ok(body(false)) }).refresh()
        assertNull(ifNoneMatch())
        // An unreadable one is not either.
        RemoteConfigStore(prefs("not json", "\"e9\""), api { ok(body(false)) }).refresh()
        assertNull(ifNoneMatch())
    }

    @Test
    fun `REQ-CFG-005 a 304 keeps the stored configuration`() = runBlocking {
        val prefs = prefs(record(true), "\"e1\"")
        val store = RemoteConfigStore(prefs, api { FakeApis.Answer(304, "") })
        assertTrue(store.refresh())
        assertTrue(store.flags.notifyMe)
        assertEquals(record(true), prefs.getString(STORAGE_KEY))
        assertEquals("\"e1\"", prefs.getString(ETAG_KEY))
    }

    @Test
    fun `REQ-CFG-005 a failed fetch keeps the stored configuration, shows nothing and returns false`() = runBlocking {
        val failures = listOf(
            FakeApis.Answer(500, """{"success":false,"error":"x","code":"server.unavailable"}"""),
            FakeApis.Answer(429, "{}", mapOf("Retry-After" to "5")),
            FakeApis.Answer(200, "not json"),
            FakeApis.Answer(200, "{}"),
            FakeApis.Answer(200, """{"config_version":"seven","flags":{"notify_me":false}}"""),
            FakeApis.Answer(200, """{"config_version":3,"flags":"off"}"""),
            FakeApis.Answer(200, """{"config_version":3,"flags":{},"client":"old"}"""),
        )
        for (failure in failures) {
            val prefs = prefs(record(true), "\"e1\"")
            val standing = ClientStanding()
            val store = RemoteConfigStore(prefs, api { failure }, standing = standing)
            assertFalse("${failure.status} ${failure.body}", store.refresh())
            assertTrue(store.flags.notifyMe)
            assertEquals(record(true), prefs.getString(STORAGE_KEY))
            assertEquals("\"e1\"", prefs.getString(ETAG_KEY))
            assertFalse(standing.upgradeRequired)
            assertNull(standing.recommendation)
        }
        // No answer at all.
        val prefs = prefs(record(true))
        val offline = RemoteConfigStore(prefs, FakeApis.refusing())
        assertFalse(offline.refresh())
        assertTrue(offline.flags.notifyMe)
        assertEquals(record(true), prefs.getString(STORAGE_KEY))
        // No API: nothing to ask.
        assertFalse(RemoteConfigStore(prefs).refresh())
    }

    @Test
    fun `REQ-CFG-005 one fetch at a time`() = runBlocking {
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val requests = Collections.synchronizedList(mutableListOf<Request>())
        val http = OkHttpClient.Builder().addInterceptor { chain ->
            requests += chain.request()
            entered.countDown()
            release.await(5, TimeUnit.SECONDS)
            Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1).code(200).message("OK")
                .body(body(true).toResponseBody("application/json".toMediaType())).build()
        }.build()
        val api = TranApiClient(baseUrl = "http://api.test", includeDebugCountry = false, http = http, io = Dispatchers.IO)
        val store = RemoteConfigStore(api = api)
        val first = async(Dispatchers.Default) { store.refresh() }
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        assertFalse("a second fetch while one is in flight does nothing", store.refresh())
        release.countDown()
        assertTrue(first.await())
        assertEquals(1, requests.size)
        assertTrue("and the next one goes", store.refresh())
        assertEquals(2, requests.size)
    }

    @Test
    fun `REQ-CFG-006 the bucket from the fixture is sent as X-Tran-Bucket`() = runBlocking {
        val buckets = JSONObject(File(repoRoot, "fixtures/flags.json").readText()).getJSONArray("buckets")
        assertTrue(buckets.length() > 0)
        for (i in 0 until buckets.length()) {
            val case = buckets.getJSONObject(i)
            sent.clear()
            RemoteConfigStore(api = api { ok(body(false)) }, installationId = { case.getString("installationId") }).refresh()
            assertEquals(case.getString("installationId"), case.getInt("bucket").toString(), configRequests().single().header(TranApiClient.BUCKET_HEADER))
        }
    }

    @Test
    fun `REQ-CFG-006 without an installation id no bucket is sent`() = runBlocking {
        for (id in listOf(null, "", "  ")) {
            sent.clear()
            RemoteConfigStore(api = api { ok(body(false)) }, installationId = { id }).refresh()
            assertNull(configRequests().single().header(TranApiClient.BUCKET_HEADER))
        }
    }

    @Test
    fun `REQ-CFG-006 the installation id itself never reaches the config route`() = runBlocking {
        RemoteConfigStore(prefs(record(true), "\"e1\""), api { ok(body(false)) }, installationId = { INSTALLATION_ID }).refresh()
        val request = configRequests().single()
        val everything = buildString {
            append(request.url.toString())
            request.headers.forEach { (name, value) -> append("\n$name: $value") }
            request.body?.let { body -> Buffer().also { body.writeTo(it) }.readUtf8().let(::append) }
        }
        assertFalse(everything.contains(INSTALLATION_ID, ignoreCase = true))
        assertFalse(everything.contains(INSTALLATION_ID.replace("-", ""), ignoreCase = true))
        assertNull(request.url.query)
        assertEquals("83", request.header(TranApiClient.BUCKET_HEADER))
    }

    @Test
    fun `REQ-CFG-007 a fetch turns the live flag off at once`() = runBlocking {
        var on = true
        val store = RemoteConfigStore(prefs(), api { ok(body(on)) })
        store.refresh()
        assertTrue(store.flags.notifyMe)
        on = false
        store.refresh()
        assertFalse("a live flag follows the latest answer in the same run", store.flags.notifyMe)
    }

    @Test
    fun `REQ-CFG-008 thresholds from a fetch reach the standing`() = runBlocking {
        val blocked = ClientStanding()
        RemoteConfigStore(api = api { ok(body(false, minimum = "99.0.0")) }, standing = blocked).refresh()
        assertTrue(blocked.upgradeRequired)

        val nudged = ClientStanding()
        RemoteConfigStore(api = api { ok(body(false, recommended = "99.1.0")) }, standing = nudged).refresh()
        assertFalse(nudged.upgradeRequired)
        assertEquals(UpdateRecommendation("99.1.0"), nudged.recommendation)

        val served = ClientStanding()
        RemoteConfigStore(api = api { ok(body(false, minimum = "0.0.1", recommended = "0.0.1")) }, standing = served).refresh()
        assertFalse(served.upgradeRequired)
        assertNull(served.recommendation)
    }

    @Test
    fun `REQ-CFG-008 the stored thresholds act at launch, before any request`() {
        val standing = ClientStanding()
        RemoteConfigStore(prefs(record(false, minimum = "99.0.0")), api { null }, standing = standing)
        assertTrue(standing.upgradeRequired)
        val nudged = ClientStanding()
        RemoteConfigStore(prefs(record(false, recommended = "99.1.0")), api { null }, standing = nudged)
        assertEquals("99.1.0", nudged.recommendation?.version)
        assertTrue(sent.isEmpty())
    }

    @Test
    fun `REQ-CFG-008 the default standing is the API client's own`() = runBlocking {
        val api = api { ok(body(false, minimum = "99.0.0")) }
        RemoteConfigStore(api = api).refresh()
        assertTrue(api.standing.upgradeRequired)
    }
}
