package dev.appolon.homelab

import android.Manifest
import android.annotation.SuppressLint
import android.app.AlertDialog
import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslCertificate
import android.net.http.SslError
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.text.TextUtils
import android.util.Base64
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.animation.PathInterpolator
import android.webkit.CookieManager
import android.webkit.MimeTypeMap
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.core.graphics.Insets
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.net.URISyntaxException
import kotlin.concurrent.thread

internal data class WebPage(
    val url: String,
    val title: String,
    /** Closes by itself once a Pocket ID session cookie appears. */
    val login: Boolean,
    /** Where Pocket ID runs. */
    val authUrl: String,
)

/**
 * The in-app browser: a bar with close, reload and "open in browser", and the page below. It covers
 * the interface inside the same Activity, so it survives a tap on the launcher icon.
 *
 * Pages get no JavaScript bridge into the app.
 */
@SuppressLint("ViewConstructor")
internal class WebPane(private val activity: MainActivity, private val parent: FrameLayout) {
    private var page: WebPage? = null
    val open: Boolean get() = page != null

    private var pane: LinearLayout? = null
    private var holder: FrameLayout? = null
    private var view: WebView? = null
    private lateinit var titleText: TextView
    private lateinit var hostText: TextView
    private lateinit var progress: ProgressBar
    private lateinit var failure: LinearLayout

    private var safe = Insets.NONE
    private var ime = Insets.NONE
    private var night = MainActivity.isNight(activity.resources.configuration)

    private var video: View? = null
    private var videoDone: WebChromeClient.CustomViewCallback? = null

    private var upload: ValueCallback<Array<Uri>>? = null
    private var asked: PermissionRequest? = null

    /** Whether a question of this page is on screen. */
    var asking = false
        private set

    /** Hosts and certificates the user chose to trust, until the page closes. */
    private val trusted = mutableSetOf<String>()

    // Opening and closing

    fun show(next: WebPage) {
        if (!isWeb(next.url)) {
            Host.openExternal(next.url)
            return
        }
        close(animate = false)
        page = next
        val pane = build(next)
        parent.addView(pane, parent.childCountBelowLock(), FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        this.pane = pane
        applyInsets()
        load(next.url)
        pane.translationX = parent.width.toFloat()
        pane.animate().translationX(0f).setDuration(OPEN_MS).setInterpolator(EASE).start()
        pane.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED)
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        activity.coverChanged()
        activity.back.update()
        if (next.login) parent.postDelayed(watchSession, SESSION_MS)
    }

    fun close(animate: Boolean = true) {
        val pane = pane ?: return
        endVideo()
        parent.removeCallbacks(watchSession)
        upload?.onReceiveValue(null)
        upload = null
        asked?.deny()
        asked = null
        trusted.clear()
        val old = view
        old?.stopLoading()
        page = null
        this.pane = null
        view = null
        holder = null
        activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.getInsetsController(activity.window, pane).hide(WindowInsetsCompat.Type.ime())
        activity.coverChanged()
        activity.back.update()
        val remove = {
            parent.removeView(pane)
            old?.let(::end)
            Unit
        }
        if (animate) {
            pane.animate().translationX(parent.width.toFloat()).setDuration(CLOSE_MS)
                .setInterpolator(EASE).withEndAction(remove).start()
        } else {
            pane.animate().cancel()
            remove()
        }
        parent.requestApplyInsets()
    }

    /** The video, then the page's history, then the page itself. */
    fun back() {
        val view = view
        when {
            video != null -> endVideo()
            view != null && view.canGoBack() -> {
                backProgress(0f)
                view.goBack()
            }
            else -> close()
        }
    }

    /** Pulls the page aside a little under the finger, when going back would close it. */
    fun backProgress(progress: Float) {
        val pane = pane ?: return
        if (video != null || view?.canGoBack() == true) return
        pane.translationX = progress * pane.width * 0.12f
    }

    fun destroy() {
        page?.let { close(animate = false) }
    }

    fun resume() {
        view?.onResume()
    }

    fun pause() {
        view?.onPause()
    }

    /** Only the address, because a page's whole state can be too large for Android. */
    fun save(state: Bundle) {
        val page = page ?: return
        state.putStringArray(STATE, arrayOf(view?.url ?: page.url, page.title, page.url, page.authUrl))
        state.putBoolean(STATE_LOGIN, page.login)
    }

