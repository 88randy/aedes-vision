package mx.aedesvision.field

import android.app.Application
import android.content.Context
import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/** Firebase, with the project that the server says. Without one, nothing here starts. */
object Push {
    private const val SAVED = "push"

    /** To `lib.rs`, while the app is open. */
    @Volatile
    private var heard: Channel? = null

    /** What the last visit saved, because Firebase can start the app when nobody opened it. */
    fun start(context: Context) {
        if (FirebaseApp.getApps(context).isNotEmpty()) return
        val saved = context.getSharedPreferences(SAVED, Context.MODE_PRIVATE)
        val options = FirebaseOptions.Builder()
        options.setProjectId(saved.getString("project", null) ?: return)
        options.setApplicationId(saved.getString("app", null) ?: return)
        options.setApiKey(saved.getString("key", null) ?: return)
        options.setGcmSenderId(saved.getString("sender", null) ?: return)
        FirebaseApp.initializeApp(context, options.build())
    }

    /** With another project than before, it changes the next time that the app starts. */
    fun listen(context: Context, args: ListenArgs) {
        heard = args.heard
        context.getSharedPreferences(SAVED, Context.MODE_PRIVATE).edit()
            .putString("project", args.projectId)
            .putString("app", args.appId)
            .putString("key", args.apiKey)
            .putString("sender", args.senderId)
            .apply()
        start(context)
        // Answers in onRegistered. Without Google services it fails, and the app asks the server as always.
        FirebaseMessaging.getInstance().register()
    }

    fun tell(what: JSObject) {
        heard?.send(what)
    }
}

class FieldApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        Push.start(this)
    }
}

class PushService : FirebaseMessagingService() {
    override fun onRegistered(installationId: String) = Push.tell(JSObject().put("id", installationId))

    override fun onMessageReceived(message: RemoteMessage) {
        val told = Notices.show(this, message.data["news"])
        Push.tell(JSObject().put("told", told))
    }
}
