package dev.agora.android.ui

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import dev.agora.android.AppModel

/** First start: the API key, the speech models, the microphone. */
@Composable
fun SetupScreen(model: AppModel) {
  val context = LocalContext.current
  var micOk by remember { mutableStateOf(granted(context, Manifest.permission.RECORD_AUDIO)) }
  val ask =
    rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
      micOk = granted(context, Manifest.permission.RECORD_AUDIO)
    }
  val missing = model.models.filter { it.required && !it.installed }
  val total = size(missing.sumOf { it.size.toLong() })
  LaunchedEffect(model.ready()) { if (model.ready() && micOk) model.back() }

  Scaffold { pad ->
    Column(Modifier.fillMaxSize().padding(pad).padding(20.dp).verticalScroll(rememberScrollState())) {
      Text("Welcome to Agora", style = MaterialTheme.typography.headlineMedium)
      Spacer(Modifier.height(8.dp))
      Dim("Voice chats with Claude personas. Speech recognition and the voices run on this phone.")
      Spacer(Modifier.height(24.dp))
      Text("1. Microphone", style = MaterialTheme.typography.titleMedium)
      if (micOk) Dim("Allowed.")
      else
        Button(
          onClick = {
            val perms = mutableListOf(Manifest.permission.RECORD_AUDIO)
            if (Build.VERSION.SDK_INT >= 33) perms += Manifest.permission.POST_NOTIFICATIONS
            ask.launch(perms.toTypedArray())
          }
        ) {
          Text("Allow the microphone")
        }
      Spacer(Modifier.height(24.dp))
      KeySection(model, "2. Claude API key")
      Spacer(Modifier.height(24.dp))
      Text("3. Speech models", style = MaterialTheme.typography.titleMedium)
      if (missing.isEmpty()) Dim("All downloaded.")
      else {
        Dim(
          "About $total to download once." +
            if (onMobileData(context)) " You are on mobile data: Wi-Fi is better." else ""
        )
        Spacer(Modifier.height(8.dp))
        Button(onClick = { missing.forEach { model.download(it.id) } }, Modifier.fillMaxWidth()) {
          Text("Download all")
        }
        missing.forEach { ModelRow(model, it) }
      }
      Spacer(Modifier.height(24.dp))
      OutlinedButton(onClick = { model.back() }, enabled = model.ready()) { Text("Continue") }
    }
  }
}

private fun granted(context: Context, permission: String) =
  ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

private fun onMobileData(context: Context): Boolean {
  val cm = context.getSystemService(ConnectivityManager::class.java)
  val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return false
  return caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) &&
    !caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
}
