package net.scannermap.app

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.BitmapFactory
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log

/** What the site's player is doing. The sound itself comes from the web view. */
data class Playing(val on: Boolean, val title: String, val artist: String, val album: String)

/** Keeps the sound going with the screen off, and puts the player on the lock screen. */
class ListenService : Service() {
    private lateinit var session: MediaSession
    private val main = Handler(Looper.getMainLooper())
    private val giveUp = Runnable { stopSelf() }
    /** Headphones pulled out: a scanner shouldn't carry on out loud. */
    private val unplugged = object : BroadcastReceiver() { override fun onReceive(c: Context, i: Intent) { press("pause", 0) } }
    private val art by lazy { BitmapFactory.decodeResource(resources, R.drawable.art) }

    override fun onBind(intent: Intent?): IBinder? = null
    override fun onCreate() {
        super.onCreate()
        running = this
        session = MediaSession(this, "Scanner Map").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = press("play", 0)
                override fun onPause() = press("pause", 0)
                override fun onSkipToNext() = press("nexttrack", 0)
                override fun onSkipToPrevious() = press("previoustrack", 0)
                override fun onStop() = press("stop", 0)
                override fun onSeekTo(pos: Long) = press("seekto", pos)
            })
            isActive = true
        }
        registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
    }
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == PRESS) intent.getStringExtra("what")?.let { press(it, 0) }
        show()
        // Stopped again before Android got round to starting it.
        if (now.title.isEmpty()) stopSelf()
        return START_NOT_STICKY
    }
    override fun onTaskRemoved(rootIntent: Intent?) = stopSelf()
    override fun onDestroy() {
        running = null
        main.removeCallbacks(giveUp)
        unregisterReceiver(unplugged)
        session.release()
        super.onDestroy()
    }

    private fun button(icon: Int, name: String, what: String) = Notification.Action.Builder(android.graphics.drawable.Icon.createWithResource(this, icon), name,
        PendingIntent.getService(this, what.hashCode(), Intent(this, ListenService::class.java).setAction(PRESS).putExtra("what", what), PendingIntent.FLAG_IMMUTABLE)).build()
    private fun show() {
        val p = now
        session.setMetadata(MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, p.title).putString(MediaMetadata.METADATA_KEY_ARTIST, p.artist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, p.album).putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, art).putLong(MediaMetadata.METADATA_KEY_DURATION, length).build())
        session.setPlaybackState(PlaybackState.Builder().setActions(PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_SKIP_TO_NEXT or
            PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_STOP or PlaybackState.ACTION_SEEK_TO)
            .setState(if (p.on) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED, position, 1f).build())
        val n = Notes.builder(this, App.LISTENING).setContentTitle(p.title).setContentText(p.artist).setSubText(p.album).setLargeIcon(art).setShowWhen(false).setOngoing(p.on)
            .setCategory(Notification.CATEGORY_TRANSPORT).setVisibility(Notification.VISIBILITY_PUBLIC).setContentIntent(Notes.opening(this, "", "listen"))
            .addAction(button(R.drawable.ic_previous, "Previous call", "previoustrack"))
            .addAction(if (p.on) button(R.drawable.ic_pause, "Pause", "pause") else button(R.drawable.ic_play, "Play", "play"))
            .addAction(button(R.drawable.ic_next, "Next call", "nexttrack"))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2)).build()
        runCatching { startForeground(NOTE, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK) }.onFailure { Log.w("Listen", "Not allowed in front: ${it.message}"); stopSelf() }
        main.removeCallbacks(giveUp)
        if (!p.on) main.postDelayed(giveUp, PAUSED_MS)
    }

    companion object {
        private const val NOTE = 11
        private const val PRESS = "press"
        private const val PAUSED_MS = 10 * 60_000L
        @Volatile private var running: ListenService? = null
        private var now = Playing(false, "", "", "")
        private var position = 0L
        private var length = 0L
        /** Sends a pressed button to the page. */
        var onPress: ((String, Long) -> Unit)? = null
        val isOn get() = running != null && now.on
        private fun press(what: String, at: Long) { onPress?.invoke(what, at) }

        fun update(c: Context, p: Playing) {
            if (p == now && running != null) return
            now = p
            if (p.title.isEmpty()) { running?.stopSelf(); return }
            running?.show() ?: if (p.on) runCatching { c.startForegroundService(Intent(c, ListenService::class.java)) }.onFailure { Log.w("Listen", "Couldn't start: ${it.message}") } else Unit
        }
        fun at(ms: Long, of: Long) { position = ms; length = of; running?.show() }
        fun stop() { now = Playing(false, "", "", ""); running?.stopSelf() }
    }
}
