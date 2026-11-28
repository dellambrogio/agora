package dev.agora.android.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.CallEnd
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.MicOff
import androidx.compose.material.icons.filled.PersonAdd
import androidx.compose.material.icons.filled.RecordVoiceOver
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.automirrored.filled.VolumeOff
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import dev.agora.android.AppModel
import dev.agora.android.CallModel
import dev.agora.android.Entry
import dev.agora.android.Screen
import uniffi.agora_android.CallState

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CallScreen(model: AppModel) {
  val call = model.call ?: return
  val context = LocalContext.current
  val snackbar = remember { SnackbarHostState() }
  val micGranted = {
    ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
  }
  val askMic =
    rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
      if (granted && call.handsFree) call.switchHandsFree(true)
      if (!granted) call.notice = "Agora needs the microphone to hear you. You can still type."
    }
  LaunchedEffect(Unit) { if (!micGranted()) askMic.launch(Manifest.permission.RECORD_AUDIO) }
  LaunchedEffect(call.notice) {
    call.notice?.let {
      snackbar.showSnackbar(it)
      call.notice = null
    }
  }

  Scaffold(
    topBar = {
      TopAppBar(
        title = {
          Column {
            Text(call.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Dim(statusLine(call))
          }
        },
        actions = {
          IconButton(onClick = { call.switchMuted(!call.muted) }) {
            Icon(
              if (call.muted) Icons.AutoMirrored.Filled.VolumeOff else Icons.AutoMirrored.Filled.VolumeUp,
              if (call.muted) "Unmute the voices" else "Mute the voices (text only)",
            )
          }
          IconButton(
            onClick = { model.go(Screen.Picker(addToCall = true)) },
            enabled = call.personas.size < 4,
          ) {
            Icon(Icons.Default.PersonAdd, "Add a persona")
          }
        },
      )
    },
    snackbarHost = { SnackbarHost(snackbar) },
  ) { pad ->
    Column(Modifier.fillMaxSize().padding(pad).imePadding()) {
      Tiles(call)
      call.error?.let { (message, retryable) ->
        Surface(color = MaterialTheme.colorScheme.errorContainer, modifier = Modifier.fillMaxWidth()) {
          Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(message, Modifier.weight(1f), color = MaterialTheme.colorScheme.onErrorContainer)
            if (retryable) TextButton(onClick = { call.retry() }) { Text("Retry") }
            TextButton(onClick = { call.error = null }) { Text("Close") }
          }
        }
      }
      Transcript(call, Modifier.weight(1f))
      TypeBar(call)
      Controls(model, call, micGranted, askMic::launch)
    }
  }
}

private fun statusLine(call: CallModel): String {
  val name = { id: Long -> call.personas.firstOrNull { it.id == id }?.name ?: "Someone" }
  return when (val s = call.state) {
    CallState.Recording -> if (call.handsFree && !call.held) "hearing you…" else "listening…"
    CallState.Transcribing -> "transcribing…"
    CallState.Choosing -> "deciding who answers…"
    is CallState.Thinking -> "${name(s.persona)} is thinking…"
    is CallState.Speaking -> "${name(s.persona)} is speaking"
    CallState.Idle ->
      when {
        call.handsFree && call.listening -> "listening: just talk"
        call.handsFree -> "microphone off"
        else -> "hold the button to talk"
      }
  }
}

/** The participants: a ring shows who is speaking or thinking, and when I am heard. */
@Composable
private fun Tiles(call: CallModel) {
  LazyRow(
    Modifier.fillMaxWidth().padding(vertical = 12.dp),
    horizontalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterHorizontally),
  ) {
    items(call.personas, key = { it.id }) { p ->
      val ring =
        when (val s = call.state) {
          is CallState.Speaking -> if (s.persona == p.id) Speaking else null
          is CallState.Thinking -> if (s.persona == p.id) Thinking else null
          else -> null
        }
      Tile(p.name, ring, p.avatar)
    }
    item { Tile("You", if (call.state == CallState.Recording) Listening else null) }
  }
}

@Composable
private fun Tile(name: String, ring: Color?, picture: ByteArray? = null) {
  Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.width(84.dp)) {
    Avatar(name, 64.dp, ring, picture)
    Spacer(Modifier.height(6.dp))
    Text(name, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
  }
}