    fun restore(state: Bundle?) {
        val saved = state?.getStringArray(STATE)?.takeIf { it.size == 4 } ?: return
        val url = saved[0].takeIf(::isWeb) ?: saved[2]
        show(WebPage(url, saved[1], state.getBoolean(STATE_LOGIN), saved[3]))
        pane?.animate()?.cancel()
        pane?.translationX = 0f
    }

    fun insets(safe: Insets, ime: Insets) {
        this.safe = safe
        this.ime = ime
        applyInsets()
    }

    private fun applyInsets() {
        // The bar keeps its color beside the camera of a phone on its side.
        pane?.getChildAt(0)?.setPadding(safe.left, safe.top, safe.right, 0)
        holder?.setPadding(safe.left, 0, safe.right, maxOf(safe.bottom, ime.bottom))
    }

    /** Darkening is applied as a page is drawn, so a page of the other theme loads again. */
    fun themeChanged(configuration: Configuration) {
        val now = MainActivity.isNight(configuration)
        if (now == night) return
        night = now
        val page = page ?: return
        val url = view?.url ?: page.url
        show(page.copy(url = url))
        pane?.animate()?.cancel()
        pane?.translationX = 0f
    }

    // Signing in

    private val watchSession = object : Runnable {
        override fun run() {
            val page = page ?: return
            if (Cookies.hasSession(page.authUrl.ifEmpty { page.url })) {
                CookieManager.getInstance().flush()
                Native.webSignedIn()
            } else {
                parent.postDelayed(this, SESSION_MS)
            }
        }
    }

    /** Rust took the session over, or could not and the page stays for another try. */
    fun loginEnded(done: Boolean) {
        if (page?.login != true) return
        if (done) close() else parent.postDelayed(watchSession, SESSION_MS * 3)
    }

    // The bar and the page

