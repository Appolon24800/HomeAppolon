package dev.appolon.homelab

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.Gravity
import android.view.PixelCopy
import android.view.SurfaceView
import android.view.ViewTreeObserver
import android.widget.FrameLayout
import android.widget.ImageView

/**
 * Shows the logo until Rust has drawn, in place of a black surface. Android takes its splash screen
 * away once the window draws, so the window waits for the first page. If that page is not on the
 * surface yet by then, the same logo stands in the window until it is.
 */
internal object Splash {
    /** Both logos go after this, so that a failed start cannot hide behind them. */
    private const val LONGEST_MS = 10_000L

    /** The size Android gives the icon of a splash screen. */
    private const val LOGO_DP = 288

    @Volatile
    private var ready = false

    fun hold(parent: FrameLayout, surface: SurfaceView) {
        val deadline = SystemClock.uptimeMillis() + LONGEST_MS
        val cover = FrameLayout(parent.context).apply {
            setBackgroundResource(R.color.splash_bg)
            val size = (LOGO_DP * resources.displayMetrics.density).toInt()
            val logo = ImageView(context).apply { setImageResource(R.drawable.ic_launcher_foreground) }
            addView(logo, FrameLayout.LayoutParams(size, size, Gravity.CENTER))
        }
        parent.addView(cover)
        FirstFrame(surface, deadline) { parent.removeView(cover) }.run()

        if (ready) return
        parent.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            /** Refuses to draw, which Android tries again on the next frame. */
            override fun onPreDraw(): Boolean {
                if (!ready && SystemClock.uptimeMillis() < deadline) return false
                parent.viewTreeObserver.removeOnPreDrawListener(this)
                return true
            }
        })
    }

    fun release() {
        ready = true
    }

    /**
     * Android covers an app that comes back from a widget or a notification with an empty splash
     * screen. This drops it as soon as the app has drawn. Called as the Activity stops, so that a
     * cold start keeps its logo.
     */
    fun skipOnReturn(activity: Activity) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        activity.splashScreen.setOnExitAnimationListener { it.remove() }
    }

    private class FirstFrame(
        private val surface: SurfaceView,
        private val deadline: Long,
        private val shown: () -> Unit,
    ) : Runnable {
        private val pixel = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
        private val corner = Rect(0, 0, 1, 1)

        /** Copies one pixel, which finds no data for as long as nothing was drawn. */
        override fun run() {
            when {
                SystemClock.uptimeMillis() >= deadline -> shown()
                !ready || surface.holder.surface?.isValid != true -> surface.postOnAnimation(this)
                else -> try {
                    PixelCopy.request(surface, corner, pixel, { result ->
                        if (result == PixelCopy.ERROR_SOURCE_NO_DATA) {
                            surface.postOnAnimation(this)
                        } else {
                            shown()
                        }
                    }, Host.main)
                } catch (_: IllegalArgumentException) {
                    // The surface went away between the check and the copy.
                    surface.postOnAnimation(this)
                }
            }
        }
    }
}
