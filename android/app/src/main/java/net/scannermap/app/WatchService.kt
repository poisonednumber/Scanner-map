package net.scannermap.app

import android.Manifest
import android.app.AlarmManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.location.LocationRequest
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException

/** Holds the connection alerts arrive on, and knows roughly where the phone is while "near me" alerts are on. All its work is done on one thread. */
class WatchService : Service() {
    private val prefs get() = App.prefs
    private lateinit var thread: HandlerThread
    private lateinit var work: Handler
    private lateinit var nearby: Nearby
    private val announced = Announced()
    private var socket: WebSocket? = null
    private var linkedTo = ""
    private var lastHeard = 0L
    private var tries = 0
    private var wasLinked = false
    private var every = 0L
    private var exact = false
    private var pace = Pace()
    private var goodFixAt = 0L
    private var lookingSince = 0L
    private var seenNanos = 0L
    private var stillSince = 0L
    private var lastFix: Location? = null

    private val network = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) { work.post { tries = 0; if (socket == null) connect() } }
    }
    private val onPlace = object : LocationListener {
        override fun onLocationChanged(l: Location) = moved(l)
        override fun onProviderEnabled(provider: String) {}
        override fun onProviderDisabled(provider: String) { say("Location is off on this phone") }
        @Deprecated("Android 10 still calls it") override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) {}
    }

    override fun onBind(intent: Intent?): IBinder? = null
    override fun onCreate() {
        super.onCreate()
        thread = HandlerThread("watch").apply { start() }
        work = Handler(thread.looper)
        nearby = Nearby(LinkedHashMap(prefs.told))
        running = this
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(network)
    }
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!front() || !prefs.watching) { stopSelf(); return START_NOT_STICKY }
        wakeLater(this)
        work.post(::refresh)
        return START_STICKY
    }
    override fun onDestroy() {
        running = null; status = ""
        runCatching { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(network) }
        getSystemService(LocationManager::class.java).removeUpdates(onPlace)
        work.removeCallbacksAndMessages(null)
        socket?.cancel()
        thread.quitSafely()
        super.onDestroy()
    }

    private fun note() = Notes.builder(this, App.LINK).setContentTitle(if (prefs.near) "Watching for things near you" else "Watching for alerts")
        .setContentText(status.ifEmpty { "Tap to change what you're told about" }).setOngoing(true).setShowWhen(false)
        .setContentIntent(PendingIntent.getActivity(this, 1, Intent(this, FeaturesActivity::class.java), PendingIntent.FLAG_IMMUTABLE)).build()
    /** False when Android won't allow it right now. */
    private fun front(): Boolean {
        val watch = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        val place = ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION
        val types = if (prefs.near && canLocate(this)) listOf(watch or place, watch) else listOf(watch)
        // Started from the background without "all the time", location is refused; alerts still work then.
        return types.any { t -> runCatching { startForeground(NOTE, note(), t) }.onFailure { Log.w(TAG, "Not allowed in front: ${it.message}") }.isSuccess }
    }
    private fun say(text: String) {
        if (text == status) return
        status = text
        Notes.manager(this).notify(NOTE, note())
        onStatus?.invoke()
    }

    /** The person changed something, signed in, or the phone restarted. */
    private fun refresh() {
        val now = prefs.server + prefs.cookie
        if (linkedTo != now) { socket?.cancel(); socket = null; tries = 0 }
        if (socket == null) connect()
        every = 0
        if (prefs.near) { if (goodFixAt == 0L) { goodFixAt = SystemClock.elapsedRealtime(); lookingSince = goodFixAt }; look(); tell() } else { getSystemService(LocationManager::class.java).removeUpdates(onPlace); work.removeCallbacks(lookAgain); nearby.here = null; lastFix = null; seenNanos = 0; pace = Pace(); goodFixAt = 0; showState() }
    }

    // --- the connection ---
    private fun connect() {
        work.removeCallbacks(retry)
        linkedTo = prefs.server + prefs.cookie
        if (socket == null) say("Connecting…")
        val mine = object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { post(webSocket) { tries = 0; wasLinked = true; heard(); catchUp() } }
            override fun onMessage(webSocket: WebSocket, text: String) { post(webSocket) { heard(); take(text) } }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null) }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { post(webSocket) { lost(null) } }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) { val code = response?.code; post(webSocket) { lost(code) } }
            private fun post(from: WebSocket, what: () -> Unit) { work.post { if (socket === from) what() } }
        }
        heard()
        socket = App.http.newWebSocket(prefs.request("/api/ws?for=app").build(), mine)
    }
    private val retry = Runnable { if (socket == null) connect() }
    private fun heard() { lastHeard = SystemClock.elapsedRealtime() }
    private fun lost(code: Int?) {
        socket = null
        if (code == 401 || code == 403) {
            say("Sign in to Scanner Map to get alerts")
            if (wasLinked) { wasLinked = false; Notes.show(this, App.OWN, "Sign in again", "Scanner Map signed this phone out, so alerts have stopped.", "/", "signin") }
            return
        }
        say("No connection to Scanner Map. Trying again…")
        work.postDelayed(retry, WAITS_MS[tries.coerceAtMost(WAITS_MS.lastIndex)])
        tries++
    }
    /** Timers stand still while a phone sleeps, so an alarm looks after the connection too. */
    private fun check() {
        if (prefs.near) look()
        if (socket != null && SystemClock.elapsedRealtime() - lastHeard < SILENT_MS) return
        socket?.cancel(); socket = null
        if (!status.startsWith("Sign in")) connect()
    }

    private fun fetch(path: String, use: (JSONObject) -> Unit) = App.http.newCall(prefs.request(path).build()).enqueue(object : Callback {
        override fun onFailure(call: Call, e: IOException) { Log.w(TAG, "$path: ${e.message}") }
        override fun onResponse(call: Call, response: Response) = response.use { r ->
            if (!r.isSuccessful) return@use
            val o = runCatching { JSONObject(r.body.string()) }.getOrNull() ?: return@use
            work.post { runCatching { use(o) }.onFailure { Log.w(TAG, "$path: ${it.message}") } }
            Unit
        }
    })
    /** What happened while there was no connection. */
    private fun catchUp() {
        fetch("/api/incidents?open=1&limit=200") { o -> nearby.replace(o.getJSONArray("incidents").objects().map(::incidentOf)); tell() }
        if (prefs.rules) fetch("/api/alerts?limit=20") { o ->
            val since = maxOf(prefs.lastAlertAt, System.currentTimeMillis() - MISSED_MS)
            o.getJSONArray("alerts").objects().filter { it.getLong("at") > since }.sortedBy { it.getLong("at") }.forEach(::alert)
        }
        showState()
    }
    private fun JSONArray.objects() = (0 until length()).map(::getJSONObject)

    private fun take(text: String) = try {
        val e = JSONObject(text)
        when (e.optString("type")) {
            "alert" -> if (prefs.rules) alert(e.getJSONObject("data"))
            "incident_updated" -> {
                val i = incidentOf(e.getJSONObject("data"))
                nearby.put(i)
                val near = tell()
                if (prefs.news > 0 && announced.isNews(i, prefs.news, System.currentTimeMillis()) && i.id !in near)
                    awake { Notes.show(this, App.NEWS, i.type + if (i.place.isBlank()) "" else " at ${i.place}", prefs.siteName.ifEmpty { "Scanner Map" }, "/incidents/${i.id}", "incident-${i.id}", serious = i.priority == 1) }
            }
            "incident_removed" -> nearby.drop(e.getJSONObject("data").getLong("id"))
        }
        Unit
    } catch (x: Exception) { Log.w(TAG, "A message made no sense: ${x.message}"); Unit }

    private fun alert(a: JSONObject) {
        val at = a.optLong("at")
        if (at > prefs.lastAlertAt) prefs.lastAlertAt = at
        val incident = if (a.isNull("incidentId")) null else a.getLong("incidentId")
        val call = if (a.isNull("callId")) null else a.getLong("callId")
        val path = when { incident != null -> "/incidents/$incident"; call != null -> "/calls/$call"; else -> "/" }
        awake { Notes.show(this, App.ALERTS, a.optString("title"), a.optString("body").take(300), path, if (incident != null) "incident-$incident" else "alert-${a.optLong("id")}", serious = true) }
    }
    /** Long enough awake for the phone to make its sound. */
    private fun awake(what: () -> Unit) {
        getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "scannermap:alert").acquire(4_000)
        what()
    }

    // --- near me ---
    private fun tell(): Set<Long> {
        val hits = nearby.due(prefs.nearRule, System.currentTimeMillis())
        if (hits.isNotEmpty()) {
            awake { hits.take(AT_ONCE).forEach { Notes.near(this, it) } }
            prefs.told = nearby.toldAlready()
        }
        showState()
        return hits.mapTo(HashSet()) { it.incident.id }
    }
    private fun showState() {
        if (socket == null || !wasLinked) return
        val m = getSystemService(LocationManager::class.java)
        val far = nearby.closest(prefs.nearRule, System.currentTimeMillis())
        say(when {
            !prefs.near -> "Connected"
            !canLocate(this) -> "Allow location to be told about things near you"
            !m.isLocationEnabled -> "Location is off on this phone"
            nearby.here == null -> "Finding out where you are…"
            far == null -> "Nothing going on right now"
            else -> "Closest right now: ${distanceText(far, App.usesMiles)} away"
        })
    }
    /** Asks for the phone's place as often, and as exactly, as is worth its battery right now. */
    @Suppress("MissingPermission") // canLocate() has just looked
    private fun look() {
        work.removeCallbacks(lookAgain)
        if (!prefs.near) return
        if (!canLocate(this)) { showState(); return }
        val m = getSystemService(LocationManager::class.java)
        val now = SystemClock.elapsedRealtime()
        // Not knowing at all is worth more haste, though not for ever: indoors there may be no answer.
        val ms = if (nearby.here == null && now - lookingSince < HASTE_MS) 10_000 else lookEvery(pace.speed, if (stillSince == 0L) 0 else now - stillSince)
        val sharp = needsSatellites(m.allProviders.contains(LocationManager.NETWORK_PROVIDER) && m.isProviderEnabled(LocationManager.NETWORK_PROVIDER), pace.speed, now - goodFixAt, ms)
        work.postDelayed(lookAgain, LOOK_AGAIN_MS)
        if (ms == every && sharp == exact) return
        m.removeUpdates(onPlace)
        val fused = Build.VERSION.SDK_INT >= 31 && m.hasProvider(LocationManager.FUSED_PROVIDER)
        val use = if (fused) LocationManager.FUSED_PROVIDER else if (sharp) LocationManager.GPS_PROVIDER else LocationManager.NETWORK_PROVIDER
        runCatching {
            if (Build.VERSION.SDK_INT >= 31 && fused) {
                val how = LocationRequest.Builder(ms).setQuality(if (sharp) LocationRequest.QUALITY_HIGH_ACCURACY else LocationRequest.QUALITY_BALANCED_POWER_ACCURACY).setMinUpdateIntervalMillis(ms / 2).build()
                m.requestLocationUpdates(use, how, { work.post(it) }, onPlace)
            } else m.requestLocationUpdates(use, ms, 0f, onPlace, thread.looper)
        }.onSuccess { every = ms; exact = sharp }.onFailure { Log.w(TAG, "No location: ${it.message}") }
        if (nearby.here == null) runCatching { m.getLastKnownLocation(use) }.getOrNull()?.takeIf { System.currentTimeMillis() - it.time < 10 * 60_000 }?.let(::moved)
    }
    private val lookAgain = Runnable { look() }
    private fun moved(l: Location) {
        // A guess wider than the circle itself would tell about things that aren't near.
        if (l.accuracy > maxOf(500f, prefs.nearMetres)) return
        // Asking anew brings the last place once more, which looks like standing still.
        if (l.elapsedRealtimeNanos <= seenNanos) return
        seenNanos = l.elapsedRealtimeNanos
        val now = SystemClock.elapsedRealtime()
        goodFixAt = now
        val before = lastFix
        val went = before?.distanceTo(l) ?: 0f
        if (before == null || went > maxOf(60f, l.accuracy)) stillSince = now
        val seconds = before?.let { (l.elapsedRealtimeNanos - it.elapsedRealtimeNanos) / 1e9 } ?: 0.0
        pace.moved(if (l.hasSpeed()) l.speed.toDouble() else 0.0, went.toDouble(), seconds, now)
        if (before == null || went > 30) lastFix = l
        nearby.here = Spot(l.latitude, l.longitude)
        look()
        tell()
    }

    companion object {
        private const val TAG = "Watch"
        private const val NOTE = 10
        private const val AT_ONCE = 5
        /** The server says something at least every 75 seconds. */
        private const val SILENT_MS = 200_000L
        private const val MISSED_MS = 30 * 60_000L
        private const val HASTE_MS = 3 * 60_000L
        private const val LOOK_AGAIN_MS = 60_000L
        private const val WAKE_MS = 5 * 60_000L
        private val WAITS_MS = longArrayOf(2_000, 5_000, 15_000, 60_000, 300_000)
        @Volatile private var running: WatchService? = null
        /** In words, for the settings page. */
        @Volatile var status = ""; private set
        var onStatus: (() -> Unit)? = null

        fun has(c: Context, permission: String) = c.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        fun canLocate(c: Context) = has(c, Manifest.permission.ACCESS_COARSE_LOCATION) || has(c, Manifest.permission.ACCESS_FINE_LOCATION)
        fun canLocateAlways(c: Context) = canLocate(c) && has(c, Manifest.permission.ACCESS_BACKGROUND_LOCATION)

        /** Starts, changes or stops it, whichever the settings ask for. */
        fun sync(c: Context) {
            val i = Intent(c, WatchService::class.java)
            // One that is still starting looks at the settings itself: Android ends an app that stops it before then.
            if (!App.prefs.watching) { running?.stopSelf(); return }
            runCatching { c.startForegroundService(i) }.onFailure { Log.w(TAG, "Couldn't start: ${it.message}") }
        }
        private fun wakeLater(c: Context) = c.getSystemService(AlarmManager::class.java).setAndAllowWhileIdle(
            AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + WAKE_MS, PendingIntent.getBroadcast(c, 0, Intent(c, WakeReceiver::class.java), PendingIntent.FLAG_IMMUTABLE))
        fun wake(c: Context) {
            if (!App.prefs.watching) return
            wakeLater(c)
            running?.let { s -> s.work.post(s::check) } ?: sync(c)
        }
    }
}

class WakeReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        WatchService.wake(c)
        val done = goAsync()
        Thread { try { Updater.daily(c.applicationContext) } finally { done.finish() } }.start()
    }
}
/** After the phone restarts, and after the app updated itself. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        if (i.action != Intent.ACTION_BOOT_COMPLETED && i.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        if (i.action == Intent.ACTION_MY_PACKAGE_REPLACED) Updater.done(c)
        WatchService.sync(c)
    }
}
