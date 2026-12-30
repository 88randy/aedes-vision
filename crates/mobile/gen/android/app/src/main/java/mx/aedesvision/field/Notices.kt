package mx.aedesvision.field

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent

private const val CHANNEL = "news"
private const val NEWS_ID = 2

/** Says that something is waiting in the app. Never what it says, because anyone can see a locked screen. */
object Notices {
    /** Whether the person is looking at the app. Firebase can start the process without it. */
    @Volatile
    var isAppSeen = false

    /** Inside the app the person already sees what is new. */
    fun appIsSeen(context: Context) {
        isAppSeen = true
        manager(context).cancel(NEWS_ID)
    }

    /** Without permission, Android shows nothing. */
    fun show(context: Context, about: String?): Boolean {
        val manager = manager(context)
        if (isAppSeen || !manager.areNotificationsEnabled()) return false
        val name = context.getString(R.string.news_channel)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_DEFAULT))
        val title = if (about == "paper") R.string.news_paper else R.string.news_message
        val open = Intent(context, MainActivity::class.java)
        val notice =
            Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_notice)
                .setContentTitle(context.getString(title))
                .setContentText(context.getString(R.string.news_text))
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setAutoCancel(true)
                .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
                .build()
        manager.notify(NEWS_ID, notice)
        return true
    }

    private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)
}
