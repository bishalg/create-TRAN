// Verifies: REQ-CFG-002 REQ-CFG-005 REQ-CFG-006 REQ-CFG-007 REQ-CFG-008 REQ-DB-011 REQ-DB-012
package com.tran.voting.api

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.tran.voting.generated.Flags
import com.tran.voting.generated.FlagsCatalogue
import com.tran.voting.storage.StoredSchema
import java.util.concurrent.atomic.AtomicBoolean
import org.json.JSONException
import org.json.JSONObject
import uniffi.tran_uniffi.clientStanding
import uniffi.tran_uniffi.parseClient
import uniffi.tran_uniffi.tranDeriveBucket
import uniffi.tran_uniffi.tranStoredConfigSchema

/**
 * The remote configuration on Android (spec 029, ADR-0048): one per app, made in `MainActivity` with
 * the app's API client. It starts from the stored answer or the compiled defaults and never blocks
 * a screen; [refresh] asks the config route in the background at launch and on every return to the
 * foreground. Features read [flags] only: a `live` flag follows the latest answer at once (Compose
 * state, so the screen recomposes), any other keeps its launch value for the run. The answer's
 * thresholds go to [standing], the same place a `426` or `X-Tran-Update` goes (REQ-CFG-008).
 */
class RemoteConfigStore(
    private val preferences: ConfigPreferences = MemoryConfigPreferences(),
    private val api: TranApiClient? = null,
    /** The push store's installation id (REQ-PSH-010); only its bucket leaves the device (REQ-CFG-006). */
    private val installationId: () -> String? = { null },
    private val standing: ClientStanding? = api?.standing,
    /** This app's `X-Tran-Client`, which Rust judges against the thresholds. */
    private val client: String = TranClientIdentity.header,
) {
    private val storageKey = "tran.remote_config"
    private val etagKey = "tran.remote_config_etag"

    /** The values at launch, for every flag that is not `live`: fixed for the run. */
    private val launchFlags: Map<String, Any?>

    var minimumVersion: String? = null
        private set

    var recommendedVersion: String? = null
        private set

    var version: Int = 1
        private set

    /**
     * Sent as `If-None-Match` only for a record this build uses: one loaded at launch or stored
     * this run. A newer or unreadable record's `ETag` would turn a fetch into a `304` for a body
     * this build cannot use (REQ-DB-012).
     */
    @Volatile
    private var etag: String? = null

    private val fetching = AtomicBoolean(false)

    init {
        val initial = mutableMapOf<String, Any?>(Flags.NOTIFY_ME_ID to Flags.NOTIFY_ME_DEFAULT)
        val raw = preferences.getString(storageKey)
        if (raw != null) {
            when (val stored = stored(raw)) {
                is Stored.Config -> {
                    initial.putAll(stored.flags)
                    minimumVersion = stored.minimumVersion
                    recommendedVersion = stored.recommendedVersion
                    stored.version?.let { version = it }
                    etag = preferences.getString(etagKey)
                }
                // Left for the app version that wrote it; its ETag must not turn a fetch into a `304`
                // for a body this build cannot use (REQ-DB-012).
                Stored.Newer -> preferences.remove(etagKey)
                Stored.Unreadable -> {
                    preferences.remove(storageKey)
                    preferences.remove(etagKey)
                }
            }
        }
        launchFlags = HashMap(initial)
    }

    /**
     * Every flag's value, typed (REQ-CFG-005, REQ-CFG-007). Made with its launch value rather than
     * written after: a write outside any composition would leave a change no recomposer applies.
     */
    var flags: FlagsCatalogue by mutableStateOf(Flags.read(launchFlags, launchFlags))
        private set

    init {
        judge()
    }

    /**
     * Asks the config route once, in the background; a second call while one is in flight returns
     * `false` at once. A `200` is stored and applied, a `304` keeps what is in use; any failure keeps
     * the stored configuration, shows nothing and returns `false` (REQ-CFG-005). Nothing is logged:
     * not a header, not the bucket, not the installation id.
     */
    suspend fun refresh(): Boolean {
        val api = api ?: return false
        if (!fetching.compareAndSet(false, true)) return false
        try {
            val bucket = installationId()?.takeIf { it.isNotBlank() }?.let { tranDeriveBucket(it).toInt() }
            return when (val answer = api.fetchConfig(bucket = bucket, etag = etag)) {
                ConfigAnswer.NotModified -> true
                is ConfigAnswer.Fresh -> {
                    apply(answer)
                    true
                }
            }
        } catch (_: TranRequestFailure) {
            return false
        } finally {
            fetching.set(false)
        }
    }

    private fun apply(answer: ConfigAnswer.Fresh) {
        val config = answer.config
        val record = JSONObject(config.record.toString()).put("schema", tranStoredConfigSchema().toLong())
        preferences.setString(storageKey, record.toString())
        if (answer.etag != null) preferences.setString(etagKey, answer.etag) else preferences.remove(etagKey)
        etag = answer.etag
        version = config.version
        minimumVersion = config.minimumVersion
        recommendedVersion = config.recommendedVersion
        flags = Flags.read(launchFlags, config.flags)
        judge()
    }

    /** This version against the thresholds in use, through the one Rust rule (REQ-CFG-008). */
    private fun judge() {
        val standing = standing ?: return
        if (minimumVersion == null && recommendedVersion == null) return
        standing.observe(clientStanding(parseClient(client), minimumVersion, recommendedVersion), recommendedVersion)
    }

    /** What the stored configuration cache comes to (REQ-DB-011, REQ-DB-012). */
    internal sealed interface Stored {
        /** Usable: the current version, or an older one read as it is. Never rewritten on read. */
        class Config(
            val flags: Map<String, Any?>,
            val minimumVersion: String?,
            val recommendedVersion: String?,
            val version: Int?,
        ) : Stored

        /** Written by a newer app version: compiled defaults, the cache left in place. */
        data object Newer : Stored

        /** Not a configuration this or an earlier release wrote: deleted, compiled defaults. */
        data object Unreadable : Stored
    }

    internal companion object {
        /** Reads a cache of any version this or an earlier release wrote; never coerces, never throws. */
        fun stored(raw: String): Stored {
            val json = try {
                JSONObject(raw)
            } catch (_: JSONException) {
                return Stored.Unreadable
            }
            when (StoredSchema.verdict(json.has("schema"), json.opt("schema"), tranStoredConfigSchema())) {
                StoredSchema.Verdict.NEWER -> return Stored.Newer
                StoredSchema.Verdict.UNREADABLE -> return Stored.Unreadable
                StoredSchema.Verdict.USE -> Unit
            }
            val flagsObj = json.opt("flags") as? JSONObject ?: return Stored.Unreadable
            val flags = flagsObj.keys().asSequence().associateWith { flagsObj.get(it) }
            var minimum: String? = null
            var recommended: String? = null
            when (val client = json.opt("client")) {
                null, JSONObject.NULL -> Unit
                is JSONObject -> {
                    minimum = client.opt("minimum_version") as? String
                    recommended = client.opt("recommended_version") as? String
                }
                else -> return Stored.Unreadable
            }
            val version = when (val v = json.opt("config_version")) {
                null -> null
                is Int -> v
                else -> return Stored.Unreadable
            }
            return Stored.Config(flags, minimum, recommended, version)
        }
    }
}
