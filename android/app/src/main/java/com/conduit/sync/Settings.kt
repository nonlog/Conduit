package com.conduit.sync

import android.content.Context
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File

private const val TAG = "conduit.settings"

/**
 * The handful of choices that are the user's rather than the design's.
 *
 * Two `key=value` lines in `filesDir` — the same way [Identity] keeps the peer's name, and for
 * a blunt reason: `getSharedPreferences` never creates its directory on the phone this was
 * built against, so every `apply()` is silently dropped and the choice resets on the next
 * launch. No error, no exception, and it looks exactly like a switch that was never touched.
 * `filesDir` demonstrably works there. Two booleans do not need a key-value store anyway.
 *
 * Note what is *not* here. Android decides on its own whether a notification listener may see
 * sensitive content, and when it decides no, it substitutes the string "Sensitive notification
 * content" before this app is ever called — so no setting here can turn that off. That one is
 * granted per-install with:
 *
 *   adb shell cmd appops set com.conduit.sync RECEIVE_SENSITIVE_NOTIFICATIONS allow
 */
object Settings {

    private const val FILE = "settings.txt"
    private const val HIDE_NOTIFICATION_CONTENT = "hide_notification_content"
    private const val LINK_WANTED = "link_wanted"
    private const val LIQUID_GLASS = "liquid_glass"
    private const val THEME_MODE = "theme_mode"
    private const val LANGUAGE = "language"
    private const val WALLPAPER_ACCENT = "wallpaper_accent"
    private const val MUTED_NOTIF_APPS = "muted_notif_apps"
    private const val ENABLED_ADDONS = "enabled_addons"
    private const val CLIPBOARD_MODE_PREF = "clipboard_mode_pref"
    internal val VALID_LANGUAGES = setOf("system", "en", "zh")
    internal val VALID_CLIPBOARD_MODES = setOf("auto", "lsposed", "elevated", "accessibility")
    internal const val MAX_MUTED_NOTIF_APPS = 256
    internal const val MAX_ENABLED_ADDONS = 16

    /**
     * Whether a mirrored notification arrives on the desktop with its text removed.
     *
     * Off by default. A companion app that silently blanked what it mirrored would be
     * indistinguishable from a broken one, so hiding is a decision the user makes.
     *
     * Written through to disk by the setter, so nothing has to remember to save.
     */
    var hideNotificationContent: Boolean
        get() = hidden
        set(value) {
            hidden = value
            save()
        }

    /**
     * Whether the user wants a link at all, which is the one thing here that is not a
     * preference so much as a memory of a tap.
     *
     * On by default, and persisted because the service can survive or be restarted while the UI
     * is gone. A restart that silently reconnects after an explicit Disconnect would override the
     * user, so that choice has to live on disk.
     */
    var linkWanted: Boolean
        get() = wanted
        set(value) {
            wanted = value
            save()
        }

    var themeMode: String
        get() = appearanceMode
        set(value) {
            require(value in setOf("system", "light", "dark"))
            appearanceMode = value
            save()
        }

    var language: String
        get() = languageMode
        set(value) {
            val normalized = value.trim().lowercase().takeIf { it in VALID_LANGUAGES } ?: "system"
            languageMode = normalized
            save()
        }

    var wallpaperAccent: Boolean
        get() = wallpaperColors
        set(value) { wallpaperColors = value; save() }

    /** Preferred clipboard background backend: auto, lsposed, elevated, or accessibility. */
    var clipboardModePreference: String
        get() = clipboardPrefState
        set(value) {
            val normalized = value.trim().lowercase().takeIf { it in VALID_CLIPBOARD_MODES } ?: "auto"
            clipboardPrefState = normalized
            clipboardPrefFast = normalized
            save()
        }

    fun clipboardModePreferenceFast(): String = clipboardPrefFast

    private var appearanceMode by mutableStateOf("system")
    private var languageMode by mutableStateOf("system")
    private var wallpaperColors by mutableStateOf(false)
    private var clipboardPrefState by mutableStateOf("auto")
    @Volatile private var clipboardPrefFast: String = "auto"

