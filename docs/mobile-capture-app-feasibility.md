Feasibility: a Tauri capture app for iOS and Android
====================================================

Question (2026-12-08): how feasible is an application written in Rust with Tauri, running on iOS
and Android, which takes the pictures of a light setup and sends them to the capture API of the
backend (`webapi/CAPTURE_API.md`)?

**Status, 2026-12-16:** implemented as planned in `docs/configurator-app-plan.md`; see
`docs/configurator-app-notes.md` for what running it on the Android emulator showed. One claim
below was wrong: Tauri cannot pass raw bytes from the web view to a command **on Android**
(`InvokeBody::Raw` is not supported there), so pictures go as base64.

**Short answer: feasible, with two caveats that decide the design.**

1. *Camera control.* The API asks to "fix exposure, white balance and focus if the camera allows
   it". Through the web view, iOS can lock white balance but **not exposure or focus**; Android's
   web view may allow all three, depending on the device (unverified). Full control on both needs a
   small native Tauri plugin (Swift and Kotlin). The current configurator sets none of these either,
   so the web view route is at least on par with today.
2. *Not everything can be Rust.* The protocol, the HTTP client, the picture handling and even the
   UI (Yew or Leptos) can be Rust. Camera access goes through the web view (JavaScript APIs via
   `web-sys`) or a native plugin, and a few platform chores (Android's new local network
   permission, keeping the screen on) need a few lines of Kotlin/Swift or a third-party plugin.

Nothing found makes it infeasible. The largest pieces of work are moving the capture logic of the
configurator into a shared crate and testing on real phones, which no agent can do here.

