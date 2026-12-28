package net.scannermap.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.widget.TextView
import android.widget.Toast

/** What the app can do that the site can't, each with its switch. It's both the tour on the first day and the settings afterwards. */
class FeaturesActivity : Activity() {
    private lateinit var ui: Ui
    private val prefs get() = App.prefs
    private var state: TextView? = null
    private var isFirst = false
    /** What to switch on once the person has allowed it. */
    private var waiting: String? = null

    override fun onCreate(s: Bundle?) {
        super.onCreate(s)
        ui = Ui(this)
        isFirst = intent.getBooleanExtra(FIRST, false)
        waiting = s?.getString("waiting")
        if (intent.getBooleanExtra(UPDATE, false)) update()
    }
    override fun onSaveInstanceState(out: Bundle) { super.onSaveInstanceState(out); out.putString("waiting", waiting) }
    override fun onResume() { super.onResume(); visible = true; WatchService.onStatus = { runOnUiThread { state?.text = WatchService.status } }; draw() }
    override fun onPause() { super.onPause(); visible = false; WatchService.onStatus = null }

    private fun changed() { WatchService.sync(this); draw() }
    private fun feature(icon: Int, name: String, about: String, on: Boolean?, change: (Boolean) -> Unit = {}, more: List<View> = emptyList(), star: Boolean = false): View {
        val body = ui.column(ui.heading(name), ui.text(about, 15f, ui.dim), gap = 4)
        val top = ui.row(icon, body, on?.let { ui.switch(name, it, change) })
        return ui.card(ui.column(top, *more.toTypedArray(), gap = 12), if (star) ui.amber else ui.line)
    }
    private fun draw() {
        val y = (findViewById<View>(android.R.id.content) as? android.view.ViewGroup)?.getChildAt(0)?.scrollY ?: 0
        state = null
        val page = ui.column(
            ui.title(if (isFirst) "What this app can do" else getString(R.string.features)),
            ui.text(if (isFirst) "Turn on what you'd like. You can change it at any time: press and hold the app's icon, or open Look, sounds and alerts." else hostOf(prefs.server).orEmpty(), 15f, ui.dim),
            nearCard(), alertCard(), feature(R.drawable.ic_listen, "Listen with the screen off", "Start listening on the site, then lock your phone. Pause, skip and see who's talking on the lock screen. Nothing to turn on.", null),
            updateCard(), gap = 14)
        if (!isFirst) page.addView(ui.button("Use another Scanner Map", main = false) { startActivity(Intent(this, WelcomeActivity::class.java)); finish() }, ui.wide(14))
        page.addView(ui.button(if (isFirst) "Go to the map" else "Done") { finish() }, ui.wide(14))
        ui.page(this, page)
        (findViewById<View>(android.R.id.content) as android.view.ViewGroup).getChildAt(0).let { it.post { it.scrollTo(0, y) } }
    }

