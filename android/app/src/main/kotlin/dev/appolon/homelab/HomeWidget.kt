package dev.appolon.homelab

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.util.SizeF
import android.view.View
import android.widget.RemoteViews

/** Active downloads and upcoming releases, as many rows as the widget has room for. */
class HomeWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        val glance = Glance.read(context)
        ids.forEach { draw(context, manager, it, glance) }
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        manager: AppWidgetManager,
        id: Int,
        options: Bundle,
    ) = draw(context, manager, id, Glance.read(context))

    internal companion object {
        private const val PADDING_DP = 24
        private const val HEADER_DP = 28
        private const val ROW_DP = 26
        private const val PROGRESS_ROW_DP = 32
        private const val NARROW_DP = 200

        internal fun draw(context: Context, manager: AppWidgetManager, id: Int, glance: Glance?) {
            val options = manager.getAppWidgetOptions(id)
            @Suppress("DEPRECATION")
            val sizes = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                options.getParcelableArrayList<SizeF>(AppWidgetManager.OPTION_APPWIDGET_SIZES)
            } else {
                null
            }
            val views = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && !sizes.isNullOrEmpty()) {
                RemoteViews(sizes.distinct().take(16).associateWith { build(context, glance, it.width.toInt(), it.height.toInt()) })
            } else {
                // The launcher gives the height of the upright phone as the largest one.
                val width = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 250)
                val height = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 110)
                build(context, glance, width, height)
            }
            manager.updateAppWidget(id, views)
        }

        private fun build(context: Context, glance: Glance?, width: Int, height: Int): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.widget)
            views.removeAllViews(R.id.widget_rows)
            views.setOnClickPendingIntent(R.id.widget, Notices.open(context, "homelab://arr/calendar"))
            var left = height - PADDING_DP
            var drawn = 0

            fun section(title: Int, rows: List<Glance.Row>, reserve: Int) {
                val room = left - reserve
                val first = rows.firstOrNull() ?: return
                if (room < HEADER_DP + size(first)) return
                val header = RemoteViews(context.packageName, R.layout.widget_header)
                header.setTextViewText(R.id.header, context.getString(title))
                views.addView(R.id.widget_rows, header)
                left -= HEADER_DP
                for (row in rows) {
                    if (left - reserve < size(row)) break
                    views.addView(R.id.widget_rows, row(context, row, width))
                    left -= size(row)
                    drawn += 1
                }
            }

            if (glance != null) {
                // Downloads leave room for one release below them, when the widget can hold both.
                val next = glance.upcoming.firstOrNull()?.let { HEADER_DP + size(it) } ?: 0
                val both = left >= next + HEADER_DP + PROGRESS_ROW_DP
                section(R.string.widget_downloads, glance.downloads, if (both) next else 0)
                section(R.string.widget_upcoming, glance.upcoming, 0)
            }
            views.setViewVisibility(R.id.widget_empty, if (drawn == 0) View.VISIBLE else View.GONE)
            views.setTextViewText(
                R.id.widget_empty,
                context.getString(if (glance == null) R.string.widget_unset else R.string.widget_empty),
            )
            return views
        }

        private fun size(row: Glance.Row) = if (row.progress == null) ROW_DP else PROGRESS_ROW_DP

        private fun row(context: Context, row: Glance.Row, width: Int): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.widget_row)
            views.setTextViewText(R.id.row_title, row.title)
            views.setTextViewText(R.id.row_detail, row.detail)
            views.setViewVisibility(
                R.id.row_detail,
                if (width < NARROW_DP || row.detail.isBlank()) View.GONE else View.VISIBLE,
            )
            views.setViewVisibility(R.id.row_progress, if (row.progress == null) View.GONE else View.VISIBLE)
            row.progress?.let { views.setProgressBar(R.id.row_progress, 100, it, false) }
            if (row.link.isNotBlank()) {
                views.setOnClickPendingIntent(R.id.row, Notices.open(context, row.link))
            }
            return views
        }
    }
}
