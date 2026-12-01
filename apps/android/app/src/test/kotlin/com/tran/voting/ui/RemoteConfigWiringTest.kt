// Verifies: REQ-CFG-005 REQ-CFG-007 REQ-CFG-008
package com.tran.voting.ui

import android.content.Context
import androidx.activity.ComponentActivity
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.printToString
import androidx.lifecycle.Lifecycle
import com.tran.voting.NavigationCoordinator
import com.tran.voting.api.RemoteConfigStore
import com.tran.voting.api.SharedConfigPreferences
import com.tran.voting.api.TranApiClient
import com.tran.voting.generated.ApiContract
import com.tran.voting.generated.ScreenContract
import com.tran.voting.generated.TranStrings
import com.tran.voting.parity.VoteEligibilityParityTest
import com.tran.voting.push.STAGED_PUSH_TOKEN
import com.tran.voting.push.StagedPushGateway
import com.tran.voting.permissions.StagedPermissionGateway
import com.tran.voting.testing.ConfigFixtures
import com.tran.voting.testing.FakeApis
import java.util.Collections
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import uniffi.tran_uniffi.TranPermissionStatus
import uniffi.tran_uniffi.tranStoredConfigSchema

/**
 * Spec 029 through the app's own coordinator on a stubbed API: the configuration is asked for at
 * launch and on every return to the foreground, the reminder follows the live `notify_me` flag
 * without a restart, and the thresholds drive the same update screen and prompt as spec 028.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RemoteConfigWiringTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    /** Every request, as "METHOD path". */
    private val calls: MutableList<String> = Collections.synchronizedList(mutableListOf())

    /** What the config route answers now; product routes and health answer an empty 200. */
    @Volatile
    private var configAnswer: FakeApis.Answer = FakeApis.Answer(200, ConfigFixtures.body(notifyMe = false))

    private val api: TranApiClient = FakeApis.serving { request ->
        val path = request.url.encodedPath
        calls.add("${request.method} $path")
        if (path == CONFIG_PATH) configAnswer else null
    }

    /**
     * A store written with no composition on screen leaves a change in the global snapshot that no
     * recomposer applies; the next Compose test in this JVM would then never be idle. Apply it.
     */
    @After
    fun applySnapshotChanges() = Snapshot.sendApplyNotifications()

    private fun configCalls() = calls.count { it == "GET $CONFIG_PATH" }

    private fun text(res: Int): String = RuntimeEnvironment.getApplication().getString(res)

    private fun present(tag: String) = compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()

    private fun await(matcher: SemanticsMatcher) {
        try {
            compose.waitUntil(TIMEOUT_MS) { compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty() }
        } catch (timeout: ComposeTimeoutException) {
            throw AssertionError("no node ${matcher.description}; screen:\n" + compose.onRoot().printToString(), timeout)
        }
    }

    /** A below-minimum verdict: the reminder's one occasion (REQ-PSH-008). */
    private fun checkUnderage() {
        await(hasTestTag(ScreenContract.Eligibility.checkButton))
        compose.onNodeWithTag(ScreenContract.Eligibility.ageField).performTextReplacement("17")
        compose.onNodeWithTag(ScreenContract.Eligibility.countryField).performTextReplacement("US")
        compose.onNodeWithTag(ScreenContract.Eligibility.checkButton).performScrollTo().performClick()
        compose.waitForIdle()
    }

    private fun showReminder(config: RemoteConfigStore) {
        val push = StagedPushGateway(available = true, current = STAGED_PUSH_TOKEN)
        val permissions = StagedPermissionGateway(TranPermissionStatus.NOT_DETERMINED)
        compose.setContent { NavigationCoordinator(api = api, push = push, permissions = permissions, config = config) }
    }

    @Test
    fun `REQ-CFG-005 the configuration is asked for at launch and on every return to the foreground`() {
        compose.setContent { NavigationCoordinator(api = api) }
        compose.waitUntil(TIMEOUT_MS) { configCalls() == 1 }
        // The screen did not wait for it.
        assertTrue(present(ScreenContract.Eligibility.checkButton))
        repeat(2) { time ->
            compose.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
            compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
            compose.waitUntil(TIMEOUT_MS) { configCalls() == time + 2 }
        }
    }

    @Test
    fun `REQ-CFG-007 the reminder shows only with the flag on and hides on the next fetch that turns it off`() {
        configAnswer = FakeApis.Answer(304, "")
        val config = ConfigFixtures.store(api, notifyMe = true)
        showReminder(config)
        checkUnderage()
        await(hasTestTag(ScreenContract.Eligibility.notifyMeButton))

        // The kill switch: a fetch brings the flag off, and the control goes without a restart.
        configAnswer = FakeApis.Answer(200, ConfigFixtures.body(notifyMe = false))
        assertTrue(runBlocking { config.refresh() })
        compose.waitUntil(TIMEOUT_MS) { !present(ScreenContract.Eligibility.notifyMeButton) }
        assertTrue("the verdict stays", present(ScreenContract.Eligibility.offlineResult))
    }

    @Test
    fun `REQ-CFG-007 with the flag off the reminder never shows`() {
        configAnswer = FakeApis.Answer(304, "")
        showReminder(ConfigFixtures.store(api, notifyMe = false))
        checkUnderage()
        compose.waitUntil(TIMEOUT_MS) { configCalls() >= 1 }
        compose.waitForIdle()
        assertFalse(present(ScreenContract.Eligibility.notifyMeButton))
    }

    @Test
    fun `REQ-CFG-007 a launch fetch that turns the flag on shows the reminder`() {
        configAnswer = FakeApis.Answer(200, ConfigFixtures.body(notifyMe = true))
        showReminder(RemoteConfigStore(ConfigFixtures.preferences(), api))
        compose.waitUntil(TIMEOUT_MS) { configCalls() >= 1 }
        checkUnderage()
        await(hasTestTag(ScreenContract.Eligibility.notifyMeButton))
    }

    @Test
    fun `REQ-CFG-008 a minimum above this version blocks at launch, before any product call`() {
        configAnswer = FakeApis.Answer(200, ConfigFixtures.body(notifyMe = false, minimum = "99.0.0"))
        compose.setContent { NavigationCoordinator(api = api) }
        await(hasTestTag(ScreenContract.Eligibility.updateButton))
        await(hasText(text(TranStrings.Errors.updateRequired)))
        assertFalse(present(ScreenContract.Eligibility.checkButton))
        val product = calls.filter { it.contains(ApiContract.basePath) && !it.endsWith(CONFIG_PATH) }
        assertEquals("no product call before the screen", emptyList<String>(), product)
    }

    @Test
    fun `REQ-CFG-008 a stored minimum blocks at once, with no answer yet`() {
        configAnswer = FakeApis.Answer(503, "{}")
        val config = RemoteConfigStore(ConfigFixtures.preferences(ConfigFixtures.record(false, minimum = "99.0.0")), api)
        compose.setContent { NavigationCoordinator(api = api, config = config) }
        await(hasTestTag(ScreenContract.Eligibility.updateButton))
    }

    @Test
    fun `REQ-CFG-008 a recommended version offers the dismissible prompt`() {
        configAnswer = FakeApis.Answer(200, ConfigFixtures.body(notifyMe = false, recommended = "99.1.0"))
        compose.setContent { NavigationCoordinator(api = api) }
        await(hasText(text(TranStrings.Shell.updateRecommended)))
        await(hasTestTag(ScreenContract.Eligibility.dialogCancel))
        compose.onNodeWithTag(ScreenContract.Eligibility.dialogCancel).performClick()
        await(hasTestTag(ScreenContract.Eligibility.checkButton))
        assertFalse(present(ScreenContract.Eligibility.updateButton))
    }

    @Test
    fun `REQ-CFG-005 the app's preferences keep the answer for the next launch`() {
        val context = RuntimeEnvironment.getApplication()
        configAnswer = FakeApis.Answer(200, ConfigFixtures.body(notifyMe = true), mapOf("ETag" to "\"e1\""))
        assertTrue(runBlocking { RemoteConfigStore(SharedConfigPreferences(context), api).refresh() })
        val file = context.getSharedPreferences(SharedConfigPreferences.PREFERENCES, Context.MODE_PRIVATE)
        assertEquals(tranStoredConfigSchema().toInt(), JSONObject(file.getString(ConfigFixtures.STORAGE_KEY, null)!!).getInt("schema"))
        assertEquals("\"e1\"", file.getString(ConfigFixtures.ETAG_KEY, null))
        assertTrue(RemoteConfigStore(SharedConfigPreferences(context)).flags.notifyMe)
    }

    companion object {
        private const val TIMEOUT_MS = 5_000L
        private const val CONFIG_PATH = ApiContract.basePath + "/config"

        @BeforeClass
        @JvmStatic
        fun loadNativeLibrary() = VoteEligibilityParityTest.loadNativeLibrary()
    }
}
