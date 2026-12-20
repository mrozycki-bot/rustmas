package io.rustmas.configurator.device

import android.Manifest
import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Build
import android.view.WindowManager
import android.webkit.WebView
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

internal fun isPolish(activity: Activity): Boolean {
    val locales = activity.resources.configuration.locales
    for (i in 0 until locales.size()) {
        when (locales.get(i).language.lowercase()) {
            "pl" -> return true
            "en" -> return false
        }
    }
    return false
}

@InvokeArg
class OnOff {
    var on: Boolean = false
}

/**
 * Functions which the web view cannot do. The Rust side of the app calls them.
 *
 * Android 17 blocks apps which target SDK 37 from the local network (the backend of the lights
 * is there) until they have the ACCESS_LOCAL_NETWORK permission, which is asked for at runtime.
 */
@TauriPlugin(
    permissions = [
        Permission(strings = ["android.permission.ACCESS_LOCAL_NETWORK"], alias = "localNetwork"),
        Permission(strings = [Manifest.permission.CAMERA], alias = "camera")
    ]
)
class DevicePlugin(private val activity: Activity) : Plugin(activity) {
    private var webView: WebView? = null
    private var camera: NativeCamera? = null
    private val cameraThread = java.util.concurrent.Executors.newSingleThreadExecutor()

    override fun load(webView: WebView) {
        this.webView = webView
    }

    override fun onPause() {
        // The system takes the camera from an app in the background.
        camera?.close()
        camera = null
    }

    private fun nativeCamera(): NativeCamera {
        val existing = camera
        if (existing != null) return existing
        val created = NativeCamera(activity) { webView }
        camera = created
        return created
    }

    @Command
    fun cameraOpen(invoke: Invoke) {
        if (activity.checkSelfPermission(Manifest.permission.CAMERA) ==
            PackageManager.PERMISSION_GRANTED) {
            openCamera(invoke)
        } else {
            requestPermissionForAlias("camera", invoke, "cameraPermissionResult")
        }
    }

    @PermissionCallback
    fun cameraPermissionResult(invoke: Invoke) {
        if (activity.checkSelfPermission(Manifest.permission.CAMERA) ==
            PackageManager.PERMISSION_GRANTED) {
            openCamera(invoke)
        } else {
            val message = if (isPolish(activity)) {
                "Brak uprawnień do aparatu. Zezwól tej aplikacji na dostęp do aparatu w " +
                    "ustawieniach telefonu (Ustawienia, Aplikacje, Konfigurator Rustmas, " +
                    "Uprawnienia), a następnie spróbuj ponownie"
            } else {
                "The camera is not allowed. Allow the camera for this app in the settings of the " +
                    "phone (Settings, Apps, Rustmas Configurator, Permissions), then try again"
            }
            invoke.reject(message)
        }
    }

    private fun openCamera(invoke: Invoke) {
        // Blocks until the camera has settled, which the main thread must not.
        cameraThread.execute {
            try {
                val opened = nativeCamera().open()
                val result = JSObject()
                result.put("width", opened.width)
                result.put("height", opened.height)
                result.put("name", opened.name)
                result.put("locked", org.json.JSONArray(opened.locked))
                result.put("automatic", org.json.JSONArray(opened.automatic))
                invoke.resolve(result)
            } catch (e: Exception) {
                camera?.close()
                val fallback = if (isPolish(activity)) {
                    "nie udało się otworzyć aparatu"
                } else {
                    "the camera could not be opened"
                }
                invoke.reject(e.message ?: fallback)
            }
        }
    }

    @Command
    fun cameraTakePicture(invoke: Invoke) {
        cameraThread.execute {
            try {
                val shot = nativeCamera().take()
                val result = JSObject()
                result.put("data", shot.data)
                result.put("width", shot.width)
                result.put("height", shot.height)
                invoke.resolve(result)
            } catch (e: Exception) {
                val fallback = if (isPolish(activity)) "brak zdjęcia" else "no picture"
                invoke.reject(e.message ?: fallback)
            }
        }
    }

    @Command
    fun preferredLanguages(invoke: Invoke) {
        val locales = activity.resources.configuration.locales
        val tags = org.json.JSONArray()
        for (i in 0 until locales.size()) {
            tags.put(locales.get(i).toLanguageTag())
        }
        val result = JSObject()
        result.put("languages", tags)
        invoke.resolve(result)
    }

    @Command
    fun cameraClose(invoke: Invoke) {
        // Not on the thread which may be waiting for a frame: closing ends that wait.
        Thread {
            camera?.close()
            camera = null
            invoke.resolve()
        }.start()
    }

    private fun hasLocalNetwork(): Boolean {
        // Earlier systems have no such permission, and don't need one.
        if (Build.VERSION.SDK_INT < 37) return true
        return activity.checkSelfPermission("android.permission.ACCESS_LOCAL_NETWORK") ==
            PackageManager.PERMISSION_GRANTED
    }

    @Command
    fun requestLocalNetwork(invoke: Invoke) {
        if (hasLocalNetwork()) {
            answer(invoke, true)
        } else {
            requestPermissionForAlias("localNetwork", invoke, "localNetworkResult")
        }
    }

    @PermissionCallback
    fun localNetworkResult(invoke: Invoke) {
        answer(invoke, hasLocalNetwork())
    }

    private fun answer(invoke: Invoke, granted: Boolean) {
        val result = JSObject()
        result.put("granted", granted)
        invoke.resolve(result)
    }

    @Command
    fun keepScreenOn(invoke: Invoke) {
        val args = invoke.parseArgs(OnOff::class.java)
        activity.runOnUiThread {
            if (args.on) {
                activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
            invoke.resolve()
        }
    }

    @Command
    fun lockOrientation(invoke: Invoke) {
        val args = invoke.parseArgs(OnOff::class.java)
        activity.runOnUiThread {
            activity.requestedOrientation = if (args.on) {
                ActivityInfo.SCREEN_ORIENTATION_LOCKED
            } else {
                ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            }
            invoke.resolve()
        }
    }
}
