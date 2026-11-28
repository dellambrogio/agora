package dev.agora.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.agora.android.AppModel
import dev.agora.android.Screen

/** New call: tick up to four personas. Add person: pick one not in the call yet. */
@Composable
fun PickerScreen(model: AppModel, addToCall: Boolean) {
  val max = if (addToCall) 1 else 4
  val exclude = if (addToCall) model.call?.personas?.map { it.id }.orEmpty() else emptyList()
  val choices = model.personas.filter { it.id !in exclude }
  val picked = remember { mutableStateListOf<Long>() }
  fun toggle(id: Long) {
    when {
      id in picked -> picked.remove(id)
      max == 1 -> {
        picked.clear()
        picked.add(id)
      }
      picked.size < max -> picked.add(id)
    }
  }
  Scaffold(
    topBar = {
      BackBar(if (addToCall) "Add person" else "New chat", { model.back() }) {
        Button(
          onClick = {
            if (addToCall) {
              model.addToCall(picked.first())
              model.back()
            } else {
              model.newCall(picked.toList())
            }
          },
          enabled = picked.isNotEmpty(),
          modifier = Modifier.padding(end = 8.dp),
        ) {
          Text(if (addToCall) "Add" else "Start chat")
        }
      }
    }
  ) { pad ->
    Column(Modifier.fillMaxSize().padding(pad)) {
      Dim(
        if (addToCall) "Pick who joins the chat." else "Pick one persona, or up to four for a group chat.",
        Modifier.padding(16.dp),
      )
      LazyColumn(Modifier.weight(1f)) {
        if (choices.isEmpty()) {
          item {
            ListItem(
              headlineContent = { Text("No personas to pick") },
              supportingContent = { Text("Add ready-made ones from the gallery, or create your own.") },
            )
          }
        }
        items(choices, key = { it.id }) { p ->
          ListItem(
            headlineContent = { Text(p.name) },
            supportingContent = { Text(p.modelLabel) },
            leadingContent = {
              Row(verticalAlignment = Alignment.CenterVertically) {
                if (max == 1) RadioButton(p.id in picked, { toggle(p.id) })
                else Checkbox(p.id in picked, { toggle(p.id) })
                Avatar(p.name, 40.dp, picture = p.avatar)
              }
            },
            trailingContent = {
              IconButton(onClick = { model.go(Screen.Editor(p.id)) }) { Icon(Icons.Default.Edit, "Edit") }
            },
            modifier = Modifier.clickable { toggle(p.id) },
          )
        }
      }
      Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(onClick = { model.go(Screen.Gallery) }, Modifier.weight(1f)) { Text("Browse gallery") }
        OutlinedButton(onClick = { model.go(Screen.Editor(null)) }, Modifier.weight(1f)) { Text("New persona") }
      }
    }
  }
}
