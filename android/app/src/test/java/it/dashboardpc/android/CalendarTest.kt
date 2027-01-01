package it.dashboardpc.android

import org.junit.Assert.assertEquals
import org.junit.Test
import java.time.ZoneId
import java.time.ZonedDateTime

private val ROME = ZoneId.of("Europe/Rome")
private val NOW: ZonedDateTime = ZonedDateTime.of(2027, 1, 4, 10, 0, 0, 0, ROME)
private fun at(day: Int, hour: Int, minute: Int = 0) =
    ZonedDateTime.of(2027, 1, day, hour, minute, 0, 0, ROME).toInstant().toEpochMilli()

class CalendarTest {
    @Test
    fun timedEventsComeBeforeAllDayOnes() {
        fun event(title: String, start: Long, allDay: Boolean = false) =
            CalendarEvent(title, "", start, start + 3_600_000 * if (allDay) 24 else 1, allDay)
        val events = listOf(
            event("finito", at(4, 8)), event("festa", at(4, 0), allDay = true), event("c", at(6, 9)),
            event("b", at(5, 9)), event("a", at(4, 11)),
        )
        assertEquals(listOf("a", "b", "c"), upcoming(events, NOW.toInstant()).map { it.title })
        assertEquals(listOf("festa", "a"), upcoming(events.take(2) + events[4], NOW.toInstant()).map { it.title })
    }

    @Test
    fun describesTimes() {
        fun describe(start: Long, allDay: Boolean = false) =
            describeTime(CalendarEvent("", "", start, start + 5_400_000, allDay), NOW)
        assertEquals("In corso fino alle 11:00", describe(at(4, 9, 30)))
        assertEquals("Tra 12 min, alle 10:12", describe(at(4, 10, 12)))
        assertEquals("Oggi 15:00", describe(at(4, 15)))
        assertEquals("Domani 09:30", describe(at(5, 9, 30)))
        assertEquals("Mer 6 09:30", describe(at(6, 9, 30)))
        assertEquals("Oggi, tutto il giorno", describe(at(4, 0), allDay = true))
    }
}
