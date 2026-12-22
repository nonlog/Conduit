package com.conduit.sync

import android.app.AppOpsManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.PowerManager
import android.os.Process
import android.provider.Settings as AndroidSettings
import android.util.Log
import rikka.shizuku.Shizuku
import rikka.sui.Sui
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

private const val ELEVATED_TAG = "conduit.elevated"
private const val SHIZUKU_PERMISSION_REQ_CODE = 4201

internal enum class ElevatedTier(
    val wireName: String,
    val label: String,
) {
    SuiActive("sui", "Enhanced · Zygisk-Sui"),
    ShizukuActive("shizuku", "Enhanced · Shizuku"),
    AdbAppOps("adb", "Enhanced · Active"),
    Lsposed("lsposed", "Enhanced · LSPosed"),
    Sui("sui", "Zygisk-Sui ready"),
    Shizuku("shizuku", "Shizuku ready"),
    None("none", "Standard access"),
}

internal data class ElevatedStatusSnapshot(
    val tier: ElevatedTier = ElevatedTier.None,
    val lsposedActive: Boolean = false,
    val sensitiveNotificationsAllowed: Boolean = false,
    val backgroundClipboardAllowed: Boolean = false,
    val accessibilityEnabled: Boolean = false,
    val batteryOptimizationIgnored: Boolean = false,
    val suiAvailable: Boolean = false,
    val shizukuRunning: Boolean = false,
    val shizukuInstalled: Boolean = false,
    val adbEnabled: Boolean = false,
    val rootDetected: Boolean = false,
    val rootGranted: Boolean = false,
) {
    val isElevated: Boolean
        get() = tier == ElevatedTier.SuiActive || tier == ElevatedTier.ShizukuActive ||
            tier == ElevatedTier.AdbAppOps || tier == ElevatedTier.Lsposed ||
            sensitiveNotificationsAllowed || backgroundClipboardAllowed

    /** True when either Zygisk-Sui or the Shizuku binder is live and ready to grant permissions. */
    val binderReady: Boolean
        get() = suiAvailable || shizukuRunning

    val providerDisplayName: String
        get() = when {
            suiAvailable -> "Zygisk-Sui"
            shizukuRunning || shizukuInstalled -> "Shizuku"
            else -> "Shizuku / Sui"
        }
}

/**
 * Pure + on-demand inspection and one-tap privilege grant via Zygisk-Sui, Shizuku,
 * USB/Wireless ADB (`conduit-daemon elevated grant`), or LSPosed.
 * Zero background polling or hidden timers.
 */
internal object ElevatedMode {
    const val SHIZUKU_PACKAGE = "moe.shizuku.privileged.api"
    const val PC_UNLOCK_COMMAND = "conduit-daemon elevated grant"
    private const val OP_READ_CLIPBOARD_IN_BACKGROUND = "android:read_clipboard_in_background"
    private const val OP_RECEIVE_SENSITIVE_NOTIFICATIONS = "android:receive_sensitive_notifications"

    private val suiInitialized = AtomicBoolean(false)
    @Volatile
    private var suiDetected = false
    @Volatile
    private var cachedRootGranted: Boolean? = null
    private val mainHandler by lazy { Handler(Looper.getMainLooper()) }

    fun hasSuBinary(): Boolean =
        listOf("/system/bin/su", "/system/xbin/su", "/sbin/su").any { path ->
            runCatching { java.io.File(path).exists() }.getOrDefault(false)
        }

    fun hasCachedRootGrant(): Boolean = cachedRootGranted == true

    fun probeRootGrantBlocking(): Boolean {
        cachedRootGranted?.let { return it }
        if (!hasSuBinary()) {
            cachedRootGranted = false
            return false
        }
        val ok =
            runCatching {
                val p = ProcessBuilder("su", "-c", "id").redirectErrorStream(true).start()
                val out = p.inputStream.bufferedReader().readText()
                p.waitFor(4L, TimeUnit.SECONDS) && p.exitValue() == 0 && out.contains("uid=0")
            }.getOrDefault(false)
        cachedRootGranted = ok
        return ok
    }

