package net.scannermap.app

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.content.SharedPreferences

import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.util.Locale
import java.util.concurrent.TimeUnit

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        prefs = Prefs(getSharedPreferences("app", Context.MODE_PRIVATE))
        val channels = listOf(
            Triple(NEAR, "Near you", NotificationManager.IMPORTANCE_HIGH), Triple(ALERTS, "Your alerts", NotificationManager.IMPORTANCE_HIGH),
            Triple(NEWS, "New incidents", NotificationManager.IMPORTANCE_DEFAULT), Triple(LISTENING, "Listening", NotificationManager.IMPORTANCE_LOW),
            Triple(LINK, "Watching for alerts", NotificationManager.IMPORTANCE_MIN), Triple(OWN, "About this app", NotificationManager.IMPORTANCE_DEFAULT),
        )
        val m = getSystemService(NotificationManager::class.java)
        channels.forEach { (id, name, weight) ->
            m.createNotificationChannel(NotificationChannel(id, name, weight).apply {
                if (id == NEAR) { vibrationPattern = longArrayOf(0, 250, 120, 250, 120, 450); enableVibration(true) }
                if (id == LINK || id == LISTENING) setShowBadge(false)
            })
        }
    }
    companion object {
        const val NEAR = "near"; const val ALERTS = "alerts"; const val NEWS = "news"; const val LISTENING = "listening"; const val LINK = "link"; const val OWN = "own"
        lateinit var prefs: Prefs private set
        val http: OkHttpClient by lazy { OkHttpClient.Builder().connectTimeout(15, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build() }
        val usesMiles get() = Locale.getDefault().country in setOf("US", "GB", "LR", "MM", "")
    }
}

/** Everything the app remembers. The sign-in is the web view's own; a copy is kept so alerts don't need the web view running. */
class Prefs(private val p: SharedPreferences) {
    var server: String get() = p.getString("server", "")!!; set(v) = p.edit { putString("server", v) }
    var cookie: String get() = p.getString("cookie", "")!!; set(v) = p.edit { putString("cookie", v) }
    var siteName: String get() = p.getString("name", "")!!; set(v) = p.edit { putString("name", v) }
    /** Alerts from the person's own rules. */
    var rules: Boolean get() = p.getBoolean("rules", false); set(v) = p.edit { putBoolean("rules", v) }
    /** New incidents anywhere, from this seriousness up; 0 is none. */
    var news: Int get() = p.getInt("news", 0); set(v) = p.edit { putInt("news", v) }
    var near: Boolean get() = p.getBoolean("near", false); set(v) = p.edit { putBoolean("near", v) }
    var nearMetres: Float get() = p.getFloat("nearMetres", MILE_M.toFloat()); set(v) = p.edit { putFloat("nearMetres", v) }
    var nearLeast: Int get() = p.getInt("nearLeast", 2); set(v) = p.edit { putInt("nearLeast", v) }
    var nearServices: Set<String> get() = p.getStringSet("nearServices", null)?.toSet() ?: setOf("police", "fire", "ems"); set(v) = p.edit { putStringSet("nearServices", v) }
    var selfUpdate: Boolean get() = p.getBoolean("selfUpdate", true); set(v) = p.edit { putBoolean("selfUpdate", v) }
    /** Someone pressed Check now, and Android closes the app to install: say so when it's done. */
    var updateByHand: Boolean get() = p.getBoolean("updateByHand", false); set(v) = p.edit { putBoolean("updateByHand", v) }
    var updateCheckedAt: Long get() = p.getLong("updateCheckedAt", 0); set(v) = p.edit { putLong("updateCheckedAt", v) }
    var updateTold: Int get() = p.getInt("updateTold", 0); set(v) = p.edit { putInt("updateTold", v) }
    var lastAlertAt: Long get() = p.getLong("lastAlertAt", 0); set(v) = p.edit { putLong("lastAlertAt", v) }
    var told: Map<Long, Int>
        get() = p.getString("told", "")!!.split(',').mapNotNull { t -> t.split(':').takeIf { it.size == 2 }?.let { (a, b) -> (a.toLongOrNull() ?: return@mapNotNull null) to (b.toIntOrNull() ?: 4) } }.toMap()
        set(v) = p.edit { putString("told", v.entries.joinToString(",") { "${it.key}:${it.value}" }) }

    val nearRule get() = NearRule(near, nearMetres.toDouble(), nearLeast, nearServices)
    /** Anything at all to hold a connection for. */
    val watching get() = server.isNotEmpty() && (rules || news > 0 || near)
    /** Another server: nothing about the old one applies. */
    fun moveTo(origin: String) = p.edit { putString("server", origin); putString("cookie", ""); putString("name", ""); putString("told", ""); putLong("lastAlertAt", 0); putLong("updateCheckedAt", 0) }

    fun request(path: String): Request.Builder = Request.Builder().url(server + path).apply { cookie.takeIf { it.isNotEmpty() }?.let { header("Cookie", it) } }
    /** For the site, so it can point at what isn't switched on yet. */
    fun state() = JSONObject().put("near", near).put("alerts", rules || news > 0).put("miles", App.usesMiles)
}

private inline fun SharedPreferences.edit(change: SharedPreferences.Editor.() -> Unit) = edit().apply(change).apply()
