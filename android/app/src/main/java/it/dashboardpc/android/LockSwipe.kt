package it.dashboardpc.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlin.math.abs

private const val PADLOCK = "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3M12 14.5v2.5"
private const val CLOSES_AFTER_MS = 4_000L
private val SwipeLength = 90.dp
private val TapLimit = 24.dp

/**
 * Scorrendo da sinistra verso destra, in qualunque punto, compare il pulsante
 * che blocca il PC. Servono due gesti, così non lo si blocca per sbaglio.
 * [swipedRight] e [swipedLeft] rispondono `true` se il gesto serviva a loro.
 */
@Composable
internal fun LockSwipe(
    lock: () -> Unit,
    swipedRight: () -> Boolean,
    swipedLeft: () -> Boolean,
    content: @Composable () -> Unit,
) {
    val currentRight by rememberUpdatedState(swipedRight)
    val currentLeft by rememberUpdatedState(swipedLeft)
    var shown by remember { mutableStateOf(false) }
    val length = with(LocalDensity.current) { SwipeLength.toPx() }
    val tapLimit = with(LocalDensity.current) { TapLimit.toPx() }
    // Riportare indietro un elenco orizzontale non è una richiesta di blocco.
    val lists = remember {
        object : NestedScrollConnection {
            var scrolled = false

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (consumed.x != 0f) scrolled = true
                return Offset.Zero
            }
        }
    }
    LaunchedEffect(shown) {
        if (shown) {
            delay(CLOSES_AFTER_MS)
            shown = false
        }
    }
    Box(
        Modifier
            .fillMaxSize()
            .nestedScroll(lists)
            .pointerInput(length) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    lists.scrolled = false
                    if (shown) return@awaitEachGesture
                    var handled = false
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        val finger = event.changes.firstOrNull { it.id == down.id } ?: break
                        val moved = finger.position - down.position
                        if (!handled && !lists.scrolled && abs(moved.x) > length && abs(moved.x) > 2 * abs(moved.y)) {
                            handled = if (moved.x < 0) {
                                currentLeft()
                            } else {
                                if (!currentRight()) shown = true
                                true
                            }
                        }
                        // Da qui in poi il gesto non deve premere ciò che sta sotto.
                        if (handled) finger.consume()
                        // Strisciare lungo un pulsante largo non è un tocco. Gli elenchi
                        // vengono prima, quindi continuano a scorrere.
                        if (abs(moved.x) > tapLimit) {
                            awaitPointerEvent(PointerEventPass.Main).changes.forEach { it.consume() }
                        }
                        if (!finger.pressed) break
                    }
                }
            },
    ) {
        content()
        AnimatedVisibility(shown, enter = fadeIn(), exit = fadeOut()) {
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = 0.65f))
                    .pointerInput(Unit) { detectTapGestures { shown = false } },
            )
        }
        AnimatedVisibility(
            shown,
            enter = slideInHorizontally { -it },
            exit = slideOutHorizontally { -it },
        ) {
            Column(
                Modifier
                    .width(190.dp)
                    .fillMaxHeight()
                    .pill(TileActive, TileShape)
                    .clickable {
                        shown = false
                        lock()
                    },
                verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                VectorIcon(PADLOCK, 88.dp, TextPrimary)
                Text(
                    "Blocca il PC",
                    color = TextPrimary,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Medium,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}
