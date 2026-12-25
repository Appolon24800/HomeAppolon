package dev.appolon.homelab

import android.os.Build
import android.view.MotionEvent
import android.view.animation.AnimationUtils
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import android.window.SystemOnBackInvokedCallbacks
import androidx.annotation.RequiresApi

/**
 * Passes the system's back gesture on, from Android 13. While nothing is left to go back from, it
 * steps aside and Android previews the home screen under the finger.
 */
internal class Back(private val activity: MainActivity) {
    private var registered: Any? = null

    /** From the start of a back gesture until the next touch. */
    private var taking = false

    /** Registers for back, or leaves it to Android. */
    fun update() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        register(
            when {
                held || activity.web.open -> ours
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA -> away
                // Android would end the Activity here, so the app moves itself to the back.
                else -> ours
            } as OnBackInvokedCallback?,
        )
    }

    private val ours: Any? by lazy {
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE -> Gesture()
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU ->
                OnBackInvokedCallback { activity.goBack() }
            else -> null
        }
    }

    private val away: Any? by lazy {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            SystemOnBackInvokedCallbacks.moveTaskToBackCallback(activity)
        } else {
            null
        }
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun register(callback: OnBackInvokedCallback?) {
        val last = registered as OnBackInvokedCallback?
        if (last === callback) return
        val dispatcher = activity.onBackInvokedDispatcher
        last?.let(dispatcher::unregisterOnBackInvokedCallback)
        callback?.let {
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
        }
        registered = callback
    }

    /**
     * Whether `event` belongs to a back gesture. Android works out the progress from the touches
     * its views get, so they must have these.
     */
    fun takes(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) taking = false
        return taking
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private inner class Gesture : OnBackAnimationCallback {
        override fun onBackStarted(event: BackEvent) {
            val right = event.swipeEdge == BackEvent.EDGE_RIGHT
            // A back button held down starts one too, without a finger on the page.
            taking = right || event.swipeEdge == BackEvent.EDGE_LEFT
            if (activity.web.open) return
            if (Native.started) Native.backGesture(STARTED, right, 0f, 0L)
        }

        override fun onBackProgressed(event: BackEvent) {
            if (activity.web.open) {
                activity.web.backProgress(event.progress)
            } else if (Native.started) {
                Native.backGesture(
                    MOVED,
                    event.swipeEdge == BackEvent.EDGE_RIGHT,
                    event.progress,
                    // Android moves the gesture on in its frames, so this is the refresh.
                    AnimationUtils.currentAnimationTimeMillis(),
                )
            }
        }

        override fun onBackCancelled() {
            if (activity.web.open) {
                activity.web.backProgress(0f)
            } else if (Native.started) {
                Native.backGesture(CANCELLED, false, 0f, 0L)
            }
        }

        override fun onBackInvoked() = activity.goBack()
    }

    companion object {
        /** Whether back has something to do in the app. Until Rust says otherwise, it has. */
        var held = true

        private const val STARTED = 0
        private const val MOVED = 1
        private const val CANCELLED = 2
    }
}
