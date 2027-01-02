package it.dashboardpc.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

private const val PLAY = "M8 5l11 7-11 7z"
private const val PAUSE = "M9 5v14M15 5v14"
private const val PREVIOUS = "M18 6l-9 6 9 6zM6 6v12"
private const val NEXT = "M6 6l9 6-9 6zM18 6v12"
private const val SPEAKER = "M4 9.5v5h4l5 4v-13l-5 4zM16.5 9a4 4 0 0 1 0 6M19 6.5a8 8 0 0 1 0 11"
private const val SPEAKER_MUTED = "M4 9.5v5h4l5 4v-13l-5 4zM16.5 9.5l5 5M21.5 9.5l-5 5"
private const val MICROPHONE = "M12 4a3 3 0 0 1 3 3v4a3 3 0 0 1-6 0V7a3 3 0 0 1 3-3zM6 11a6 6 0 0 0 12 0M12 17v3M9 20h6"
private const val MICROPHONE_OFF = "$MICROPHONE M4 4l16 16"
private const val CAMERA = "M3 7h12v10H3zM15 11l6-3v8l-6-3"
private const val CAMERA_OFF = "$CAMERA M4 4l16 16"
private const val DESKTOP = "M3 5h18v11H3zM9 20h6M12 16v4M9.5 9.5l2.5 2.5 2.5-2.5"
private const val NOTE =
    "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0M19 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0"

private const val BAR_CLOSES_MS = 10_000L
private const val SWITCH_LIMIT_MS = 5_000L
private const val SLIDER_CLOSES_MS = 4_000L

/** Distanza minima tra due invii del volume mentre il dito si muove. */
private const val VOLUME_EVERY_MS = 50L

/** Dopo il rilascio il PC impiega un attimo a riferire il nuovo valore. */
private const val VOLUME_SETTLES_MS = 1_200L

private val Live = Color(0xFF1F6B45)
private val Warning = Color(0xFFB36B00)
private val Gap = Arrangement.spacedBy(8.dp)

/** Desktop, riunione in corso, brano in riproduzione e volume, sempre a portata di pollice. */
@Composable
internal fun MediaColumn(state: DashboardState, send: (ClientMessage) -> Unit) {
    var showSlider by remember { mutableStateOf(false) }
    Column(Modifier.width(96.dp).fillMaxHeight(), verticalArrangement = Gap) {
        IconButton(DESKTOP, "Mostra desktop", Modifier.fillMaxWidth().height(44.dp)) {
            send(ClientMessage.ShowDesktop)
        }
        if (state.capture != Capture()) Row(horizontalArrangement = Gap) { CaptureButtons(state.capture, send, Modifier.weight(1f)) }
        Box(Modifier.weight(1f)) {
            if (showSlider && state.volume != null) {
                VolumePanel(state.volume, send) { showSlider = false }
            } else if (state.track != null || state.volume != null) {
                Player(state.track, state.cover, state.volume, send) { showSlider = true }
            }
        }
    }
}

/** Richiude la barra se nessuno la tocca per un po'. */
@Composable
internal fun ClosesWhenUnused(close: () -> Unit, content: @Composable () -> Unit) {
    var touches by remember { mutableIntStateOf(0) }
    LaunchedEffect(touches) {
        delay(BAR_CLOSES_MS)
        close()
    }
    Box(
        Modifier.pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    awaitPointerEvent(PointerEventPass.Initial)
                    touches++
                }
            }
        },
    ) { content() }
}

/** Un segno sul bordo ricorda che la barra c'è; in riunione restano i suoi pulsanti. */
@Composable
internal fun CollapsedMedia(capture: Capture, send: (ClientMessage) -> Unit) {
    if (capture != Capture()) {
        Column(Modifier.width(52.dp).fillMaxHeight(), verticalArrangement = Gap) { CaptureButtons(capture, send) }
    } else {
        Box(Modifier.fillMaxHeight(), contentAlignment = Alignment.Center) {
            Box(Modifier.width(4.dp).height(72.dp).clip(PillShape).background(Accent))
        }
    }
}