    fun grantViaRootBlocking(context: Context): Pair<Boolean, String> {
        if (!probeRootGrantBlocking()) {
            return false to "Root permission not granted for Conduit"
        }
        val pkg = context.packageName
        if (pkg.isEmpty() || !pkg.all { it.isLetterOrDigit() || it == '.' || it == '_' }) {
            return false to "Invalid package name"
        }
        val cmd =
            "cmd appops set $pkg RECEIVE_SENSITIVE_NOTIFICATIONS allow; " +
                "cmd appops set $pkg READ_CLIPBOARD allow; " +
                "cmd appops set $pkg WRITE_CLIPBOARD allow; " +
                "cmd appops set $pkg RUN_ANY_IN_BACKGROUND allow; " +
                "cmd appops set $pkg RUN_IN_BACKGROUND allow; " +
                "cmd appops set $pkg MANAGE_EXTERNAL_STORAGE allow; " +
                "dumpsys deviceidle whitelist +$pkg"
        return runCatching {
            val p = ProcessBuilder("su", "-c", cmd).redirectErrorStream(true).start()
            val out = p.inputStream.bufferedReader().readText().trim()
            val done = p.waitFor(10L, TimeUnit.SECONDS)
            if (!done) {
                p.destroyForcibly()
                return false to "Root grant timed out"
            }
            val ok = p.exitValue() == 0
            if (ok) cachedRootGranted = true
            ok to if (ok) "Enhanced access granted via Root" else out.ifBlank { "Root grant failed (exit ${p.exitValue()})" }
        }.getOrElse { err -> false to (err.message ?: "Root grant failed") }
    }

    fun grantViaRoot(
        context: Context,
        onComplete: (Boolean, String) -> Unit,
    ) {
        val appCtx = context.applicationContext
        Thread({
            val (ok, msg) = grantViaRootBlocking(appCtx)
            mainHandler.post { onComplete(ok, msg) }
        }, "conduit-root-grant").apply { isDaemon = true; start() }
    }

    fun startShellClipboardViaRootBlocking(
        context: Context,
        socketName: String,
        authToken: String,
        userId: Int,
    ): Pair<Boolean, String> {
        if (!probeRootGrantBlocking()) return false to "Root permission not granted"
        val apkPath = context.applicationContext.applicationInfo?.sourceDir.orEmpty()
        if (apkPath.isEmpty() || !apkPath.endsWith(".apk") || !java.io.File(apkPath).isFile ||
            !apkPath.all { it.isLetterOrDigit() || it in "/._-+=" }
        ) {
            return false to "Invalid Conduit APK path"
        }
        if (socketName.isEmpty() || !socketName.all { it.isLetterOrDigit() || it == '_' }) {
            return false to "Invalid socket name"
        }
        if (authToken.length < 16 || !authToken.all { it.isLetterOrDigit() }) {
            return false to "Invalid auth token"
        }
        if (userId < 0) return false to "Invalid userId"
        val shellCmd =
            "CLASSPATH=$apkPath /system/bin/app_process /system/bin --nice-name=conduit_clip_shell " +
                "com.conduit.sync.SuiShellClipboardMain $socketName $authToken $userId </dev/null >/dev/null 2>&1 &"
        return runCatching {
            val p = ProcessBuilder("su", "2000", "-c", shellCmd).redirectErrorStream(true).start()
            val ok = p.waitFor(5L, TimeUnit.SECONDS) && p.exitValue() == 0
            ok to if (ok) "Launched uid 2000 clipboard worker via Root" else "Root shell launch failed"
        }.getOrElse { err -> false to (err.message ?: "Root shell launch failed") }
    }