    /** Purely visual preference; the background companion service never renders glass. */
    var liquidGlassEnabled: Boolean
        get() = glass
        set(value) {
            glass = value
            save()
        }

    /** Snapshot state of muted notification packages for Settings UI recomposition. */
    var mutedNotificationApps: Set<String>
        get() = mutedAppsState
        private set(value) {
            mutedAppsState = value
            mutedAppsFast = value
        }

    /** Thread-safe check read by NotificationRelay without hitting disk. */
    fun isNotificationAppMuted(packageName: String): Boolean =
        packageName.isNotEmpty() && mutedAppsFast.contains(packageName)

    @Synchronized
    fun setNotificationAppMuted(packageName: String, muted: Boolean) {
        val cleaned = sanitizePackageName(packageName) ?: return
        val current = mutedAppsFast
        val next = if (muted) {
            if (cleaned in current || current.size >= MAX_MUTED_NOTIF_APPS) return
            current + cleaned
        } else {
            if (cleaned !in current) return
            current - cleaned
        }
        mutedNotificationApps = next
        save()
    }

    internal fun parseMutedApps(raw: String?): Set<String> =
        raw.orEmpty()
            .split(',')
            .mapNotNull(::sanitizePackageName)
            .take(MAX_MUTED_NOTIF_APPS)
            .toSet()

