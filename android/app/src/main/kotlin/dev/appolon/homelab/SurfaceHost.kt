package dev.appolon.homelab

import android.os.Build
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView

/** Hands the surface of a `SurfaceView` to Rust, while the Activity is in front. */
internal object SurfaceHost {
    private var surface: Surface? = null
    private var density = 0f
    private var resumed = false
    private var reported = false

    fun resume() {
        resumed = true
        report()
    }

    fun pause() {
        resumed = false
    }

    fun attach(view: SurfaceView) {
        val holder = view.holder
        holder.addCallback(Callback(view))
        if (holder.surface?.isValid == true) {
            surface = holder.surface
            density = view.resources.displayMetrics.density
            report()
        }
    }

    private class Callback(private val view: SurfaceView) : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) {
            requestFastestMode(holder.surface)
            changed(holder)
        }

        /** The same surface with another size is a resize to Rust. */
        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) =
            changed(holder)

        override fun surfaceDestroyed(holder: SurfaceHolder) {
            // The view of an older Activity can end after the new one started.
            if (surface !== holder.surface) return
            surface = null
            if (reported) {
                reported = false
                Native.surfaceDestroyed()
            }
        }

        private fun changed(holder: SurfaceHolder) {
            surface = holder.surface
            density = view.resources.displayMetrics.density
            report()
        }

        /** Asks for the display's fastest mode. Android can still choose a slower one. */
        private fun requestFastestMode(surface: Surface) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || !surface.isValid) return
            val display = view.display ?: return
            val mode = display.mode
            val fastest = display.supportedModes
                .filter { it.physicalWidth == mode.physicalWidth && it.physicalHeight == mode.physicalHeight }
                .maxOfOrNull { it.refreshRate } ?: return
            surface.setFrameRate(fastest, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
        }
    }

    private fun report() {
        val surface = surface ?: return
        if (!resumed || !surface.isValid) return
        Native.surfaceCreated(surface, density)
        reported = true
    }
}