* [Decisions](#decisions)
* [What was checked, and how](#what-was-checked-and-how)
* [Experiments](#experiments)
* [Findings](#findings)
* [Recommended architecture](#recommended-architecture)
* [Effort and risks](#effort-and-risks)
* [Testing on Android in the emulator](#testing-on-android-in-the-emulator)
* [Open questions for the owner](#open-questions-for-the-owner)
* [Sources](#sources)
* [Appendix: reproducing the Android experiments](#appendix-reproducing-the-android-experiments)

Decisions
---------

Taken by the owner on 2026-12-08, after the first version of this report:

1. **Both iOS and Android.** Reusing existing Rust code is preferred only where it makes the app
   simpler.
2. **The frontend is Rust, with Yew.**
3. **Raising the workspace's Rust version is acceptable**, up to the latest release.
4. **`webapi-client` may drop reqwest's default TLS or switch to rustls.**
5. **The configurator's capture logic goes into a shared crate if reusing it makes sense**,
   otherwise it stays where it is. [It does make sense](#the-capture-driver-reuse-it); the
   sections below are written with these decisions in mind.
6. **The app lives in `configurator-app/`**, at the top of the repository next to the other crates.
7. **Android is tested in the emulator** for now (setup in
   [Testing on Android in the emulator](#testing-on-android-in-the-emulator)).
8. **A free Apple account is enough during development**, re-signing every 7 days; a paid
   developer account may be discussed later.
9. **`configurator-app/` gets its own `just` recipe** and is not checked on every CI run.

What was checked, and how
-------------------------

* The sources of Tauri, wry and the official plugins (`main` on 2026-12-08; the permission and
  origin code quoted below is the same in the published `tauri` 2.13.0 and `wry` 0.58.2), and the
  WebKit camera code (`AVVideoCaptureSource.mm` on WebKit `main`, last changed 2026-11-26).
* The existing client crates (`webapi-client` with `capture`, `webapi-model`) and the
  configurator's session logic, for what can be reused.
* Builds for Android in Docker (see [Experiments](#experiments)). iOS cannot be built in a Linux
  container, and this Mac has only the command line tools, not Xcode, so nothing was built for iOS.
* Nothing ran on a phone or an emulator: Docker on this Mac has no KVM for the Android emulator,
  and the iOS simulator has no camera.

Experiments
-----------

All in Docker on this Mac (Apple Silicon, Docker Desktop 29.10.1), with Rust 1.100.1 (`rust:1-trixie`).
The repository was mounted read-only; everything else lived in a scratch directory. Android
builds ran in a `linux/amd64` container (the NDK and `aapt2` exist only for x86-64 Linux hosts)
with JDK 21, Android command line tools 13114758, platform `android-37.0`, build tools 37.0.0, NDK
29.0.13846066 (the version Tauri's CLI installs) and `@tauri-apps/cli` 2.13.0.

The probe app (`capture-probe`): a Tauri 2.13.0 app whose Rust side depends on `webapi-client`
(feature `capture`) and `webapi-model` by path, with two commands: `list_sessions` (through
`CaptureClient`) and `prepare_picture`, which takes a picture as raw IPC bytes, scales it to 1920
pixels on the long edge with the `image` crate and returns a JPEG. Its page shows the camera with
`getUserMedia`, prints `track.getCapabilities()`, tries to lock exposure, white balance and focus,
and sends a frame to `prepare_picture`.

| # | Experiment | Result |
|---|---|---|
| A | Build `webapi-client` (`capture`) for `aarch64-linux-android` as it is | **Fails**: `openssl-sys` finds no OpenSSL (reqwest's default `native-tls`) |
| B | Same, adding `openssl` with feature `vendored` | Fails: OpenSSL's build calls `aarch64-linux-android-ranlib`, which the NDK doesn't have. **Passes** with `RANLIB_aarch64_linux_android` set to the NDK's `llvm-ranlib` |
| C | `tauri android init`, add the `CAMERA` and `ACCESS_LOCAL_NETWORK` permissions, `tauri android build --debug --apk --target aarch64` | Fails the same way as B with Tauri's own environment. **Passes** with `RANLIB_aarch64_linux_android` set: a 219 MB debug APK (unstripped), target SDK 37, the three permissions, `arm64-v8a`, OpenSSL 3.6.3 linked statically |
| D1 | A scratch copy of `webapi-client` with `reqwest` `default-features = false` | **Passes**, no TLS crate in the tree |
| D2 | The same with reqwest's `rustls-tls` | **Passes** (rustls 0.21, ring 0.17) |
| E | `cargo check --target aarch64-apple-ios` of `webapi-client` (`capture`) | **Passes** |
| F | Same for the probe app | Fails: `objc2-exception-helper`, a dependency of Tauri, compiles C and needs `xcrun` and the iOS SDK, i.e. Xcode. Expected; an iOS build has to happen on a Mac with Xcode |

What this shows: the shared crates and a Tauri app using them build for Android today, with one
environment variable or a one-line change to `webapi-client`'s reqwest features, and the Rust side
type-checks for iOS. It does **not** show that anything works at run time: the APK was neither
installed nor run, since there is no phone or emulator here. Gradle printed a file watcher error
under x86 emulation ("Couldn't poll for events"), which did not affect the build.

Findings
--------

### Tauri on mobile

* Tauri 2 supports iOS and Android as stable targets. Current releases: `tauri` 2.13.0 (2026-11-28),
  `wry` 0.58.2, CLI 2.13.0.
* **Toolchain:** `tauri` 2.13 and `wry` 0.58 need **Rust 1.92**; official plugins need 1.94
  (`tauri-plugin-http`) to 1.95 (`tauri-plugin-barcode-scanner` 2.5.3). The workspace pins Rust
  1.90.0 in CI and the dockerfiles. Either the app lives in its own Cargo workspace with its own
  toolchain file (and uses `webapi-client`/`webapi-model` by path), or the pin is raised first
  (chosen, decision 3).
* The app is a Rust library (`staticlib`/`cdylib`) loaded by a generated Xcode or Gradle project.
  Generated Android projects target SDK 37 and use Gradle 9.9.2 with the Android Gradle plugin
  9.5.2; JDK 21 worked.
* **iOS builds need a Mac with full Xcode** and an Apple ID. With a free account the app on a
  personal iPhone must be re-signed every 7 days; a paid developer account (yearly fee) removes that
  and allows TestFlight. Android APKs can be sideloaded.

### Camera through the web view (getUserMedia)

* **Permissions are wired up by Tauri.** On Android, wry's `RustWebChromeClient.onPermissionRequest`
  turns a web view request for the camera into the runtime `CAMERA` permission prompt; the app has
  to add `<uses-permission android:name="android.permission.CAMERA"/>` to the generated manifest.
  On iOS, wry implements `requestMediaCapturePermissionForOrigin` (grants by default) and sets
  `allowsInlineMediaPlayback`; the app needs `NSCameraUsageDescription` in `Info.plist`.
* **Secure context.** `getUserMedia` needs one. Android serves the app from
  `http://tauri.localhost`, which Chromium treats as trustworthy (`*.localhost`). iOS serves it from
  `tauri://localhost`. WebKit used to expose `getUserMedia` only to HTTP(S) pages; WebKit bug
  220184 (fixed in 2021) opened it to app content, at first for custom schemes with the host
  `localhost`, which is what Tauri uses. Expected to work, but to be confirmed on the iPhone.
* **Camera controls on iOS (WebKit).** The WebKit source shows support for `whiteBalanceMode`
  (`manual` maps to `AVCaptureWhiteBalanceModeLocked`), `torch` and `zoom`, and reports a
  `focusDistance` capability. There is **no `exposureMode` and no `focusMode`**: exposure and focus
  stay automatic.
* **Camera controls on Android (Chromium web view).** Chromium implements `exposureMode`,
  `focusMode`, `whiteBalanceMode` and more through the Image Capture extensions to
  `MediaStreamTrack`, but whether they work inside the *Android System WebView* and with a given
  camera was not confirmed by any source; it must be tried on the device
  (`track.getCapabilities()` tells).
* **How much it matters.** The configurator sets only the buffer size and format of its camera
  (`configurator/src/camera.rs`) and locks nothing, so the web view is not behind it. Detection
  compares the off and on picture of one light, taken moments apart, in which only that light
  differs, so automatic settings should usually be workable; that is reasoning, not a measurement.
  Locking is still better, especially exposure in a dark room.
* **Resolution.** A frame grabbed from a video track has the size of the stream, which depends on
  the device and web view; 1920×1080 is commonly offered. The API recommends about 1920 pixels on
  the long edge, so that is enough.
* **Fresh frames.** The API requires a picture taken after the lights were set plus a settle time.
  With a `<video>` element the app must wait for frames presented after that moment
  (`requestVideoFrameCallback`, or simply drop a few frames), as the configurator does with its
  `Freshness` check. Feasible, but the timing must be measured on the phones.
* **Getting pixels out.** Draw the frame on a canvas, encode it (`canvas.toBlob`, JPEG), and either
  upload from JavaScript or pass the bytes to Rust. Tauri 2 IPC accepts raw binary bodies
  (`tauri::ipc::Request` / `InvokeBody::Raw`), so no base64 is needed.

### Camera through a native plugin

* Tauri mobile plugins are written in Swift (iOS) and Kotlin (Android) with a Rust facade. The
  official `barcode-scanner` plugin is a working model: AVFoundation on iOS and CameraX on Android,
  with the native preview placed behind a transparent web view ("windowed" mode), in about 500 lines
  of Swift and 600 of Kotlin.
* A capture plugin following that model can lock exposure, white balance and focus
  (`AVCaptureDevice` lock modes; CameraX with `Camera2Interop` for AE/AWB lock and manual focus),
  read frame timestamps, and deliver full-quality pictures.
* This is the only way to get full camera control on iOS.

### Network

* **Do the HTTP in Rust.** `webapi-client` (reqwest) runs in the app's Rust core. That avoids CORS
  and mixed-content questions in the web view, reuses the client the configurator uses (timeouts,
  error classification), and keeps the protocol logic in Rust.
* **TLS dependency.** `webapi-client` uses reqwest 0.11 with its default features, i.e.
  `native-tls`. On iOS that is Apple's Security framework; on **Android it is OpenSSL**, which the
  NDK does not provide, so the build fails (experiment A). Two ways out, both tried:
  * the app adds `openssl` with `vendored` for Android and the build sets
    `RANLIB_aarch64_linux_android` (experiments B, C); this compiles OpenSSL from source (B took
    about 4 minutes in all, as a debug build under emulation);
  * `webapi-client` uses reqwest with `default-features = false` (the API is plain HTTP) or with
    `rustls-tls`, which keeps HTTPS possible for when authentication arrives (D1, D2). This is the
    cleaner fix, but it changes an existing crate, which the configurator uses too. **Chosen
    (decision 4): `rustls-tls`**, so that native clients can still use HTTPS if the backend gets
    authentication behind TLS; plain `default-features = false` would make HTTPS URLs fail.
* **Cleartext HTTP.** The backend is plain HTTP. Tauri's Android template allows cleartext only in
  debug builds (`usesCleartextTraffic`), and iOS App Transport Security restricts `URLSession`.
  Both rules apply to the platform's HTTP stacks; a Rust client opening its own sockets is not
  subject to them (Android documents the flag as not covering direct socket use). If HTTP is done in
  the web view instead, both must be relaxed for the backend.
* **Local network permission, iOS.** Since iOS 14, connections to the local network (any API,
  sockets included) trigger a one-time prompt; the app needs `NSLocalNetworkUsageDescription`.
* **Local network permission, Android 17.** Apps targeting SDK 37, as Tauri's template does, are
  blocked from local network addresses by default and must declare and *request at runtime*
  `ACCESS_LOCAL_NETWORK`, raw sockets included. Tauri core does not request it; a few lines of a
  Kotlin plugin (or a lower target SDK, which only postpones the problem) are needed.

### Other platform chores

* **Keeping the screen on.** A 500-light view takes minutes. Neither Tauri nor its official plugins
  keep the screen awake. Options: the Screen Wake Lock API in the web view (support inside
  WKWebView and Android WebView to be checked), a community plugin, or a few native lines
  (`isIdleTimerDisabled`, `FLAG_KEEP_SCREEN_ON`).
* **Backgrounding.** Both systems take the camera away from an app in the background. The protocol
  already copes: the client reads the status, retakes the light, and asks the user to confirm the
  camera position, as the configurator does after reopening the camera.

### Reusing the existing code

* `webapi-model` and `webapi-client` (feature `capture`) can be used as they are, apart from the
  TLS point above.
* Reviewing and rejecting detections (`detections/`, `reference/raw/`, `reject/`, `restore/`) has
  no client yet; the roadmap puts it in the phone app. Drawing marks on the reference picture is
  straightforward in a web view.

### The capture driver: reuse it

The configurator's capture logic (`configurator/src/session.rs`,
`session/{setup,steps,requests}.rs` and the `Backend` trait in `api.rs`: about 1,300 lines, plus
2,300 lines of tests in `session/tests.rs`) is the part of a client that is hard to get right: it
carries out the rules of "Writing a client" in `CAPTURE_API.md`. It verifies after a `start` whose
answer was lost whether the new attempt exists, retakes a light whose off picture is too old,
unknown, or from before the camera was reopened or the user was asked something, counts light
failures per light across retakes, waits out an unreachable backend, asks the user after repeated
409s, 500s or 503s, notices a camera that delivers another picture size, and releases the lights on
the way out. A new app would need every one of these rules, and the tests that pin them down
already exist. Rewriting it would be more work and more risk than moving it, so **extract it**.

What ties it to the terminal today, and what it would become:

| Now | In a shared crate |
|---|---|
| `Ui` (`say`, `warn`, progress bar) with English sentences | An event sink: structured events (view started, step progress with counts, light skipped, outage, view summary, …) that each frontend words itself |
| `Rig::read_line`, `ask`, `confirm` ("Press Return … or Ctrl-C to stop", about 20 call sites) | A prompt interface: "this problem needs the user: continue or stop", plus the one real choice (try a light again or skip it) as a typed answer |
| `Rig::preview` (show the camera until Return) | "Let the user aim the camera; resolve when they confirm" |
| `Rig::open_camera`, `take_picture(not_before)` | Unchanged in meaning: the camera trait |
| `Interrupt` (Ctrl-C through a `tokio::sync::watch`) | A cancellation handle; the app's Stop button sets it |
| Hints naming CLI flags and keys (`--session`, `--redo`, `apply --session`, Ctrl-C; about 25 lines) | Data in events (session ID, views to redo); the configurator turns them into flags, the app into buttons |
| `finish`: writes the CSV to `-o`, backs up the old file, applies | The crate ends at "result available"; saving and applying stay with each frontend (`apply` with its retry could stay shared) |
| `Options` (kind, light count, session, redo, settle, debug images, server, output, apply) | The same without `output`/`apply` |

It uses `tokio` (time, `select!`, `watch`), which is fine: in the app it runs in Tauri's native
Rust core, which has a tokio runtime, not in the Yew/wasm frontend. Moving it is a refactoring of
working, tested code: the configurator keeps its behaviour and text, its tests move with the
driver (assertions on printed messages become assertions on events), and `just ci` must stay
green. A reasonable name is `capture-driver` (`rustmas-capture-driver`), depending on
`webapi-client` with `capture` and `webapi-model`, with no OpenCV and no terminal.

Recommended architecture
------------------------

```
┌──────────────────────────── Tauri app ────────────────────────────┐
│ Web view: Yew frontend (Rust → wasm)                              │
│   screens: server, sessions, views, aim, capture, result, review  │
│   camera: getUserMedia preview + frame grab via web-sys           │
│           (stage 3, if needed: native plugin, Swift/Kotlin)       │
│        ▲ events (progress, prompts,          │ commands (start,   │
│        │ "picture needed")                   ▼ answers, pictures) │
│ Native Rust core                                                  │
│   capture-driver (extracted from the configurator)                │
│   camera trait impl: asks the web view for a frame over IPC       │
│   webapi-client (capture, rustls) + webapi-model                  │
└────────────────────────────────┬──────────────────────────────────┘
                                 │ HTTP on the local network
                      rustmas-webapi on the Raspberry Pi
```

**Where things run.** The driver runs in the native core, because it needs tokio and a real HTTP
client; the Yew frontend is a view of its state. Tauri carries the traffic both ways: the core
emits events (progress, a question for the user, "a picture taken after the lights were set is
needed"), the frontend invokes commands (start a capture, answer, here is the picture as raw bytes).
The core's camera implementation turns `take_picture(not_before)` into such a request and waits
for the bytes. Since the request reaches the web view only after the lights were set, the frontend
waits the settle time and then takes a frame presented after that. With a native camera plugin
later, the same camera trait calls the plugin directly and the web view only shows the UI.

**The camera from Yew.** `web-sys` 0.3.107 binds `getUserMedia`, `MediaStreamTrack`,
`HTMLVideoElement`, canvases and `toBlob`, which is enough for the preview and grabbing frames.
It has no fields for `exposureMode`, `whiteBalanceMode`, `focusMode` or `torch` in its constraint
types, no `requestVideoFrameCallback`, and `getCapabilities` and `ImageCapture` only behind
`--cfg=web_sys_unstable_apis`. These few calls are written by hand: a small `#[wasm_bindgen]`
extern block or `js_sys::Reflect` on a plain object. That stays Rust, with a handful of lines of
JavaScript-facing declarations. (Whether WKWebView implements `ImageCapture` was not checked; the
plan does not depend on it.)

**Workspace.** With the Rust version raised (decision 3), the app can be part of the workspace:
`configurator-app/` (the Tauri crate) and, for example, `configurator-app/ui/` (the Yew crate, built with
`trunk` like `webui`). Things to plan for:

* Tauri 2.13 needs Rust 1.92, `tauri-plugin-barcode-scanner` 1.95 (only relevant as a model). The
  pin lives in CI, the dockerfiles and `nix/packages.nix` (`rust-overlay`); all must move together.
* Building the Tauri crate for the host needs the Linux web view libraries (WebKitGTK 4.1 and
  friends) on Linux. As decided, it is not part of every CI run: the `clippy` and `test` recipes,
  which use `--workspace`, get `--exclude` for the app's crates (as `test` already does for
  `rustmas-webui` and `rustmas-visualizer`), and a separate recipe lints, tests and builds the app
  by hand. Formatting (`fmt-check`) needs no build and can keep covering it.
* The Yew crate is wasm only, like `webui`.
* Mobile builds (`tauri android build`, `tauri ios build`) stay outside `just ci`: Android needs the
  SDK and NDK, iOS a Mac with Xcode.

**Stages**, so that the risky parts are tried on real phones first:

1. **Probe** (Android in the emulator first, then the owner's iPhone): a minimal Yew + Tauri app that shows the camera, prints its
   capabilities, tries the locks, grabs a frame, and lists sessions on the backend. It answers the
   open device questions: camera access from `tauri://localhost` on iOS, which locks Android's web
   view honours, frame timing, the local network prompts.
2. **Shared driver**: extract `capture-driver` from the configurator (configurator unchanged in
   behaviour, `just ci` green), switch `webapi-client` to `rustls-tls`, raise the Rust pin.
3. **The app**: server address, session list, the views with aiming, capture with progress and
   prompts, result and `apply`, then reviewing and rejecting detections.
4. **Native camera plugin** only if the probe or real captures show that automatic exposure or
   focus hurts detection, or that frame timing is unreliable: Swift and Kotlin, modelled on
   `barcode-scanner`, behind the same camera trait.

Effort and risks
----------------

Rough estimates for one experienced developer, not measured:

| Piece | Effort | Risk |
|---|---|---|
| App skeleton, builds for both platforms, signing on the owner's iPhone | 1–2 days | Low; needs Xcode |
| Probe on real phones (camera, permissions, timing, network) | 1–2 days | This is where surprises would show |
| Capture driver shared with the configurator (refactor of `session*`, keeping its tests) | 3–5 days | Medium: changes working, tested code |
| Raising the Rust pin (CI, dockerfiles, Nix) and `rustls-tls` in `webapi-client` | 1 day | Low; check the Docker images and the Nix build afterwards |
| Core ↔ frontend bridge: events, commands, camera requests over IPC | 2–3 days | Low to medium: timing of picture requests |
| Yew UI: server, sessions, views, aiming, capture, result, apply | 4–7 days | Low |
| Reviewing and rejecting detections on the reference picture | 2–3 days | Low |
| Native capture plugin (Swift + Kotlin, preview behind the web view) | 4–8 days | Medium: camera APIs differ per device |
| Android local network permission, keeping the screen on | 1 day | Low |

Main risks:

* **iOS exposure and focus cannot be locked from the web view.** Mitigation: try it (the
  configurator never locked them), and keep the native plugin as the fallback.
* **Behaviour varies by device** (Android camera HALs, web view versions). Only testing on the
  actual phones settles it; nothing here could run on a phone.
* **iOS is the owner's main target, and Tauri's iOS side is the less travelled one**: plugin
  development there means Swift in Xcode, and iOS builds need a Mac with Xcode.
* **CI needs web view libraries** once the Tauri crate is a workspace member built for the host,
  or a separate recipe for it.

Testing on Android in the emulator
---------------------------------

The emulator cannot run in Docker on a Mac (no KVM in Docker Desktop), so it and the Android build
run on the Mac itself. Installed on 2026-12-08 (Apple Silicon, macOS 27.2.1, 16 GiB), with the
owner's go-ahead; the owner accepted the SDK licences:

| What | Version | Where |
|---|---|---|
| JDK 21 (Homebrew `openjdk@21`, keg-only) | 21.0.13 | `/opt/homebrew/opt/openjdk@21`. Homebrew's `openjdk` 27 is too new: Gradle 9.9, which Tauri's Android project uses, runs on Java up to 26 |
| Android SDK command line tools (cask `android-commandlinetools`) | 15859902 | SDK root `/opt/homebrew/share/android-commandlinetools`; `sdkmanager`, `avdmanager` in `/opt/homebrew/bin` |
| Platform tools, emulator | 37.0.3, 37.3.10 | in the SDK root |
| Platform `android-37.0`, build tools | 2, 37.0.0 | in the SDK root |
| NDK | 29.0.13846066 | in the SDK root |
| System image `android-37.0;google_apis;arm64-v8a` | 8 | in the SDK root |
| AVD `rustmas-api37` | Pixel 7, 4 GB RAM, back camera `virtualscene`, front `emulated` | `~/.android/avd/rustmas-api37.avd` |
| Rust targets | `aarch64-linux-android`, `wasm32-unknown-unknown` | rustup |
| Tauri CLI, `trunk` | 2.13.0, 0.22.2 | `cargo install` (`cargo tauri`, `trunk`) |

The emulator booted: API level 37, `arm64-v8a`, Android System WebView 145.0.7632.218, with the
camera features present. `sdkmanager` warns that it is deprecated in favour of the new `android`
CLI; it still works.

Environment for builds and the emulator:

```sh
export JAVA_HOME=/opt/homebrew/opt/openjdk@21
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
export NDK_HOME=$ANDROID_HOME/ndk/29.0.13846066
export PATH=$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH
emulator -avd rustmas-api37 -no-snapshot-save &   # then: cargo tauri android dev
```

What the emulator can and cannot test:

* **Camera:** the back camera of an AVD can be `emulated` (a moving test pattern), `virtualscene`
  (a rendered room, in which pictures can be placed), or the Mac's own camera (`webcam0`). The
  first two exercise permissions, `getUserMedia`, `getCapabilities`, frame grabbing and the whole
  upload flow without touching the Mac's camera. The Mac's camera is only used with the owner's say,
  as with the configurator. No emulated camera says anything about real exposure behaviour or real
  lights.
* **Network:** the emulator reaches the Mac as `10.0.2.2`, so a backend started on the Mac with
  `lights: []` is at `http://10.0.2.2:8081/`. That address is in a private range, so Android 17's
  local network permission is exercised too (on an `android-37` image).
* **Not covered:** camera locks on real hardware, timing on a real phone, anything iOS (the iOS
  simulator has no camera; iOS needs Xcode and the iPhone).

Open questions for the owner
----------------------------

None at the moment.

Sources
-------

* Tauri, wry and the official plugins: <https://github.com/tauri-apps/tauri>,
  <https://github.com/tauri-apps/wry>, <https://github.com/tauri-apps/plugins-workspace>; in
  particular `wry/src/android/kotlin/RustWebChromeClient.kt`,
  `wry/src/wkwebview/class/wry_web_view_ui_delegate.rs`, `wry/src/wkwebview/mod.rs`,
  `tauri/crates/tauri-cli/templates/mobile/android/`, `plugins/barcode-scanner/`.
* Published versions and minimum Rust versions: crates.io and npm, 2026-12-08.
* WebKit camera code:
  <https://github.com/WebKit/WebKit/blob/main/Source/WebCore/platform/mediastream/cocoa/AVVideoCaptureSource.mm>.
* [WebKit Features in Safari 18.4](https://webkit.org/blog/16574/webkit-features-in-safari-18-4/)
  (a fix to `whiteBalanceMode` settings).
* [MediaStream Image Capture](https://www.w3.org/TR/image-capture/) (`exposureMode`, `focusMode`,
  `whiteBalanceMode`).
* [Android local network permission](https://developer.android.com/privacy-and-security/local-network-permission)
  (enforced for apps targeting API 37).
* [Tauri discussion: camera permissions on Android](https://github.com/orgs/tauri-apps/discussions/12732).
* [WebKit bug 220184](https://bugs.webkit.org/show_bug.cgi?id=220184): `getUserMedia` for
  WKWebView content loaded from the app or a custom scheme.

Appendix: reproducing the Android experiments
---------------------------------------------

The scratch files are not kept, so here are the ones that matter. The repository is mounted at
`/rustmas` (read-only), the probe app at `/exp/app`.

`Dockerfile` of the toolchain image (`docker build -t rustmas-tauri-android .`):

```dockerfile
FROM --platform=linux/amd64 rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
      openjdk-21-jdk-headless unzip nodejs npm perl make file \
    && rm -rf /var/lib/apt/lists/*
ENV ANDROID_HOME=/opt/android-sdk
RUN mkdir -p $ANDROID_HOME/cmdline-tools && cd /tmp \
    && curl -fsSLo clt.zip https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip \
    && unzip -q clt.zip && mv cmdline-tools $ANDROID_HOME/cmdline-tools/latest && rm clt.zip
ENV PATH=$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$PATH
RUN yes | sdkmanager --licenses >/dev/null \
    && sdkmanager --install "platform-tools" "platforms;android-37.0" "build-tools;37.0.0" "ndk;29.0.13846066" >/dev/null
ENV NDK_HOME=$ANDROID_HOME/ndk/29.0.13846066
RUN rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
RUN npm install -g @tauri-apps/cli@2.13.0
```

`app/src-tauri/Cargo.toml`:

```toml
[package]
name = "capture-probe"
version = "0.1.0"
edition = "2024"

[lib]
name = "capture_probe_lib"
crate-type = ["staticlib", "cdylib", "rlib"]

[build-dependencies]
tauri-build = { version = "=2.8.0", features = [] }

[dependencies]
tauri = { version = "=2.13.0", features = [] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
url = "2"
image = { version = "0.25", default-features = false, features = ["jpeg", "png"] }
rustmas-webapi-client = { path = "/rustmas/webapi-client", features = ["capture"] }
webapi-model = { path = "/rustmas/webapi-model" }

# The client enables reqwest's default TLS (native-tls), which is OpenSSL on Android.
[target.'cfg(target_os = "android")'.dependencies]
openssl = { version = "0.10", features = ["vendored"] }
```

`app/src-tauri/src/lib.rs`:

```rust
use std::io::Cursor;

use rustmas_webapi_client::capture::CaptureClient;

/// Lists the capture sessions of a backend, through the client the configurator uses.
#[tauri::command]
async fn list_sessions(server: String) -> Result<String, String> {
    let url = server.parse().map_err(|e| format!("{e}"))?;
    let client = CaptureClient::new(url).map_err(|e| e.to_string())?;
    let list = client.list_sessions().await.map_err(|e| e.to_string())?;
    serde_json::to_string(&list).map_err(|e| e.to_string())
}

/// Takes a picture as raw bytes from the webview, scales it to at most 1920 pixels on the long
/// edge and encodes it as JPEG, as the API recommends.
#[tauri::command]
fn prepare_picture(request: tauri::ipc::Request<'_>) -> Result<tauri::ipc::Response, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected raw bytes".into());
    };
    let picture = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let picture = if picture.width().max(picture.height()) > 1920 {
        picture.resize(1920, 1920, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let mut jpeg = Cursor::new(Vec::new());
    picture
        .to_rgb8()
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(jpeg.into_inner()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![list_sessions, prepare_picture])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

`app/src-tauri/tauri.conf.json`:

```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "capture-probe",
  "version": "0.1.0",
  "identifier": "io.rustmas.captureprobe",
  "build": { "frontendDist": "../dist" },
  "app": {
    "withGlobalTauri": true,
    "windows": [{ "title": "capture-probe" }],
    "security": { "csp": null }
  },
  "bundle": { "active": true, "icon": ["icons/icon.png"] }
}
```

`app/src-tauri/capabilities/default.json`:

```json
{
  "identifier": "default",
  "windows": ["main"],
  "permissions": ["core:default"]
}
```

`app/dist/index.html`:

```html
<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"></head>
<body>
<video id="v" autoplay playsinline muted style="width:100%"></video>
<input id="server" value="http://192.168.1.10:8081/"><button id="list">List sessions</button>
<button id="shot">Take picture</button><pre id="out"></pre>
<script>
const { invoke } = window.__TAURI__.core;
const out = document.getElementById('out');
let track;
navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment', width: { ideal: 1920 } } })
  .then(stream => {
    document.getElementById('v').srcObject = stream;
    track = stream.getVideoTracks()[0];
    out.textContent = JSON.stringify(track.getCapabilities(), null, 1);
    // Lock what the platform allows.
    return track.applyConstraints({ advanced: [{ exposureMode: 'manual', whiteBalanceMode: 'manual', focusMode: 'manual' }] });
  })
  .then(() => { out.textContent += '\nsettings: ' + JSON.stringify(track.getSettings()); })
  .catch(e => { out.textContent += '\n' + e; });
document.getElementById('list').onclick = async () => {
  try { out.textContent = await invoke('list_sessions', { server: document.getElementById('server').value }); }
  catch (e) { out.textContent = 'error: ' + e; }
};
document.getElementById('shot').onclick = async () => {
  const v = document.getElementById('v');
  const c = new OffscreenCanvas(v.videoWidth, v.videoHeight);
  c.getContext('2d').drawImage(v, 0, 0);
  const blob = await c.convertToBlob({ type: 'image/png' });
  const jpeg = await invoke('prepare_picture', new Uint8Array(await blob.arrayBuffer()));
  out.textContent = 'JPEG of ' + jpeg.byteLength + ' bytes';
};
</script>
</body></html>
```

Also `src-tauri/build.rs` (`tauri_build::build()`), `src-tauri/src/main.rs` (calls
`capture_probe_lib::run()`), a 512×512 `src-tauri/icons/icon.png`, and a `package.json` with
`@tauri-apps/cli` 2.13.0 as a dev dependency (the globally installed npm CLI refuses to run:
"could not find the Node CLI entry script").

Build, in the image, from `/exp/app`:

```sh
npm install
npx tauri android init --ci
# add to src-tauri/gen/android/app/src/main/AndroidManifest.xml, after INTERNET:
#   <uses-permission android:name="android.permission.CAMERA" />
#   <uses-permission android:name="android.permission.ACCESS_LOCAL_NETWORK" />
export RANLIB_aarch64_linux_android=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib
npx tauri android build --debug --apk --target aarch64 --ci
```

The image is built for `linux/amd64`, which Docker on Apple Silicon runs under emulation. Mount the
repository read-only: `docker run --rm -v "$PWD":/rustmas:ro -v <scratch>:/exp rustmas-tauri-android ...`.