    private fun sanitizePackageName(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty() || trimmed.length > 256) return null
        return trimmed.takeIf { pkg ->
            pkg.all { it.isLetterOrDigit() || it == '.' || it == '_' || it == '-' }
        }
    }

    /** The snapshot state behind [hideNotificationContent]; the settings screen reads it. */
    private var hidden by mutableStateOf(false)
    private var glass by mutableStateOf(true)
    private var mutedAppsState by mutableStateOf<Set<String>>(emptySet())
    @Volatile private var mutedAppsFast: Set<String> = emptySet()
    private var enabledAddonsState by mutableStateOf<Set<String>>(emptySet())
    @Volatile private var enabledAddonsFast: Set<String> = emptySet()

    var enabledAddons: Set<String>
        get() = enabledAddonsState
        private set(value) {
            enabledAddonsState = value
            enabledAddonsFast = value
        }

    fun isAddonEnabled(id: String): Boolean = id.isNotEmpty() && enabledAddonsFast.contains(id)

    @Synchronized
    fun setAddonEnabled(id: String, enabled: Boolean) {
        val cleaned = sanitizeAddonId(id) ?: return
        val current = enabledAddonsFast
        val next =
            if (enabled) {
                if (cleaned in current || current.size >= MAX_ENABLED_ADDONS) return
                current + cleaned
            } else {
                if (cleaned !in current) return
                current - cleaned
            }
        enabledAddons = next
        save()
    }

    internal fun parseEnabledAddons(raw: String?): Set<String> =
        raw.orEmpty()
            .split(',', ';')
            .mapNotNull(::sanitizeAddonId)
            .take(MAX_ENABLED_ADDONS)
            .toSet()

    private fun sanitizeAddonId(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty() || trimmed.length > 48) return null
        return trimmed.takeIf { s -> s.all { it in 'a'..'z' || it in '0'..'9' || it == '-' } }
    }

    /**
     * Volatile rather than snapshot state: nothing recomposes on it, but [SyncService] reads
     * it from [Link]'s reader thread while the taps that write it arrive on the main one.
     */
    @Volatile private var wanted = true

    /** Set once by [load]; null until then, which is why the setters cannot write before it. */
    private var dir: File? = null

    /** Idempotent: the activity, the service and the listener each start independently. */
    @Synchronized
    fun load(context: Context) {
        if (dir != null) return
        val files = context.applicationContext.filesDir
        dir = files
        val stored = runCatching { File(files, FILE).readText() }.getOrNull()
            ?.lineSequence()
            ?.map { it.trim().split('=', limit = 2) }
            ?.filter { it.size == 2 }
            ?.associate { it[0] to it[1] }
            .orEmpty()
        // Absent means the default, and so does unparseable: a file that has been corrupted
        // should leave the link willing to come up, because that is one tap to undo, where a
        // link stuck down reads as an app that stopped working.
        hidden = stored[HIDE_NOTIFICATION_CONTENT].toBoolean()
        wanted = stored[LINK_WANTED]?.toBooleanStrictOrNull() ?: true
        glass = stored[LIQUID_GLASS]?.toBooleanStrictOrNull() ?: true
        appearanceMode = stored[THEME_MODE]?.takeIf { it in setOf("system", "light", "dark") } ?: "system"
        languageMode = stored[LANGUAGE]?.trim()?.lowercase()?.takeIf { it in VALID_LANGUAGES } ?: "system"
        wallpaperColors = stored[WALLPAPER_ACCENT]?.toBooleanStrictOrNull() ?: false
        mutedNotificationApps = parseMutedApps(stored[MUTED_NOTIF_APPS])
        enabledAddons = parseEnabledAddons(stored[ENABLED_ADDONS])
        val clipPref = stored[CLIPBOARD_MODE_PREF]?.trim()?.lowercase()?.takeIf { it in VALID_CLIPBOARD_MODES } ?: "auto"
        clipboardPrefState = clipPref
        clipboardPrefFast = clipPref
        // Says what was restored, because a setting that silently fails to persist looks
        // exactly like one that was never toggled.
        Log.i(TAG, "settings loaded, hide=$hidden wanted=$wanted muted=${mutedAppsFast.size}")
    }

    @Synchronized
    internal fun loadFromDirForTest(files: File) {
        dir = files
        val stored = runCatching { File(files, FILE).readText() }.getOrNull()
            ?.lineSequence()
            ?.map { it.trim().split('=', limit = 2) }
            ?.filter { it.size == 2 }
            ?.associate { it[0] to it[1] }
            .orEmpty()
        hidden = stored[HIDE_NOTIFICATION_CONTENT].toBoolean()
        wanted = stored[LINK_WANTED]?.toBooleanStrictOrNull() ?: true
        glass = stored[LIQUID_GLASS]?.toBooleanStrictOrNull() ?: true
        appearanceMode = stored[THEME_MODE]?.takeIf { it in setOf("system", "light", "dark") } ?: "system"
        languageMode = stored[LANGUAGE]?.trim()?.lowercase()?.takeIf { it in VALID_LANGUAGES } ?: "system"
        wallpaperColors = stored[WALLPAPER_ACCENT]?.toBooleanStrictOrNull() ?: false
        mutedNotificationApps = parseMutedApps(stored[MUTED_NOTIF_APPS])
        enabledAddons = parseEnabledAddons(stored[ENABLED_ADDONS])
        val clipPref = stored[CLIPBOARD_MODE_PREF]?.trim()?.lowercase()?.takeIf { it in VALID_CLIPBOARD_MODES } ?: "auto"
        clipboardPrefState = clipPref
        clipboardPrefFast = clipPref
    }

    /**
     * Rewrites the whole file, which for a few lines is the simplest thing that cannot
     * half-succeed. Best effort: a setting that fails to save is worth less than a crash on
     * the main thread, and [load] falls back to the defaults.
     */
    private fun save() {
        val files = dir
        if (files == null) {
            Log.w(TAG, "not loaded, so hide=$hidden wanted=$wanted is not being saved")
            return
        }
        runCatching {
            val muted = mutedAppsFast.sorted().joinToString(",")
            val addons = enabledAddonsFast.sorted().joinToString(",")
            File(files, FILE).writeText(
                "$HIDE_NOTIFICATION_CONTENT=$hidden\n$LINK_WANTED=$wanted\n$LIQUID_GLASS=$glass\n$THEME_MODE=$appearanceMode\n$LANGUAGE=$languageMode\n$WALLPAPER_ACCENT=$wallpaperColors\n$MUTED_NOTIF_APPS=$muted\n$ENABLED_ADDONS=$addons\n$CLIPBOARD_MODE_PREF=$clipboardPrefFast\n",
            )
        }.onFailure { Log.w(TAG, "could not save settings", it) }
    }
}
