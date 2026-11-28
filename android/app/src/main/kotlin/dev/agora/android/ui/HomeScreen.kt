package dev.agora.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Call
import androidx.compose.material.icons.filled.GridView
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.agora.android.AppModel
import dev.agora.android.Screen
import uniffi.agora_android.CallSummary

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun HomeScreen(model: AppModel) {
  var menuFor by remember { mutableStateOf<CallSummary?>(null) }
  Scaffold(
    topBar = {
      TopAppBar(
        title = { Text("Agora") },
        actions = {
          IconButton(onClick = { model.go(Screen.Gallery) }) { Icon(Icons.Default.GridView, "Persona gallery") }
          IconButton(onClick = { model.go(Screen.Settings) }) { Icon(Icons.Default.Settings, "Settings") }
        },
      )
    },
    floatingActionButton = {
      ExtendedFloatingActionButton(
        onClick = { model.go(Screen.Picker(addToCall = false)) },
        icon = { Icon(Icons.Default.Add, null) },
        text = { Text("New chat") },
      )
    },
  ) { pad ->
    if (model.calls.isEmpty()) {
      Column(
        Modifier.fillMaxSize().padding(pad).padding(32.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
      ) {
        Icon(Icons.Default.Call, null, Modifier.padding(8.dp))
        Text("Talk with an expert", style = MaterialTheme.typography.headlineSmall)
        Spacer(Modifier.height(8.dp))
        Dim("Start a chat with a persona. Ready-made personas are in the gallery.")
        Spacer(Modifier.height(24.dp))
        Button(onClick = { model.go(Screen.Picker(addToCall = false)) }) { Text("New chat") }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(onClick = { model.go(Screen.Gallery) }) { Text("Persona gallery") }
      }
    } else {
      LazyColumn(Modifier.fillMaxSize().padding(pad)) {
        items(model.calls, key = { it.id }) { c ->
          ListItem(
            headlineContent = { Text(c.names.ifEmpty { "(no persona)" }) },
            supportingContent = { Text(c.title.ifEmpty { "New conversation" }, maxLines = 1) },
            leadingContent = { Avatar(c.names, 44.dp, picture = c.avatar) },
            modifier =
              Modifier.fillMaxWidth()
                .combinedClickable(onClick = { model.openCall(c.id) }, onLongClick = { menuFor = c }),
          )
        }
      }
    }
  }
  menuFor?.let { c -> CallMenu(model, c) { menuFor = null } }
}

/** Rename or delete a conversation (long press). */
@Composable
private fun CallMenu(model: AppModel, c: CallSummary, close: () -> Unit) {
  var title by remember { mutableStateOf(c.title) }
  var confirmDelete by remember { mutableStateOf(false) }
  if (confirmDelete) {
    AlertDialog(
      onDismissRequest = close,
      title = { Text("Delete this conversation?") },
      text = { Text("Its transcript is deleted too.") },
      confirmButton = {
        TextButton(
          onClick = {
            model.agora.deleteCall(c.id)
            model.refresh()
            close()
          }
        ) {
          Text("Delete")
        }
      },
      dismissButton = { TextButton(onClick = close) { Text("Cancel") } },
    )
    return
  }
  AlertDialog(
    onDismissRequest = close,
    title = { Text(c.names, textAlign = TextAlign.Start) },
    text = { OutlinedTextField(title, { title = it }, label = { Text("Title") }, singleLine = true) },
    confirmButton = {
      TextButton(
        onClick = {
          model.agora.renameCall(c.id, title)
          model.refresh()
          close()
        }
      ) {
        Text("Rename")
      }
    },
    dismissButton = { TextButton(onClick = { confirmDelete = true }) { Text("Delete…") } },
  )
}
