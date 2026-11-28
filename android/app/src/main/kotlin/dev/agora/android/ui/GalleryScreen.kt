package dev.agora.android.ui

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.agora.android.AppModel

/** Ready-made personas: listen to the voice, add with one tap. */
@Composable
fun GalleryScreen(model: AppModel) {
  Scaffold(topBar = { BackBar("Persona gallery", { model.back() }) }) { pad ->
    LazyColumn(Modifier.fillMaxSize().padding(pad)) {
      item { Dim("Ready-made personas, each with its own voice. Added ones become yours to edit.", Modifier.padding(16.dp)) }
      items(model.gallery, key = { it.index.toLong() }) { g ->
        ListItem(
          headlineContent = { Text(g.name) },
          supportingContent = { Text(g.description) },
          leadingContent = { Avatar(g.name, 48.dp, picture = g.avatar) },
          trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
              IconButton(
                onClick = { model.playSample(g.speaker, "Hi, this is your ${g.name}. What shall we talk about?") {} }
              ) {
                Icon(Icons.Default.PlayArrow, "Listen")
              }
              if (g.added) Dim("Added", Modifier.padding(start = 8.dp))
              else FilledTonalButton(onClick = { model.addFromGallery(g.index) }) { Text("Add") }
            }
          },
        )
      }
    }
  }
}
