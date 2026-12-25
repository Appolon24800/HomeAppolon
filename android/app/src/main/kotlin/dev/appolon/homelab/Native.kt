package dev.appolon.homelab

import android.content.Context
import android.util.Log
import android.view.MotionEvent
import android.view.Surface

/** Every function Rust exports. `crates/android_host/src/exports.rs` holds the other side. */
internal object Native {
    /** Whether [start] succeeded in this process. */
    @Volatile
    var started = false
        private set

    /** Loads the library and hands it the process. Blocks while the library loads. */
    @Synchronized
    fun start(context: Context): Boolean {
        if (started) return true
        try {
            System.loadLibrary("homelab")
            init(context.applicationContext, BuildInfo.debuggable(context))
            started = true
            Notices.createChannels(context)
        } catch (error: Throwable) {
            Log.e(TAG, "cannot start the native code", error)
        }
        return started
    }

    @JvmStatic
    private external fun init(context: Context, debuggable: Boolean)

    /** Runs one background check on a thread of its own, which ends in [Host.checkDone]. */
    @JvmStatic
    external fun check(job: Int)

    /** The system took the job's time back. */
    @JvmStatic
    external fun stopCheck()

    /** Mutes a channel for the server behind `link`. Blocks. */
    @JvmStatic
    external fun mute(channel: String, link: String): Boolean

    /** The answer to a request with this token. `null` is no answer. */
    @JvmStatic
    external fun answer(token: Long, value: String?)

    /** The web view holds a Pocket ID session. */
    @JvmStatic
    external fun webSignedIn()

    /** The text of a QR code in a plane of brightness values, or `null`. */
    @JvmStatic
    external fun readQr(luma: ByteArray, width: Int, height: Int, stride: Int): String?

    @JvmStatic
    external fun connectivity(online: Boolean)

    @JvmStatic
    external fun trimMemory(level: Int)

    /** Called from every `onCreate`: starts the interface once, and keeps the Activity. */
    @JvmStatic
    external fun attach(activity: MainActivity)

    @JvmStatic
    external fun resumed()

    @JvmStatic
    external fun paused()

    @JvmStatic
    external fun visible(visible: Boolean)

    @JvmStatic
    external fun destroyed()

    @JvmStatic
    external fun surfaceCreated(surface: Surface, density: Float)

    /** Blocks until Rust let go of the surface. */
    @JvmStatic
    external fun surfaceDestroyed()

    @JvmStatic
    external fun motion(event: MotionEvent, nanos: Long): Boolean

    @JvmStatic
    external fun cancelTouches()

    @JvmStatic
    external fun key(code: Int, action: Int, meta: Int)

    @JvmStatic
    external fun ime(session: Long, kind: Int, text: String, start: Int, end: Int)

    /** Physical pixels, and the cutouts as left, top, right and bottom in dp, one after another. */
    @JvmStatic
    external fun insets(
        left: Int,
        top: Int,
        right: Int,
        bottom: Int,
        imeLeft: Int,
        imeTop: Int,
        imeRight: Int,
        imeBottom: Int,
        cutouts: FloatArray,
    )

    /** Night mode, font scale or colors may have changed. */
    @JvmStatic
    external fun systemChanged(dark: Boolean, fontScale: Float)

    @JvmStatic
    external fun openLink(link: String)

    @JvmStatic
    external fun back()

    /**
     * `step` is 0 for the start, 1 for a move and 2 for the end without going back. `millis` is
     * the refresh it belongs to, on the animation clock.
     */
    @JvmStatic
    external fun backGesture(step: Int, right: Boolean, progress: Float, millis: Long)

    const val TAG = "homelab"
}
