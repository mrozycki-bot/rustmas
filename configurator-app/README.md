# Configurator app

A phone app (iOS and Android, [Tauri 2](https://tauri.app) with a [Yew](https://yew.rs) UI) which
captures the positions of the lights with the phone's camera. It does what `rustmas-configurator
capture`, `capture2d`, `apply` and `sessions` do, plus **reviewing** detections (rejecting wrong
ones on the reference picture). Plan and reasons: [docs/configurator-app-plan.md](../docs/configurator-app-plan.md),
decisions and findings of the implementation:
[docs/configurator-app-notes.md](../docs/configurator-app-notes.md), background:
[docs/mobile-capture-app-feasibility.md](../docs/mobile-capture-app-feasibility.md).

It is the client of the [capture API](../webapi/CAPTURE_API.md): the backend has to be reachable
from the phone (you type its address; there is no discovery). Nothing here is authenticated.

## Layout

This directory is **its own Cargo workspace** (own `Cargo.lock` and `rust-toolchain.toml`), excluded
from the one at the root: Tauri needs a newer Rust than the root's pin, and its dependencies must
not end up in the lock file which the Docker and Nix builds depend on. The shared crates
(`capture-driver`, `webapi-client`, `webapi-model`) are used by path. It is not part of `just ci`.

| Path | Role |
|---|---|
| `app/` | `rustmas-configurator-app`: the native core. The HTTP client, the capture driver (on a thread of its own), settings, the commands of the web view. `tauri.conf.json`, `Info.ios.plist`, and the generated, committed projects `gen/android` and `gen/apple`. |
| `ui/` | `rustmas-configurator-app-ui`: the screens (Yew, built by `trunk`). The camera (`getUserMedia`, locks, frame grabs) is Rust in `src/camera.rs`. Code which touches the browser is only built for `wasm32`; the rest (wording, picture size, state of the capture screen) is tested on the host. The picture with marks and which light a tap hits are in the crate `capture-review`, shared with the web UI. |
| `bridge/` | The messages between the two: settings, the requests of a capture, the outcome. |
| `plugin/` | `tauri-plugin-rustmas-device`: asking for the Android 17 local network permission, keeping the screen on, locking the orientation. Kotlin (`android/`) and Swift (`ios/`) behind a Rust facade. |

How a capture works: the UI starts it with `capture_start` and a channel. The driver in the core
runs the protocol; whenever it needs the camera or the person it sends a request over the channel
(open the camera, take a picture, aim, ask), and the UI answers with `capture_reply` or, for a
picture, `capture_picture` (a base64 JPEG: Tauri cannot pass raw bytes to a command on Android).
`take_picture` asks the web view for the first frame presented *after* the request, so the clocks of
the two sides are never compared.

## Setting up

* The Rust of `rust-toolchain.toml` (rustup installs it) with the targets listed there, and
  `cargo install trunk tauri-cli --version '^2'` (tested with trunk 0.22 and tauri-cli 2.13).
* **Android:** JDK 21 (`JAVA_HOME`; newer ones do not work with the Gradle of the template),
  the Android SDK with platform 37, build tools and NDK 29 (`ANDROID_HOME`, `NDK_HOME`), and an
  emulator image or a phone with USB debugging. The emulator reaches the Mac at `10.0.2.2`, so a
  backend on the Mac is at `http://10.0.2.2:8081/` (start it with `lights: []`).
* **iOS:** Xcode, CocoaPods (`brew install cocoapods xcodegen`; run the tools with
  `LANG=en_US.UTF-8`), and for a real iPhone an Apple ID added in Xcode. Set your team in
  `tauri.conf.json` under `bundle.iOS.developmentTeam` (the bundle identifier is
  `io.rustmas.configurator`; with a free account you may need your own, as identifiers are
  unique per team). With a free account the app has to be installed again every 7 days.

## Commands

From the root of the repository (`just --list`):

```
just app           # fmt, clippy (host and wasm32), tests, trunk build
just app-android   # clippy for Android, then an APK: configurator-app/app/gen/android/app/build/outputs/apk/universal/debug/
just app-ios       # a build for the iOS simulator
```

Running on the emulator, with a backend on the Mac:

```
adb install -r configurator-app/app/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb shell am start -n io.rustmas.configurator/.MainActivity
```

On a phone, build with `cargo tauri android build` or `cargo tauri ios build` (`--debug` for a
debug build) from this directory, or open `app/gen/apple/*.xcodeproj` in Xcode. `cargo tauri
android dev` and `cargo tauri ios dev` use `trunk serve` on port 1420.

`cargo check` of the core needs `ui/dist` to exist (`mkdir -p ui/dist`, which the recipes do).

## Two cameras

The first screen has **Use the native camera**, and both are always built in, so a poor result with
one can be tried again with the other without a new build:

* **Web view camera** (default): `getUserMedia`, in `ui/src/camera.rs`. Works everywhere; locks what
  the web view offers.
* **Native camera**: `plugin/` talks to Camera2 (`NativeCamera.kt`) or AVFoundation
  (`NativeCamera.swift`). The preview is a native view *behind* the web view (which is made
  see-through while capturing), exposure, white balance and focus are locked after 1.5 s of
  settling and the capture screen says which locks were verified, frames are asked for by time
  (the first one exposed after the request; on Android through the sensor timestamp when it is
  comparable, otherwise three frames are let go by), and the JPEG is made upright and at most 1920
  pixels on the long side. The core (`app/src/rig.rs`, trait `NativeCamera`) calls it instead of
  asking the web view, so the driver and everything else are the same for both.

## Using it

1. **Server:** the address of the backend, and how long to wait after setting the lights before a
   picture is taken (raise it if the pictures lag behind). The phone asks for the local network
   permission.
2. **Captures:** start a 3D or a 2D capture, with a name if you like, or resume one; choose views
   to redo; open the result; release the lights of a capture; delete one (no undo). Archived and imported captures are only in
   the web UI, as is renaming.
3. **Capture:** point the phone at the lights as asked and tap Start; keep it still. The phone
   stays awake and keeps its orientation during a view. Stop releases the lights. If the camera
   stops (the app went to the background), the capture asks you to confirm the position again.
4. **Result:** what was found per view, and *Apply*, which makes the positions the active ones.
   *Mark the trunk* (3D, also for captures made earlier) puts the trunk in the middle instead of the
   point halfway between the outermost lights: tap it in one picture from the front or back and in
   one from the right or left, then apply.
5. **Review:** every light is a ring on the reference picture (green found, red not found,
   crossed rejected); pinch and drag to zoom and pan, tap a green ring to reject that detection
   (a reflection, something which moved) or a crossed one to take it back.

## Known limits

* Exposure and white balance may stay automatic: what can be locked depends on the web view and
  the phone (the capture screen says what was locked). The emulator's camera locks focus only.
* iOS: not run on a real iPhone by an agent. Locking the orientation there is not effective (see
  the notes); the driver notices a change of picture size and asks you to fix it.
* The capture needs the screen on and the app in the front; the camera is lost in the background.
* Moving the active points by numbers (`rustmas-configurator center`), saving the CSV on the phone, finding the backend on the network, several
  light configurations and authentication are not part of the app.
