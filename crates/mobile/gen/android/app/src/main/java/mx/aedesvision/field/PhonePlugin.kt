package mx.aedesvision.field

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import android.location.LocationRequest
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.content.pm.PackageInfoCompat
import androidx.core.location.LocationManagerCompat
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** How long a visit waits for the position. Being indoors never blocks the work. */
private const val LOCATE_LIMIT_MS = 15_000L

@InvokeArg
class RouteArgs {
    var ask = false
    lateinit var positions: Channel
}

@InvokeArg
class PlaceArgs {
    var latitude = 0.0
    var longitude = 0.0
}

@InvokeArg
class InstallArgs {
    lateinit var path: String
    /** Whether the person is looking and can answer. */
    var ask = false
}

@InvokeArg
class NoticeArgs {
    lateinit var about: String
}

@InvokeArg
class ListenArgs {
    lateinit var projectId: String
    lateinit var appId: String
    lateinit var apiKey: String
    lateinit var senderId: String
    lateinit var heard: Channel
}

/** What only Android can do. The other side is `phone.rs`. */
@TauriPlugin(
    permissions = [
        Permission(
            strings = [Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION],
            alias = "location",
        ),
        Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications"),
    ],
)
class PhonePlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun secret(invoke: Invoke) {
        try {
            invoke.resolve(JSObject().put("key", Secret.read(activity)))
        } catch (error: Exception) {
            invoke.reject("storage", error)
        }
    }

    @Command
    fun locate(invoke: Invoke) {
        if (hasLocation(activity)) locateAllowed(invoke) else requestPermissionForAlias("location", invoke, "locateAllowed")
    }

    @PermissionCallback
    fun locateAllowed(invoke: Invoke) {
        val found = { location: Location? ->
            invoke.resolve(JSObject().put("location", location?.toJson()))
        }
        val manager = activity.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        val provider = provider(activity, manager)
        if (provider == null) {
            found(null)
            return
        }
        // Whoever answers first wins: the position, or the time limit.
        val cancel = CancellationSignal()
        val clock = Handler(Looper.getMainLooper())
        var answered = false
        val answer = { location: Location? ->
            if (!answered) {
                answered = true
                clock.removeCallbacksAndMessages(null)
                found(location)
            }
        }
        clock.postDelayed({
            answer(null)
            cancel.cancel()
        }, LOCATE_LIMIT_MS)
        try {
            val executor = ContextCompat.getMainExecutor(activity)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                // The usual quality may be off by a street, and the visit would look far from its point.
                val best = LocationRequest.Builder(0).setQuality(LocationRequest.QUALITY_HIGH_ACCURACY).build()
                manager.getCurrentLocation(provider, best, cancel, executor) { answer(it) }
            } else {
                LocationManagerCompat.getCurrentLocation(manager, provider, cancel, executor) { answer(it) }
            }
        } catch (_: SecurityException) {
            answer(null)
        }
    }

    @Command
    fun startRoute(invoke: Invoke) {
        val asks = invoke.parseArgs(RouteArgs::class.java).ask
        when {
            !asks -> routeAllowed(invoke)
            hasLocation(activity) -> routeAllowed(invoke)
            else -> requestPermissionForAlias("location", invoke, "routeAllowed")
        }
    }

    @PermissionCallback
    fun routeAllowed(invoke: Invoke) {
        val manager = activity.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        if (provider(activity, manager) == null) {
            invoke.reject("no_location")
            return
        }
        RouteService.next = invoke.parseArgs(RouteArgs::class.java).positions
        try {
            ContextCompat.startForegroundService(activity, Intent(activity, RouteService::class.java))
            invoke.resolve()
        } catch (error: Exception) {
            invoke.reject("no_location", error)
        }
    }

    @Command
    fun stopRoute(invoke: Invoke) {
        activity.stopService(Intent(activity, RouteService::class.java))
        invoke.resolve()
    }

    /** Before Android 13 nobody asks. */
    @Command
    fun allowNotices(invoke: Invoke) {
        val asks = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
        if (asks && getPermissionState("notifications") != PermissionState.GRANTED) {
            requestPermissionForAlias("notifications", invoke, "noticesAnswered")
        } else {
            invoke.resolve()
        }
    }

    @PermissionCallback
    fun noticesAnswered(invoke: Invoke) = invoke.resolve()

    @Command
    fun tell(invoke: Invoke) {
        Notices.show(activity, invoke.parseArgs(NoticeArgs::class.java).about)
        invoke.resolve()
    }

    @Command
    fun listen(invoke: Invoke) {
        Push.listen(activity, invoke.parseArgs(ListenArgs::class.java))
        invoke.resolve()
    }

    @Command
    fun directions(invoke: Invoke) {
        val place = invoke.parseArgs(PlaceArgs::class.java)
        val at = "${place.latitude},${place.longitude}"
        try {
            activity.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("geo:$at?q=$at")))
            invoke.resolve()
        } catch (error: Exception) {
            invoke.reject("no_maps", error)
        }
    }

    /** The version of this app, and whether downloading the next one may cost money. */
    @Command
    fun status(invoke: Invoke) {
        val info = activity.packageManager.getPackageInfo(activity.packageName, 0)
        val network = activity.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        invoke.resolve(
            JSObject()
                .put("name", info.versionName ?: "")
                .put("code", PackageInfoCompat.getLongVersionCode(info))
                .put("metered", network.isActiveNetworkMetered),
        )
    }

    private var untilLeft: Invoke? = null

    /** Answers when the person leaves the app. */
    @Command
    fun left(invoke: Invoke) {
        untilLeft = invoke
    }

    init {
        Notices.appIsSeen(activity)
    }

    override fun onResume(activity: AppCompatActivity) = Notices.appIsSeen(activity)

    override fun onStop(activity: AppCompatActivity) {
        Notices.isAppSeen = false
        untilLeft?.resolve()
        untilLeft = null
    }

    /** Ends with the problem, or with nothing when the person said no. When it works, Android closes the app. */
    @Command
    fun install(invoke: Invoke) {
        val args = invoke.parseArgs(InstallArgs::class.java)
        Thread { Installer(activity) { Notices.isAppSeen }.install(File(args.path), args.ask) { invoke.resolve(JSObject().put("problem", it)) } }.start()
    }
}

