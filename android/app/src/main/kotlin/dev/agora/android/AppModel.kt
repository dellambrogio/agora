package dev.agora.android

import android.app.Application
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.agora_android.Agora
import uniffi.agora_android.AgoraException
import uniffi.agora_android.CallObserver
import uniffi.agora_android.CallSummary
import uniffi.agora_android.DownloadObserver
import uniffi.agora_android.GalleryItem
import uniffi.agora_android.ModelInfo
import uniffi.agora_android.PersonaInfo
import uniffi.agora_android.SettingsInfo

/** What went wrong, from the core's error. */
fun reason(e: AgoraException): String = (e as? AgoraException.Failed)?.reason ?: e.message ?: "failed"

sealed interface Screen {
  data object Home : Screen

  data object Setup : Screen

  data class Call(val id: Long) : Screen

  /** Pick personas: for a new call (up to four) or to add one to the open call. */
  data class Picker(val addToCall: Boolean) : Screen

  data object Gallery : Screen

  data class Editor(val personaId: Long?) : Screen

  data object Settings : Screen
}

/** A download in progress (or failed). */
data class Download(val done: Long, val total: Long, val error: String? = null)

/** Everything the screens show, kept across configuration changes; talks to the Rust core. */
class AppModel(app: Application) : AndroidViewModel(app) {
  val agora: Agora = (app as AgoraApp).agora
  private val main = Handler(Looper.getMainLooper())

  val stack = mutableStateListOf<Screen>(Screen.Home)
  val screen: Screen
    get() = stack.last()

  var calls by mutableStateOf(listOf<CallSummary>())
    private set

  var personas by mutableStateOf(listOf<PersonaInfo>())
    private set

  var gallery by mutableStateOf(listOf<GalleryItem>())
    private set

  var models by mutableStateOf(listOf<ModelInfo>())
    private set

  var settings by mutableStateOf(agora.settings())
    private set

  var hasKey by mutableStateOf(agora.hasKey())
    private set

  val downloads = mutableStateMapOf<String, Download>()

  /** The open call, if any. */
  var call by mutableStateOf<CallModel?>(null)
    private set

  init {
    refresh()
    if (!ready()) stack.add(Screen.Setup)
  }

  /** Opens on a given screen, skipping setup (debug builds, for screenshots): home, chat (the latest), gallery. */
  fun show(view: String) {
    stack.clear()
    stack.add(Screen.Home)
    when (view) {
      "chat" -> calls.firstOrNull()?.let { openCall(it.id) }
      "gallery" -> stack.add(Screen.Gallery)
    }
  }

  /** The key is set and every required model is installed. */
  fun ready(): Boolean = hasKey && models.filter { it.required }.all { it.installed }

  fun go(s: Screen) {
    stack.add(s)
  }

  fun back() {
    when (screen) {
      is Screen.Call -> endCall()
      else -> if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }
    refresh()
  }

  /** Replaces the current screen. */
  fun replace(s: Screen) {
    stack[stack.lastIndex] = s
  }

  fun refresh() {
    calls = agora.calls()
    personas = agora.personas()
    gallery = agora.gallery()
    models = agora.models()
    settings = agora.settings()
    hasKey = agora.hasKey()
  }

  // --- background work ---

  /** Runs `work` off the main thread; a failure's reason goes to `onError`. */
  fun io(onError: (String) -> Unit = {}, work: () -> Unit) {
    viewModelScope.launch {
      val error =
        withContext(Dispatchers.IO) {
          try {
            work()
            null
          } catch (e: AgoraException) {
            reason(e)
          }
        }
      if (error != null) {
        android.util.Log.w("agora", error)
        onError(error)
      }
    }
  }

  fun setKey(raw: String): String? =
    try {
      agora.setKey(raw)
      hasKey = true
      null
    } catch (e: AgoraException) {
      reason(e)
    }

  fun removeKey() {
    agora.removeKey()
    hasKey = false
  }

  fun saveSettings(s: SettingsInfo) {
    agora.saveSettings(s)
    settings = s
  }

  fun download(id: String) {
    if (downloads[id]?.error == null && downloads.containsKey(id)) return
    downloads[id] = Download(0, 0)
    agora.downloadModel(
      id,
      object : DownloadObserver {
        override fun progress(done: ULong, total: ULong) {
          main.post { downloads[id] = Download(done.toLong(), total.toLong()) }
        }

        override fun finished(error: String?) {
          main.post {
            if (error == null) downloads.remove(id) else downloads[id] = Download(0, 0, error)
            models = agora.models()
          }
        }
      },
    )
  }

  fun deleteModel(id: String) {
    agora.deleteModel(id)
    models = agora.models()
  }

  fun playSample(speaker: Int, text: String, onError: (String) -> Unit) = io(onError) { agora.playSample(speaker, text) }

  fun addFromGallery(index: UInt) {
    agora.addFromGallery(index)
    refresh()
  }

  // --- calls ---

  fun newCall(ids: List<Long>) {
    val id = agora.createCall(ids)
    replace(Screen.Call(id))
    openCall(id)
  }

