// Verifies: REQ-CFG-005 REQ-DB-012
package com.tran.voting.api

import android.content.Context
import android.content.SharedPreferences

/** Where the remote configuration and its `ETag` are kept between launches (spec 029). */
interface ConfigPreferences {
    fun getString(key: String): String?
    fun setString(key: String, value: String)

    /** Deletes [key]; an unreadable cache is removed (REQ-DB-012). */
    fun remove(key: String)
}

/** For tests and the screen contract: forgotten when the process ends. */
class MemoryConfigPreferences : ConfigPreferences {
    private val map = mutableMapOf<String, String>()

    override fun getString(key: String): String? = map[key]

    override fun setString(key: String, value: String) {
        map[key] = value
    }

    override fun remove(key: String) {
        map.remove(key)
    }
}

/**
 * [ConfigPreferences] in plain `SharedPreferences` (`tran.config`, private to the app). The record
 * is the public config route's answer: no credential and nothing personal (spec 029, rule 7), so
 * not the vault. `SessionVaultGuardTest` pins that this writes only what the store hands it.
 */
class SharedConfigPreferences(private val preferences: SharedPreferences) : ConfigPreferences {
    constructor(context: Context) : this(context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE))

    override fun getString(key: String): String? = preferences.getString(key, null)

    override fun setString(key: String, value: String) {
        preferences.edit().putString(key, value).apply()
    }

    override fun remove(key: String) {
        preferences.edit().remove(key).apply()
    }

    companion object {
        const val PREFERENCES = "tran.config"
    }
}
