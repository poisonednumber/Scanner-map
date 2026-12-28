package net.scannermap.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.security.MessageDigest

/**
 * Every Scanner Map release on GitHub carries the app, so that is where it looks for a newer one.
 * Nothing about the person or their Scanner Map is sent there.
 * Android itself refuses any app that isn't signed with the same key as this one.
 */
object Updater {
    private const val TAG = "Update"
    private const val DAY_MS = 24 * 3_600_000L
    private const val MAX_BYTES = 60L * 1024 * 1024
    data class Version(val code: Int, val name: String, val sha256: String, val minSdk: Int)
    enum class Result { NEWEST, STARTED, NEEDS_PERMISSION }

    fun parse(text: String): Version? = runCatching { JSONObject(text).let { Version(it.getInt("versionCode"), it.getString("versionName"), it.getString("sha256").lowercase(), it.optInt("minSdk")) } }.getOrNull()

    /** Quietly, once a day, while nobody is using the app: installing closes it for a moment. */
    fun daily(c: Context) {
        val p = App.prefs
        if (!p.selfUpdate || p.server.isEmpty() || System.currentTimeMillis() - p.updateCheckedAt < DAY_MS || MainActivity.visible || ListenService.isOn) return
        p.updateCheckedAt = System.currentTimeMillis()
        try {
            val v = newer() ?: return
            if (c.packageManager.canRequestPackageInstalls()) install(c, v) else tell(c, v.code, v.name)
        } catch (e: IOException) { Log.w(TAG, "No update today: ${e.message}") }
    }
    /** Asked for by hand. Never on the main thread. */
    @Throws(IOException::class) fun now(c: Context): Result {
        val v = newer() ?: return Result.NEWEST
        if (!c.packageManager.canRequestPackageInstalls()) return Result.NEEDS_PERMISSION
        App.prefs.updateByHand = true
        install(c, v)
        return Result.STARTED
    }
    /** Without the sign-in: that belongs to the person's own Scanner Map. */
    private fun get(kind: String) = App.http.newCall(Request.Builder().url("${BuildConfig.UPDATES}/ScannerMap-Android.$kind").build())
    private fun newer(): Version? = get("json").execute().use { r ->
        // The newest release came without the app.
        if (r.code == 404) return null
        if (!r.isSuccessful) throw IOException("GitHub answered ${r.code}")
        parse(r.body.string())?.takeIf { it.code > BuildConfig.VERSION_CODE && it.minSdk <= Build.VERSION.SDK_INT }
    }
    private fun install(c: Context, v: Version) {
        val file = File(c.cacheDir, "update.apk")
        try {
            val sum = MessageDigest.getInstance("SHA-256")
            get("apk").execute().use { r ->
                if (!r.isSuccessful) throw IOException("GitHub answered ${r.code}")
                file.outputStream().use { out ->
                    val from = r.body.byteStream()
                    val part = ByteArray(65_536)
                    var total = 0L
                    while (true) {
                        val n = from.read(part)
                        if (n < 0) break
                        total += n
                        if (total > MAX_BYTES) throw IOException("The download is too big")
                        sum.update(part, 0, n); out.write(part, 0, n)
                    }
                }
            }
            if (sum.digest().joinToString("") { "%02x".format(it) } != v.sha256) throw IOException("The download is damaged")
            val found = c.packageManager.getPackageArchiveInfo(file.path, 0)
            if (found?.packageName != c.packageName || found.longVersionCode <= BuildConfig.VERSION_CODE) throw IOException("That isn't a newer Scanner Map app")
            hand(c, file)
        } finally { file.delete() }
    }
    private fun hand(c: Context, file: File) {
        val installer = c.packageManager.packageInstaller
        val how = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(c.packageName); setSize(file.length())
            if (Build.VERSION.SDK_INT >= 31) setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        installer.openSession(installer.createSession(how)).use { s ->
            s.openWrite("app", 0, file.length()).use { out -> file.inputStream().use { it.copyTo(out) }; s.fsync(out) }
            // Android fills in what happened, so this one has to be changeable.
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            s.commit(PendingIntent.getBroadcast(c, 2, Intent(c, InstallReceiver::class.java), flags).intentSender)
        }
    }
    private fun tell(c: Context, code: Int, name: String) {
        if (App.prefs.updateTold == code) return
        App.prefs.updateTold = code
        note(c, "Version $name of the app is ready", "Tap to install it.", Intent(c, FeaturesActivity::class.java).putExtra(FeaturesActivity.UPDATE, true))
    }
    /** The app has just been replaced by a newer one. */
    fun done(c: Context) {
        if (!App.prefs.updateByHand) return
        App.prefs.updateByHand = false
        note(c, "The app is up to date", "Version ${BuildConfig.VERSION_NAME} is installed. Tap to open it.", Intent(c, MainActivity::class.java))
    }
    fun note(c: Context, title: String, body: String, to: Intent) = Notes.manager(c).notify("update", 1, Notes.builder(c, App.OWN).setContentTitle(title).setContentText(body).setAutoCancel(true)
        .setContentIntent(PendingIntent.getActivity(c, 3, to.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)).build())
}

class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        when (val what = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> {}
            // The first time, and on some phones every time, Android wants a tap.
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION") val ask = i.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                if (MainActivity.visible || FeaturesActivity.visible) c.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                else Updater.note(c, "An update of the app is ready", "Tap to install it.", ask)
            }
            else -> Log.w("Update", "Not installed ($what): ${i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)}")
        }
    }
}
