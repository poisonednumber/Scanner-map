package net.scannermap.app

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class IncidentsTest {
    private val now = 1_800_000_000_000
    private val me = Spot(39.0, -77.0)
    private val rule = NearRule(true, MILE_M, 4, setOf("fire", "police", "ems"))
    /** About so many metres north of `me`. */
    private fun at(m: Double, id: Long = 1, priority: Int = 2, service: String = "fire", age: Long = 0) =
        Incident(id, "Crash", "Main St", Spot(me.lat + m / 111_195, me.lon), false, priority, service, now - age, now - age, false)
    private fun nearby(vararg i: Incident) = Nearby().apply { here = me; i.forEach(::put) }

    @Test fun `tells about what is close, once`() {
        val n = nearby(at(800.0), at(5000.0, id = 2))
        assertEquals(listOf(1L), n.due(rule, now).map { it.incident.id })
        assertTrue(n.due(rule, now).isEmpty())
    }
    @Test fun `tells about something already going on when the person drives up to it`() {
        val n = nearby(at(5000.0, age = 20 * 60_000))
        assertTrue(n.due(rule, now).isEmpty())
        n.here = Spot(me.lat + 4500.0 / 111_195, me.lon)
        assertEquals(1, n.due(rule, now).size)
    }
    @Test fun `tells again only when it gets more serious`() {
        val n = nearby(at(100.0, priority = 3)); n.due(rule, now)
        n.put(at(100.0, priority = 4)); assertTrue(n.due(rule, now).isEmpty())
        n.put(at(100.0, priority = 1)); assertEquals(1, n.due(rule, now).size)
    }
    @Test fun `leaves out what wasn't asked for, what is old and what has no place`() {
        assertTrue(nearby(at(100.0, priority = 3)).due(rule.copy(least = 2), now).isEmpty())
        assertTrue(nearby(at(100.0, service = "police")).due(rule.copy(services = setOf("fire")), now).isEmpty())
        assertTrue(nearby(at(100.0, age = Nearby.STALE_MS + 1)).due(rule, now).isEmpty())
        assertTrue(nearby(at(100.0).copy(spot = null)).due(rule, now).isEmpty())
        assertTrue(nearby(at(100.0)).due(rule.copy(on = false), now).isEmpty())
    }
    @Test fun `says nothing while it doesn't know where the phone is`() {
        assertTrue(Nearby().apply { put(at(10.0)) }.due(rule, now).isEmpty())
    }
    @Test fun `an incident that is over is forgotten, and a restart doesn't repeat what was told`() {
        val n = nearby(at(100.0)); n.due(rule, now)
        val again = Nearby(n.toldAlready().toMutableMap()).apply { here = me; put(at(100.0)) }
        assertTrue(again.due(rule, now).isEmpty())
        n.put(at(100.0).copy(closed = true)); assertEquals(0, n.count())
    }
    @Test fun `the closest is one the person asked about`() {
        val n = nearby(at(100.0, priority = 4), at(900.0, id = 2, priority = 1))
        assertEquals(900.0, n.closest(rule.copy(least = 2), now)!!, 5.0); assertNull(n.closest(rule.copy(services = emptySet()), now))
    }
    @Test fun `new incidents anywhere are news once`() {
        val a = Announced()
        assertTrue(a.isNews(at(9e4, priority = 1), 2, now)); assertFalse(a.isNews(at(9e4, priority = 1), 2, now))
        assertFalse(a.isNews(at(9e4, id = 2, priority = 3), 2, now))
        assertFalse(a.isNews(at(9e4, id = 3, priority = 1, age = 31 * 60_000), 2, now))
    }
    @Test fun `reads what the server sends`() {
        val i = incidentOf(JSONObject("""{"id":5,"incidentType":"Structure fire","priority":"p1","service":"fire","address":null,"openedAt":1,"updatedAt":2,"closedAt":null,"placement":{"lat":39.1,"lon":-77.2,"label":"1 Main St","radiusM":900}}"""))
        assertEquals("1 Main St", i.place); assertEquals(1, i.priority); assertTrue(i.rough); assertFalse(i.closed); assertEquals(39.1, i.spot!!.lat, 0.0)
        assertNull(incidentOf(JSONObject("""{"id":5,"placement":null,"closedAt":9}""")).spot)
    }
    @Test fun `distances and directions read well`() {
        assertEquals("0.5 miles", distanceText(MILE_M / 2, true)); assertEquals("1 mile", distanceText(MILE_M, true)); assertEquals("300 feet", distanceText(90.0, true))
        assertEquals("2.5 km", distanceText(2500.0, false)); assertEquals("50 m", distanceText(50.0, false))
        assertEquals("north", sideOf(me, Spot(39.1, -77.0))); assertEquals("west", sideOf(me, Spot(39.0, -77.1)))
        assertEquals(111_195.0, metres(me, Spot(40.0, -77.0)), 200.0)
    }
    @Test fun `uses the satellites only when they are needed`() {
        assertFalse(needsSatellites(true, 0.0, 5_000, 60_000)); assertTrue("in a car", needsSatellites(true, 20.0, 5_000, 20_000))
        assertTrue("nothing else on this phone", needsSatellites(false, 0.0, 0, 60_000)); assertTrue("nothing good came", needsSatellites(true, 0.0, 200_000, 60_000))
    }
    @Test fun `a red light does not end a drive`() {
        val p = Pace(); assertEquals(0.0, p.moved(0.0, 0.0, 0.0, 0), 0.0)
        assertEquals("worked out from the ground covered", 20.0, p.moved(0.0, 1200.0, 60.0, 60_000), 0.0)
        assertEquals("a second look straight after", 20.0, p.moved(0.0, 3.0, 4.0, 64_000), 0.0); assertEquals(20.0, p.moved(0.0, 0.0, 60.0, 180_000), 0.0)
        assertEquals("parked", 0.0, p.moved(0.0, 0.0, 200.0, 300_000), 0.0)
    }
    @Test fun `looks often in a car and seldom on a desk`() {
        assertTrue(lookEvery(20.0, 0) < lookEvery(1.0, 0)); assertTrue(lookEvery(0.0, 3_600_000) > lookEvery(0.0, 0))
    }
}
