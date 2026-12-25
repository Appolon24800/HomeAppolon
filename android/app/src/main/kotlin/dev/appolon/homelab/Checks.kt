package dev.appolon.homelab

import android.annotation.SuppressLint
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.util.Log
import kotlin.concurrent.thread

/**
 * Plans the background checks with Android's own scheduler, which keeps a job over a restart and
 * runs it in the pauses of Doze.
 *
 * Two job numbers take turns, because planning a job under the number of the one that runs would
 * stop it. Each run plans a late successor before it starts, so a crash never ends the chain.
 */
internal object Checks {
    private const val FIRST = 101
    private const val SECOND = 102
    private const val FALLBACK_MS = 6L * 60 * 60 * 1000
    private const val SOON_MS = 30L * 60 * 1000
    private const val PAUSE_MS = 24L * 60 * 60 * 1000

    /** Runs in a row that never came to an end before checks pause for a day. */
    private const val CRASHES = 2

    @Volatile
    private var running = 0

    private fun store(context: Context) =
        context.getSharedPreferences("checks", Context.MODE_PRIVATE)

    @SuppressLint("MissingPermission")
    @Synchronized
    fun plan(context: Context, millis: Long) {
        val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
        val id = if (running == FIRST) SECOND else FIRST
        val job = JobInfo.Builder(id, ComponentName(context, CheckService::class.java))
            .setMinimumLatency(millis)
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .setBackoffCriteria(SOON_MS, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
            .setPersisted(true)
            .build()
        try {
            scheduler.schedule(job)
            val other = if (id == FIRST) SECOND else FIRST
            if (other != running) scheduler.cancel(other)
        } catch (error: Exception) {
            Log.w(Native.TAG, "cannot plan a check: ${error.javaClass.simpleName}")
        }
    }

    /** Plans a check unless one is planned, after an update or when the user stopped the app. */
    fun ensure(context: Context) {
        val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
        if (running == 0 && scheduler.allPendingJobs.none { it.id == FIRST || it.id == SECOND }) {
            plan(context, SOON_MS)
        }
    }

    /** Marks a run as begun, and answers whether it may go on. */
    @SuppressLint("ApplySharedPref")
    fun begin(context: Context, job: Int): Boolean {
        running = job
        val store = store(context)
        val unfinished = store.getInt("unfinished", 0)
        val last = store.getLong("last", 0)
        val now = System.currentTimeMillis()
        if (unfinished >= CRASHES && now - last in 0 until PAUSE_MS) {
            plan(context, FALLBACK_MS)
            running = 0
            return false
        }
        // On disk before any native code runs, or a crash would leave no trace.
        store.edit().putInt("unfinished", unfinished + 1).putLong("last", now).commit()
        plan(context, FALLBACK_MS)
        return true
    }

    fun end(context: Context) {
        store(context).edit().putInt("unfinished", 0).apply()
        running = 0
    }
}

class CheckService : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        if (!Checks.begin(this, params.jobId)) return false
        current?.let { it.first.jobFinished(it.second, false) }
        current = this to params
        thread(name = "check-start") {
            // Loading the library takes too long for the main thread.
            if (Native.start(this)) Native.check(params.jobId) else Host.checkDone(params.jobId, false)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        if (Native.started) Native.stopCheck()
        Checks.end(this)
        current = null
        // Android tries this one again as soon as it may.
        return true
    }

    internal companion object {
        private var current: Pair<CheckService, JobParameters>? = null

        fun done(job: Int, planned: Boolean) {
            val (service, params) = current?.takeIf { it.second.jobId == job } ?: return
            current = null
            Checks.end(service)
            Log.i(Native.TAG, "check $job ended, next planned: $planned")
            service.jobFinished(params, false)
        }
    }
}

/** An update replaces the Kotlin app's own schedule, so a new one starts without opening the app. */
class Updated : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) Checks.ensure(context)
    }
}
