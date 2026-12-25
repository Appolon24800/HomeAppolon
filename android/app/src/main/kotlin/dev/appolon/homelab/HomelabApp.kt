package dev.appolon.homelab

import android.app.Application

/**
 * Loads no native code by itself: Android starts this process for the widget and the tile too,
 * and those only read a file. [Native.start] brings Rust up for the Activity and the jobs.
 */
class HomelabApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Host.app = this
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (Native.started) Native.trimMemory(level)
    }
}
