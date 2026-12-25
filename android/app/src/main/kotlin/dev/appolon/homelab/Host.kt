package dev.appolon.homelab

import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.util.Log
import android.view.HapticFeedbackConstants
import android.view.View
import java.lang.ref.WeakReference

/** What the build is, without a generated `BuildConfig`. */
internal object BuildInfo {
    fun debuggable(context: Context): Boolean =
        context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
}

/**
 * Every function Rust calls, from any thread. Each one works without an Activity, or does nothing.
 * `crates/android_host/src/java.rs` lists them.
 */
internal object Host {
    lateinit var app: Application

    val main = Handler(Looper.getMainLooper())

    /** The Activity, from its creation to its end. Used on the main thread only. */
    private var current: WeakReference<MainActivity>? = null
    val activity: MainActivity?
        get() = current?.get()?.takeUnless { it.isDestroyed || it.isFinishing }

    fun attach(activity: MainActivity) {
        current = WeakReference(activity)
    }

    fun detach(activity: MainActivity) {
        if (current?.get() === activity) current = null
    }

    /** Runs on the main thread, where a failure is logged and does not end the app. */
    fun onMain(what: String, work: () -> Unit) {
        val run = Runnable {
            try {
                work()
            } catch (error: Exception) {
                Log.w(Native.TAG, "$what failed: ${error.javaClass.simpleName}")
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else main.post(run)
    }

    /** As [onMain], for a request that Rust waits on: a failure answers it with nothing. */
    private fun ask(what: String, token: Long, work: () -> Unit) {
        main.post {
            try {
                work()
            } catch (error: Exception) {
                Log.w(Native.TAG, "$what failed: ${error.javaClass.simpleName}")
                Native.answer(token, null)
            }
        }
    }

    @JvmStatic
    fun filesDir(): String = app.filesDir.path

    @JvmStatic
    fun cacheDir(): String = app.cacheDir.path

    @JvmStatic
    fun seal(alias: String, plain: ByteArray): ByteArray = Secrets.seal(alias, plain)

    @JvmStatic
    fun open(alias: String, sealed: ByteArray): ByteArray? = Secrets.open(alias, sealed)

    @JvmStatic
    fun systemRoots(): String = SystemRoots.pem()

    // Connectivity

    @JvmStatic
    fun isOnline(): Boolean {
        val manager = app.getSystemService(ConnectivityManager::class.java) ?: return true
        val network = manager.activeNetwork ?: return false
        // A home network without internet still reaches the servers on it.
        return manager.getNetworkCapabilities(network) != null
    }

    @JvmStatic
    fun watchConnectivity() {
        val manager = app.getSystemService(ConnectivityManager::class.java) ?: return
        manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = Native.connectivity(true)

            override fun onLost(network: Network) = Native.connectivity(false)

            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) =
                Native.connectivity(true)
        }, main)
    }

    @JvmStatic
    fun hasOrbot(): Boolean = try {
        app.packageManager.getPackageInfo("org.torproject.android", 0)
        true
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    // Web

    @JvmStatic
    fun openWeb(url: String, title: String, login: Boolean, authUrl: String) =
        onMain("opening a page") { activity?.openWeb(WebPage(url, title, login, authUrl)) }

    @JvmStatic
    fun openExternal(url: String) = onMain("opening a link") {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
            .addCategory(Intent.CATEGORY_BROWSABLE)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        // Links to the dashboard belong to this app, so a plain intent would come straight back.
        val own = app.packageManager.resolveActivity(intent, 0)?.activityInfo?.packageName
        if (own == app.packageName) {
            intent.selector = Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com"))
                .addCategory(Intent.CATEGORY_BROWSABLE)
        }
        (activity ?: app).startActivity(intent)
    }

    @JvmStatic
    fun webCookies(token: Long, url: String) = ask("reading cookies", token) {
        Native.answer(token, Cookies.read(url))
    }

    /** `cookies` holds one `Set-Cookie` value a line. */
    @JvmStatic
    fun setWebCookies(token: Long, url: String, cookies: String) = ask("saving cookies", token) {
        Cookies.replace(url, cookies.lines().filter { it.isNotBlank() }) { saved ->
            Native.answer(token, if (saved) "" else null)
        }
    }

    @JvmStatic
    fun clearWebCookies(token: Long) = ask("clearing cookies", token) {
        Cookies.clear { Native.answer(token, "") }
    }

    /** The sign-in the web view was opened for is done, or did not work out. */
    @JvmStatic
    fun closeLogin(done: Boolean) = onMain("closing the sign-in page") {
        activity?.web?.loginEnded(done)
    }

    /** `name` is the app as its own web page calls itself, such as `Radarr`. */
    @JvmStatic
    fun findKey(token: Long, name: String, url: String) = ask("looking for a key", token) {
        KeyFinder.start(app, token, name, url)
    }

    @JvmStatic
    fun stopFinding(token: Long) = onMain("stopping a search") { KeyFinder.stop(token) }

    // Notifications and background work

    @JvmStatic
    fun notice(key: String, channel: String, group: String, title: String, body: String, link: String) {
        try {
            Notices.post(app, key, channel, group, title, body, link)
        } catch (error: Exception) {
            Log.w(Native.TAG, "posting a notification failed: ${error.javaClass.simpleName}")
        }
    }

    @JvmStatic
    fun notificationPermission(token: Long, ask: Boolean) = ask("asking for notifications", token) {
        Prompts.notifications(token, ask)
    }

    @JvmStatic
    fun scheduleCheck(millis: Long) = Checks.plan(app, millis)

    @JvmStatic
    fun checkDone(job: Int, planned: Boolean) = onMain("ending a check") { CheckService.done(job, planned) }

    /** Rust wrote a new `glance.json`. */
    @JvmStatic
    fun glanceChanged() = onMain("updating the home screen") { Glance.publish(app) }

    // Device

    @JvmStatic
    fun copy(text: String, sensitive: Boolean) = onMain("copying") {
        val clip = ClipData.newPlainText("", text)
        if (sensitive) {
            clip.description.extras = PersistableBundle().apply {
                // The constant is new in Android 13, and keyboards read the name before it too.
                putBoolean(
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        ClipDescription.EXTRA_IS_SENSITIVE
                    } else {
                        "android.content.extra.IS_SENSITIVE"
                    },
                    true,
                )
            }
        }
        app.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(clip)
    }

    @JvmStatic
    fun share(text: String) = onMain("sharing") {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
        val chooser = Intent.createChooser(send, null)
        activity?.startActivity(chooser)
            ?: app.startActivity(chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** `kind` is the order of `model::Haptic`. */
    @JvmStatic
    fun haptic(kind: Int) = onMain("a vibration") {
        val view: View = activity?.window?.decorView ?: return@onMain
        val modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
        view.performHapticFeedback(
            when (kind) {
                0 -> HapticFeedbackConstants.CLOCK_TICK
                1 -> if (modern) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.CONTEXT_CLICK
                2 -> if (modern) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
                else -> HapticFeedbackConstants.LONG_PRESS
            },
        )
    }

    @JvmStatic
    fun authenticate(token: Long, reason: String) = ask("asking for the screen lock", token) {
        val activity = activity
        if (activity == null) {
            Native.answer(token, null)
        } else {
            Prompts.authenticate(activity, reason) { Native.answer(token, if (it) "" else null) }
        }
    }

    /** `request` is the server's JSON, and `hash` that of the client data Rust made for `origin`. */
    @JvmStatic
    fun passkey(token: Long, origin: String, request: String, hash: ByteArray) =
        ask("asking for a passkey", token) { Passkeys.get(activity, token, origin, request, hash) }

    @JvmStatic
    fun stopPasskey(token: Long) = onMain("stopping a passkey request") { Passkeys.stop(token) }

    @JvmStatic
    fun scanQr(token: Long) = ask("opening the camera", token) { Prompts.scan(token) }

    @JvmStatic
    fun pickFile(token: Long, types: String) = ask("opening the file picker", token) {
        Prompts.file(token, types.lines().filter { it.isNotBlank() })
    }

    /** One `name=value` a line, with the color as a signed decimal. */
    @JvmStatic
    fun systemColors(): String = SystemColors.read(app)

    // The window

    /** The interface drew its first page, so the splash screen can go. */
    @JvmStatic
    fun ready() {
        Splash.release()
        onMain("reporting the first page") { activity?.onReady() }
    }

    /** Rust cannot start. `reason` is what the user reads. */
    @JvmStatic
    fun failed(reason: String) {
        Splash.release()
        onMain("showing a failure") { activity?.showFailure(reason) }
    }

    /** Whether the focused field takes a number, which GPUI does not say. */
    @JvmStatic
    fun numberKeyboard(number: Boolean) = onMain("choosing the keyboard") {
        KeyboardHost.numbers = number
        activity?.keyboardChanged()
    }

    @JvmStatic
    fun holdBack(held: Boolean) = onMain("holding back") {
        Back.held = held
        activity?.back?.update()
    }

    @JvmStatic
    fun leave() = onMain("leaving") { activity?.moveTaskToBack(true) }

    @JvmStatic
    fun darkStatusIcons(dark: Boolean) = onMain("coloring the status bar") {
        MainActivity.darkIcons = dark
        activity?.applyBars()
    }

    @JvmStatic
    fun setAppLock(enabled: Boolean) = onMain("changing the app lock") { Lock.enable(app, enabled) }
}
