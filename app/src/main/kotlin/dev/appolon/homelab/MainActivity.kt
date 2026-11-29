package dev.appolon.homelab

import android.os.Bundle
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import dev.appolon.homelab.ui.HomeScreen

class MainActivity : ComponentActivity() {

    private var externalUrl by mutableStateOf<String?>(null)
    private var externalRequestId by mutableStateOf(0L)

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        super.onCreate(savedInstanceState)
        // Draw edge-to-edge: the status bar (clock, icons, battery) stays
        // visible and the app content renders behind it.
        enableEdgeToEdge()
        externalUrl = intent?.dataString
        setContent {
            HomeScreen(externalUrl = externalUrl, externalRequestId = externalRequestId)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        externalUrl = intent.dataString
        externalRequestId++
    }
}