    /**
     * Probes Zygisk-Sui once per process. Safe to call in unit tests (falls back gracefully
     * when Android framework / binder classes are absent).
     */
    fun ensureSuiInitialized(context: Context): Boolean {
        if (suiDetected && runCatching { Shizuku.pingBinder() }.getOrDefault(false)) return true
        val ok = runCatching { Sui.init(context.packageName) }.getOrDefault(false)
        if (ok) {
            suiDetected = true
            suiInitialized.set(true)
            Log.i(ELEVATED_TAG, "Zygisk-Sui detected and initialized")
        }
        return ok
    }

    fun isSuiAvailable(context: Context): Boolean {
        val inited = ensureSuiInitialized(context)
        val isSuiFlag = runCatching { Sui.isSui() }.getOrDefault(false)
        val binderAlive = runCatching { Shizuku.pingBinder() }.getOrDefault(false)
        return (inited || isSuiFlag) && binderAlive
    }

    fun isShizukuBinderRunning(): Boolean =
        runCatching { Shizuku.pingBinder() }.getOrDefault(false)

    fun selectTier(
        lsposedActive: Boolean,
        sensitiveNotificationsAllowed: Boolean,
        backgroundClipboardAllowed: Boolean,
        shizukuInstalled: Boolean,
        suiAvailable: Boolean = false,
        shizukuRunning: Boolean = false,
        suiOrShizukuGranted: Boolean = false,
    ): ElevatedTier =
        when {
            suiAvailable && (suiOrShizukuGranted || backgroundClipboardAllowed || sensitiveNotificationsAllowed) ->
                ElevatedTier.SuiActive
            shizukuRunning && (suiOrShizukuGranted || backgroundClipboardAllowed || sensitiveNotificationsAllowed) ->
                ElevatedTier.ShizukuActive
            sensitiveNotificationsAllowed || backgroundClipboardAllowed -> ElevatedTier.AdbAppOps
            lsposedActive -> ElevatedTier.Lsposed
            suiAvailable -> ElevatedTier.Sui
            shizukuRunning || shizukuInstalled -> ElevatedTier.Shizuku
            else -> ElevatedTier.None
        }

    fun adbShellCommand(packageName: String = "com.conduit.sync"): String =
        "adb shell \"cmd appops set $packageName RECEIVE_SENSITIVE_NOTIFICATIONS allow; " +
            "cmd appops set $packageName READ_CLIPBOARD allow; " +
            "dumpsys deviceidle whitelist +$packageName\""

    private fun checkAppOpExplicitlyAllowed(
        context: Context,
        opName: String,
    ): Boolean =
        runCatching {
            val appOps = context.getSystemService(AppOpsManager::class.java) ?: return false
            appOps.unsafeCheckOpNoThrow(opName, Process.myUid(), context.packageName) ==
                AppOpsManager.MODE_ALLOWED
        }.getOrDefault(false)

    fun hasSuiOrShizukuPermission(context: Context): Boolean {
        ensureSuiInitialized(context)
        val alive = runCatching { Shizuku.pingBinder() }.getOrDefault(false)
        if (!alive) return false
        return runCatching {
            Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
        }.getOrDefault(false)
    }

    fun hasBackgroundClipboardOp(context: Context): Boolean =
        hasSuiOrShizukuPermission(context) ||
            hasCachedRootGrant() ||
            runCatching {
                context.checkSelfPermission("android.permission.READ_CLIPBOARD_IN_BACKGROUND") ==
                    PackageManager.PERMISSION_GRANTED
            }.getOrDefault(false) ||
            checkAppOpExplicitlyAllowed(context, OP_READ_CLIPBOARD_IN_BACKGROUND)

    fun hasSensitiveNotificationsOp(context: Context): Boolean =
        checkAppOpExplicitlyAllowed(context, OP_RECEIVE_SENSITIVE_NOTIFICATIONS)