  fun openCall(id: Long) {
    call?.end()
    val c = CallModel(this, id)
    call = c
    if (screen != Screen.Call(id)) go(Screen.Call(id))
    CallService.start(getApplication(), c.title)
  }

  fun endCall() {
    call?.end()
    call = null
    CallService.stop(getApplication())
    stack.removeAll { it is Screen.Call }
    if (stack.isEmpty()) stack.add(Screen.Home)
    refresh()
  }

  fun addToCall(personaId: Long) {
    val c = call ?: return
    agora.addParticipant(c.id, personaId)
    c.reloadPersonas()
  }

  override fun onCleared() {
    call?.end()
    CallService.stop(getApplication())
  }

  internal fun post(block: () -> Unit) {
    main.post(block)
  }
}

/** One transcript entry. `pending`: a reply still arriving. */
data class Entry(
  val key: Long,
  val speaker: Long?,
  val name: String,
  val text: String,
  val interrupted: Boolean = false,
  val pending: Boolean = false,
)

/** The open call: its state for the screen, and the Rust `Call` behind it. */
class CallModel(private val app: AppModel, val id: Long) {
  var personas by mutableStateOf(app.agora.callPersonas(id))
    private set

  val title: String
    get() = personas.joinToString(", ") { it.name }

  val entries = mutableStateListOf<Entry>()
  var state by mutableStateOf<uniffi.agora_android.CallState>(uniffi.agora_android.CallState.Idle)
    private set

  var listening by mutableStateOf(false)
    private set

  var muted by mutableStateOf(app.settings.muted)
    private set

  var handsFree by mutableStateOf(app.settings.handsFree)
    private set

  /** An error shown in a banner, and whether Retry makes sense. */
  var error by mutableStateOf<Pair<String, Boolean>?>(null)

  /** A short notice (snackbar); the screen clears it once shown. */
  var notice by mutableStateOf<String?>(null)

  /** Push-to-talk is held. */
  var held by mutableStateOf(false)
    private set

  private var nextKey = -1L
  private val call: uniffi.agora_android.Call

  init {
    app.agora.messages(id).forEach {
      entries.add(Entry(it.id, it.speaker, it.speakerName, it.text, it.interrupted))
    }
    call =
      app.agora.startCall(
        id,
        object : CallObserver {
          override fun onEvent(event: uniffi.agora_android.CallEvent) {
            app.post { handle(event) }
          }
        },
      )
    if (handsFree) call.listen(true)
  }

  fun reloadPersonas() {
    personas = app.agora.callPersonas(id)
  }

  private fun handle(e: uniffi.agora_android.CallEvent) {
    when (e) {
      is uniffi.agora_android.CallEvent.State -> state = e.state
      is uniffi.agora_android.CallEvent.UserMessage ->
        entries.add(Entry(e.message.id, null, "You", e.message.text))
      is uniffi.agora_android.CallEvent.AssistantDelta -> {
        val i = entries.indexOfLast { it.pending && it.speaker == e.persona }
        if (i >= 0) {
          entries[i] = entries[i].copy(text = entries[i].text + e.text)
        } else {
          val name = personas.firstOrNull { it.id == e.persona }?.name ?: "Someone"
          entries.add(Entry(nextKey--, e.persona, name, e.text, pending = true))
        }
      }
      is uniffi.agora_android.CallEvent.AssistantDone -> {
        val m = e.message
        val done = Entry(m.id, m.speaker, m.speakerName, m.text, m.interrupted)
        val i = entries.indexOfFirst { it.pending && it.speaker == m.speaker }
        if (i >= 0) entries[i] = done else entries.add(done)
      }
      is uniffi.agora_android.CallEvent.Error -> {
        entries.removeAll { it.pending }
        error = e.message to e.retryable
      }
      is uniffi.agora_android.CallEvent.NothingHeard -> notice = "Didn't catch that. Hold the button while you speak."
      is uniffi.agora_android.CallEvent.Spelled ->
        notice = "Spelled out: ${e.words.joinToString(", ")}. Add a pronunciation in Settings."
      is uniffi.agora_android.CallEvent.Listening -> listening = e.on
      is uniffi.agora_android.CallEvent.Latency -> Unit
    }
  }

  fun pressTalk() {
    if (!held) {
      held = true
      error = null
      call.talkPressed()
    }
  }

  fun releaseTalk() {
    if (held) {
      held = false
      call.talkReleased()
    }
  }

  fun toggleMic() = call.listen(!listening)

  fun switchHandsFree(on: Boolean) {
    handsFree = on
    app.saveSettings(app.settings.copy(handsFree = on))
    call.listen(on)
  }

  fun switchMuted(on: Boolean) {
    muted = on
    app.saveSettings(app.settings.copy(muted = on))
    call.setMuted(on)
  }

  fun send(text: String) {
    if (text.isBlank()) return
    error = null
    call.sendText(text.trim())
  }

  fun interrupt() = call.interrupt()

  fun retry() {
    error = null
    call.retry()
  }

  fun end() {
    call.end()
    call.destroy()
  }
}
