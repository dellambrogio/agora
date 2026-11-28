package dev.agora.android

import android.content.pm.ApplicationInfo
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import dev.agora.android.ui.CallScreen
import dev.agora.android.ui.EditorScreen
import dev.agora.android.ui.GalleryScreen
import dev.agora.android.ui.HomeScreen
import dev.agora.android.ui.PickerScreen
import dev.agora.android.ui.SettingsScreen
import dev.agora.android.ui.SetupScreen
import dev.agora.android.ui.theme.AgoraTheme

class MainActivity : ComponentActivity() {
  private val model: AppModel by viewModels()

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    enableEdgeToEdge()
    // Debug builds: open on a given screen (`--es show home|chat|gallery`), for the README screenshots.
    if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0 && savedInstanceState == null) {
      intent.getStringExtra("show")?.let { model.show(it) }
    }
    setContent {
      AgoraTheme {
        Surface(modifier = Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { App(model) }
      }
    }
  }
}

@Composable
fun App(model: AppModel) {
  BackHandler(enabled = model.stack.size > 1) { model.back() }
  when (val s = model.screen) {
    Screen.Home -> HomeScreen(model)
    Screen.Setup -> SetupScreen(model)
    is Screen.Call -> CallScreen(model)
    is Screen.Picker -> PickerScreen(model, s.addToCall)
    Screen.Gallery -> GalleryScreen(model)
    is Screen.Editor -> EditorScreen(model, s.personaId)
    Screen.Settings -> SettingsScreen(model)
  }
}
