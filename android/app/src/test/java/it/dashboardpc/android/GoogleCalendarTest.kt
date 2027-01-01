package it.dashboardpc.android

import android.Manifest
import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime

private val ROME = ZoneId.of("Europe/Rome")
private val NOW: ZonedDateTime = ZonedDateTime.of(2027, 1, 4, 10, 0, 0, 0, ROME)
private fun at(day: Int, hour: Int, minute: Int = 0): Instant =
    ZonedDateTime.of(2027, 1, day, hour, minute, 0, 0, ROME).toInstant()
private fun utcMidnight(day: Int) = ZonedDateTime.of(2027, 1, day, 0, 0, 0, 0, ZoneId.of("UTC")).toInstant()

/** Risponde come il provider del calendario di Android. */
class FakeCalendarProvider : ContentProvider() {
    override fun onCreate() = true
    override fun query(uri: Uri, columns: Array<String>?, where: String?, args: Array<String>?, sort: String?): Cursor {
        val cursor = MatrixCursor(columns)
        if (uri.pathSegments.first() == "calendars") {
            assertEquals(listOf("com.google"), args!!.toList())
            cursor.addRow(arrayOf<Any>(7L))
            return cursor
        }
        fun event(calendar: Long, title: String?, start: Instant, end: Instant, allDay: Int = 0, answer: Int = 0) =
            cursor.addRow(arrayOf<Any?>(calendar, title, start.toEpochMilli(), end.toEpochMilli(), allDay, "", answer, null))
        event(7, "Ieri", utcMidnight(3), utcMidnight(4), allDay = 1)
        event(7, "Fiera", utcMidnight(4), utcMidnight(5), allDay = 1)
        event(9, "Di un altro account", at(4, 11), at(4, 12))
        event(7, "Rifiutato", at(4, 11), at(4, 12), answer = 2)
        event(7, null, at(4, 15), at(4, 16))
        return cursor
    }
    override fun getType(uri: Uri) = null
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, where: String?, args: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, where: String?, args: Array<String>?) = 0
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class GoogleCalendarTest {
    private val app: Application = RuntimeEnvironment.getApplication()

    @Test
    fun readsOnlyGoogleEventsNotDeclined() {
        Robolectric.setupContentProvider(FakeCalendarProvider::class.java, "com.android.calendar")
        assertNull("senza permesso", GoogleCalendar(app).upcoming(NOW.toInstant(), ROME))
        shadowOf(app).grantPermissions(Manifest.permission.READ_CALENDAR)
        val events = GoogleCalendar(app).upcoming(NOW.toInstant(), ROME)!!
        assertEquals(listOf("Fiera", "(senza titolo)"), events.map { it.title })
        assertEquals(at(4, 0), events.first().start)
    }

    @Test
    fun timedEventsComeBeforeAllDayOnes() {
        fun event(title: String, start: Instant, allDay: Boolean = false) =
            CalendarEvent(title, start, start.plusSeconds(3600 * if (allDay) 24L else 1L), allDay)
        val events = listOf(
            event("finito", at(4, 8)), event("festa", at(4, 0), allDay = true), event("c", at(6, 9)),
            event("b", at(5, 9)), event("a", at(4, 11)), event("lontano", at(20, 9)),
        )
        assertEquals(listOf("a", "b", "c"), upcoming(events, NOW.toInstant()).map { it.title })
        assertEquals(listOf("festa", "a"), upcoming(events.take(2) + events[4], NOW.toInstant()).map { it.title })
    }

    @Test
    fun describesTimes() {
        fun describe(start: Instant, allDay: Boolean = false) =
            describeTime(CalendarEvent("", start, start.plusSeconds(5400), allDay), NOW)
        assertEquals("In corso fino alle 11:00", describe(at(4, 9, 30)))
        assertEquals("Tra 12 min, alle 10:12", describe(at(4, 10, 12)))
        assertEquals("Oggi 15:00", describe(at(4, 15)))
        assertEquals("Domani 09:30", describe(at(5, 9, 30)))
        assertEquals("Mer 6 09:30", describe(at(6, 9, 30)))
        assertEquals("Oggi, tutto il giorno", describe(at(4, 0), allDay = true))
    }
}
