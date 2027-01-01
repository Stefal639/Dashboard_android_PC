package it.dashboardpc.android

import java.time.Duration
import java.time.Instant
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

private const val MAX_EVENTS = 3
private val DAY = DateTimeFormatter.ofPattern("EEE d", Locale.ITALIAN)
internal val TIME: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm", Locale.ITALIAN)

/** I prossimi impegni: prima quelli con un orario, poi quelli di un giorno intero. */
fun upcoming(events: List<CalendarEvent>, now: Instant): List<CalendarEvent> =
    events.filter { it.endsAt > now }
        .sortedWith(compareBy({ it.allDay }, { it.start }))
        .take(MAX_EVENTS)
        .sortedBy { it.start }

/** "Tra 12 min", "In corso fino alle 15:00", "Domani 09:30"… */
fun describeTime(event: CalendarEvent, now: ZonedDateTime): String {
    val start = event.startsAt.atZone(now.zone)
    val day = when (ChronoUnit.DAYS.between(now.toLocalDate(), start.toLocalDate())) {
        0L -> "Oggi"
        1L -> "Domani"
        else -> DAY.format(start).replaceFirstChar(Char::uppercase)
    }
    val started = event.startsAt <= now.toInstant()
    // Si arrotonda per eccesso: "tra 0 min" non direbbe nulla.
    val minutes = (Duration.between(now.toInstant(), event.startsAt).seconds + 59) / 60
    return when {
        event.allDay -> if (started) "Oggi, tutto il giorno" else "$day, tutto il giorno"
        started -> "In corso fino alle ${TIME.format(event.endsAt.atZone(now.zone))}"
        minutes < 60 -> "Tra $minutes min, alle ${TIME.format(start)}"
        else -> "$day ${TIME.format(start)}"
    }
}
