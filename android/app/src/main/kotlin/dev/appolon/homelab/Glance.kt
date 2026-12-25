package dev.appolon.homelab

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.service.quicksettings.TileService
import android.util.Log
import java.io.File
import java.io.IOException
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/** What Rust last published for the home screen. It is read from a file, without Rust. */
internal class Glance(
    val upcoming: List<Row>,
    val downloads: List<Row>,
    val favorites: List<Row>,
    val problems: Int,
) {
    class Row(val title: String, val detail: String, val progress: Int?, val link: String)

    companion object {
        private const val FILE = "glance.json"

        /** `null` before the first publication. */
        fun read(context: Context): Glance? = try {
            val json = JSONObject(File(context.filesDir, FILE).readText())
            Glance(
                rows(json.optJSONArray("upcoming")),
                rows(json.optJSONArray("downloads")),
                rows(json.optJSONArray("favorites")),
                json.optInt("problems"),
            )
        } catch (_: IOException) {
            null
        } catch (_: JSONException) {
            null
        }

        private fun rows(array: JSONArray?): List<Row> =
            (0 until (array?.length() ?: 0)).mapNotNull { array?.optJSONObject(it) }.map { row ->
                Row(
                    row.optString("title"),
                    row.optString("detail"),
                    if (row.isNull("progress")) null else row.optInt("progress").coerceIn(0, 100),
                    row.optString("link"),
                )
            }

        /** Redraws the widgets, the launcher shortcuts and the tile. */
        fun publish(context: Context) {
            val glance = read(context) ?: return
            val widgets = AppWidgetManager.getInstance(context)
            val ids = widgets?.getAppWidgetIds(ComponentName(context, HomeWidget::class.java))
            ids?.forEach { HomeWidget.draw(context, widgets, it, glance) }
            TileService.requestListeningState(context, ComponentName(context, DownloadsTile::class.java))
            shortcuts(context, glance)
        }

        private fun shortcuts(context: Context, glance: Glance) {
            val manager = context.getSystemService(ShortcutManager::class.java) ?: return
            val limit = manager.maxShortcutCountPerActivity.coerceAtMost(4)
            val shortcuts = glance.favorites
                .filter { it.title.isNotBlank() && it.link.isNotBlank() }
                .distinctBy { it.link }.take(limit).mapIndexed { rank, row ->
                    ShortcutInfo.Builder(context, row.link)
                        .setShortLabel(row.title)
                        .setIcon(Icon.createWithResource(context, R.mipmap.ic_shortcut))
                        .setIntent(Notices.intent(context, row.link))
                        .setRank(rank)
                        .build()
                }
            try {
                manager.dynamicShortcuts = shortcuts
            } catch (error: Exception) {
                Log.w(Native.TAG, "cannot set the shortcuts: ${error.javaClass.simpleName}")
            }
        }
    }
}