@Composable
private fun Transcript(call: CallModel, modifier: Modifier) {
  val list = rememberLazyListState()
  LaunchedEffect(call.entries.size, call.entries.lastOrNull()?.text?.length) {
    if (call.entries.isNotEmpty()) list.animateScrollToItem(call.entries.size - 1)
  }
  LazyColumn(modifier.fillMaxWidth().padding(horizontal = 12.dp), state = list) {
    items(call.entries, key = { it.key }) { Bubble(it) }
  }
}

@Composable
private fun Bubble(e: Entry) {
  val mine = e.speaker == null
  Row(
    Modifier.fillMaxWidth().padding(vertical = 4.dp),
    horizontalArrangement = if (mine) Arrangement.End else Arrangement.Start,
  ) {
    Surface(
      color = if (mine) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceVariant,
      shape = RoundedCornerShape(14.dp),
      modifier = Modifier.widthIn(max = 320.dp),
    ) {
      Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
        if (!mine) {
          Text(
            if (e.interrupted) "${e.name} · interrupted" else e.name,
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.SemiBold,
          )
        }
        Text(e.text.removeSuffix("[interrupted by user]").trim())
      }
    }
  }
}

@Composable
private fun TypeBar(call: CallModel) {
  var text by rememberSaveable { mutableStateOf("") }
  Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
    OutlinedTextField(
      text,
      { text = it },
      modifier = Modifier.weight(1f),
      placeholder = { Text("Type a message…") },
      maxLines = 4,
    )
    IconButton(
      onClick = {
        call.send(text)
        text = ""
      },
      enabled = text.isNotBlank(),
    ) {
      Icon(Icons.AutoMirrored.Filled.Send, "Send")
    }
  }
}

/** Mic mode, the talk / mic button, end call. */
@Composable
private fun Controls(model: AppModel, call: CallModel, micGranted: () -> Boolean, askMic: (String) -> Unit) {
  Row(
    Modifier.fillMaxWidth().navigationBarsPadding().padding(16.dp),
    horizontalArrangement = Arrangement.SpaceEvenly,
    verticalAlignment = Alignment.CenterVertically,
  ) {
    // Mic mode: always listening, or hold to talk.
    FilledIconButton(
      onClick = { call.switchHandsFree(!call.handsFree) },
      modifier = Modifier.size(52.dp),
      colors = IconButtonDefaults.filledTonalIconButtonColors(),
    ) {
      Icon(
        if (call.handsFree) Icons.Default.RecordVoiceOver else Icons.Default.TouchApp,
        if (call.handsFree) "Always listening (tap for hold to talk)" else "Hold to talk (tap for always listening)",
      )
    }
    TalkButton(call, micGranted, askMic)
    FilledIconButton(
      onClick = { model.endCall() },
      modifier = Modifier.size(52.dp),
      colors = IconButtonDefaults.filledIconButtonColors(containerColor = Color(0xFFD32F2F)),
    ) {
      Icon(Icons.Default.CallEnd, "End chat", tint = Color.White)
    }
  }
}

@Composable
private fun TalkButton(call: CallModel, micGranted: () -> Boolean, askMic: (String) -> Unit) {
  val on = !call.handsFree || call.listening
  val color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant
  val label =
    when {
      call.handsFree && call.listening -> if (call.state == CallState.Recording) "Hearing you…" else "Listening"
      call.handsFree -> "Mic off"
      call.held -> "Listening…"
      else -> "Hold to talk"
    }
  Box(
    Modifier.size(width = 168.dp, height = 64.dp)
      .background(color, CircleShape)
      .pointerInput(call.handsFree) {
        detectTapGestures(
          onPress = {
            if (!micGranted()) {
              askMic(Manifest.permission.RECORD_AUDIO)
              return@detectTapGestures
            }
            if (call.handsFree) {
              if (tryAwaitRelease()) call.toggleMic()
            } else {
              call.pressTalk()
              tryAwaitRelease()
              call.releaseTalk()
            }
          }
        )
      },
    contentAlignment = Alignment.Center,
  ) {
    Row(verticalAlignment = Alignment.CenterVertically) {
      val tint = if (on) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant
      Icon(if (on) Icons.Default.Mic else Icons.Default.MicOff, null, tint = tint)
      Spacer(Modifier.width(8.dp))
      Text(label, color = tint, fontWeight = FontWeight.SemiBold)
    }
  }
}