/** Compaiono solo mentre un'app usa il dispositivo, o finché è bloccato. */
@Composable
private fun CaptureButtons(
    capture: Capture,
    send: (ClientMessage) -> Unit,
    modifier: Modifier = Modifier.fillMaxWidth(),
) {
    capture.microphone?.let {
        CaptureButton(
            if (it.blocked) MICROPHONE_OFF else MICROPHONE,
            if (it.blocked) "Sblocca microfono" else "Blocca microfono",
            if (it.blocked) Danger else Live,
            modifier,
        ) { send(ClientMessage.BlockMicrophone(!it.blocked)) }
    }
    capture.camera?.let {
        CaptureButton(
            if (it.blocked) CAMERA_OFF else CAMERA,
            if (it.blocked) "Sblocca videocamera" else "Blocca videocamera",
            // Bloccata ma ancora accesa: non deve sembrare al sicuro.
            if (it.blocked && it.inUse) Warning else if (it.blocked) Danger else if (it.inUse) Live else Tile,
            modifier,
        ) { send(ClientMessage.BlockCamera(!it.blocked)) }
    }
}

@Composable
private fun CaptureButton(
    icon: String,
    description: String,
    color: Color,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    // Spegnere la videocamera richiede qualche secondo: intanto si vede che il tocco è arrivato.
    var waiting by remember(description) { mutableStateOf(false) }
    LaunchedEffect(waiting) {
        if (waiting) {
            delay(SWITCH_LIMIT_MS)
            waiting = false
        }
    }
    Box(
        modifier
            .height(44.dp)
            .alpha(if (waiting) 0.45f else 1f)
            .pill(color)
            .clickable(enabled = !waiting) {
                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                waiting = true
                onClick()
            }
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) { VectorIcon(icon, 26.dp, TextPrimary) }
}

