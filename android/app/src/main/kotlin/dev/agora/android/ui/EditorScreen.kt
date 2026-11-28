package dev.agora.android.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.agora.android.AppModel
import dev.agora.android.reason
import uniffi.agora_android.AgoraException
import uniffi.agora_android.PersonaFields

/** Create (`personaId` null) or edit a persona. */
@Composable
fun EditorScreen(model: AppModel, personaId: Long?) {
  val existing = model.personas.firstOrNull { it.id == personaId }
  val voices = remember { model.agora.voices() }
  val llms = remember { model.agora.llmModels() }
  var name by remember { mutableStateOf(existing?.name ?: "") }
  var speaker by remember { mutableStateOf(existing?.speaker ?: 3) }
  var llm by remember { mutableStateOf(existing?.model ?: llms.first().id) }
  var topics by remember { mutableStateOf(existing?.topicWords ?: "") }
  var prompt by remember { mutableStateOf(existing?.systemPrompt ?: "") }
  var error by remember { mutableStateOf<String?>(null) }
  var confirmDelete by remember { mutableStateOf(false) }
  // The picture shown, and whether it changed (saved with the persona).
  var picture by remember { mutableStateOf(existing?.avatar) }
  var pictureChanged by remember { mutableStateOf(false) }
  val context = LocalContext.current
  val pick =
    rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
      if (uri != null) {
        model.io({ error = it }) {
          val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return@io
          val png = model.agora.avatarFromImage(bytes)
          model.post {
            picture = png
            pictureChanged = true
          }
        }
      }
    }

  fun save() {
    val fields = PersonaFields(name, prompt, speaker, llm, topics)
    try {
      val id =
        if (existing == null) model.agora.createPersona(fields)
        else existing.id.also { model.agora.updatePersona(it, fields) }
      if (pictureChanged) model.agora.setAvatar(id, picture)
      model.refresh()
      model.back()
    } catch (e: AgoraException) {
      error = reason(e)
    }
  }

  Scaffold(
    topBar = {
      BackBar(if (existing == null) "New persona" else "Edit persona", { model.back() }) {
        Button(onClick = ::save, enabled = name.isNotBlank(), modifier = Modifier.padding(end = 8.dp)) {
          Text(if (existing == null) "Create" else "Save")
        }
      }
    }
  ) { pad ->
    Column(Modifier.fillMaxSize().padding(pad).padding(16.dp).verticalScroll(rememberScrollState())) {
      Row(verticalAlignment = Alignment.CenterVertically) {
        Avatar(name.ifBlank { "?" }, 72.dp, picture = picture)
        Spacer(Modifier.width(16.dp))
        OutlinedButton(
          onClick = { pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
        ) {
          Text("Choose picture")
        }
        if (picture != null) {
          TextButton(
            onClick = {
              picture = null
              pictureChanged = true
            }
          ) {
            Text("Remove")
          }
        }
      }
      Spacer(Modifier.height(12.dp))
      OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
      Spacer(Modifier.height(12.dp))
      Row(verticalAlignment = Alignment.CenterVertically) {
        Choose(
          "Voice",
          voices.map { it.speaker.toString() to it.name },
          speaker.toString(),
          { speaker = it.toInt() },
          Modifier.weight(1f),
        )
        IconButton(
          onClick = {
            val who = name.ifBlank { "your new persona" }
            model.playSample(speaker, "Hi, I'm $who. What would you like to talk about?") { error = it }
          }
        ) {
          Icon(Icons.Default.PlayArrow, "Play a sample")
        }
      }
      Spacer(Modifier.height(12.dp))
      Choose("Claude model", llms.map { it.id to it.label }, llm, { llm = it }, Modifier.fillMaxWidth())
      Dim("Sonnet is faster; Opus thinks deeper.", Modifier.padding(top = 4.dp))
      Spacer(Modifier.height(12.dp))
      OutlinedTextField(
        topics,
        { topics = it },
        Modifier.fillMaxWidth(),
        label = { Text("Topic words (help speech recognition, e.g. LoRA, PyTorch)") },
      )
      Spacer(Modifier.height(12.dp))
      OutlinedTextField(
        prompt,
        { prompt = it },
        Modifier.fillMaxWidth().heightIn(min = 180.dp),
        label = { Text("System prompt") },
        placeholder = { Text("Who this persona is and how it should help. Empty: a plain assistant.") },
      )
      error?.let { Text(it, Modifier.padding(top = 8.dp), color = androidx.compose.material3.MaterialTheme.colorScheme.error) }
      if (existing != null) {
        Spacer(Modifier.height(24.dp))
        OutlinedButton(onClick = { confirmDelete = true }, Modifier.align(Alignment.CenterHorizontally)) {
          Text("Delete persona")
        }
      }
    }
  }
  if (confirmDelete && existing != null) {
    AlertDialog(
      onDismissRequest = { confirmDelete = false },
      title = { Text("Delete this persona?") },
      text = { Text("Its conversations are deleted too.") },
      confirmButton = {
        TextButton(
          onClick = {
            model.agora.deletePersona(existing.id)
            model.refresh()
            model.back()
          }
        ) {
          Text("Delete")
        }
      },
      dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Cancel") } },
    )
  }
}

/** A dropdown of (id, label) choices. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Choose(
  label: String,
  options: List<Pair<String, String>>,
  selected: String,
  onSelect: (String) -> Unit,
  modifier: Modifier = Modifier,
) {
  var open by remember { mutableStateOf(false) }
  ExposedDropdownMenuBox(open, { open = it }, modifier) {
    OutlinedTextField(
      options.firstOrNull { it.first == selected }?.second ?: "",
      {},
      readOnly = true,
      label = { Text(label) },
      trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
      modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
    )
    ExposedDropdownMenu(open, { open = false }) {
      options.forEach { (id, text) ->
        DropdownMenuItem(
          text = { Text(text) },
          onClick = {
            onSelect(id)
            open = false
          },
        )
      }
    }
  }
}
