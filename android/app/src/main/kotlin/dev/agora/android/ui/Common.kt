package dev.agora.android.ui

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.RowScope

/** A top bar with a back arrow. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BackBar(title: String, onBack: () -> Unit, actions: @Composable RowScope.() -> Unit = {}) {
  TopAppBar(
    title = { Text(title) },
    navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
    actions = actions,
  )
}

private val palette =
  listOf(
    Color(0xFF8E44AD),
    Color(0xFF2E86C1),
    Color(0xFF16A085),
    Color(0xFFD35400),
    Color(0xFFC0392B),
    Color(0xFF7D6608),
    Color(0xFF1F618D),
    Color(0xFF6C3483),
  )

/**
 * A round avatar: the persona's picture (PNG bytes) if it has one, else initials on a colour; `ring` draws a coloured
 * ring (who is speaking, thinking, listening).
 */
@Composable
fun Avatar(name: String, size: Dp, ring: Color? = null, picture: ByteArray? = null) {
  val bitmap =
    remember(picture) { picture?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }
  var m = Modifier.size(size)
  if (ring != null) m = m.border(4.dp, ring, CircleShape)
  if (bitmap != null) {
    Image(bitmap, name, m.clip(CircleShape), contentScale = ContentScale.Crop)
    return
  }
  val initials = name.split(" ").filter { it.isNotEmpty() }.take(2).joinToString("") { it.take(1).uppercase() }
  val color = palette[(name.hashCode() and 0x7fffffff) % palette.size]
  Box(m.clip(CircleShape).background(color), contentAlignment = Alignment.Center) {
    Text(initials, color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = (size.value / 2.6).sp)
  }
}

val Speaking = Color(0xFF2ECC71)
val Thinking = Color(0xFFF5B041)
val Listening = Color(0xFF5DADE2)

@Composable
fun Dim(text: String, modifier: Modifier = Modifier) {
  Text(text, modifier, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
