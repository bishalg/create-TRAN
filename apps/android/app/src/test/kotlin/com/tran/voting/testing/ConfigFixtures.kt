package com.tran.voting.testing

import com.tran.voting.api.MemoryConfigPreferences
import com.tran.voting.api.RemoteConfigStore
import com.tran.voting.api.TranApiClient
import org.json.JSONObject
import uniffi.tran_uniffi.tranStoredConfigSchema

/**
 * Remote configuration for the JVM suites (spec 029): config-route bodies, and stores seeded the
 * way the app's own starts, from a stored record read by the real constructor. The reminder ships
 * dark, so a test that shows it seeds `notify_me` on.
 */
object ConfigFixtures {
    const val STORAGE_KEY = "tran.remote_config"
    const val ETAG_KEY = "tran.remote_config_etag"

    /** A config-route answer. */
    fun body(notifyMe: Boolean, minimum: String? = null, recommended: String? = null, version: Int = 2): String =
        JSONObject()
            .put("config_version", version)
            .put("flags", JSONObject().put("notify_me", notifyMe))
            .put(
                "client",
                JSONObject()
                    .put("minimum_version", minimum ?: JSONObject.NULL)
                    .put("recommended_version", recommended ?: JSONObject.NULL),
            )
            .toString()

    /** A stored record as this build writes it. */
    fun record(notifyMe: Boolean, minimum: String? = null, recommended: String? = null): String =
        JSONObject(body(notifyMe, minimum, recommended)).put("schema", tranStoredConfigSchema().toLong()).toString()

    /** Preferences holding [record] (and [etag]). */
    fun preferences(record: String? = null, etag: String? = null) = MemoryConfigPreferences().apply {
        record?.let { setString(STORAGE_KEY, it) }
        etag?.let { setString(ETAG_KEY, it) }
    }

    /** A store on [api] that starts with `notify_me` at [notifyMe]. */
    fun store(api: TranApiClient, notifyMe: Boolean = true): RemoteConfigStore =
        RemoteConfigStore(preferences(record(notifyMe)), api)
}