    private fun build(page: WebPage): LinearLayout {
        val context = activity
        titleText = text(context, 14f, R.color.shell_text).apply { text = page.title.ifBlank { host(page.url) } }
        hostText = text(context, 11f, R.color.shell_text_dim).apply { text = host(page.url) }
        val names = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(4), 0, dp(4), 0)
            addView(titleText)
            addView(hostText)
        }
        val row = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(4), 0, dp(4), 0)
            addView(button(R.drawable.ic_close, R.string.web_close) { close() })
            addView(names, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            addView(button(R.drawable.ic_refresh, R.string.web_reload) { reload() })
            addView(button(R.drawable.ic_open, R.string.web_open) { Host.openExternal(view?.url ?: page.url) })
        }
        val bar = FrameLayout(context).apply {
            setBackgroundResource(R.color.shell_bar)
            addView(row, FrameLayout.LayoutParams(MATCH_PARENT, dp(52)))
        }
        progress = ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            visibility = View.GONE
        }
        failure = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            isClickable = true
            setBackgroundResource(R.color.shell_background)
            addView(
                text(context, 16f, R.color.shell_text).apply { setText(R.string.web_failed) },
                LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT),
            )
            addView(
                Button(context).apply {
                    setText(R.string.retry)
                    setOnClickListener { reload() }
                },
                LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = dp(16) },
            )
            visibility = View.GONE
        }
        val holder = FrameLayout(context).apply {
            setBackgroundResource(R.color.shell_background)
            addView(failure, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(progress, FrameLayout.LayoutParams(MATCH_PARENT, dp(4), Gravity.TOP))
        }
        this.holder = holder
        return LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            isClickable = true
            setBackgroundResource(R.color.shell_background)
            addView(bar, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
            addView(holder, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        }
    }

    /** Loads once the view has a size, because a page measured without one stays zoomed out. */
    private fun load(url: String) {
        val holder = holder ?: return
        val web = try {
            create()
        } catch (error: Exception) {
            // Android is updating its web view, or it is turned off.
            Log.w(Native.TAG, "no web view: ${error.javaClass.simpleName}")
            showFailure()
            return
        }
        view = web
        holder.addView(web, 0, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        web.requestFocus()
        web.addOnLayoutChangeListener(object : View.OnLayoutChangeListener {
            override fun onLayoutChange(v: View, l: Int, t: Int, r: Int, b: Int, ol: Int, ot: Int, or: Int, ob: Int) {
                if (r <= l || b <= t) return
                v.removeOnLayoutChangeListener(this)
                web.loadUrl(url)
            }
        })
    }

    private fun reload() {
        val page = page ?: return
        failure.visibility = View.GONE
        val web = view
        if (web == null) load(page.url) else if (web.url == null) web.loadUrl(page.url) else web.reload()
    }

    private fun showFailure() {
        failure.visibility = View.VISIBLE
        progress.visibility = View.GONE
    }

    private fun end(web: WebView) {
        (web.parent as? FrameLayout)?.removeView(web)
        web.destroy()
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun create(): WebView = TouchGatedWebView(activity).apply {
        if (BuildInfo.debuggable(context)) WebView.setWebContentsDebuggingEnabled(true)
        settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = true
            displayZoomControls = false
            allowFileAccess = false
            allowContentAccess = false
            mediaPlaybackRequiresUserGesture = true
            userAgentString = mobileAgent(userAgentString.orEmpty())
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                isAlgorithmicDarkeningAllowed = true
            } else {
                @Suppress("DEPRECATION")
                forceDark = if (night) WebSettings.FORCE_DARK_ON else WebSettings.FORCE_DARK_OFF
            }
        }
        setBackgroundColor(context.getColor(R.color.shell_background))
        // Signing in at Pocket ID goes over several hosts.
        CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
        webViewClient = Client()
        webChromeClient = Chrome()
        setDownloadListener { url, agent, disposition, type, _ -> download(url, agent, disposition, type) }
    }

    /** Some web views call themselves a desktop browser, and then get desktop pages. */
    private fun mobileAgent(agent: String): String {
        if (agent.contains("Mobile")) return agent
        val chrome = Regex("Chrome/[\\d.]+").find(agent)?.value ?: "Chrome/141.0.0.0"
        return "Mozilla/5.0 (Linux; Android ${Build.VERSION.RELEASE}; ${Build.MODEL}) " +
            "AppleWebKit/537.36 (KHTML, like Gecko) $chrome Mobile Safari/537.36"
    }

    private inner class Client : WebViewClient() {
        private fun current(web: WebView) = web === view

        override fun shouldOverrideUrlLoading(web: WebView, request: WebResourceRequest): Boolean {
            val target = request.url
            if (!isWeb(target.toString())) {
                if (request.isForMainFrame && request.hasGesture()) openForeign(target.toString())
                return true
            }
            // Pocket ID's "Go back" leads to its own front page, because a web view has no
            // referrer. The page before is what the user wants.
            val auth = Uri.parse(page?.authUrl.orEmpty())
            val front = target.host == auth.host && target.path.orEmpty().trim('/').isEmpty()
            if (front && page?.login != true && web.canGoBack()) {
                web.goBack()
                return true
            }
            return false
        }

        override fun onPageStarted(web: WebView, url: String, icon: Bitmap?) {
            if (!current(web)) return
            failure.visibility = View.GONE
            hostText.text = host(url)
        }

        override fun doUpdateVisitedHistory(web: WebView, url: String, isReload: Boolean) {
            if (current(web)) hostText.text = host(url)
        }

        override fun onReceivedError(web: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (current(web) && request.isForMainFrame) showFailure()
        }

        /** Never goes on by itself: the user sees the host and the reason first. */
        override fun onReceivedSslError(web: WebView, handler: SslErrorHandler, error: SslError) {
            val host = host(error.url)
            val key = "$host ${fingerprint(error.certificate)}"
            if (!current(web) || activity.isFinishing) return handler.cancel()
            if (key in trusted) return handler.proceed()
            // A script or a picture from a broken host is dropped without a question.
            if (host != host(web.url ?: page?.url.orEmpty())) return handler.cancel()
            val reason = when (error.primaryError) {
                SslError.SSL_EXPIRED -> R.string.tls_expired
                SslError.SSL_NOTYETVALID -> R.string.tls_not_yet
                SslError.SSL_IDMISMATCH -> R.string.tls_mismatch
                else -> R.string.tls_untrusted
            }
            var answered = false
            asking = true
            AlertDialog.Builder(activity)
                .setTitle(R.string.tls_title)
                .setMessage(activity.getString(reason, host))
                .setPositiveButton(R.string.tls_continue) { _, _ ->
                    answered = true
                    trusted += key
                    handler.proceed()
                }
                .setNegativeButton(R.string.cancel, null)
                .setOnDismissListener {
                    asking = false
                    if (!answered) {
                        handler.cancel()
                        if (current(web)) showFailure()
                    }
                }
                .show()
        }

        /** The page's process crashed or Android ended it. The app must not end with it. */
        override fun onRenderProcessGone(web: WebView, detail: RenderProcessGoneDetail): Boolean {
            Log.w(Native.TAG, "the web page's process ended, crash: ${detail.didCrash()}")
            if (current(web)) {
                page = page?.copy(url = web.url ?: page!!.url)
                endVideo()
                view = null
                showFailure()
            }
            end(web)
            return true
        }
    }

    private inner class Chrome : WebChromeClient() {
        override fun onProgressChanged(web: WebView, value: Int) {
            if (web !== view) return
            progress.progress = value
            progress.visibility = if (value < 100 && failure.visibility != View.VISIBLE) View.VISIBLE else View.GONE
        }

        override fun onReceivedTitle(web: WebView, title: String?) {
            if (web === view && !title.isNullOrBlank()) titleText.text = title
        }

        override fun onShowFileChooser(
            web: WebView,
            callback: ValueCallback<Array<Uri>>,
            params: FileChooserParams,
        ): Boolean {
            upload?.onReceiveValue(null)
            upload = callback
            return try {
                @Suppress("DEPRECATION")
                activity.startActivityForResult(params.createIntent(), UPLOAD)
                true
            } catch (_: ActivityNotFoundException) {
                upload = null
                toast(R.string.no_app)
                false
            }
        }

        override fun onPermissionRequest(request: PermissionRequest) = askPage(request)

        override fun onPermissionRequestCanceled(request: PermissionRequest) {
            if (asked === request) asked = null
        }

        override fun onShowCustomView(shown: View, callback: CustomViewCallback) {
            if (video != null) return callback.onCustomViewHidden()
            video = shown
            videoDone = callback
            shown.setBackgroundColor(android.graphics.Color.BLACK)
            parent.addView(shown, parent.childCountBelowLock(), FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR
            WindowCompat.getInsetsController(activity.window, shown).apply {
                systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                hide(WindowInsetsCompat.Type.systemBars())
            }
        }

        override fun onHideCustomView() = endVideo()
    }

    private fun endVideo() {
        val shown = video ?: return
        video = null
        parent.removeView(shown)
        activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        WindowCompat.getInsetsController(activity.window, parent).show(WindowInsetsCompat.Type.systemBars())
        videoDone?.onCustomViewHidden()
        videoDone = null
    }

    // What a page asks for

    /** Camera and microphone, for one page and one request. Everything else is refused. */
    private fun askPage(request: PermissionRequest) {
        val camera = PermissionRequest.RESOURCE_VIDEO_CAPTURE in request.resources
        val microphone = PermissionRequest.RESOURCE_AUDIO_CAPTURE in request.resources
        if ((!camera && !microphone) || asked != null) return request.deny()
        asked = request
        val wanted = when {
            camera && microphone -> R.string.web_wants_both
            camera -> R.string.web_wants_camera
            else -> R.string.web_wants_microphone
        }
        var allowed = false
        asking = true
        AlertDialog.Builder(activity)
            .setMessage(activity.getString(wanted, request.origin.host.orEmpty()))
            .setPositiveButton(R.string.allow) { _, _ ->
                allowed = true
                val missing = permissions(request).filter {
                    activity.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED
                }
                if (missing.isEmpty()) grant() else activity.requestPermissions(missing.toTypedArray(), CAPTURE)
            }
            .setNegativeButton(R.string.deny, null)
            .setOnDismissListener {
                asking = false
                if (!allowed) {
                    asked?.deny()
                    asked = null
                }
            }
            .show()
    }

    private fun permissions(request: PermissionRequest): List<String> = request.resources.mapNotNull {
        when (it) {
            PermissionRequest.RESOURCE_VIDEO_CAPTURE -> Manifest.permission.CAMERA
            PermissionRequest.RESOURCE_AUDIO_CAPTURE -> Manifest.permission.RECORD_AUDIO
            else -> null
        }
    }

    private fun grant() {
        val request = asked ?: return
        asked = null
        val resources = request.resources.filter {
            it == PermissionRequest.RESOURCE_VIDEO_CAPTURE || it == PermissionRequest.RESOURCE_AUDIO_CAPTURE
        }
        val all = permissions(request).all {
            activity.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED
        }
        if (all) request.grant(resources.toTypedArray()) else request.deny()
    }

    fun onPermissions(code: Int): Boolean {
        if (code != CAPTURE) return false
        grant()
        return true
    }

    fun onActivityResult(code: Int, data: Intent?): Boolean {
        if (code != UPLOAD) return false
        val clip = data?.clipData
        val files = when {
            clip != null -> Array(clip.itemCount) { clip.getItemAt(it).uri }
            else -> data?.data?.let { arrayOf(it) }
        }
        upload?.onReceiveValue(files)
        upload = null
        return true
    }

    /** Mail, phone and store links belong to other apps. */
    private fun openForeign(url: String) {
        try {
            if (url.startsWith("intent:")) {
                val intent = Intent.parseUri(url, Intent.URI_INTENT_SCHEME).apply {
                    addCategory(Intent.CATEGORY_BROWSABLE)
                    component = null
                    selector = null
                }
                val fallback = intent.getStringExtra("browser_fallback_url")
                try {
                    activity.startActivity(intent)
                } catch (error: ActivityNotFoundException) {
                    if (fallback != null && isWeb(fallback)) view?.loadUrl(fallback) else throw error
                }
            } else {
                activity.startActivity(
                    Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE),
                )
            }
        } catch (_: ActivityNotFoundException) {
            toast(R.string.no_app)
        } catch (_: URISyntaxException) {
            toast(R.string.no_app)
        } catch (_: SecurityException) {
            toast(R.string.no_app)
        }
    }

    // Downloads

    private fun download(url: String, agent: String?, disposition: String?, type: String?) {
        when {
            url.startsWith("blob:") -> view?.evaluateJavascript(unpack(url), null)
            url.startsWith("data:") -> saveData(url, disposition)
            isWeb(url) -> try {
                val name = fileName(url, disposition, type)
                val request = DownloadManager.Request(Uri.parse(url))
                    .setTitle(name)
                    .setMimeType(type)
                    .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                    .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
                agent?.let { request.addRequestHeader("User-Agent", it) }
                CookieManager.getInstance().getCookie(url)?.let { request.addRequestHeader("Cookie", it) }
                activity.getSystemService(DownloadManager::class.java).enqueue(request)
                Toast.makeText(activity, activity.getString(R.string.download_started, name), Toast.LENGTH_SHORT).show()
            } catch (error: Exception) {
                Log.w(Native.TAG, "a download failed: ${error.javaClass.simpleName}")
                toast(R.string.download_failed)
            }
            else -> toast(R.string.download_failed)
        }
        // A link that only downloads leaves an empty page behind.
        val web = view
        if (web != null && web.url == null && page?.url == url) close()
    }

    /** A page's own file, which it hands over again as a `data:` link. */
    private fun unpack(url: String): String {
        val quoted = org.json.JSONObject.quote(url)
        return "(function(){var n=(document.querySelector('a[download][href='+JSON.stringify($quoted)+']')||{}).download||'';" +
            "fetch($quoted).then(function(r){return r.blob()}).then(function(b){var f=new FileReader();" +
            "f.onload=function(){var a=document.createElement('a');" +
            "a.href=f.result.replace(/^data:([^,]*?);base64,/,function(m,t){" +
            "return 'data:'+t+';name='+encodeURIComponent(n)+';base64,'});a.download=n;" +
            "document.body.appendChild(a);a.click();a.remove()};f.readAsDataURL(b)})})()"
    }

    private fun saveData(url: String, disposition: String?) {
        val resolver = activity.contentResolver
        thread(name = "save-download") {
            val saved = try {
                val header = url.substring(5, url.indexOf(','))
                val body = url.substring(url.indexOf(',') + 1)
                val type = header.substringBefore(';').ifEmpty { "application/octet-stream" }
                val given = header.split(';').firstOrNull { it.startsWith("name=") }
                    ?.let { Uri.decode(it.removePrefix("name=")) }.orEmpty()
                val name = given.ifBlank {
                    val extension = MimeTypeMap.getSingleton().getExtensionFromMimeType(type) ?: "bin"
                    given(disposition) ?: "download.$extension"
                }.replace('/', '_')
                val bytes = if (header.endsWith("base64")) {
                    Base64.decode(body, Base64.DEFAULT)
                } else {
                    Uri.decode(body).toByteArray()
                }
                val entry = resolver.insert(
                    MediaStore.Downloads.EXTERNAL_CONTENT_URI,
                    ContentValues().apply {
                        put(MediaStore.Downloads.DISPLAY_NAME, name)
                        put(MediaStore.Downloads.MIME_TYPE, type)
                    },
                )
                if (entry == null) {
                    null
                } else {
                    resolver.openOutputStream(entry)?.use { it.write(bytes) }
                    name
                }
            } catch (error: Exception) {
                Log.w(Native.TAG, "a download failed: ${error.javaClass.simpleName}")
                null
            }
            Host.onMain("reporting a download") {
                val text = if (saved == null) {
                    activity.getString(R.string.download_failed)
                } else {
                    activity.getString(R.string.download_done, saved)
                }
                Toast.makeText(activity, text, Toast.LENGTH_SHORT).show()
            }
        }
    }

    // Small things

    private fun text(context: Context, size: Float, color: Int) = TextView(context).apply {
        textSize = size
        setTextColor(context.getColor(color))
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
    }

    private fun button(icon: Int, label: Int, action: () -> Unit) = ImageButton(activity).apply {
        setImageResource(icon)
        contentDescription = activity.getString(label)
        tooltipText = contentDescription
        val ripple = android.util.TypedValue()
        activity.theme.resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true)
        setBackgroundResource(ripple.resourceId)
        layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
        setOnClickListener { action() }
    }

    private fun dp(value: Int): Int = (value * activity.resources.displayMetrics.density).toInt()

    private fun toast(message: Int) = Toast.makeText(activity, message, Toast.LENGTH_SHORT).show()

    /**
     * A page that focuses a field while it loads must not bring the keyboard up, so the view takes
     * text only after the user touched it.
     */
    private class TouchGatedWebView(context: Context) : WebView(context) {
        private var touched = false

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            touched = true
            return super.onTouchEvent(event)
        }

        override fun performClick(): Boolean {
            touched = true
            return super.performClick()
        }

        override fun onCheckIsTextEditor(): Boolean = touched && super.onCheckIsTextEditor()
    }

    companion object {
        const val UPLOAD = 21
        const val CAPTURE = 22
        private const val STATE = "web"
        private const val STATE_LOGIN = "web_login"
        private const val SESSION_MS = 1_000L
        private const val OPEN_MS = 300L
        private const val CLOSE_MS = 240L
        private val EASE = PathInterpolator(0.2f, 0f, 0f, 1f)

        private fun host(url: String): String = Uri.parse(url).host.orEmpty()

        private fun isWeb(url: String): Boolean =
            url.startsWith("https://", true) || url.startsWith("http://", true)

        private fun fingerprint(certificate: SslCertificate?): String =
            certificate?.let { SslCertificate.saveState(it).getByteArray("x509-certificate") }
                ?.let { java.security.MessageDigest.getInstance("SHA-256").digest(it) }
                ?.joinToString("") { "%02x".format(it) }
                .orEmpty()

        /**
         * The name the server gives, then the one in the address, then Android's guess. The guess
         * alone would turn `book.epub` into `book.bin` when the server sends no exact type.
         */
        private fun fileName(url: String, disposition: String?, type: String?): String =
            given(disposition)
                ?: Uri.parse(url).lastPathSegment?.let(::clean)?.takeIf { '.' in it }
                ?: URLUtil.guessFileName(url, disposition, type)

        private fun given(disposition: String?): String? {
            val header = disposition ?: return null
            val encoded = Regex("filename\\*\\s*=\\s*(?:UTF-8)?'[^']*'([^;]+)", RegexOption.IGNORE_CASE)
                .find(header)?.groupValues?.get(1)?.trim()?.let(Uri::decode)
            val plain = Regex("filename\\s*=\\s*(?:\"([^\"]*)\"|([^;]+))", RegexOption.IGNORE_CASE)
                .find(header)?.let { it.groupValues[1].ifEmpty { it.groupValues[2].trim() } }
            return (encoded ?: plain)?.let(::clean)
        }

        /** Keeps a server from choosing a folder or a hidden file. */
        private fun clean(name: String): String? =
            name.substringAfterLast('/').substringAfterLast('\\')
                .filterNot { it.isISOControl() || it in ":*?\"<>|" }
                .trim().trimStart('.').takeLast(120).ifEmpty { null }

        /** Where a new cover goes, so that the lock stays above it. */
        fun FrameLayout.childCountBelowLock(): Int {
            val lock = findViewById<View>(R.id.lock) ?: return childCount
            return indexOfChild(lock)
        }
    }
}
