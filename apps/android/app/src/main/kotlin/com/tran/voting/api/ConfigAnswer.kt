// Verifies: REQ-CFG-005 REQ-CFG-008
package com.tran.voting.api

import org.json.JSONObject

/**
 * What `GET /api/v1/config` says (spec 029): the evaluated flags and this platform's thresholds.
 * [record] is the body as received, which the store keeps with its schema stamp.
 */
class RemoteConfig(
    val version: Int,
    val flags: Map<String, Any?>,
    val minimumVersion: String?,
    val recommendedVersion: String?,
    internal val record: JSONObject,
) {
    internal companion object {
        /**
         * The answer when it has the shape the store needs: a whole `config_version`, a `flags`
         * object and an optional `client` object. A missing flag or version is the default
         * (REQ-CFG-001), so neither is required; an unknown field is ignored (spec 028).
         */
        fun from(json: JSONObject): RemoteConfig? {
            val version = json.opt("config_version") as? Int ?: return null
            val flagsObj = json.opt("flags") as? JSONObject ?: return null
            val client = when (val value = json.opt("client")) {
                null, JSONObject.NULL -> null
                is JSONObject -> value
                else -> return null
            }
            return RemoteConfig(
                version = version,
                flags = flagsObj.keys().asSequence().associateWith { flagsObj.get(it) },
                minimumVersion = client?.opt("minimum_version") as? String,
                recommendedVersion = client?.opt("recommended_version") as? String,
                record = json,
            )
        }
    }
}

/** One answer of the config route. */
sealed interface ConfigAnswer {
    /** `200`: a configuration, and the `ETag` to revalidate it with. */
    class Fresh(val config: RemoteConfig, val etag: String?) : ConfigAnswer

    /** `304`: the stored configuration is still the answer. */
    data object NotModified : ConfigAnswer
}
