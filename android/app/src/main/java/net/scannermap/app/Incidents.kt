package net.scannermap.app

import org.json.JSONObject
import kotlin.math.asin
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

data class Spot(val lat: Double, val lon: Double)

/** What the app needs to know about an incident. Priority 1 is a threat to life, 4 is routine. */
data class Incident(
    val id: Long, val type: String, val place: String, val spot: Spot?, val rough: Boolean,
    val priority: Int, val service: String, val openedAt: Long, val updatedAt: Long, val closed: Boolean,
)

private const val ROUGH_M = 300.0

fun incidentOf(o: JSONObject): Incident {
    val p = o.optJSONObject("placement")
    val address = if (o.isNull("address")) "" else o.optString("address")
    return Incident(
        id = o.getLong("id"), type = o.optString("incidentType").ifBlank { "Incident" }, place = address.ifBlank { p?.optString("label").orEmpty() },
        spot = p?.let { Spot(it.getDouble("lat"), it.getDouble("lon")) }, rough = (p?.optDouble("radiusM", 0.0) ?: 0.0) > ROUGH_M,
        priority = priorityOf(o.optString("priority")), service = o.optString("service", "other"),
        openedAt = o.optLong("openedAt"), updatedAt = o.optLong("updatedAt"), closed = !o.isNull("closedAt"),
    )
}
fun priorityOf(s: String): Int = s.removePrefix("p").toIntOrNull()?.takeIf { it in 1..4 } ?: 3

fun metres(a: Spot, b: Spot): Double {
    val r = Math.PI / 180
    val h = sin((b.lat - a.lat) * r / 2).pow(2) + cos(a.lat * r) * cos(b.lat * r) * sin((b.lon - a.lon) * r / 2).pow(2)
    return 12_742_000 * asin(sqrt(h.coerceIn(0.0, 1.0)))
}
private val sides = listOf("north", "northeast", "east", "southeast", "south", "southwest", "west", "northwest")
fun sideOf(from: Spot, to: Spot): String {
    val east = (to.lon - from.lon) * cos(from.lat * Math.PI / 180)
    val turn = atan2(east, to.lat - from.lat) * 180 / Math.PI + 360
    return sides[(turn / 45).roundToInt() % 8]
}

const val MILE_M = 1609.344
fun distanceText(m: Double, miles: Boolean): String {
    val (n, unit) = if (miles) m / MILE_M to "mile" else m / 1000 to "km"
    if (n < 0.1) return if (miles) "${(m * 3.28084 / 50).roundToInt().coerceAtLeast(1) * 50} feet" else "${(m / 10).roundToInt().coerceAtLeast(1) * 10} m"
    val shown = if (n < 10) ((n * 10).roundToInt() / 10.0).toString().removeSuffix(".0") else n.roundToInt().toString()
    return "$shown $unit${if (miles && shown != "1") "s" else ""}"
}

data class NearRule(val on: Boolean, val metres: Double, val least: Int, val services: Set<String>) {
    fun covers(i: Incident, now: Long) = i.priority <= least && i.service in services && now - i.updatedAt <= Nearby.STALE_MS
}
data class Hit(val incident: Incident, val away: Double, val side: String)

/**
 * Works out, on the phone itself, which open incidents are close to the person carrying it.
 * Where they are never leaves the phone.
 */
class Nearby(private val told: MutableMap<Long, Int> = linkedMapOf()) {
    private val open = HashMap<Long, Incident>()
    var here: Spot? = null

    @Synchronized fun put(i: Incident) { if (i.closed) drop(i.id) else open[i.id] = i }
    @Synchronized fun drop(id: Long) { open.remove(id); told.remove(id) }
    /** The full list, fetched after the connection was down. */
    @Synchronized fun replace(all: List<Incident>) { open.clear(); all.filter { !it.closed }.forEach { open[it.id] = it } }
    @Synchronized fun toldAlready(): Map<Long, Int> = told.toMap()

    /** What to tell about now. Each is told once, and once more only if it becomes more serious. */
    @Synchronized fun due(rule: NearRule, now: Long): List<Hit> {
        val me = here ?: return emptyList()
        if (!rule.on) return emptyList()
        val hits = open.values.mapNotNull { i ->
            val spot = i.spot ?: return@mapNotNull null
            if (!rule.covers(i, now)) return@mapNotNull null
            if ((told[i.id] ?: Int.MAX_VALUE) <= i.priority) return@mapNotNull null
            val away = metres(me, spot)
            if (away > rule.metres) null else Hit(i, away, sideOf(me, spot))
        }.sortedBy { it.away }
        hits.forEach { told[it.incident.id] = it.incident.priority }
        while (told.size > KEEP) told.remove(told.keys.first())
        return hits
    }
    @Synchronized fun count(): Int = open.size
    /** Of what the person wants to hear about. */
    @Synchronized fun closest(rule: NearRule, now: Long): Double? = here?.let { me -> open.values.filter { rule.covers(it, now) }.mapNotNull { it.spot }.minOfOrNull { metres(me, it) } }

    companion object {
        /** Nobody has mentioned it for this long: most likely over, even if it's still listed. */
        const val STALE_MS = 45 * 60_000L
        private const val KEEP = 200
    }
}

/** New incidents wherever they are, for those who asked for them: once each, and again if it gets more serious. */
class Announced {
    private val told = HashMap<Long, Int>()
    fun isNews(i: Incident, least: Int, now: Long): Boolean {
        if (i.closed) { told.remove(i.id); return false }
        if (i.priority > least || now - i.openedAt > 30 * 60_000L || (told[i.id] ?: Int.MAX_VALUE) <= i.priority) return false
        told[i.id] = i.priority
        return true
    }
}

/** How often to look where the phone is: often in a moving car, seldom on a desk. */
fun lookEvery(metresPerSecond: Double, stillForMs: Long): Long = when {
    metresPerSecond >= DRIVING -> 20_000
    stillForMs >= 10 * 60_000L -> 180_000
    else -> 60_000
}

/**
 * Whether to use the satellites. Wi-Fi and cell towers cost next to nothing, but some phones have that switched off,
 * and from a moving car they can be a mile out.
 */
fun needsSatellites(cheapWorks: Boolean, metresPerSecond: Double, sinceGoodFixMs: Long, everyMs: Long): Boolean =
    !cheapWorks || metresPerSecond >= DRIVING || sinceGoodFixMs > maxOf(90_000L, everyMs * 2)

/** Metres per second from here on that count as being in a car. */
const val DRIVING = 7.0

/** How fast the phone is going, as far as looking often is concerned: a red light doesn't end a drive. */
class Pace {
    private var droveAt: Long? = null
    var speed = 0.0
        private set

    /** [told] is what the phone says itself; some say zero in a moving car, so the ground covered counts too. */
    fun moved(told: Double, metres: Double, seconds: Double, now: Long): Double {
        val v = maxOf(told, if (seconds > 5) metres / seconds else 0.0)
        if (v >= DRIVING) droveAt = now
        if (v >= DRIVING || droveAt.let { it == null || now - it > STILL_DRIVING_MS }) speed = v
        return speed
    }

    private companion object { const val STILL_DRIVING_MS = 3 * 60_000L }
}
