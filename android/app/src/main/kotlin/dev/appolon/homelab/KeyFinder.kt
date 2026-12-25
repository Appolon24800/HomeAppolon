package dev.appolon.homelab

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONException
import org.json.JSONTokener

/**
 * Reads a service's API key from its own web app, so the user need not type it. The services sit
 * behind a sign-in whose session the web view already holds. Only a page on the service's own
 * origin is asked, never the sign-in pages on the way. Main thread only.
 */
internal class KeyFinder private constructor(
    context: Context,
    private val token: Long,
    name: String,
    private val url: String,
) {
    private val script = script(name)
    private var tries = 0
    private var ended = false

    // The view is never shown, so it has no queue of its own and the main one must do.
    private val timeout = Runnable { end(null) }
    private val again = Runnable { probe() }

    @SuppressLint("SetJavaScriptEnabled")
    private val web = WebView(context).apply {
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.allowFileAccess = false
        CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
        webViewClient = object : WebViewClient() {
            /** Signing in goes over several pages, and each one may be the last. */
            override fun onPageFinished(view: WebView, finished: String) = probe()

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                end(null)
                return true
            }
        }
    }

    private fun begin() {
        Host.main.postDelayed(timeout, LONGEST_MS)
        web.loadUrl(url)
    }

    private fun probe() {
        if (ended || !sameOrigin(web.url, url)) return
        tries += 1
        web.evaluateJavascript(script) { answer ->
            val key = try {
                (JSONTokener(answer ?: "null").nextValue() as? String)?.trim()
            } catch (_: JSONException) {
                null
            }
            when {
                ended -> Unit
                key != null && key.length >= SHORTEST_KEY && ' ' !in key -> end(key)
                tries < TRIES -> {
                    // The web app may still be starting.
                    Host.main.removeCallbacks(again)
                    Host.main.postDelayed(again, PAUSE_MS)
                }
            }
        }
    }

    private fun end(key: String?) {
        if (ended) return
        ended = true
        running.remove(token)
        Host.main.removeCallbacks(timeout)
        Host.main.removeCallbacks(again)
        web.stopLoading()
        web.destroy()
        Native.answer(token, key)
    }

    companion object {
        private const val LONGEST_MS = 15_000L
        private const val PAUSE_MS = 700L
        private const val TRIES = 12
        private const val SHORTEST_KEY = 16

        private val running = mutableMapOf<Long, KeyFinder>()

        fun start(context: Context, token: Long, name: String, url: String) {
            val finder = KeyFinder(context, token, name, url)
            running[token] = finder
            finder.begin()
        }

        fun stop(token: Long) {
            running[token]?.end(null)
        }

        /**
         * Bazarr writes its key into the page. The others write only `urlBase` and fetch the rest
         * from `initialize.json`, which this reads when the page has not done so yet.
         */
        private fun script(name: String) =
            """
            (function () {
              try {
                var g = window.$name;
                if (!g) return null;
                var k = g.apiKey || g.apikey;
                if (k) return k;
                if (typeof g.urlBase !== 'string') return null;
                var x = new XMLHttpRequest();
                x.open('GET', g.urlBase + '/initialize.json?t=' + Date.now(), false);
                x.send(null);
                if (x.status !== 200) return null;
                var j = JSON.parse(x.responseText);
                return j.apiKey || j.apikey || null;
              } catch (e) { return null; }
            })()
            """.trimIndent()

        private fun sameOrigin(a: String?, b: String): Boolean {
            val first = Uri.parse(a ?: return false)
            val second = Uri.parse(b)
            return first.scheme.equals(second.scheme, true) &&
                first.host != null && first.host.equals(second.host, true) &&
                port(first) == port(second)
        }

        private fun port(uri: Uri): Int = when {
            uri.port != -1 -> uri.port
            uri.scheme.equals("https", true) -> 443
            else -> 80
        }
    }
}
