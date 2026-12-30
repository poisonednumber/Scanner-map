package net.scannermap.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.util.Base64
import android.util.Log
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowInsets
import android.view.WindowManager
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.RenderProcessGoneDetail
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.Toast
import android.window.OnBackInvokedDispatcher
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject

/** Shows the person's own Scanner Map, and lends it what a web page can't do by itself. */
class MainActivity : Activity() {
    private val prefs get() = App.prefs
    private lateinit var root: FrameLayout
    private var web: WebView? = null
    private var shownServer = ""
    private var trouble: View? = null
    private var wanted = "/"
    private var full: View? = null
    private var fullDone: WebChromeClient.CustomViewCallback? = null
    private var page: JavaScriptReplyProxy? = null
    private var chosen: ValueCallback<Array<Uri>>? = null
    private var placeAsked: (() -> Unit)? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        root = FrameLayout(this).apply { setBackgroundColor(getColor(R.color.ground)) }
        setContentView(root)
        Ui.clearOfBars(root)
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { back() }
        if (prefs.server.isEmpty()) { startActivity(Intent(this, WelcomeActivity::class.java)); finish(); return }
        WatchService.sync(this)
        open(safePath(intent.getStringExtra(GO)) ?: "/")
        arrived(intent)
    }
    override fun onNewIntent(i: Intent) {
        super.onNewIntent(i)
        if (prefs.server.isEmpty()) return
        if (i.getBooleanExtra(RESTART, false) && shownServer != prefs.server) open("/")
        else safePath(i.getStringExtra(GO))?.let { path -> page?.postMessage(JSONObject().put("go", path).toString()) ?: open(path) }
        arrived(i)
    }
    private fun arrived(i: Intent) {
        val tour = i.getBooleanExtra(TOUR, false)
        // Once only: Android hands the same intent over again when it rebuilds the screen.
        i.removeExtra(TOUR)
        if (tour || i.action == FEATURES) startActivity(Intent(this, FeaturesActivity::class.java).putExtra(FeaturesActivity.FIRST, tour))
    }
    override fun onResume() { super.onResume(); visible = true; lookAgain.run(); page?.postMessage(JSONObject().put("state", prefs.state()).toString()) }
    override fun onPause() { super.onPause(); visible = false; keepSignIn() }
    // Leaving the app is a good moment to update it: installing closes it.
    override fun onStop() { super.onStop(); val app = applicationContext; if (prefs.server.isNotEmpty()) Thread { Updater.daily(app) }.start() }
    override fun onDestroy() {
        root.removeCallbacks(lookAgain)
        ListenService.onPress = null
        ListenService.stop()
        web?.let { root.removeView(it); it.destroy() }
        super.onDestroy()
    }
    @SuppressLint("GestureBackNavigation") // Newer ones use the callback registered above.
    @Deprecated("Android 12 and older") override fun onBackPressed() = back()
    private fun back() {
        if (full != null) { web?.evaluateJavascript("document.exitFullscreen()", null); return }
        // Leaving keeps the page, so listening carries on.
        web?.takeIf { it.canGoBack() && trouble == null }?.goBack() ?: moveTaskToBack(true)
    }

    /** The web view keeps the sign-in; alerts need it while no page is open. */
    private fun keepSignIn() {
        if (shownServer.isEmpty() || shownServer != prefs.server) return
        val now = CookieManager.getInstance().getCookie(shownServer).orEmpty()
        CookieManager.getInstance().flush()
        if (now != prefs.cookie) { prefs.cookie = now; WatchService.sync(this) }
    }

    @SuppressLint("SetJavaScriptEnabled") // It's the person's own site, and only that one is ever shown here.
    private fun open(path: String) {
        wanted = path
        trouble?.let(root::removeView); trouble = null
        root.removeCallbacks(lookAgain)
        web?.let { root.removeView(it); it.destroy() }
        page = null
        shownServer = prefs.server
        val w = WebView(this)
        web = w
        w.setBackgroundColor(getColor(R.color.ground))
        w.settings.apply {
            javaScriptEnabled = true; domStorageEnabled = true; mediaPlaybackRequiresUserGesture = false; setGeolocationEnabled(true); allowFileAccess = false; allowContentAccess = false; setSupportMultipleWindows(false)
            useWideViewPort = true // "Small" asks for a smaller page; without this only its text would shrink.
            userAgentString = "$userAgentString ScannerMapApp/${BuildConfig.VERSION_NAME}"
        }
        // Without this Android may end the page while its sound is all that's left of it.
        w.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
        w.webViewClient = Site()
        w.webChromeClient = Window()
        w.setDownloadListener { url, _, disposition, type, _ -> download(url, disposition, type) }
        bridge(w)
        root.addView(w, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        w.loadUrl(shownServer + path)
    }
    private fun bridge(w: WebView) {
        val only = setOf(shownServer)
        ListenService.onPress = { what, at -> runOnUiThread { page?.postMessage(JSONObject().put("media", what).put("at", at / 1000.0).toString()) } }
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) || !WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) return
        WebViewCompat.addWebMessageListener(w, "ScannerApp", only) { _, message, _, isMain, reply ->
            if (isMain) { page = reply; runCatching { asked(JSONObject(message.data ?: return@addWebMessageListener)) }.onFailure { Log.w("Page", "Couldn't do that: ${it.message}") } }
        }
        val script = assets.open("bridge.js").bufferedReader().use { it.readText() }.replace("__VERSION__", BuildConfig.VERSION_NAME).replace("__STATE__", prefs.state().toString())
        WebViewCompat.addDocumentStartJavaScript(w, script, only)
    }
    /** What the page asks of the phone. */
    private fun asked(m: JSONObject) {
        when (m.optString("do")) {
            "hello" -> {}
            "open" -> startActivity(Intent(this, FeaturesActivity::class.java))
            "media" -> ListenService.update(this, Playing(m.optString("state") == "playing", m.optString("title"), m.optString("artist"), m.optString("album")))
            "position" -> ListenService.at((m.optDouble("at", 0.0) * 1000).toLong(), (m.optDouble("of", 0.0) * 1000).toLong())
            "awake" -> if (m.optBoolean("on")) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            "share" -> startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, m.optString("text")).putExtra(Intent.EXTRA_SUBJECT, m.optString("title")), null))
            "save" -> save(m.optString("name"), m.optString("type"), m.optString("data"))
        }
    }

    // --- files ---
    private fun toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_LONG).show()
    private fun plainName(s: String) = s.substringAfterLast('/').replace(Regex("[^\\w .()-]"), "_").trimStart('.').take(120).ifBlank { "scanner-map" }
    private fun save(name: String, type: String, data: String) = Thread {
        val ok = runCatching {
            val to = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, plainName(name)); put(MediaStore.Downloads.MIME_TYPE, type.substringBefore(';').ifBlank { "application/octet-stream" }) })!!
            contentResolver.openOutputStream(to)!!.use { it.write(Base64.decode(data, Base64.DEFAULT)) }
        }.isSuccess
        runOnUiThread { toast(if (ok) "Saved in Downloads" else "The file couldn't be saved") }
    }.start()
    private fun download(url: String, disposition: String?, type: String?) {
        if (originOf(url) != shownServer) { outside(Uri.parse(url)); return }
        val name = plainName(URLUtil.guessFileName(url, disposition, type))
        runCatching {
            getSystemService(DownloadManager::class.java).enqueue(DownloadManager.Request(Uri.parse(url)).setTitle(name).setMimeType(type).setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name).apply { CookieManager.getInstance().getCookie(url)?.let { addRequestHeader("Cookie", it) } })
        }.onSuccess { toast("Saving $name in Downloads") }.onFailure { toast("The file couldn't be saved") }
    }
    private fun outside(u: Uri) {
        if (u.scheme !in setOf("http", "https", "mailto", "tel")) return
        try { startActivity(Intent(Intent.ACTION_VIEW, u)) } catch (_: ActivityNotFoundException) { toast("No app on this phone can open that") }
    }
    @Deprecated("Still the way without another library") override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        if (code == PICK) { chosen?.onReceiveValue(WebChromeClient.FileChooserParams.parseResult(result, data)); chosen = null }
    }
    override fun onRequestPermissionsResult(code: Int, asked: Array<out String>, answers: IntArray) { placeAsked?.invoke(); placeAsked = null }

    private fun troubled(why: String) {
        if (trouble != null) return
        val ui = Ui(this)
        val inside = ui.column(ui.title("Can't reach Scanner Map"), ui.text("${hostOf(shownServer)} didn't answer. It may be off, or this phone may be offline.", 16f, ui.dim), ui.text(why, 14f, ui.dim),
            ui.button("Try again") { open(wanted) }, ui.button("Use another address", main = false) { startActivity(Intent(this, WelcomeActivity::class.java)) }, gap = 14)
        inside.setPadding(ui.dp(24), ui.dp(48), ui.dp(24), ui.dp(24)); inside.setBackgroundColor(ui.ground); inside.isClickable = true
        trouble = inside
        web?.visibility = View.INVISIBLE
        root.addView(inside, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        root.postDelayed(lookAgain, LOOK_AGAIN_MS)
    }
    /** Carries on by itself once Scanner Map answers again, such as after a tunnel or while it was updating. */
    private val lookAgain = object : Runnable {
        override fun run() {
            root.removeCallbacks(this)
            if (trouble == null || !visible) return
            val server = shownServer
            Thread {
                val back = runCatching { App.http.newCall(prefs.request("/api/session").build()).execute().use { it.code < 500 } }.getOrDefault(false)
                runOnUiThread {
                    if (isDestroyed || trouble == null || server != shownServer) return@runOnUiThread
                    if (back) open(wanted) else root.postDelayed(this, LOOK_AGAIN_MS)
                }
            }.start()
        }
    }

    private inner class Site : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, r: WebResourceRequest): Boolean {
            if (originOf(r.url.toString()) == shownServer) return false
            if (r.isForMainFrame) outside(r.url)
            return true
        }
        override fun onPageStarted(view: WebView, url: String?, icon: Bitmap?) { page = null; ListenService.stop(); window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
        override fun onPageFinished(view: WebView, url: String?) {
            keepSignIn()
            // The first word has to come from the page before the app can answer it.
            view.evaluateJavascript("window.ScannerApp?.postMessage('{\"do\":\"hello\"}')", null)
        }
        override fun onReceivedError(view: WebView, r: WebResourceRequest, e: WebResourceError) { if (r.isForMainFrame) troubled(e.description.toString()) }
        override fun onReceivedHttpError(view: WebView, r: WebResourceRequest, a: WebResourceResponse) { if (r.isForMainFrame && a.statusCode >= 500) troubled("It answered with error ${a.statusCode}.") }
        override fun onRenderProcessGone(view: WebView, d: RenderProcessGoneDetail): Boolean {
            // The phone ran out of memory: start the page afresh rather than crash.
            if (view === web) { root.removeView(view); view.destroy(); web = null; open("/") }
            return true
        }
    }
    private inner class Window : WebChromeClient() {
        override fun onReceivedTitle(view: WebView, title: String?) { title?.substringAfterLast(" · ")?.takeIf { it.isNotBlank() && !it.startsWith("http") }?.let { if (it != prefs.siteName) prefs.siteName = it } }
        override fun onGeolocationPermissionsShowPrompt(origin: String, answer: GeolocationPermissions.Callback) {
            if (originOf(origin) != shownServer) { answer.invoke(origin, false, false); return }
            if (WatchService.canLocate(this@MainActivity)) { answer.invoke(origin, true, false); return }
            placeAsked = { answer.invoke(origin, WatchService.canLocate(this@MainActivity), false) }
            requestPermissions(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION), 1)
        }
        override fun onShowFileChooser(view: WebView, done: ValueCallback<Array<Uri>>, how: FileChooserParams): Boolean {
            chosen?.onReceiveValue(null); chosen = done
            // Android knows few of the file kinds Scanner Map reads, so every file can be picked.
            val pick = how.createIntent().setType("*/*").apply { removeExtra(Intent.EXTRA_MIME_TYPES) }
            return try { @Suppress("DEPRECATION") startActivityForResult(pick, PICK); true } catch (_: ActivityNotFoundException) { chosen = null; false }
        }
        override fun onShowCustomView(view: View, done: CustomViewCallback) {
            full = view; fullDone = done
            root.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            bars(false)
        }
        override fun onHideCustomView() {
            full?.let(root::removeView); full = null; fullDone?.onCustomViewHidden(); fullDone = null; bars(true)
        }
    }
    private fun bars(on: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) window.insetsController?.let { if (on) it.show(WindowInsets.Type.systemBars()) else it.hide(WindowInsets.Type.systemBars()) }
        else @Suppress("DEPRECATION") { window.decorView.systemUiVisibility = if (on) 0 else View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY }
    }

    companion object {
        const val GO = "go"
        private const val LOOK_AGAIN_MS = 5_000L
        const val RESTART = "restart"
        const val TOUR = "tour"
        const val FEATURES = "net.scannermap.app.FEATURES"
        private const val PICK = 7
        @Volatile var visible = false; private set
    }
}
