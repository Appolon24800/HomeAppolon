package dev.appolon.homelab

import android.annotation.SuppressLint
import android.app.Activity
import android.app.Notification
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Region
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.service.quicksettings.TileService
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.widget.FrameLayout
import androidx.core.view.WindowCompat

/**
 * Holds the surface Rust draws on, and above it the web view and the lock. The class name is that
 * of the Kotlin app, so launcher icons on a home screen stay where they are.
 *
 * The manifest declares every configuration change, so rotation does not recreate it. If Android
 * recreates it anyway, the interface lives on in the process and gets the new surface.
 */
class MainActivity : Activity() {
    private lateinit var root: FrameLayout
    private lateinit var keyboard: KeyboardHost
    private lateinit var lock: Lock
    internal lateinit var web: WebPane
        private set
    internal lateinit var back: Back
        private set
    private var failure: FailureView? = null

    /** Whether something of Android's own covers the interface and takes the touches. */
    private val covered: Boolean
        // The lock can cover the window while the Activity is still being set up.
        get() = failure != null || (this::web.isInitialized && web.open) ||
            (this::lock.isInitialized && lock.shown)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        edgeToEdge()
        root = Root(this)
        // Android would tint the whole surface while a hardware key is in use.
        root.defaultFocusHighlightEnabled = false
        setContentView(root)
        val surface = SurfaceView(this).apply {
            isFocusable = true
            isFocusableInTouchMode = true
            defaultFocusHighlightEnabled = false
        }
        root.addView(surface, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        keyboard = KeyboardHost(
            activity = this,
            fallbackFocusView = surface,
            onIme = Native::ime,
            onKey = Native::key,
        )
        keyboard.attach(root)
        Splash.hold(root, surface)
        web = WebPane(this, root)
        lock = Lock(this, root)
        back = Back(this)
        surface.requestFocus()
        Host.attach(this)

        if (!Native.start(this)) {
            Splash.release()
            showFailure(getString(R.string.failure_native))
            return
        }
        InsetsHost.attach(root, web)
        Native.attach(this)
        reportSystem(resources.configuration)
        SurfaceHost.attach(surface)
        back.update()
        Checks.ensure(this)
        web.restore(savedInstanceState)
        // A recreated Activity gets its old intent again, whose link was opened already.
        if (savedInstanceState == null) forward(intent)
    }

