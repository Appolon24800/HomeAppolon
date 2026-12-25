package dev.appolon.homelab

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import kotlin.concurrent.thread

/** Notifications, on the channels of the Kotlin app, so what the user silenced stays silent. */
internal object Notices {
    private const val FAIL = "arr_channel_fail"
    private const val GRAB = "arr_channel_grab"

    private class Channel(val id: String, val name: Int, val about: Int, val importance: Int)

    private val channels = listOf(
        Channel(GRAB, R.string.channel_grab, R.string.channel_grab_about, NotificationManager.IMPORTANCE_DEFAULT),
        Channel("arr_channel_import", R.string.channel_import, R.string.channel_import_about, NotificationManager.IMPORTANCE_DEFAULT),
        Channel(FAIL, R.string.channel_fail, R.string.channel_fail_about, NotificationManager.IMPORTANCE_HIGH),
        Channel("arr_channel_health", R.string.channel_health, R.string.channel_health_about, NotificationManager.IMPORTANCE_LOW),
        Channel("arr_channel_disk", R.string.channel_disk, R.string.channel_disk_about, NotificationManager.IMPORTANCE_DEFAULT),
    )

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        // Creating one that exists changes only its texts.
        manager.createNotificationChannels(
            channels.map { channel ->
                NotificationChannel(channel.id, context.getString(channel.name), channel.importance).apply {
                    description = context.getString(channel.about)
                }
            },
        )
    }

    fun post(context: Context, key: String, channel: String, group: String, title: String, body: String, link: String) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (!manager.areNotificationsEnabled()) return
        createChannels(context)
        val id = key.hashCode()
        val builder = Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_arr_notification)
            .setContentTitle(title)
            .setContentText(body)
            .setSubText(group)
            .setStyle(Notification.BigTextStyle().bigText(body))
            .setContentIntent(open(context, link))
            .setGroup(group)
            .setGroupAlertBehavior(Notification.GROUP_ALERT_CHILDREN)
            .setAutoCancel(true)
        if (channel == GRAB || channel == FAIL) {
            builder.addAction(action(R.string.notice_queue, context, open(context, QUEUE)))
        }
        val mute = Intent(context, NoticeActions::class.java)
            .setAction(NoticeActions.MUTE)
            // The data makes each notification's intent its own.
            .setData(Uri.parse("notice:$id"))
            .putExtra(NoticeActions.CHANNEL, channel)
            .putExtra(NoticeActions.LINK, link)
            .putExtra(NoticeActions.ID, id)
        builder.addAction(
            action(
                R.string.notice_mute,
                context,
                PendingIntent.getBroadcast(
                    context,
                    id,
                    mute,
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            ),
        )
        manager.notify(id, builder.build())
        // Android folds a group only under a summary. This one leaves with its last notification.
        manager.notify(
            "group:$group".hashCode(),
            Notification.Builder(context, channel)
                .setSmallIcon(R.drawable.ic_arr_notification)
                .setSubText(group)
                .setGroup(group)
                .setGroupSummary(true)
                .setGroupAlertBehavior(Notification.GROUP_ALERT_CHILDREN)
                .setContentIntent(open(context, link))
                .setAutoCancel(true)
                .build(),
        )
    }

    private fun action(label: Int, context: Context, intent: PendingIntent) =
        Notification.Action.Builder(null, context.getString(label), intent).build()

    /** Opens `link` inside this app. */
    fun open(context: Context, link: String): PendingIntent = PendingIntent.getActivity(
        context,
        link.hashCode(),
        intent(context, link),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    fun intent(context: Context, link: String): Intent =
        Intent(Intent.ACTION_VIEW, Uri.parse(link), context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    const val QUEUE = "homelab://arr/queue"
}

/** The buttons of a notification that need no screen. */
class NoticeActions : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != MUTE) return
        val channel = intent.getStringExtra(CHANNEL) ?: return
        val link = intent.getStringExtra(LINK) ?: return
        val manager = context.getSystemService(NotificationManager::class.java)
        manager?.cancel(intent.getIntExtra(ID, 0))
        val pending = goAsync()
        thread(name = "notice-action") {
            try {
                if (Native.start(context)) Native.mute(channel, link)
            } finally {
                pending.finish()
            }
        }
    }

    internal companion object {
        const val MUTE = "dev.appolon.homelab.MUTE"
        const val CHANNEL = "channel"
        const val LINK = "link"
        const val ID = "id"
    }
}
