package dev.appolon.homelab

import android.annotation.SuppressLint
import android.content.ComponentName
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/** The number of downloads and problems. A tap opens the queue. */
class DownloadsTile : TileService() {
    /** Android asks this kind of tile for its state only when told to, also the first time. */
    override fun onTileAdded() =
        requestListeningState(this, ComponentName(this, DownloadsTile::class.java))

    override fun onStartListening() {
        val tile = qsTile ?: return
        val glance = Glance.read(this)
        val downloads = glance?.downloads?.size ?: 0
        val problems = glance?.problems ?: 0
        val text = listOfNotNull(
            resources.getQuantityString(R.plurals.tile_active, downloads, downloads).takeIf { downloads > 0 },
            resources.getQuantityString(R.plurals.tile_problems, problems, problems).takeIf { problems > 0 },
        ).joinToString(", ").ifEmpty { getString(R.string.tile_idle) }
        tile.subtitle = text
        tile.contentDescription = "${getString(R.string.tile_label)}, $text"
        tile.state = if (downloads > 0) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.updateTile()
    }

    override fun onClick() = unlockAndRun {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startActivityAndCollapse(Notices.open(this, Notices.QUEUE))
        } else {
            open()
        }
    }

    @Suppress("DEPRECATION")
    @SuppressLint("StartActivityAndCollapseDeprecated")
    private fun open() = startActivityAndCollapse(Notices.intent(this, Notices.QUEUE))
}
