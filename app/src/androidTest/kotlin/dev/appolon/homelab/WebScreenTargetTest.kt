package dev.appolon.homelab

import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.appolon.homelab.data.WebTarget
import dev.appolon.homelab.ui.WebScreen
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class WebScreenTargetTest {
    @get:Rule val composeRule = createAndroidComposeRule<ComponentActivity>()

    private fun webView(): WebView {
        lateinit var found: WebView
        composeRule.runOnIdle {
            fun walk(view: View) {
                if (view is WebView) found = view
                if (view is ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))
            }
            walk(composeRule.activity.window.decorView)
        }
        return found
    }

    @Test fun aNewTargetGetsANewWebView() {
        var target by mutableStateOf(WebTarget("https://example.com/first"))
        composeRule.setContent { WebScreen(target = target, onClose = {}) }
        val first = webView()

        target = WebTarget("https://example.com/second")
        val second = webView()

        // One WebView loads its URL once, so the new page needs a new instance.
        assertNotSame(first, second)
    }

    @Test fun theSameTargetKeepsItsWebViewAcrossRecomposition() {
        var target by mutableStateOf(WebTarget("https://example.com/stable"))
        var tick by mutableIntStateOf(0)
        composeRule.setContent {
            // Reading the state makes a change recompose this scope.
            tick
            WebScreen(target = target, onClose = {})
        }
        val before = webView()

        composeRule.runOnIdle { tick++ }
        assertSame(before, webView())
    }
}
