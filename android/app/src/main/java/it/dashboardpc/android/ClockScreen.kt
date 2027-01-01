package it.dashboardpc.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import java.time.Duration
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

private val TIME = DateTimeFormatter.ofPattern("HH:mm", Locale.ITALIAN)
private val DATE = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.ITALIAN)
private val DAY = DateTimeFormatter.ofPattern("EEE d", Locale.ITALIAN)
private val SoonColor = Color(0xFFFFC46B)

/** "Tra 12 min", "In corso fino alle 15:00", "Domani 09:30"… */
fun describeTime(event: CalendarEvent, now: ZonedDateTime): String {
    val start = event.start.atZone(now.zone)
    val day = when (ChronoUnit.DAYS.between(now.toLocalDate(), start.toLocalDate())) {
        0L -> "Oggi"
        1L -> "Domani"
        else -> DAY.format(start).replaceFirstChar(Char::uppercase)
    }
    val started = event.start <= now.toInstant()
    // Si arrotonda per eccesso: "tra 0 min" non direbbe nulla.
    val minutes = (Duration.between(now.toInstant(), event.start).seconds + 59) / 60
    return when {
        event.allDay -> if (started) "Oggi, tutto il giorno" else "$day, tutto il giorno"
        started -> "In corso fino alle ${TIME.format(event.end.atZone(now.zone))}"
        minutes < 60 -> "Tra $minutes min, alle ${TIME.format(start)}"
        else -> "$day ${TIME.format(start)}"
    }
}

/** Ora e prossimi impegni, mentre nessuno usa il PC. `events` è `null` senza permesso. */
@Composable
internal fun ClockScreen(
    events: List<CalendarEvent>?,
    askCalendar: () -> Unit,
    clock: () -> ZonedDateTime = { ZonedDateTime.now(ZoneId.systemDefault()) },
) {
    var now by remember { mutableStateOf(clock()) }
    LaunchedEffect(Unit) {
        while (true) {
            now = clock()
            delay(60_000L - (now.second * 1000L + now.nano / 1_000_000))
        }
    }
    // Si sposta di poco ogni minuto per non lasciare aloni sugli schermi OLED.
    val step = now.minute % 8
    Row(
        Modifier
            .fillMaxSize()
            .offset(x = (step * 3 - 10).dp, y = ((step * 5) % 8 * 3 - 10).dp)
            .padding(32.dp),
        horizontalArrangement = Arrangement.spacedBy(40.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(TIME.format(now), color = TextPrimary, fontSize = 104.sp, fontWeight = FontWeight.Light)
            Text(
                DATE.format(now).replaceFirstChar(Char::uppercase),
                color = TextSecondary,
                fontSize = 20.sp,
            )
        }
        when {
            events == null -> Text(
                "Mostra gli impegni di Google Calendar",
                Modifier
                    .clip(TileShape)
                    .background(Tile)
                    .clickable(onClick = askCalendar)
                    .padding(horizontal = 20.dp, vertical = 14.dp),
                color = Accent,
                fontSize = 16.sp,
            )
            events.isNotEmpty() -> Column(
                Modifier.widthIn(max = 340.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                // Si ricontrollano qui: l'elenco può avere un minuto di ritardo.
                events.filter { it.end > now.toInstant() }.forEach { Event(it, now) }
            }
        }
    }
}

@Composable
private fun Event(event: CalendarEvent, now: ZonedDateTime) {
    val untilStart = Duration.between(now.toInstant(), event.start)
    val soon = !event.allDay && untilStart < Duration.ofMinutes(15)
    Column {
        Text(describeTime(event, now), color = if (soon) SoonColor else Accent, fontSize = 15.sp)
        Text(
            event.title,
            color = TextPrimary,
            fontSize = 19.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (event.location.isNotBlank()) {
            Text(
                event.location,
                color = TextSecondary,
                fontSize = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
