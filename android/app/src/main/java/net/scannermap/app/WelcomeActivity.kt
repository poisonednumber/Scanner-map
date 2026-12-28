package net.scannermap.app

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.TextView
import okhttp3.Request
import org.json.JSONObject

/** The first screen: what the app is for, and which Scanner Map it should show. */
class WelcomeActivity : Activity() {
    private lateinit var ui: Ui
    private lateinit var address: EditText
    private lateinit var problem: TextView
    private lateinit var go: TextView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        ui = Ui(this)
        fun point(icon: Int, name: String, about: String) = ui.row(icon, ui.column(ui.text(name, 16f, bold = true), ui.text(about, 15f, ui.dim), gap = 2))
        address = EditText(this).apply {
            hint = "scanner.example.com"; inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI; imeOptions = EditorInfo.IME_ACTION_GO; textSize = 17f; setTextColor(ui.ink); setHintTextColor(0xFF8A979B.toInt())
            background = ui.box(0xFF111416.toInt(), 0xFF6D7B83.toInt()); setPadding(ui.dp(14), ui.dp(12), ui.dp(14), ui.dp(12)); minHeight = ui.dp(50); setText(App.prefs.server); contentDescription = "Address of your Scanner Map"
            setOnEditorActionListener { _, a, _ -> if (a == EditorInfo.IME_ACTION_GO) connect(); a == EditorInfo.IME_ACTION_GO }
        }
        problem = ui.text("", 15f, ui.bad).apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        go = ui.button("Connect") { connect() }
        ui.page(this, ui.column(
            ui.title("Your scanner, wherever you are"),
            ui.card(ui.column(
                point(R.drawable.ic_near, "Know when something happens near you", "Drive around with your phone in your pocket. It tells you when police, fire or medical crews are called to somewhere close."),
                point(R.drawable.ic_bell, "Alerts with the app closed", "Your own alerts and serious incidents, as they're heard."),
                point(R.drawable.ic_listen, "Listen with the screen off", "Pause and skip calls from the lock screen."),
                gap = 16)),
            ui.column(ui.heading("Which Scanner Map?"), ui.text("The address you open in your browser to see it. Ask whoever runs it if you're not sure.", 15f, ui.dim), address, problem, go, gap = 10),
            gap = 22))
        linked(intent)
    }
    override fun onNewIntent(i: Intent) { super.onNewIntent(i); linked(i) }

    /** From the "Open in the app" button on a site. Any page can make such a link, so nothing happens without a yes. */
    private fun linked(i: Intent) {
        val from = i.data?.takeIf { it.scheme == "scannermap" }?.getQueryParameter("url") ?: return
        val to = originOf(from) ?: return
        i.data = null
        if (to == App.prefs.server) { done(); return }
        address.setText(to)
        AlertDialog.Builder(this).setTitle("Use this Scanner Map?").setMessage(hostOf(to)).setPositiveButton("Connect") { _, _ -> connect() }.setNegativeButton("Cancel", null).show()
    }
    private fun say(text: String) { problem.text = text; problem.visibility = if (text.isEmpty()) View.GONE else View.VISIBLE }
    private fun busy(on: Boolean) { go.isEnabled = !on; go.alpha = if (on) 0.6f else 1f; go.text = if (on) "Connecting…" else "Connect" }

    private fun connect() {
        val tries = addressesFor(address.text.toString())
        if (tries.isEmpty()) { say("That doesn't look like a web address. It should be like scanner.example.com."); return }
        say(""); busy(true)
        Thread {
            val found = tries.firstNotNullOfOrNull(::look)
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                busy(false)
                when {
                    found == null -> say("No Scanner Map answered there. Check the address, and that this phone is on the right network.")
                    found.startsWith("http://") && !isAtHome(hostOf(found).orEmpty()) -> AlertDialog.Builder(this).setTitle("This address isn't private")
                        .setMessage("It doesn't use https, so others on the way could see your password and what you look at.").setPositiveButton("Connect anyway") { _, _ -> use(found) }.setNegativeButton("Cancel", null).show()
                    else -> use(found)
                }
            }
        }.start()
    }
    /** The address Scanner Map really answers at, or null. */
    private fun look(origin: String): String? = runCatching {
        App.http.newCall(Request.Builder().url("$origin/api/session").build()).execute().use { r ->
            if (r.isSuccessful && JSONObject(r.body.string()).has("setupComplete")) originOf(r.request.url.toString()) else null
        }
    }.getOrNull()
    private fun use(origin: String) {
        val isNew = origin != App.prefs.server
        if (isNew) { App.prefs.moveTo(origin); WatchService.sync(this) }
        done(isNew)
    }
    private fun done(tour: Boolean = false) { startActivity(Intent(this, MainActivity::class.java).putExtra(MainActivity.RESTART, true).putExtra(MainActivity.TOUR, tour)); finish() }
}
