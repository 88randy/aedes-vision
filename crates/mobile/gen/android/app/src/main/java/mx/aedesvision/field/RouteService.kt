package mx.aedesvision.field

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.os.SystemClock
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject

private const val NOTICE = "route"
private const val NOTICE_ID = 1

/** Enough to follow a route on foot or by motorcycle without draining the battery. */
private const val EVERY_MS = 30_000L
private const val EVERY_M = 15f

/** Records the route while the workday is open. The person always sees it in the notifications. */
class RouteService : Service(), LocationListener {
    private val manager by lazy { getSystemService(Context.LOCATION_SERVICE) as LocationManager }

    /** Where the positions go: to the encrypted storage, never to a log. */
    private var positions: Channel? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        positions = next
        val type =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION else 0
        ServiceCompat.startForeground(this, NOTICE_ID, notice(), type)
        try {
            val provider = provider(this, manager)
            if (provider == null) stopSelf()
            else manager.requestLocationUpdates(provider, EVERY_MS, EVERY_M, this, mainLooper)
        } catch (_: SecurityException) {
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        manager.removeUpdates(this)
        positions?.send(JSObject().put("stopped", true))
        super.onDestroy()
    }

    override fun onLocationChanged(location: Location) {
        positions?.send(location.toJson().put("at", System.currentTimeMillis() - ageMs(location)))
    }

    /** Both times in the clock of the phone, which may differ from the one of the satellites. */
    private fun ageMs(location: Location) =
        (SystemClock.elapsedRealtimeNanos() - location.elapsedRealtimeNanos) / 1_000_000

    // Older versions of Android call these and fail when they are missing.
    override fun onProviderEnabled(provider: String) = Unit

    override fun onProviderDisabled(provider: String) = Unit

    @Deprecated("Only called before Android 10")
    override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) = Unit

    private fun notice() =
        NotificationCompat.Builder(this, channel())
            .setSmallIcon(R.drawable.ic_route)
            .setContentTitle(getString(R.string.route_title))
            .setContentText(getString(R.string.route_text))
            .setOngoing(true)
            .setContentIntent(
                PendingIntent.getActivity(
                    this,
                    0,
                    Intent(this, MainActivity::class.java),
                    PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            .build()

    private fun channel(): String {
        val channel = NotificationChannel(NOTICE, getString(R.string.route_title), NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        return NOTICE
    }

    companion object {
        /** For the service that is about to start. */
        @Volatile
        var next: Channel? = null
    }
}
