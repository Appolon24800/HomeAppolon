package dev.appolon.homelab

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LaunchLinkTest {

    @Test
    fun firstCreationOpensTheLaunchLink() {
        assertEquals(
            "homelab://arr/server/sonarr-1",
            launchLink("homelab://arr/server/sonarr-1", restored = false),
        )
    }

    @Test
    fun recreatedActivityDoesNotReopenTheLaunchLink() {
        assertNull(launchLink("homelab://arr/server/sonarr-1", restored = true))
    }

    @Test
    fun launcherStartOpensNothing() {
        assertNull(launchLink(null, restored = false))
        assertNull(launchLink(null, restored = true))
    }
}
