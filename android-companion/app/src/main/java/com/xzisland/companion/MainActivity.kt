package com.xzisland.companion

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.xzisland.companion.ui.CompanionRootScreen
import com.xzisland.companion.ui.XzCompanionTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            XzCompanionTheme {
                CompanionRootScreen()
            }
        }
    }
}
