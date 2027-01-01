package it.dashboardpc.android

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CalendarContract.Attendees
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import androidx.core.content.ContextCompat
import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset

data class CalendarEvent(
    val title: String,
    /** Per gli eventi di un giorno intero, la mezzanotte locale. */
    val start: Instant,
    val end: Instant,
    val allDay: Boolean,
    val location: String = "",
)

private const val MAX_EVENTS = 3
private val HORIZON = Duration.ofDays(7)

/** I prossimi impegni: prima quelli con un orario, poi quelli di un giorno intero. */
fun upcoming(events: List<CalendarEvent>, now: Instant): List<CalendarEvent> =
    events.filter { it.end > now && it.start < now + HORIZON }
        .sortedWith(compareBy({ it.allDay }, { it.start }))
        .take(MAX_EVENTS)
        .sortedBy { it.start }

/**
 * Legge i calendari degli account Google dal telefono, che li tiene già
 * sincronizzati: non servono altre credenziali.
 */
class GoogleCalendar(private val context: Context) {
    /** `null` se l'utente non ha ancora dato il permesso. */
    fun upcoming(now: Instant = Instant.now(), zone: ZoneId = ZoneId.systemDefault()): List<CalendarEvent>? {
        val permission = ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALENDAR)
        if (permission != PackageManager.PERMISSION_GRANTED) return null
        val calendars = googleCalendars()
        if (calendars.isEmpty()) return emptyList()
        return upcoming(instances(calendars, now, zone), now)
    }

    private fun googleCalendars(): Set<Long> {
        val ids = mutableSetOf<Long>()
        val where = "${Calendars.ACCOUNT_TYPE} = ? AND ${Calendars.VISIBLE} = 1"
        context.contentResolver
            .query(Calendars.CONTENT_URI, arrayOf(Calendars._ID), where, arrayOf("com.google"), null)
            ?.use { while (it.moveToNext()) ids += it.getLong(0) }
        return ids
    }

    private fun instances(calendars: Set<Long>, now: Instant, zone: ZoneId): List<CalendarEvent> {
        // Un giorno di margine: gli eventi di un giorno intero sono espressi in UTC.
        val uri = Instances.CONTENT_URI.buildUpon().also {
            ContentUris.appendId(it, (now - Duration.ofDays(1)).toEpochMilli())
            ContentUris.appendId(it, (now + HORIZON).toEpochMilli())
        }.build()
        val columns = arrayOf(
            Instances.CALENDAR_ID, Instances.TITLE, Instances.BEGIN, Instances.END, Instances.ALL_DAY,
            Instances.EVENT_LOCATION, Instances.SELF_ATTENDEE_STATUS, Instances.STATUS,
        )
        val events = mutableListOf<CalendarEvent>()
        context.contentResolver.query(uri, columns, null, null, "${Instances.BEGIN} ASC")?.use {
            while (it.moveToNext()) {
                val declined = it.getInt(6) == Attendees.ATTENDEE_STATUS_DECLINED
                val cancelled = !it.isNull(7) && it.getInt(7) == Events.STATUS_CANCELED
                if (it.getLong(0) !in calendars || declined || cancelled) continue
                val allDay = it.getInt(4) == 1
                fun time(column: Int): Instant {
                    val instant = Instant.ofEpochMilli(it.getLong(column))
                    if (!allDay) return instant
                    return instant.atZone(ZoneOffset.UTC).toLocalDate().atStartOfDay(zone).toInstant()
                }
                events += CalendarEvent(
                    title = it.getString(1).orEmpty().ifBlank { "(senza titolo)" },
                    start = time(2),
                    end = time(3),
                    allDay = allDay,
                    location = it.getString(5).orEmpty(),
                )
            }
        }
        return events
    }
}