    /** `singleTask` delivers a link here while the Activity exists. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        forward(intent)
    }

    override fun onStart() {
        super.onStart()
        Host.attach(this)
        lock.started()
        if (Native.started) Native.visible(true)
    }

    override fun onResume() {
        super.onResume()
        if (Native.started) {
            SurfaceHost.resume()
            Native.resumed()
        }
        web.resume()
        lock.resumed()
        Prompts.resumed(this)
    }

    override fun onPause() {
        web.pause()
        if (Native.started) {
            Native.cancelTouches()
            Native.paused()
            SurfaceHost.pause()
        }
        super.onPause()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) lock.focused() else lock.unfocused()
        if (!hasFocus && Native.started) Native.cancelTouches()
    }

    override fun onStop() {
        lock.stopped()
        if (Native.started) Native.visible(false)
        Splash.skipOnReturn(this)
        super.onStop()
    }

    override fun onDestroy() {
        web.destroy()
        // A newer Activity may have taken over already.
        val last = Host.activity
        Host.detach(this)
        if ((last == null || last === this) && Native.started) Native.destroyed()
        super.onDestroy()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        web.save(outState)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (Native.started) reportSystem(newConfig)
        web.themeChanged(newConfig)
        applyBars()
    }

    private fun reportSystem(configuration: Configuration) =
        Native.systemChanged(isNight(configuration), configuration.fontScale)

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val result = data.takeIf { resultCode == RESULT_OK }
        if (!web.onActivityResult(requestCode, result)) {
            Prompts.onActivityResult(this, requestCode, result)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (!web.onPermissions(requestCode)) Prompts.onPermissions(this, requestCode)
    }

    /**
     * Every touch goes to Rust before the views, so that a cancellation cannot be lost. Those of a
     * back gesture go to Android alone.
     */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (covered || !Native.started) return super.dispatchTouchEvent(event)
        // Rust matches the finger to its own frames, so it wants every report as it comes.
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            window.decorView.requestUnbufferedDispatch(event)
        }
        val nanos = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            event.eventTimeNanos
        } else {
            event.eventTime * 1_000_000
        }
        return (!back.takes(event) && Native.motion(event, nanos)) || super.dispatchTouchEvent(event)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (covered || !Native.started || event.keyCode in SYSTEM_KEYS) {
            return super.dispatchKeyEvent(event)
        }
        if (keyboard.handleHardwareKey(event)) return true
        if (event.action == KeyEvent.ACTION_DOWN || event.action == KeyEvent.ACTION_UP) {
            Native.key(event.keyCode, event.action, event.metaState)
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    /** Only reached before Android 13, and by a back that [Back] left to Android. */
    @SuppressLint("GestureBackNavigation")
    @Deprecated("Replaced by OnBackInvokedCallback on Android 13 and later")
    override fun onBackPressed() = goBack()

    internal fun goBack() {
        when {
            lock.shown || failure != null -> moveTaskToBack(true)
            web.open -> web.back()
            Native.started -> Native.back()
            else -> moveTaskToBack(true)
        }
    }

    internal fun openWeb(page: WebPage) {
        Native.cancelTouches()
        web.show(page)
    }

    /** The first page is drawn. */
    internal fun onReady() {
        back.update()
        // Rust has only now told Android what a screen reader finds.
        applyReader()
    }

    internal fun showFailure(reason: String) {
        failure?.let(root::removeView)
        failure = FailureView(this, reason).also {
            root.addView(it, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
        coverChanged()
    }

    internal fun lockChanged() = lock.settingChanged()

    internal fun unlocked() = lock.unlocked()

    /** Passes a link or shared text to Rust, unless Recents only replays the first launch. */
    private fun forward(intent: Intent?) {
        if (intent == null) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val link = when (intent.action) {
            Intent.ACTION_VIEW -> intent.dataString
            Intent.ACTION_SEND -> shared(intent)
            Intent.ACTION_APPLICATION_PREFERENCES -> SETTINGS
            TileService.ACTION_QS_TILE_PREFERENCES -> QUEUE
            Intent.ACTION_MAIN ->
                SETTINGS.takeIf { intent.hasCategory(Notification.INTENT_CATEGORY_NOTIFICATION_PREFERENCES) }
            else -> null
        }
        if (link.isNullOrBlank()) return
        // A page left open would hide what the link opens.
        web.close(animate = false)
        Native.openLink(link)
    }

    private fun shared(intent: Intent): String? {
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim().orEmpty()
        val subject = intent.getStringExtra(Intent.EXTRA_SUBJECT)?.trim().orEmpty()
        val shared = text.ifEmpty { subject }.take(SHARE_LIMIT)
        return if (shared.isEmpty()) null else SHARE + Uri.encode(shared)
    }

    /** Draws behind the system bars and the camera. The pages keep clear of them by the insets. */
    @Suppress("DEPRECATION")
    private fun edgeToEdge() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        window.isStatusBarContrastEnforced = false
        window.isNavigationBarContrastEnforced = false
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            } else {
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        applyBars()
    }

    /** What a screen reader is told by Rust, kept here while something else covers the window. */
    private var reader: View.AccessibilityDelegate? = null

    /** Lets a screen reader into the web view, the lock or a failure, in place of what is below. */
    private fun applyReader() {
        val decor = window.decorView
        val rust = decor.accessibilityDelegate
        when {
            covered && rust != null -> {
                reader = rust
                decor.accessibilityDelegate = null
            }
            !covered && rust == null && reader != null -> {
                decor.accessibilityDelegate = reader
                reader = null
            }
            else -> return
        }
        decor.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
    }

    /** What covers the window changed. */
    internal fun coverChanged() {
        applyBars()
        applyReader()
    }

    internal fun applyBars() {
        val light = !isNight(resources.configuration)
        val native = covered
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = if (native) light else darkIcons
            isAppearanceLightNavigationBars = light
        }
    }

    /**
     * Android leaves out the parts of the window that only show the surface below, and works them
     * out at a layout, not while a view slides. With anything above the surface it draws it all.
     */
    private class Root(context: Context) : FrameLayout(context) {
        override fun gatherTransparentRegion(region: Region?): Boolean {
            // The surface and the keyboard's view, which draws nothing, are always there.
            if (childCount <= 2 || region == null) return super.gatherTransparentRegion(region)
            region.setEmpty()
            return true
        }
    }

    companion object {
        /** What the page under the status bar last asked for. */
        internal var darkIcons = false

        private const val SETTINGS = "homelab://arr/settings"
        private const val QUEUE = "homelab://arr/queue"
        private const val SHARE = "homelab://arr/share?text="
        private const val SHARE_LIMIT = 4_000

        private val SYSTEM_KEYS = setOf(
            KeyEvent.KEYCODE_BACK,
            KeyEvent.KEYCODE_VOLUME_UP,
            KeyEvent.KEYCODE_VOLUME_DOWN,
            KeyEvent.KEYCODE_VOLUME_MUTE,
            KeyEvent.KEYCODE_HEADSETHOOK,
            KeyEvent.KEYCODE_MEDIA_PLAY,
            KeyEvent.KEYCODE_MEDIA_PAUSE,
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
            KeyEvent.KEYCODE_MEDIA_NEXT,
            KeyEvent.KEYCODE_MEDIA_PREVIOUS,
        )

        internal fun isNight(configuration: Configuration): Boolean =
            configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
                Configuration.UI_MODE_NIGHT_YES
    }

    // gpui-mobile calls these by name, from its own thread.

    /** The focused field wants other keys. */
    internal fun keyboardChanged() = keyboard.optionsChanged()

    @Suppress("unused")
    fun gpuiShowKeyboard(keyboardType: Int, session: Long) =
        runOnUiThread { if (!covered) keyboard.show(keyboardType, session) }

    @Suppress("unused")
    fun gpuiConfigureIme(autocorrect: Int, autocapitalize: Int, suggestions: Int, action: Int) =
        runOnUiThread { keyboard.configure(autocorrect, autocapitalize, suggestions, action) }

    /** Offsets count UTF-16 units. */
    @Suppress("unused")
    fun gpuiPublishImeState(text: String, start: Int, end: Int, composingStart: Int, composingEnd: Int) =
        runOnUiThread { keyboard.publishState(text, start, end, composingStart, composingEnd) }

    @Suppress("unused")
    fun gpuiHideKeyboard(session: Long) = runOnUiThread { if (!covered) keyboard.hide(session) }

    @Suppress("unused")
    fun gpuiResetComposition(session: Long) = runOnUiThread { keyboard.resetComposition(session) }
}
