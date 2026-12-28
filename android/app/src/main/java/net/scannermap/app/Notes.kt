package net.scannermap.app

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Color

/** Notifications people see. Their text comes from the radio, so it's only ever shown as text. */
object Notes {
    private const val AMBER = 0xFFF5A524.toInt()
    fun manager(c: Context): NotificationManager = c.getSystemService(NotificationManager::class.java)
    fun opening(c: Context, path: String, tag: String = path): PendingIntent = PendingIntent.getActivity(
        c, tag.hashCode(), Intent(c, MainActivity::class.java).setAction("open:$tag").putExtra(MainActivity.GO, path).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    fun builder(c: Context, channel: String): Notification.Builder = Notification.Builder(c, channel).setSmallIcon(R.drawable.ic_pin).setColor(AMBER)

    /** One incident is one notification, whichever ways it was noticed; `again` lets it sound a second time. */
    fun show(c: Context, channel: String, title: String, body: String, path: String, tag: String, serious: Boolean = false, again: Boolean = false) {
        manager(c).notify(tag, 1, builder(c, channel).setContentTitle(title).setContentText(body).setStyle(Notification.BigTextStyle().bigText(body))
            .setContentIntent(opening(c, path, tag)).setAutoCancel(true).setOnlyAlertOnce(!again).setCategory(Notification.CATEGORY_EVENT).setShowWhen(true)
            .apply { if (serious) setColor(Color.rgb(220, 43, 47)) }.build())
    }
    fun near(c: Context, h: Hit) {
        val i = h.incident
        val about = if (i.rough) "About " else ""
        show(c, App.NEAR, "${i.type} near you", "$about${distanceText(h.away, App.usesMiles)} ${h.side}${if (i.place.isBlank()) "" else " · ${i.place}"}",
            "/incidents/${i.id}", "incident-${i.id}", serious = i.priority == 1, again = true)
    }
}