@Composable
private fun Player(
    track: MediaInfo?,
    cover: ByteArray?,
    volume: VolumeInfo?,
    send: (ClientMessage) -> Unit,
    openVolume: () -> Unit,
) {
    Column(Modifier.fillMaxSize(), verticalArrangement = Gap) {
        Column(
            Modifier.weight(1f).fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Cover(cover, Modifier.weight(1f, fill = false).size(96.dp))
            Column(
                Modifier.fillMaxWidth().plate(RoundedCornerShape(14.dp)).padding(horizontal = 6.dp, vertical = 3.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Label(track?.title?.ifEmpty { null } ?: "Nessun brano", primary = track != null)
                if (!track?.artist.isNullOrEmpty()) Label(track.artist, primary = false)
            }
        }
        if (track != null) {
            IconButton(
                if (track.playing) PAUSE else PLAY,
                if (track.playing) "Pausa" else "Riproduci",
                Modifier.fillMaxWidth().height(46.dp),
            ) { send(ClientMessage.Media(MediaAction.Toggle)) }
            Row(horizontalArrangement = Gap) {
                IconButton(PREVIOUS, "Precedente", Modifier.weight(1f).height(44.dp), track.canPrevious) {
                    send(ClientMessage.Media(MediaAction.Previous))
                }
                IconButton(NEXT, "Successivo", Modifier.weight(1f).height(44.dp), track.canNext) {
                    send(ClientMessage.Media(MediaAction.Next))
                }
            }
        }
        if (volume != null) {
            IconButton(
                if (volume.muted) SPEAKER_MUTED else SPEAKER,
                "Volume",
                Modifier.fillMaxWidth().height(44.dp),
                text = if (volume.muted) null else "${volume.level}",
                onClick = openVolume,
            )
        }
    }
}

@Composable
private fun Label(text: String, primary: Boolean) = Text(
    text,
    color = if (primary) TextPrimary else TextSecondary,
    fontSize = 12.sp,
    lineHeight = 14.sp,
    fontWeight = if (primary) FontWeight.Medium else FontWeight.Normal,
    textAlign = TextAlign.Center,
    maxLines = 1,
    overflow = TextOverflow.Ellipsis,
)

@Composable
private fun Cover(image: ByteArray?, modifier: Modifier) {
    val bitmap = remember(image) {
        image?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.asImageBitmap()
    }
    Box(modifier.pill(shape = TileShape), contentAlignment = Alignment.Center) {
        if (bitmap != null) {
            Image(bitmap, contentDescription = null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            VectorIcon(NOTE, 36.dp, TextSecondary)
        }
    }
}

@Composable
private fun IconButton(
    icon: String,
    description: String,
    modifier: Modifier,
    enabled: Boolean = true,
    text: String? = null,
    onClick: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    Row(
        modifier
            .pill()
            .clickable(enabled) {
                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                onClick()
            }
            .semantics { contentDescription = description }
            .alpha(if (enabled) 1f else 0.3f),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        VectorIcon(icon, 26.dp, Accent)
        if (text != null) Text(text, color = TextPrimary, fontSize = 16.sp)
    }
}

/** Prende il posto del lettore; si richiude da solo. */
@Composable
private fun VolumePanel(volume: VolumeInfo, send: (ClientMessage) -> Unit, close: () -> Unit) {
    // Mentre si trascina comanda il dito, non il valore (in ritardo) del PC.
    var chosen by remember { mutableStateOf<Int?>(null) }
    var dragging by remember { mutableStateOf(false) }
    var touches by remember { mutableIntStateOf(0) }
    val level = chosen ?: if (volume.muted) 0 else volume.level
    val currentSend by rememberUpdatedState(send)

    LaunchedEffect(touches, dragging) {
        if (!dragging) {
            delay(SLIDER_CLOSES_MS)
            close()
        }
    }
    LaunchedEffect(dragging) {
        var sent: Int? = null
        while (dragging) {
            chosen?.takeIf { it != sent }?.let { currentSend(ClientMessage.Volume(it)); sent = it }
            delay(VOLUME_EVERY_MS)
        }
        // L'ultimo valore può essere arrivato dopo l'ultimo invio.
        chosen?.let {
            currentSend(ClientMessage.Volume(it))
            delay(VOLUME_SETTLES_MS)
            chosen = null
        }
    }

    Column(Modifier.fillMaxSize(), verticalArrangement = Gap) {
        Box(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .pill(shape = TileShape)
                .semantics {
                    contentDescription = "Regola volume"
                    progressBarRangeInfo = ProgressBarRangeInfo(level.toFloat(), 0f..100f)
                    setProgress { currentSend(ClientMessage.Volume(it.roundToInt().coerceIn(0, 100))); true }
                }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        fun choose(y: Float) {
                            chosen = ((1 - y / size.height) * 100).roundToInt().coerceIn(0, 100)
                        }
                        val down = awaitFirstDown()
                        down.consume()
                        choose(down.position.y)
                        dragging = true
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) break
                            change.consume()
                            choose(change.position.y)
                        }
                        dragging = false
                    }
                },
            contentAlignment = Alignment.BottomCenter,
        ) {
            Box(Modifier.fillMaxWidth().fillMaxHeight(level / 100f).background(Accent.copy(alpha = 0.55f)))
            Text(
                "$level",
                Modifier.align(Alignment.Center),
                color = TextPrimary,
                fontSize = 26.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
        IconButton(
            if (volume.muted) SPEAKER_MUTED else SPEAKER,
            if (volume.muted) "Riattiva audio" else "Disattiva audio",
            Modifier.fillMaxWidth().height(44.dp),
        ) {
            touches++
            chosen = null
            send(ClientMessage.Mute(!volume.muted))
        }
        IconButton("M6 6l12 12M18 6L6 18", "Chiudi volume", Modifier.fillMaxWidth().height(44.dp), onClick = close)
    }
}
