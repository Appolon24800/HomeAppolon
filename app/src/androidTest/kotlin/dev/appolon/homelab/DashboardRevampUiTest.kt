package dev.appolon.homelab

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.appolon.homelab.ui.components.DashboardOverview
import dev.appolon.homelab.ui.theme.HomelabTheme
import dev.appolon.homelab.ui.theme.ThemeSource
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class DashboardRevampUiTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun overviewShowsReadyStateAndCounts() {
        composeRule.setContent {
            HomelabTheme(themeSource = ThemeSource.SYSTEM, homerColors = null) {
                DashboardOverview(totalServices = 12, favoriteCount = 3, offline = false)
            }
        }

        composeRule.onNodeWithText("Your homelab").assertIsDisplayed()
        composeRule.onNodeWithText("Everything in one place").assertIsDisplayed()
        composeRule.onNodeWithText("READY").assertIsDisplayed()
        composeRule.onNodeWithText("12").assertIsDisplayed()
        composeRule.onNodeWithText("3").assertIsDisplayed()
    }

    @Test
    fun overviewExplainsOfflineState() {
        composeRule.setContent {
            HomelabTheme(themeSource = ThemeSource.SYSTEM, homerColors = null) {
                DashboardOverview(totalServices = 2, favoriteCount = 0, offline = true)
            }
        }

        composeRule.onNodeWithText("Last known state").assertIsDisplayed()
        composeRule.onNodeWithText("OFFLINE").assertIsDisplayed()
    }
}
