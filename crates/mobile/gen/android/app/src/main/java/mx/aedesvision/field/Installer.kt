package mx.aedesvision.field

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.os.Build
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import java.io.File

private const val ACTION = "mx.aedesvision.field.INSTALLED"

/**
 * Puts the next version over this one. Android checks that both have the same signature, and keeps the data.
 *
 * Since Android 12 an app can update itself without asking, when the system agrees. Otherwise the person confirms.
 */
class Installer(private val activity: Activity, private val isSeen: () -> Boolean) {
    fun install(file: File, ask: Boolean, done: (String?) -> Unit) {
        if (!ask && Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            done(null)
            return
        }
        val installer = activity.packageManager.packageInstaller
        // What an earlier attempt left takes as much space as the app.
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(activity.packageName)
        params.setSize(file.length())
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        try {
            val id = installer.createSession(params)
            installer.openSession(id).use { session ->
                session.openWrite("app", 0, file.length()).use { to ->
                    file.inputStream().use { it.copyTo(to) }
                    session.fsync(to)
                }
                // Copying takes a while, and the person may be back.
                if (!ask && isSeen()) {
                    session.abandon()
                    done(null)
                    return
                }
                listen(id, ask, done)
                // Android fills in the answer, so it has to be able to change it.
                val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val answer = Intent(ACTION).setPackage(activity.packageName)
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or mutable
                session.commit(PendingIntent.getBroadcast(activity, id, answer, flags).intentSender)
            }
        } catch (_: Exception) {
            done("storage")
        }
    }

    private fun listen(id: Int, ask: Boolean, done: (String?) -> Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != id) return
                val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
                if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
                    val question = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
                    // From behind, Android would ignore the question and the screen would wait forever.
                    if (ask && question != null && isSeen()) {
                        activity.startActivity(question)
                        return
                    }
                    // Nobody is looking, so it waits for the person to press the button.
                    runCatching { activity.packageManager.packageInstaller.abandonSession(id) }
                }
                runCatching { activity.unregisterReceiver(this) }
                done(problem(status))
            }
        }
        val filter = IntentFilter(ACTION)
        ContextCompat.registerReceiver(activity, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    private fun problem(status: Int): String? =
        when (status) {
            PackageInstaller.STATUS_SUCCESS,
            PackageInstaller.STATUS_PENDING_USER_ACTION,
            PackageInstaller.STATUS_FAILURE_ABORTED,
            -> null
            PackageInstaller.STATUS_FAILURE_STORAGE -> "storage"
            PackageInstaller.STATUS_FAILURE_BLOCKED -> "blocked"
            PackageInstaller.STATUS_FAILURE_CONFLICT -> "conflict"
            PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> "incompatible"
            else -> "failed"
        }
}