    // --- near me ---
    private fun nearCard(): View {
        val more = if (!prefs.near) emptyList() else buildList {
            if (WatchService.status.isNotEmpty()) add(ui.text(WatchService.status, 15f, ui.amber).also { state = it })
            if (!WatchService.canLocate(this@FeaturesActivity)) add(ui.button("Allow location") { near(true) })
            else if (!WatchService.canLocateAlways(this@FeaturesActivity)) { add(ui.text("After a restart it only works again once you open the app. Allow location all the time to fix that.", 15f, ui.dim)); add(ui.button("Allow all the time", main = false) { always() }) }
            add(ui.choice("How close", distance(prefs.nearMetres)) { val all = distances(); pick("How close", all.map(::distance), all.indexOfFirst { it == prefs.nearMetres }) { prefs.nearMetres = all[it] } })
            add(ui.choice("How serious", LEAST[prefs.nearLeast - 1]) { pick("How serious", LEAST, prefs.nearLeast - 1) { prefs.nearLeast = it + 1 } })
            add(ui.choice("What", SERVICES.filter { it.first in prefs.nearServices }.joinToString { it.second }.ifEmpty { "Nothing" }) { services() })
            add(ui.button("Show me what it looks like", main = false) { example() })
            battery()?.let(::add)
        }
        return feature(R.drawable.ic_near, "Alerts when something happens near you",
            "Your phone tells you when something new opens close by, or when you get close to something already going on. It works anywhere your scanner covers. Where you are never leaves your phone.", prefs.near, ::near, more, star = true)
    }
    private fun near(on: Boolean) {
        if (!on) { prefs.near = false; changed(); return }
        waiting = NEAR
        if (!mayNotify()) return
        if (!WatchService.canLocate(this)) { requestPermissions(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION), ASK_PLACE); return }
        waiting = null
        prefs.near = true
        changed()
        if (!WatchService.canLocateAlways(this)) always()
    }
    private fun always() = AlertDialog.Builder(this).setTitle("One more step")
        .setMessage("To tell you about things while the app is closed, it needs your location all the time.\n\nOn the next screen, choose \"Allow all the time\". Your location stays on this phone: it isn't sent to Scanner Map or anybody else.")
        .setPositiveButton("Next") { _, _ -> requestPermissions(arrayOf(Manifest.permission.ACCESS_BACKGROUND_LOCATION), ASK_ALWAYS) }.setNegativeButton("Not now", null).show()
    private fun distances() = (if (App.usesMiles) listOf(0.5, 1.0, 2.0, 5.0, 10.0).map { it * MILE_M } else listOf(1000.0, 2000.0, 3000.0, 5000.0, 10_000.0, 15_000.0)).map { it.toFloat() }
    private fun distance(m: Float) = distanceText(m.toDouble(), App.usesMiles)
    private fun services() {
        val on = BooleanArray(SERVICES.size) { SERVICES[it].first in prefs.nearServices }
        AlertDialog.Builder(this).setTitle("What").setMultiChoiceItems(SERVICES.map { it.second }.toTypedArray(), on) { _, i, v -> on[i] = v }
            .setPositiveButton("Done") { _, _ -> prefs.nearServices = SERVICES.filterIndexed { i, _ -> on[i] }.mapTo(HashSet()) { it.first }; changed() }.show()
    }
    private fun example() = Notes.show(this, App.NEAR, "Example: Building fire near you", "${distanceText(0.4 * MILE_M, App.usesMiles)} northeast · Main St", "", "example", serious = true, again = true)

    // --- alerts ---
    private fun alertCard() = feature(R.drawable.ic_bell, "Alerts with the app closed", "The alerts you made in Scanner Map, and serious incidents anywhere it covers. No Google account needed.", prefs.rules || prefs.news > 0, ::alerts,
        if (!prefs.rules && prefs.news == 0) emptyList() else listOfNotNull(
            if (prefs.near) null else WatchService.status.takeIf { it.isNotEmpty() }?.let { ui.text(it, 15f, ui.amber).also { v -> state = v } },
            ui.choice("My own alerts", if (prefs.rules) "On" else "Off") { prefs.rules = !prefs.rules; changed() },
            ui.choice("New incidents", if (prefs.news == 0) "Off" else LEAST[prefs.news - 1]) { pick("New incidents", listOf("Off") + LEAST, prefs.news) { prefs.news = it } },
            if (prefs.near) null else battery()))
    private fun alerts(on: Boolean) {
        if (!on) { prefs.rules = false; prefs.news = 0; changed(); return }
        waiting = ALERTS
        if (!mayNotify()) return
        waiting = null
        prefs.rules = true; prefs.news = 1
        changed()
    }
    /** Some phones cut off apps that work in the background. */
    @SuppressLint("BatteryLife") // Holding this connection is what the app is for.
    private fun battery(): View? = if (getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)) null else ui.button("Keep my phone from stopping this", main = false) {
        runCatching { startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName"))) }.onFailure { startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) }
    }

    // --- updates ---
    private fun updateCard() = feature(R.drawable.ic_update, "Keeps itself up to date", "New versions come from Scanner Map's page on GitHub. Android asks you to approve the first one.", prefs.selfUpdate, { prefs.selfUpdate = it; draw() },
        listOf(ui.text("Version ${BuildConfig.VERSION_NAME}", 15f, ui.dim), ui.button("Check now", main = false) { update() }))
    private fun update() {
        toast("Checking…")
        val app = applicationContext
        Thread {
            val r = runCatching { Updater.now(app) }
            runOnUiThread {
                when (r.getOrNull()) {
                    Updater.Result.NEWEST -> toast("You have the newest version")
                    Updater.Result.STARTED -> toast("Installing the new version")
                    Updater.Result.NEEDS_PERMISSION -> if (!isDestroyed) AlertDialog.Builder(this).setTitle("There's a new version").setMessage("Android first wants you to allow Scanner Map to install its own updates. Turn that on, come back, and check again.")
                        .setPositiveButton("Next") { _, _ -> startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName"))) }.setNegativeButton("Not now", null).show()
                    null -> toast("That didn't work: ${r.exceptionOrNull()?.message}")
                }
            }
        }.start()
    }

    // --- asking ---
    private fun toast(s: String) = Toast.makeText(applicationContext, s, Toast.LENGTH_LONG).show()
    private fun pick(name: String, all: List<String>, now: Int, done: (Int) -> Unit) = AlertDialog.Builder(this).setTitle(name)
        .setSingleChoiceItems(all.toTypedArray(), now) { d, i -> done(i); d.dismiss(); changed() }.show()
    private fun mayNotify(): Boolean {
        if (Build.VERSION.SDK_INT < 33 || WatchService.has(this, Manifest.permission.POST_NOTIFICATIONS)) return true
        requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), ASK_NOTES)
        return false
    }
    override fun onRequestPermissionsResult(code: Int, asked: Array<out String>, answers: IntArray) {
        val yes = answers.any { it == PackageManager.PERMISSION_GRANTED }
        if (code == ASK_ALWAYS) { changed(); return }
        val what = waiting
        waiting = null
        if (yes) { if (what == NEAR) near(true) else if (what == ALERTS) alerts(true); return }
        draw()
        // Android stops asking after two times no, and then says no by itself at once.
        if (answers.isNotEmpty()) AlertDialog.Builder(this).setMessage(if (code == ASK_PLACE) "Without your location, the phone can't tell what's near you." else "Without notifications, the phone can't tell you anything.")
            .setPositiveButton("Open settings") { _, _ -> startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName"))) }.setNegativeButton("Leave it off", null).show()
    }

    companion object {
        const val FIRST = "first"
        const val UPDATE = "update"
        private const val NEAR = "near"
        private const val ALERTS = "alerts"
        private const val ASK_NOTES = 1
        private const val ASK_PLACE = 2
        private const val ASK_ALWAYS = 3
        private val LEAST = listOf("Life threats only", "Serious and above", "Minor and above", "Everything")
        private val SERVICES = listOf("police" to "Police", "fire" to "Fire", "ems" to "Medical", "public_works" to "Public works", "other" to "Other")
        @Volatile var visible = false; private set
    }
}