    fun isShizukuInstalled(context: Context): Boolean =
        runCatching {
            context.packageManager.getPackageInfo(SHIZUKU_PACKAGE, 0) != null
        }.getOrDefault(false)

    fun inspect(context: Context): ElevatedStatusSnapshot {
        val lsposed = ClipboardAccess.isLsposedActive()
        val suiOrShizukuGranted = hasSuiOrShizukuPermission(context)
        val bgOp = hasBackgroundClipboardOp(context)
        val bgClip = bgOp || lsposed
        val sensitive = hasSensitiveNotificationsOp(context)
        val accessibility = ClipboardAccess.isAccessibilityEnabled(context)
        val batteryIgnored =
            runCatching {
                context
                    .getSystemService(PowerManager::class.java)
                    ?.isIgnoringBatteryOptimizations(context.packageName) == true
            }.getOrDefault(false)
        val sui = isSuiAvailable(context)
        val shizukuRun = isShizukuBinderRunning()
        val shizukuPkg = isShizukuInstalled(context)
        val adbEnabled =
            runCatching {
                AndroidSettings.Global.getInt(
                    context.contentResolver,
                    AndroidSettings.Global.ADB_ENABLED,
                    0,
                ) == 1
            }.getOrDefault(false)
        val tier =
            selectTier(
                lsposedActive = lsposed,
                sensitiveNotificationsAllowed = sensitive,
                backgroundClipboardAllowed = bgOp,
                shizukuInstalled = shizukuPkg,
                suiAvailable = sui,
                shizukuRunning = shizukuRun,
                suiOrShizukuGranted = suiOrShizukuGranted,
            )
        return ElevatedStatusSnapshot(
            tier = tier,
            lsposedActive = lsposed,
            sensitiveNotificationsAllowed = sensitive,
            backgroundClipboardAllowed = bgClip,
            accessibilityEnabled = accessibility,
            batteryOptimizationIgnored = batteryIgnored,
            suiAvailable = sui,
            shizukuRunning = shizukuRun,
            shizukuInstalled = shizukuPkg,
            adbEnabled = adbEnabled,
            rootDetected = hasSuBinary(),
            rootGranted = hasCachedRootGrant(),
        )
    }

    /**
     * Requests Sui/Shizuku permission if needed, then binds [ElevatedGrantUserService] to grant
     * Conduit's AppOps and battery exemption directly on-device.
     */
    fun grantViaSuiOrShizuku(
        context: Context,
        onComplete: (Boolean, String) -> Unit,
    ) {
        val appCtx = context.applicationContext
        ensureSuiInitialized(appCtx)
        val alive = runCatching { Shizuku.pingBinder() }.getOrDefault(false)
        Log.i(ELEVATED_TAG, "grantViaSuiOrShizuku: suiDetected=$suiDetected alive=$alive")
        if (!alive) {
            mainHandler.post {
                onComplete(false, "Zygisk-Sui / Shizuku service is not running")
            }
            return
        }
        val granted =
            runCatching { Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED }
                .getOrDefault(false)
        if (granted) {
            Log.i(ELEVATED_TAG, "Sui/Shizuku permission already granted; binding UserService")
            bindAndRunGrant(appCtx, onComplete)
            return
        }
        val permanentlyDenied =
            runCatching { Shizuku.shouldShowRequestPermissionRationale() }.getOrDefault(false)
        if (permanentlyDenied) {
            Log.w(ELEVATED_TAG, "Sui/Shizuku permission previously denied with rationale")
            mainHandler.post {
                onComplete(false, "Permission was denied in Sui / Shizuku — allow Conduit in Sui / Shizuku manager")
            }
            return
        }
        val listener = object : Shizuku.OnRequestPermissionResultListener {
            override fun onRequestPermissionResult(requestCode: Int, grantResult: Int) {
                if (requestCode != SHIZUKU_PERMISSION_REQ_CODE) return
                runCatching { Shizuku.removeRequestPermissionResultListener(this) }
                Log.i(ELEVATED_TAG, "Sui/Shizuku permission result: grantResult=$grantResult")
                if (grantResult == PackageManager.PERMISSION_GRANTED) {
                    bindAndRunGrant(appCtx, onComplete)
                } else {
                    mainHandler.post { onComplete(false, "Permission denied in Sui / Shizuku") }
                }
            }
        }
        runCatching {
            Shizuku.addRequestPermissionResultListener(listener)
            Log.i(ELEVATED_TAG, "Requesting Sui/Shizuku permission (code=$SHIZUKU_PERMISSION_REQ_CODE)")
            Shizuku.requestPermission(SHIZUKU_PERMISSION_REQ_CODE)
        }.onFailure { err ->
            runCatching { Shizuku.removeRequestPermissionResultListener(listener) }
            Log.w(ELEVATED_TAG, "Shizuku/Sui permission request failed", err)
            mainHandler.post { onComplete(false, "Could not request Sui/Shizuku permission: ${err.message}") }
        }
    }

