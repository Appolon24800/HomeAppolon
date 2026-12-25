package dev.appolon.homelab

import android.annotation.SuppressLint
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.system.exitProcess

/** What the user sees when Rust cannot start: the reason, and another try. */
@SuppressLint("ViewConstructor")
internal class FailureView(activity: MainActivity, reason: String) : LinearLayout(activity) {
    init {
        orientation = VERTICAL
        gravity = Gravity.CENTER
        isClickable = true
        setBackgroundResource(R.color.shell_background)
        val margin = (24 * resources.displayMetrics.density).toInt()
        setPadding(margin, margin, margin, margin)
        addView(TextView(context).apply {
            text = reason
            textSize = 16f
            gravity = Gravity.CENTER
            setTextColor(context.getColor(R.color.shell_text))
        })
        addView(
            Button(context).apply {
                setText(R.string.retry)
                // Rust starts once per process, so another try needs a new one.
                setOnClickListener {
                    val again = activity.packageManager.getLaunchIntentForPackage(activity.packageName)
                    activity.finishAndRemoveTask()
                    again?.let(activity::startActivity)
                    exitProcess(0)
                }
            },
            LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = margin },
        )
    }
}
