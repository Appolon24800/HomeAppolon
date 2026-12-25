package dev.appolon.homelab

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.KeyguardManager
import android.app.NotificationManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlin.concurrent.thread

/**
 * What needs the user's answer. Each request holds a token that Rust waits on, and gets exactly one
 * answer, also when no Activity is there or a second request replaces the first. Main thread only.
 */
internal object Prompts {
    private const val FILE = 11
    private const val SCAN = 12
    private const val NOTIFICATIONS = 13

    /** The largest file that is copied for Rust. Subtitles are far smaller. */
    private const val FILE_LIMIT = 64L * 1024 * 1024

    private const val DAY_MS = 24L * 60 * 60 * 1000

    /** The token behind each open request. It outlives the Activity, as the result does. */
    private val waiting = mutableMapOf<Int, Long>()

    /** Whether the user is in the system's settings to allow notifications. */
    private var inSettings = false

    private fun begin(code: Int, token: Long) {
        waiting.put(code, token)?.let { Native.answer(it, null) }
    }

    private fun end(code: Int, value: String?) {
        waiting.remove(code)?.let { Native.answer(it, value) }
    }

    /** Asks for a fingerprint, a face or the screen lock. Passes when none is set up. */
    fun authenticate(activity: Activity, reason: String, done: (Boolean) -> Unit) {
        val keyguard = activity.getSystemService(KeyguardManager::class.java)
        if (keyguard?.isDeviceSecure != true) return done(true)
        val builder = BiometricPrompt.Builder(activity).setTitle(reason)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            builder.setAllowedAuthenticators(
                BiometricManager.Authenticators.BIOMETRIC_WEAK or
                    BiometricManager.Authenticators.DEVICE_CREDENTIAL,
            )
        } else {
            @Suppress("DEPRECATION")
            builder.setDeviceCredentialAllowed(true)
        }
        builder.build().authenticate(
            CancellationSignal(),
            activity.mainExecutor,
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) =
                    done(true)

                override fun onAuthenticationError(code: Int, message: CharSequence) = done(false)
            },
        )
    }

    fun scan(token: Long) {
        val activity = Host.activity ?: return Native.answer(token, null)
        begin(SCAN, token)
        launch(activity, Intent(activity, ScanActivity::class.java), SCAN)
    }

    fun file(token: Long, types: List<String>) {
        val activity = Host.activity ?: return Native.answer(token, null)
        begin(FILE, token)
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(types.singleOrNull() ?: "*/*")
        if (types.size > 1) intent.putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
        launch(activity, intent, FILE)
    }

    @Suppress("DEPRECATION")
    private fun launch(activity: Activity, intent: Intent, code: Int) {
        try {
            activity.startActivityForResult(intent, code)
        } catch (_: ActivityNotFoundException) {
            end(code, null)
        }
    }

    fun onActivityResult(context: Context, code: Int, data: Intent?) {
        when (code) {
            SCAN -> end(SCAN, data?.getStringExtra(ScanActivity.TEXT))
            FILE -> {
                val uri = data?.data ?: return end(FILE, null)
                val token = waiting.remove(FILE) ?: return
                val app = context.applicationContext
                thread(name = "copy-file") { Native.answer(token, copy(app, uri)) }
            }
        }
    }

    /** Copies the file into the cache under its own name, whose ending says the format. */
    private fun copy(app: Context, uri: Uri): String? {
        val picked = File(app.cacheDir, "picked")
        // Earlier files were sent long ago. A recent one may still be on its way.
        picked.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - DAY_MS }
            ?.forEach { it.deleteRecursively() }
        val folder = File(picked, UUID.randomUUID().toString())
        return try {
            val resolver = app.contentResolver
            val given = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
            val name = given.orEmpty().map { if (it == '/' || it.isISOControl()) '_' else it }
                .joinToString("").takeLast(120).trim('.', ' ').ifEmpty { "file" }
            folder.mkdirs()
            val file = File(folder, name)
            val input = resolver.openInputStream(uri) ?: throw IOException("no data")
            input.use { source ->
                file.outputStream().use { target ->
                    val buffer = ByteArray(1 shl 16)
                    var total = 0L
                    while (true) {
                        val count = source.read(buffer)
                        if (count < 0) break
                        total += count
                        if (total > FILE_LIMIT) throw IOException("too large")
                        target.write(buffer, 0, count)
                    }
                }
            }
            file.path
        } catch (error: Exception) {
            Log.w(Native.TAG, "cannot read the picked file: ${error.javaClass.simpleName}")
            folder.deleteRecursively()
            null
        }
    }

    // Notifications

    private fun allowed(context: Context): Boolean =
        context.getSystemService(NotificationManager::class.java)?.areNotificationsEnabled() == true

    @SuppressLint("InlinedApi") // The permission is only asked for from Android 13.
    fun notifications(token: Long, ask: Boolean) {
        val activity = Host.activity
        if (allowed(Host.app) || !ask || activity == null) return answerNotifications(token)
        begin(NOTIFICATIONS, token)
        val store = activity.getSharedPreferences("shell", Context.MODE_PRIVATE)
        val permission = Manifest.permission.POST_NOTIFICATIONS
        val canAsk = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            activity.checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED &&
            (activity.shouldShowRequestPermissionRationale(permission) || !store.getBoolean("asked_notifications", false))
        if (canAsk) {
            store.edit().putBoolean("asked_notifications", true).apply()
            activity.requestPermissions(arrayOf(permission), NOTIFICATIONS)
        } else {
            // Android shows no question any more, so the user gets the page with the switch.
            inSettings = true
            activity.startActivity(
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName),
            )
        }
    }

    private fun answerNotifications(token: Long) =
        Native.answer(token, if (allowed(Host.app)) "" else null)

    fun onPermissions(context: Context, code: Int) {
        if (code == NOTIFICATIONS) end(code, if (allowed(context)) "" else null)
    }

    fun resumed(context: Context) {
        if (!inSettings) return
        inSettings = false
        end(NOTIFICATIONS, if (allowed(context)) "" else null)
    }
}