private fun allows(context: Context, permission: String) =
    ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

/** An approximate position is better than none, so the person may choose only that. */
private fun hasLocation(context: Context) = allows(context, Manifest.permission.ACCESS_COARSE_LOCATION)

/** The best source of positions that is on and allowed. */
fun provider(context: Context, manager: LocationManager): String? {
    if (!hasLocation(context)) return null
    val sources = mutableListOf(LocationManager.NETWORK_PROVIDER)
    if (allows(context, Manifest.permission.ACCESS_FINE_LOCATION)) sources.add(0, LocationManager.GPS_PROVIDER)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) sources.add(0, LocationManager.FUSED_PROVIDER)
    return sources.firstOrNull { manager.allProviders.contains(it) && manager.isProviderEnabled(it) }
}

fun Location.toJson(): JSObject =
    JSObject()
        .put("latitude", latitude)
        .put("longitude", longitude)
        .put("accuracy_m", if (hasAccuracy()) accuracy.toDouble() else null as Any?)

/** The key of the database. Only this phone can open it, with a key that never leaves the Keystore. */
private object Secret {
    private const val STORE = "AndroidKeyStore"
    private const val NAME = "database"
    private const val TAG_BITS = 128
    private const val IV_BYTES = 12

    fun read(context: Context): String {
        val saved = context.getSharedPreferences("secret", Context.MODE_PRIVATE)
        val sealed = saved.getString(NAME, null)
        if (sealed == null) {
            // A new key would leave the records of the old one closed for good.
            check(!File(context.dataDir, "field.db").exists()) { "the key is gone" }
            return create(context)
        }
        val bytes = Base64.decode(sealed, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, checkNotNull(existing()) { "the key is gone" }, GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES))
        return encode(cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES))
    }

    private fun create(context: Context): String {
        val key = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, master())
        val sealed = encode(cipher.iv + cipher.doFinal(key))
        val saved = context.getSharedPreferences("secret", Context.MODE_PRIVATE)
        check(saved.edit().putString(NAME, sealed).commit()) { "the key was not saved" }
        return encode(key)
    }

    private fun existing() = KeyStore.getInstance(STORE).apply { load(null) }.getKey(NAME, null) as? SecretKey

    private fun master(): SecretKey {
        existing()?.let { return it }
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val spec = KeyGenParameterSpec.Builder(NAME, purposes)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).apply { init(spec) }.generateKey()
    }

    private fun encode(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)
}
