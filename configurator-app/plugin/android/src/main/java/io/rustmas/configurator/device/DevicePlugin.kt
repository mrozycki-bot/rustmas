package io.rustmas.configurator.device

import android.Manifest
import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Build
import android.view.WindowManager
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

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
        Permission(strings = ["android.permission.ACCESS_LOCAL_NETWORK"], alias = "localNetwork")
    ]
)
class DevicePlugin(private val activity: Activity) : Plugin(activity) {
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
