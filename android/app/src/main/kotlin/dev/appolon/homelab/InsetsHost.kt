package dev.appolon.homelab

import android.view.View
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat

/** Reports what covers the window's edges, with the keyboard, also while it moves. */
internal object InsetsHost {
    private val bars = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()

    fun attach(view: View, web: WebPane) {
        var animations = 0
        ViewCompat.setOnApplyWindowInsetsListener(view) { _, insets ->
            // The page takes the final values in one step, because the web view brings the field
            // with the cursor into view only at the first change of its size.
            web.insets(insets.getInsets(bars), insets.getInsets(WindowInsetsCompat.Type.ime()))
            // A running animation reports its own steps, and these are its final values.
            if (animations == 0) report(view, insets, web)
            WindowInsetsCompat.CONSUMED
        }
        ViewCompat.setWindowInsetsAnimationCallback(
            view,
            object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onPrepare(animation: WindowInsetsAnimationCompat) {
                    animations += 1
                }

                override fun onProgress(
                    insets: WindowInsetsCompat,
                    running: MutableList<WindowInsetsAnimationCompat>,
                ): WindowInsetsCompat {
                    report(view, insets, web)
                    return insets
                }

                override fun onEnd(animation: WindowInsetsAnimationCompat) {
                    animations = (animations - 1).coerceAtLeast(0)
                    if (animations > 0) return
                    ViewCompat.getRootWindowInsets(view)?.let { report(view, it, web) }
                }
            },
        )
        ViewCompat.requestApplyInsets(view)
    }

    private fun report(view: View, insets: WindowInsetsCompat, web: WebPane) {
        val safe = insets.getInsets(bars)
        val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
        val density = view.resources.displayMetrics.density
        // The room beside the camera is free only while the clock and the icons are away.
        val hidden = !insets.isVisible(WindowInsetsCompat.Type.statusBars())
        val cutouts = insets.displayCutout?.boundingRects.orEmpty().filter { hidden }
            .flatMap { listOf(it.left, it.top, it.right, it.bottom) }
            .map { it / density }
            .toFloatArray()
        // The keyboard of a web page is not the interface's.
        val keyboard = if (web.open) androidx.core.graphics.Insets.NONE else ime
        Native.insets(
            safe.left, safe.top, safe.right, safe.bottom,
            keyboard.left, keyboard.top, keyboard.right, keyboard.bottom,
            cutouts,
        )
    }
}