    private fun bindAndRunGrant(
        appCtx: Context,
        onComplete: (Boolean, String) -> Unit,
    ) {
        val args =
            Shizuku.UserServiceArgs(
                ComponentName(appCtx.packageName, ElevatedGrantUserService::class.java.name),
            )
                .daemon(false)
                .processNameSuffix("elevated_grant")
                .debuggable(false)
                .version(runCatching { appCtx.packageManager.getPackageInfo(appCtx.packageName, 0).longVersionCode.toInt() }.getOrDefault(1))
        val finished = AtomicBoolean(false)
        val conn = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                if (service == null || !service.pingBinder()) {
                    if (finished.compareAndSet(false, true)) {
                        mainHandler.post { onComplete(false, "Privileged service binder unavailable") }
                    }
                    return
                }
                Thread {
                    var ok = false
                    var msg = "Grant failed"
                    val data = Parcel.obtain()
                    val reply = Parcel.obtain()
                    try {
                        data.writeInterfaceToken(ElevatedGrantUserService.DESCRIPTOR)
                        data.writeString(appCtx.packageName)
                        if (service.transact(ElevatedGrantUserService.TX_GRANT, data, reply, 0)) {
                            reply.readException()
                            ok = reply.readInt() == 1
                            msg = reply.readString().orEmpty().ifBlank { if (ok) "Enhanced access granted" else "Grant failed" }
                        }
                    } catch (e: Throwable) {
                        Log.w(ELEVATED_TAG, "UserService grant transaction failed", e)
                        msg = e.message ?: "Grant transaction failed"
                    } finally {
                        reply.recycle()
                        data.recycle()
                        runCatching { Shizuku.unbindUserService(args, this, true) }
                    }
                    if (finished.compareAndSet(false, true)) {
                        mainHandler.post { onComplete(ok, msg) }
                    }
                }.start()
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                if (finished.compareAndSet(false, true)) {
                    mainHandler.post { onComplete(false, "Privileged service disconnected") }
                }
            }
        }
        val timeout = Runnable {
            if (finished.compareAndSet(false, true)) {
                Log.w(ELEVATED_TAG, "Timed out waiting for ElevatedGrantUserService")
                runCatching { Shizuku.unbindUserService(args, conn, true) }
                onComplete(false, "Timed out waiting for Sui / Shizuku service")
            }
        }
        mainHandler.postDelayed(timeout, 8_000L)
        runCatching {
            Shizuku.bindUserService(args, conn)
        }.onFailure { err ->
            mainHandler.removeCallbacks(timeout)
            Log.w(ELEVATED_TAG, "bindUserService failed", err)
            if (finished.compareAndSet(false, true)) {
                mainHandler.post { onComplete(false, "Could not bind Sui/Shizuku service: ${err.message}") }
            }
        }
    }

    /**
     * Single-shot, zero-idle-cost APK install via Zygisk-Sui / Shizuku UserService.
     * Returns null when neither Sui nor Shizuku is running and already granted.
     */
    fun installApkViaBinderBlocking(
        context: Context,
        uri: Uri,
        sizeBytes: Long,
    ): Pair<Boolean, String>? {
        val appCtx = context.applicationContext
        val sui = isSuiAvailable(appCtx)
        val shizuku = isShizukuBinderRunning()
        if (!sui && !shizuku) return null
        val granted =
            runCatching { Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED }
                .getOrDefault(false)
        if (!granted) return null
        val pfd =
            runCatching { appCtx.contentResolver.openFileDescriptor(uri, "r") }.getOrNull()
                ?: return false to "Could not open APK file descriptor"

        val args =
            Shizuku.UserServiceArgs(
                ComponentName(appCtx.packageName, ElevatedGrantUserService::class.java.name),
            )
                .daemon(false)
                .processNameSuffix("elevated_install")
                .debuggable(false)
                .version(
                    runCatching {
                        appCtx.packageManager.getPackageInfo(appCtx.packageName, 0).longVersionCode.toInt()
                    }.getOrDefault(1),
                )

        val latch = CountDownLatch(1)
        val resultRef = AtomicReference<Pair<Boolean, String>?>(null)
        val conn = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                if (service == null || !service.pingBinder()) {
                    resultRef.compareAndSet(null, false to "Privileged service binder unavailable")
                    latch.countDown()
                    return
                }
                Thread({
                    var outcome: Pair<Boolean, String> = false to "APK install failed"
                    val data = Parcel.obtain()
                    val reply = Parcel.obtain()
                    try {
                        data.writeInterfaceToken(ElevatedGrantUserService.DESCRIPTOR)
                        data.writeLong(sizeBytes)
                        data.writeFileDescriptor(pfd.fileDescriptor)
                        if (service.transact(ElevatedGrantUserService.TX_INSTALL_APK, data, reply, 0)) {
                            reply.readException()
                            val ok = reply.readInt() == 1
                            val msg = reply.readString().orEmpty().ifBlank { if (ok) "Success" else "Install failed" }
                            outcome = ok to msg
                        }
                    } catch (e: Throwable) {
                        Log.w(ELEVATED_TAG, "UserService APK install transaction failed", e)
                        outcome = false to (e.message ?: "APK install transaction failed")
                    } finally {
                        reply.recycle()
                        data.recycle()
                        runCatching { Shizuku.unbindUserService(args, this, true) }
                    }
                    resultRef.compareAndSet(null, outcome)
                    latch.countDown()
                }, "conduit-sui-apk-tx").apply { isDaemon = true; start() }
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                resultRef.compareAndSet(null, false to "Privileged service disconnected")
                latch.countDown()
            }
        }
        try {
            val bound = runCatching {
                Shizuku.bindUserService(args, conn)
                true
            }.getOrElse { err ->
                resultRef.compareAndSet(null, false to "Could not bind Sui/Shizuku service: ${err.message}")
                latch.countDown()
                false
            }
            if (bound && !latch.await(95L, TimeUnit.SECONDS)) {
                runCatching { Shizuku.unbindUserService(args, conn, true) }
                resultRef.compareAndSet(null, false to "Timed out waiting for Sui/Shizuku APK install")
            }
            return resultRef.get() ?: (false to "APK install failed")
        } finally {
            runCatching { pfd.close() }
        }
    }

    fun startShellClipboardLauncherBlocking(
        context: Context,
        socketName: String,
        authToken: String,
        userId: Int,
    ): Pair<Boolean, String> {
        val appCtx = context.applicationContext
        if (!hasSuiOrShizukuPermission(appCtx)) {
            return false to "Sui/Shizuku permission not granted"
        }
        val apkPath = appCtx.applicationInfo?.sourceDir.orEmpty()
        if (apkPath.isBlank()) return false to "Missing application APK path"

        val args =
            Shizuku.UserServiceArgs(
                ComponentName(appCtx.packageName, ElevatedGrantUserService::class.java.name),
            )
                .daemon(false)
                .processNameSuffix("shell_clip_launch")
                .debuggable(false)
                .version(
                    runCatching {
                        appCtx.packageManager.getPackageInfo(appCtx.packageName, 0).longVersionCode.toInt()
                    }.getOrDefault(1),
                )

        val latch = CountDownLatch(1)
        val resultRef = AtomicReference<Pair<Boolean, String>?>(null)
        val conn = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                if (service == null || !service.pingBinder()) {
                    resultRef.compareAndSet(null, false to "Privileged launcher binder unavailable")
                    latch.countDown()
                    return
                }
                Thread({
                    var outcome: Pair<Boolean, String> = false to "Shell clipboard launch failed"
                    val data = Parcel.obtain()
                    val reply = Parcel.obtain()
                    try {
                        data.writeInterfaceToken(ElevatedGrantUserService.DESCRIPTOR)
                        data.writeString(apkPath)
                        data.writeString(socketName)
                        data.writeString(authToken)
                        data.writeInt(userId)
                        if (service.transact(ElevatedGrantUserService.TX_START_SHELL_CLIPBOARD, data, reply, 0)) {
                            reply.readException()
                            val ok = reply.readInt() == 1
                            val msg = reply.readString().orEmpty()
                            outcome = ok to msg.ifBlank { if (ok) "Launched" else "Launch failed" }
                        }
                    } catch (e: Throwable) {
                        Log.w(ELEVATED_TAG, "Shell clipboard launch transaction failed", e)
                        outcome = false to (e.message ?: "Shell clipboard launch failed")
                    } finally {
                        reply.recycle()
                        data.recycle()
                        runCatching {
                            val d = Parcel.obtain()
                            val r = Parcel.obtain()
                            try {
                                d.writeInterfaceToken(ElevatedGrantUserService.DESCRIPTOR)
                                service.transact(ElevatedGrantUserService.TX_DESTROY, d, r, IBinder.FLAG_ONEWAY)
                            } finally {
                                r.recycle()
                                d.recycle()
                            }
                        }
                        runCatching { Shizuku.unbindUserService(args, this, true) }
                    }
                    resultRef.compareAndSet(null, outcome)
                    latch.countDown()
                }, "conduit-sui-clip-launch").apply { isDaemon = true; start() }
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                resultRef.compareAndSet(null, false to "Privileged launcher disconnected")
                latch.countDown()
            }
        }
        val bound = runCatching {
            Shizuku.bindUserService(args, conn)
            true
        }.getOrElse { err ->
            resultRef.compareAndSet(null, false to "Could not bind launcher: ${err.message}")
            latch.countDown()
            false
        }
        if (bound && !latch.await(15L, TimeUnit.SECONDS)) {
            runCatching { Shizuku.unbindUserService(args, conn, true) }
            resultRef.compareAndSet(null, false to "Timed out launching shell clipboard worker")
        }
        return resultRef.get() ?: (false to "Shell clipboard launch failed")
    }

    fun openDeveloperOptions(context: Context) {
        val devIntent =
            Intent(AndroidSettings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { context.startActivity(devIntent) }
            .onFailure {
                runCatching {
                    context.startActivity(
                        Intent(AndroidSettings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                    )
                }
            }
    }

    fun openShizuku(context: Context) {
        val launch = context.packageManager.getLaunchIntentForPackage(SHIZUKU_PACKAGE)
        if (launch != null) {
            runCatching {
                context.startActivity(launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                return
            }
        }
        runCatching {
            context.startActivity(
                Intent(Intent.ACTION_VIEW, Uri.parse("https://shizuku.rikka.app/"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
    }
}
