package it.dashboardpc.android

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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import java.time.Duration
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

private val DATE = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.ITALIAN)
private val SoonColor = Color(0xFFFFC46B)

/** Ora e prossimi impegni, mentre nessuno usa il PC. */
@Composable
internal fun ClockScreen(calendar: CalendarInfo?, clock: PcClock) {
    var now by remember(clock) { mutableStateOf(clock.now()) }
    LaunchedEffect(clock) {
        while (true) {
            now = clock.now()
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
        val events = calendar?.events.orEmpty().let { upcoming(it, now.toInstant()) }
        if (calendar?.configured == false) {
            Text(
                "Per vedere qui i tuoi impegni aggiungi i calendari Google da DashboardPC, nella scheda Calendari.",
                Modifier.widthIn(max = 260.dp),
                color = TextSecondary,
                fontSize = 15.sp,
            )
        } else if (events.isNotEmpty()) {
            Column(Modifier.widthIn(max = 340.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                events.forEach { Event(it, now) }
            }
        }
    }
}

@Composable
private fun Event(event: CalendarEvent, now: ZonedDateTime) {
    val untilStart = Duration.between(now.toInstant(), event.startsAt)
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
