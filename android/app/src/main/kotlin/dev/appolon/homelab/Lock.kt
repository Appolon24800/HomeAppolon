package dev.appolon.homelab

import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout

/**
 * Covers the whole window until the user shows a fingerprint, a face or the screen lock. The switch
 * is kept here too, because the cover must be up before Rust has read its settings.
 */
internal class Lock(private val activity: MainActivity, private val parent: FrameLayout) {
    private var cover: View? = null
    private var veil: View? = null
    val shown: Boolean get() = cover != null

    /** Whether the prompt came up since the cover did. Later ones wait for the button. */
    private var prompted = false

    init {
        hideFromRecents()
        if (enabled(activity) && !unlocked) show()
    }

    fun started() {
        val away = stoppedAt?.let { SystemClock.elapsedRealtime() - it } ?: 0
        stoppedAt = null
        if (enabled(activity) && !prompting && away > GRACE_MS) {
            unlocked = false
            show()
        }
    }

    fun stopped() {
        if (!activity.isChangingConfigurations) stoppedAt = SystemClock.elapsedRealtime()
    }

    /**
     * The task switcher shows the live window, and all the app hears of it is that the focus went.
     * A question of the app's own takes the focus too, and must not hide what it is about.
     */
    fun unfocused() {
        if (!enabled(activity) || shown || veil != null || activity.web.asking) return
        veil = page(null).also { parent.addView(it, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT)) }
    }

    fun focused() {
        veil?.let(parent::removeView)
        veil = null
    }

    fun resumed() {
        if (shown && !prompted) prompt()
    }

    fun settingChanged() {
        hideFromRecents()
        // The user just switched it on, and is looking at the app.
        if (!enabled(activity)) hide() else if (!shown) unlocked = true
    }

    private fun show() {
        if (shown) return
        prompted = false
        val view = page(
            Button(activity).apply {
                setText(R.string.unlock)
                setOnClickListener { prompt() }
            },
        ).apply { id = R.id.lock }
        cover = view
        parent.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        activity.coverChanged()
    }

    private fun page(button: Button?) = LinearLayout(activity).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER
        isClickable = true
        setBackgroundResource(R.color.splash_bg)
        val size = (96 * resources.displayMetrics.density).toInt()
        addView(
            ImageView(context).apply { setImageResource(R.drawable.homer_logo) },
            LinearLayout.LayoutParams(size, size),
        )
        button?.let {
            addView(it, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = size / 3 })
        }
    }

    private fun hide() {
        cover?.let(parent::removeView)
        cover = null
        activity.coverChanged()
    }

    private fun prompt() {
        if (prompting) return
        prompted = true
        prompting = true
        Prompts.authenticate(activity, activity.getString(R.string.unlock_reason)) { passed ->
            prompting = false
            if (passed) {
                unlocked = true
                Host.activity?.unlocked()
            }
        }
    }

    fun unlocked() = hide()

    /** Keeps the last picture of the app out of the task switcher. */
    private fun hideFromRecents() {
        val hidden = enabled(activity)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.setRecentsScreenshotEnabled(!hidden)
        } else if (hidden) {
            activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    companion object {
        /** A short look at another app does not lock this one. */
        private const val GRACE_MS = 15_000L
        private const val KEY = "app_lock"

        /** Per process, so a new process starts locked. */
        private var unlocked = false
        private var prompting = false
        private var stoppedAt: Long? = null

        private fun store(context: Context) =
            context.getSharedPreferences("shell", Context.MODE_PRIVATE)

        fun enabled(context: Context): Boolean = store(context).getBoolean(KEY, false)

        fun enable(context: Context, enabled: Boolean) {
            if (enabled(context) == enabled) return
            store(context).edit().putBoolean(KEY, enabled).apply()
            Host.activity?.lockChanged()
        }
    }
}
