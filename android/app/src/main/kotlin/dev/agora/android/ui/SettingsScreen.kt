package dev.agora.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import dev.agora.android.AppModel
import uniffi.agora_android.ModelInfo

@Composable
fun SettingsScreen(model: AppModel) {
  Scaffold(topBar = { BackBar("Settings", { model.back() }) }) { pad ->
    Column(Modifier.fillMaxSize().padding(pad).padding(16.dp).verticalScroll(rememberScrollState())) {
      KeySection(model)
      Section("Listening")
      Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
          Text("Always listening")
          Dim("Just talk; talking over a persona interrupts it. Off: hold the button to talk.")
        }
        Switch(model.settings.handsFree, { model.saveSettings(model.settings.copy(handsFree = it)) })
      }
      Section("Speech models")
      Dim("Downloaded once and used on the phone. Large: use Wi-Fi.")
      model.models.forEach { ModelRow(model, it) }
      Section("Speech recognition")
      model.models.filter { it.kind == "whisper" && it.installed }.forEach { m ->
        Row(verticalAlignment = Alignment.CenterVertically) {
          RadioButton(model.settings.sttModel == m.id, { model.saveSettings(model.settings.copy(sttModel = m.id)) })
          Text(m.label)
        }
      }
      PronunciationSection(model)
    }
  }
}

@Composable
private fun Section(title: String) {
  Spacer(Modifier.height(20.dp))
  HorizontalDivider()
  Spacer(Modifier.height(12.dp))
  Text(title, style = MaterialTheme.typography.titleMedium)
  Spacer(Modifier.height(8.dp))
}

@Composable
fun KeySection(model: AppModel, title: String = "Claude API key") {
  var raw by remember { mutableStateOf("") }
  var error by remember { mutableStateOf<String?>(null) }
  Text(title, style = MaterialTheme.typography.titleMedium)
  Spacer(Modifier.height(8.dp))
  if (model.hasKey) {
    Row(verticalAlignment = Alignment.CenterVertically) {
      Text("A key is saved (encrypted on this phone).", Modifier.weight(1f))
      TextButton(onClick = { model.removeKey() }) { Text("Remove") }
    }
  } else {
    OutlinedTextField(
      raw,
      {
        raw = it
        error = null
      },
      Modifier.fillMaxWidth(),
      label = { Text("Paste your key (sk-ant-…)") },
      singleLine = true,
      visualTransformation = PasswordVisualTransformation(),
      isError = error != null,
      supportingText = { error?.let { Text(it) } },
    )
    Button(
      onClick = {
        error = model.setKey(raw)
        if (error == null) raw = ""
      },
      enabled = raw.isNotBlank(),
    ) {
      Text("Save key")
    }
  }
}

@Composable
fun ModelRow(model: AppModel, m: ModelInfo) {
  val dl = model.downloads[m.id]
  Column(Modifier.padding(vertical = 8.dp)) {
    Row(verticalAlignment = Alignment.CenterVertically) {
      Column(Modifier.weight(1f)) {
        Text(m.label)
        Dim(size(m.size.toLong()) + if (m.required) " · needed" else "")
      }
      Spacer(Modifier.width(8.dp))
      when {
        dl != null && dl.error == null -> Dim(if (dl.total > 0) "${dl.done * 100 / dl.total} %" else "starting…")
        m.installed -> TextButton(onClick = { model.deleteModel(m.id) }) { Text("Delete") }
        else -> OutlinedButton(onClick = { model.download(m.id) }) { Text(if (dl?.error != null) "Retry" else "Download") }
      }
    }
    if (dl != null && dl.error == null) {
      LinearProgressIndicator(
        progress = { if (dl.total > 0) dl.done.toFloat() / dl.total else 0f },
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
      )
    }
    dl?.error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
  }
}

@Composable
private fun PronunciationSection(model: AppModel) {
  var text by remember { mutableStateOf(model.settings.pronunciations) }
  Section("Pronunciations")
  Dim("One per line: word = how to say it (e.g. Siobhan = shiv on).")
  OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().heightIn(min = 120.dp))
  Button(
    onClick = { model.saveSettings(model.settings.copy(pronunciations = text)) },
    enabled = text != model.settings.pronunciations,
  ) {
    Text("Save")
  }
}

fun size(bytes: Long): String = if (bytes >= 1_000_000) "${bytes / 1_000_000} MB" else "${bytes / 1000} KB"
