package dev.appolon.homelab

import android.net.Uri
import android.webkit.CookieManager

/** The web view's cookie jar. Main thread only. */
internal object Cookies {
    /** The cookies sent to `url`, as `name=value` pairs, one a line. */
    fun read(url: String): String =
        CookieManager.getInstance().getCookie(url).orEmpty()
            .split(';').map(String::trim).filter(String::isNotEmpty).joinToString("\n")

    /** Whether a Pocket ID session is there. The prefixes come with HTTPS. */
    fun hasSession(url: String): Boolean = read(url).lines().any { pair ->
        pair.substringBefore('=') in SESSION && pair.substringAfter('=', "").isNotBlank()
    }

    /** Drops what `url` has and sets `cookies`, each a `Set-Cookie` value. */
    fun replace(url: String, cookies: List<String>, done: (Boolean) -> Unit) {
        val manager = CookieManager.getInstance()
        val secure = if (Uri.parse(url).scheme.equals("https", true)) "; Secure" else ""
        val expired = read(url).lines().filter(String::isNotEmpty)
            .map { "${it.substringBefore('=')}=; Path=/; Max-Age=0$secure" }
        fun next(left: List<String>, saved: Boolean) {
            val cookie = left.firstOrNull()
            if (cookie == null) {
                manager.flush()
                done(saved)
                return
            }
            manager.setCookie(url, cookie) { accepted ->
                // Removing one that is not there may be refused, and that is fine.
                next(left.drop(1), saved && (accepted || cookie in expired))
            }
        }
        next(expired + cookies, true)
    }

    fun clear(done: () -> Unit) {
        val manager = CookieManager.getInstance()
        manager.removeAllCookies {
            manager.flush()
            done()
        }
    }

    private val SESSION = setOf("access_token", "__Host-access_token", "__Secure-access_token")
}
