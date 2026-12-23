# Plan: the configurator app for iOS and Android

Written 2026-12-08 for implementation agents and the owner. Background, the reasons behind the
choices, and the experiments are in [mobile-capture-app-feasibility.md](mobile-capture-app-feasibility.md);
this plan does not repeat them.

## 1. Goal and scope

A phone app which captures light positions through the capture API (`webapi/CAPTURE_API.md`): it
connects to the backend, creates or resumes a session, has the user aim the phone for each view,
takes and uploads the pictures, shows the result, applies it, and lets the user review and reject
wrong detections. It does what `rustmas-configurator capture`/`capture2d`, `apply` and `sessions`
do, plus reviewing, which the configurator will never get.

Out of scope for now: centring the points (`POST /points/center/`, the configurator keeps it; since
2026-12-23 the trunk can be marked in the pictures instead),
saving the result CSV on the phone, discovering the backend on the network (the user types its
address), several light configurations, authentication. None of these may be made harder.

## 2. Decisions

From the owner (2026-12-08), see the feasibility report:

| Topic | Decision |
|---|---|
| Platforms | iOS and Android, with Tauri 2. |
| Frontend | Rust, with Yew. |
| Location | `configurator-app/` at the top of the repository, next to the other crates. |
| CI | Not checked on every CI run; it has its own `just` recipe. |
| Rust version | May be raised, up to the latest release (1.100.1 on 2026-12-08). |
| TLS | `webapi-client` drops reqwest's default TLS or uses rustls. |
| Capture logic | Extracted from the configurator into a shared crate, since reusing it makes sense. |
| Testing | Android in the emulator (`rustmas-api37`, installed); iOS on the owner's iPhone. |
| Apple account | Free account during development (re-signing every 7 days). |

Confirmed by the owner on 2026-12-08, after the first version of this plan:

| Topic | Decision |
|---|---|
| Workspace | `configurator-app/` is its **own Cargo workspace** (own `Cargo.lock` and `rust-toolchain.toml`), excluded from the main one, using the shared crates by path. |
| Main Rust pin | Stays at 1.90.0; this work does not raise it. |
| Identity | Bundle identifier `io.rustmas.configurator`, product name "Rustmas Configurator". |
| Branch | `feature/configurator-app`, created from `feature/nix-support` (`837ef29`). |
| Xcode | The owner is installing it, so WP-G can start once WP-D works. |

## 3. Facts checked while planning

- Tauri 2.13.0 needs Rust 1.92. The main workspace pins 1.90.0 in `.github/workflows/rust.yml`,
  `docker/backend.dockerfile`, `docker/frontend.dockerfile` and `nix/packages.nix`.
- The main `Cargo.lock` has `wasm-bindgen` 0.2.93, which `docker/frontend.dockerfile` (`wasm-bindgen-cli
  0.2.93`) and the Nix web UI package must match. A shared lock file with Tauri's dependency tree
  is likely to force a newer `wasm-bindgen` (Tauri's dependencies have `wasm32` branches), and
  `nix/packages.nix` vendors **every** crate of the lock file. Both are reasons for decision 1.
  Not verified by building; moot with the separate workspace.
- `web-sys` 0.3.70 (in the main lock file) and 0.3.107 (latest) bind `getUserMedia`,
  `MediaStreamTrack`, `HTMLVideoElement`, canvases and `toBlob`. Neither has `exposureMode`,
  `whiteBalanceMode`, `focusMode` or `torch` in the constraint types, nor
  `requestVideoFrameCallback`; `getCapabilities` and `ImageCapture` need
  `--cfg=web_sys_unstable_apis`. These are reached through `js_sys::Reflect` or a hand-written
  `#[wasm_bindgen]` extern block.
- `webapi-client` (`capture`) has no methods yet for `reject/`, `restore/`, `reference/raw/` and
  `result/` (JSON). `webapi-model` has the types (`CaptureLightsRequest`, `CaptureResult`).
- `webapi` and `light-client` use reqwest with default features too, with OpenSSL/LibreSSL in
  Docker. Only `webapi-client` changes; the backend keeps its TLS.
- The configurator's capture logic: `configurator/src/session.rs` and `session/{setup,steps,requests}.rs`
  (about 1,300 lines), the `Backend` trait and `CaptureClient` impl in `api.rs`, `Interrupt` in
  `console.rs`. It reports through `Ui` at 41 `say`/`warn` call sites, asks through `ask`/`confirm`
  at about 20, and names CLI flags in about 25 lines. `session/tests.rs` has 57 tests with a fake
  backend (`FakeBackend`) and camera (`FakeRig`) in simulated time; only one test reads printed
  messages. Some tests use `commands::{center, delete_session}` and `output::tests::TestDir`.
- Tauri 2 IPC: commands can take raw bytes (`tauri::ipc::Request`, `InvokeBody::Raw`); the probe
  of the feasibility report built with such a command, but nothing ran. Request headers
  (`invoke(cmd, bytes, { headers })`) and `tauri::ipc::Channel<T>` for ordered messages to the
  frontend are taken from Tauri's API, not tried yet; WP-C and WP-D confirm them.
- The emulator reaches the Mac as `10.0.2.2`. Its WebView is 145.0.7632.218, API level 37.

## 4. Design

### 4.1 Repository layout

```
capture-driver/                  rustmas-capture-driver   (main workspace member)
configurator/                    uses capture-driver; CLI, OpenCV camera, terminal
configurator-app/                own workspace (decision 1)
  Cargo.toml  Cargo.lock  rust-toolchain.toml  README.md
  app/                           rustmas-configurator-app: the Tauri crate (native core)
    tauri.conf.json  build.rs  capabilities/  icons/  Info.ios.plist
    gen/android/  gen/apple/     generated by `tauri android|ios init`, committed
  ui/                            rustmas-configurator-app-ui: Yew, built by trunk
    index.html  Trunk.toml  style.css
  bridge/                        rustmas-configurator-app-bridge: messages between core and UI
  plugin/                        tauri-plugin-rustmas-device: Rust + android/ (Kotlin) + ios/ (Swift)
```

The root `Cargo.toml` gets `exclude = ["configurator-app"]`. `just fmt-check` at the root does not
see the app; its own recipe formats it.

### 4.2 `capture-driver`

The configurator's `Capture` with its helpers, independent of the terminal and of OpenCV. It keeps
the behaviour exactly; only the edges change.

```rust
pub trait Backend { /* moved from configurator/src/api.rs, with the CaptureClient impl */ }

pub trait Rig {
    /// Opens (or reopens) the camera and checks that it delivers pictures.
    async fn open_camera(&mut self) -> Result<CameraInfo, String>;
    /// A picture which the camera has delivered after `not_before`.
    async fn take_picture(&mut self, not_before: Instant) -> Result<Shot, String>;
    /// Lets the user aim the camera for `view`; resolves when they confirm.
    async fn aim(&mut self, request: Aim) -> Result<(), String>;
    /// Puts a problem to the user. Stopping is done through `Cancel`, not through an answer.
    async fn ask(&mut self, question: Question) -> Answer;
    /// Tells the user what is happening.
    fn report(&mut self, event: Event);
}

pub enum Question { Confirm(Problem), RetryOrSkip { problem: Problem, index: usize } }
pub enum Answer { Continue, Skip }
pub struct Cancel { /* tokio::sync::watch, from console::Interrupt without the Ctrl-C handler */ }
// `Capture::run` returns the session ID once every view is captured and the lights are released,
// or `Stop::{Interrupted, Failed}` as now.
```

- **`Event`** replaces `Ui::say`/`warn` and the progress bar: one variant per kind of message
  (session created/resumed, created although the answer was lost, no physical endpoints, view
  already complete, unfinished view redone, view started, progress with done/total/found, detection,
  light skipped, retaking a light and why (`Spoiled`), outage begun/continuing/over, view summary
  with skipped lights and "less than half found", lights released, could not release, camera
  description, warnings). Each carries data, not sentences: session ID, views, counts, and for
  errors the HTTP status (if any) and the client's explanation as a string, not the
  `CaptureClientError` itself. `Event::level()` tells information from warning.
- **`Problem`** covers what `confirm`/`ask` put to the user today (lights cannot be set, another
  session holds the lights, the backend keeps failing, the camera cannot be opened, a view was lost
  or the camera changed, the started view keeps being replaced, an upload keeps failing), with the
  error and the view.
- **`Options`** loses `output` and `apply`. The driver ends when the views are captured and the
  lights released; it does not fetch or save the result. `finish` (CSV, backup, apply) moves to the
  configurator. Applying with its retry is offered by the driver as a function, since both
  frontends need it.
- Hints with CLI flags (`--session`, `--redo`, Ctrl-C) leave the driver; the configurator words
  events and problems exactly as it does now, so its output does not change. `set_parting_words`
  becomes an event ("session known / forgotten") that the configurator turns into parting words.
- **Two layers in one crate.** The types that cross to a UI (`Event`, `Problem`, `Question`,
  `Answer`, `Aim`, `CameraInfo`, the options) live in a module that needs only `serde` and
  `webapi-model`, with `Serialize`/`Deserialize`. The driver itself (`tokio` time/sync/macros,
  `webapi-client`) is behind a default feature `runtime`. The configurator and the app's core use
  the default; the Yew UI uses `default-features = false`, so nothing of tokio or reqwest is built
  for wasm.
- Tests: `session/tests.rs` moves along. `FakeRig` implements the new trait: `aim` replaces
  `preview`, `ask` replaces `read_line`. The test reading messages asserts on events instead. Tests
  that need `commands::center`, `delete_session` or `TestDir` stay in the configurator.

### 4.3 The app's native core (`configurator-app/app`)

- **State**: the server URL and the settle time in a JSON file in the app data directory (no store
  plugin). At most one capture runs; it is a tokio task holding the driver.
- **Commands** (all `async`, errors as strings with the client's explanation):
  `settings_get`, `settings_set`, `sessions_list`, `session_status`, `session_delete`,
  `session_release`, `session_result`, `session_apply`, `view_detections`, `view_reference_raw`
  (returns bytes), `view_reject`, `view_restore`, `capture_start(options, channel)`,
  `capture_reply(request_id, reply)`, `capture_picture` (raw JPEG bytes; `request-id`, `width`,
  `height` in headers), `capture_cancel`.
- **`AppRig`**, the app's `Rig`: `report` sends `Event`s over the `Channel` given to
  `capture_start`. `open_camera`, `aim`, `ask` and `take_picture` send a request with a fresh
  ID and wait on a `oneshot` for `capture_reply`/`capture_picture`; `Cancel` ends the wait.
  `take_picture(not_before)` first sleeps until `not_before` and only then asks the web view,
  which returns the first frame *presented after the request arrived*: the two clocks are never
  compared. The core checks the JPEG's size from its header against the headers.
- **HTTP** stays in the core (`CaptureClient`), also for pictures shown in the UI: the reference
  picture is fetched as bytes and handed over, so the web view never loads `http://` content
  (mixed content, ATS).

### 4.4 The UI (`configurator-app/ui`, Yew 0.21 like `webui`)

Screens, as a state machine in the root component (no router needed):

1. **Server**: address field (stored), "Connect" lists the sessions; errors in words.
2. **Sessions**: list (state, kind, lights, completed views, size); actions: new 3D/2D (light
   count 1–21845, debug images), resume (choose views to redo), review, apply, release, delete
   (with confirmation; there is no undo).
3. **Capture**: the camera preview fills the screen. Aim step: which side ("from the right: 90°
   counterclockwise from the front"), the lights are gray, a "Start" button. Running: light i of N,
   found so far, the last detection, warnings, a "Stop" button. Problems as a modal with
   Continue (and Skip light where offered); Stop cancels. Warn clearly when the backend has no
   physical endpoints.
4. **Result**: per view detected/skipped/rejected, the computed positions or the 422 message,
   "Apply" with the outcome (`no_animation`, `reloaded`, `turned_off` and why).
5. **Review**: the raw reference picture of a view with a ring per light (green found, red not
   found, a distinct mark for rejected, none for skipped, as the backend's marked pictures do), pan and zoom, tap to reject or restore (sent with the `attempt`),
   409 handled by reloading.

Camera code (`ui/src/camera.rs`), all Rust:

- `getUserMedia` with `facingMode: environment` and an ideal width of 1920; `getCapabilities` and
  `applyConstraints({advanced: [{exposureMode, whiteBalanceMode, focusMode: 'manual'}]})` through
  `Reflect`, applying only what the capabilities list; the result is shown on the capture screen.
- Frame grab: wait for a frame presented after the request (`requestVideoFrameCallback` through
  `Reflect`; fallback: wait for two `timeupdate`/animation frames), draw it on a canvas scaled to at
  most 1920 pixels on the long edge, `toBlob("image/jpeg", 0.92)`, send the bytes with
  `capture_picture`.
- Orientation: the picture size must stay the same for a whole attempt. The plugin locks the
  screen orientation from "Start" to the end of the view; the driver's check for another picture
  size stays the safety net.

Interop (`ui/src/tauri.rs`): `invoke` and `Channel` from `window.__TAURI__.core`
(`app.withGlobalTauri`), through a `#[wasm_bindgen]` extern block. Messages between UI and core:
the driver's UI types (4.2) plus the app's own (settings, requests with their IDs, replies) in a
fourth crate, `configurator-app/bridge` (`serde`, `webapi-model`, the driver without `runtime`),
used by both the core and the UI. In the UI crate, code using `web-sys` is gated on
`target_arch = "wasm32"`, so that its pure logic builds and is tested on the host.

### 4.5 The device plugin (`tauri-plugin-rustmas-device`)

Small, created with `cargo tauri plugin new --android --ios`:

| Function | Android (Kotlin) | iOS (Swift) |
|---|---|---|
| Local network permission | Request `ACCESS_LOCAL_NETWORK` at runtime (Android 17, target SDK 37) | Nothing to request; `NSLocalNetworkUsageDescription` in `Info.ios.plist`, the system asks on first use |
| Keep the screen on | `FLAG_KEEP_SCREEN_ON` on the activity window | `UIApplication.shared.isIdleTimerDisabled` |
| Lock orientation | `requestedOrientation` of the activity | `supportedInterfaceOrientations` via the view controller (iOS 16+: `requestGeometryUpdate`) |

Manifest/Info.plist: `CAMERA` and `ACCESS_LOCAL_NETWORK` in the generated Android manifest;
`NSCameraUsageDescription` and `NSLocalNetworkUsageDescription` for iOS (check that Tauri merges
`Info.ios.plist`; otherwise edit the generated project, which is committed).

### 4.6 Checks

A recipe `just app` (name to taste) in the root `justfile`, not part of `ci`:

- `cargo fmt --check`, clippy for the host (core, plugin, bridge), for `wasm32-unknown-unknown` (UI)
  and for `aarch64-linux-android` (core, plugin; needs `NDK_HOME` and the NDK's `CC`/`AR`/`RANLIB`
  for `ring`), tests for the host, `trunk build` of the UI.
- `cargo tauri android build --debug --apk --target aarch64` when `ANDROID_HOME` is set.
- Unit tests where logic lives: the bridge (`AppRig` against a fake web view side, in simulated
  time), the UI's pure logic on the host (state transitions, scaling, ring geometry, rejection set
  handling).
- `RUSTFLAGS=-Dwarnings`, as in the rest of the repository.

## 5. Work packages

Each package ends with its checks passing and an adversarial review, as with the capture work.
WP-A and WP-B change the main workspace and end with `just ci` passing (and
`just skip_configurator=true ci`). Work in the emulator needs the environment from the feasibility
report (`JAVA_HOME`, `ANDROID_HOME`, `NDK_HOME`) and a backend on the Mac with `lights: []`.

Order: WP-A and WP-B are independent of each other. WP-C needs WP-A (no OpenSSL on Android). WP-D
follows WP-C. WP-E needs WP-B and WP-D (the bridge crate takes the driver's UI types from WP-B).
WP-F needs WP-A and WP-C, best after WP-E. WP-G can start once WP-D works, if Xcode is installed;
its "done" needs WP-E and WP-F. WP-H comes last. WP-I only if needed. WP-A and WP-B both touch the
main `Cargo.lock`, so not in parallel.

### WP-A: `webapi-client` for phones

- reqwest with `default-features = false, features = ["json", "rustls-tls"]`.
- New methods: `reject_lights`, `restore_lights` (with optional attempt), `reference_raw` (bytes
  and content type), `result` (JSON). Tests in the style of `webapi-client/src/capture/tests.rs`.
- Check that `webui` and `visualizer` (wasm) still build, and that the configurator still runs
  against the backend (its tests; a short run with the fake camera).
- Done when: `just ci` passes; `cargo tree -p rustmas-webapi-client --features capture` has no
  `native-tls`/`openssl`.

### WP-B: extract `capture-driver`

- New crate as in 4.2; move the code and its tests; the configurator becomes a frontend of it
  (`Studio` implements the new `Rig`; console wording of events and problems moves into the
  configurator and stays word for word).
- Done when: `just ci` passes with the moved tests; the configurator's output is unchanged
  (compare a fake-camera run against the backend before and after, as text); CLAUDE.md's layout
  table lists the crate.
- Risk: the largest refactoring here. Keep commits small (traits first, then events, then
  problems, then `finish`), each passing the tests.

### WP-C: app skeleton on the emulator

- Workspace, toolchain file (latest stable), the four crates, `tauri.conf.json` (identifier,
  `frontendDist` = trunk's output, `beforeBuildCommand`/`beforeDevCommand` running trunk,
  `withGlobalTauri`), `cargo tauri android init`, manifest permissions, plugin with the local
  network permission (Android) and stubs for the rest, `just` recipe.
- Screens 1–2 (server, session list) working against the backend at `http://10.0.2.2:8081/`.
- Find out whether `cargo tauri android dev` reaches trunk's dev server from the emulator (Tauri
  may set up `adb reverse`); otherwise develop with debug builds installed by `adb install`.
  Check also that the CLI finds `app/tauri.conf.json` when run from `configurator-app/`.
- Done when: the APK installs on `rustmas-api37`, asks for the local network permission, lists the
  sessions; the recipe passes.

### WP-D: camera in the web view

- Camera code of 4.4; capture screen preview; capabilities and lock results shown; a debug action
  that grabs a frame and shows its size and JPEG length. Camera permission prompt and denial
  handled (explain how to enable it in the settings).
- Done when: on the emulator (back camera `virtualscene`) the preview runs, frames arrive in the
  core with the right size, a denied permission gives a clear message. Record the capabilities the
  emulator reports (they say nothing about real phones).

### WP-E: capturing

- `AppRig`, `capture_start`/`reply`/`picture`/`cancel`, screen 3, keep-awake and orientation lock
  in the plugin (Android implemented, iOS written), new and resumed sessions, redo of views,
  release on stop and on leaving the screen.
- Behaviour when the app goes to the background: the camera stops; on return the driver reopens
  it (`open_camera`), which makes it retake the current light, and the user confirms the camera
  position.
- Done when, on the emulator against the Mac's backend (`lights: []`, so nothing is detected): a
  2D session of 5 lights and a 3D session of 3 lights run to "complete" for every view; and these
  are handled as the driver intends: backend stopped and restarted mid-view, app sent to the
  background and back, Stop pressed, a second client holding the lights (409), the app killed
  mid-view (`adb shell am force-stop`; revoking a runtime permission also kills an app) and the
  session resumed from the list. Use `adb shell pm grant/revoke`, `adb shell input`, `adb exec-out
  screencap` and the WebView's remote debugging for automation; never `webcam0` without the
  owner's say.

### WP-F: result, apply, review

- Screens 4 and 5, with the new client methods.
- Test data: a session with real detections cannot come from the emulator (no lights). Seed one by
  uploading synthetic pictures through the API (as in the Docker verification of the capture work:
  a dark picture and the same with one bright spot per light), then open it in the app.
- Done when: result and 422 shown correctly, apply reports the outcome, rejecting and restoring
  change the result, an `attempt` mismatch (redo meanwhile from the configurator) reloads the
  detections.

### WP-G: iOS

Needs Xcode on the owner's Mac (installed by the owner, an Apple ID added in Xcode). Then:

- `cargo tauri ios init` (the CLI names anything else it needs), commit `gen/apple`, signing team
  in `tauri.conf.json` (free account), `Info.ios.plist` entries, the plugin's Swift side.
- Build and run on the owner's iPhone; the owner trusts the developer profile on the phone.
- Check on the phone: camera access from `tauri://localhost`, the local network prompt, which
  locks apply (white balance expected, exposure and focus not), frame timing (`requestVideoFrameCallback`
  in WKWebView), keep-awake, orientation lock, background and return.
- Done when: a real capture with the real lights completes and its result is comparable to one
  from the configurator (the owner judges; agents can compare the CSVs).

### WP-H: documentation

- `configurator-app/README.md`: prerequisites, the environment, the recipe, running on the
  emulator and on an iPhone, re-signing every 7 days, known limits.
- CLAUDE.md: layout table (`capture-driver`, `configurator-app`), checks, open issues; the
  feasibility report's status; `CAPTURE_API.md` only if the API changed (it should not).

### WP-I (only if needed): native camera

If WP-E/WP-G show that automatic exposure or focus spoils detections, or frame timing is
unreliable: a camera in the plugin (AVFoundation, CameraX with Camera2 interop) with locked
exposure, white balance and focus, its preview behind the transparent web view as in
`tauri-plugin-barcode-scanner`, behind the same `Rig` in the core. Planned separately then.

## 6. Risks

| Risk | Mitigation |
|---|---|
| The driver extraction changes tested behaviour | Small steps, tests moved first, output compared before/after |
| Camera behaviour differs on real phones (locks, timing, orientation) | Shown in the UI; settle time configurable; WP-G on the iPhone early; WP-I as fallback |
| `tauri://localhost` camera access on iOS | Checked first in WP-G; WebKit allows it since 2021 for `localhost` custom schemes |
| Android 17 local network permission | Plugin requests it in WP-C, tested on the emulator |
| The app is killed in the background during a view | Sessions live on the backend; resume from the session list (the driver resumes) |
| Free signing expires after 7 days | Re-install from Xcode; a paid account later |
| Toolchain drift between the two workspaces | `rust-toolchain.toml` in the app; the shared crates still build with 1.90.0 in `just ci` |
| The shared crates resolve to other dependency versions in the app's lock file | Expected and harmless; the app's recipe builds them with its own lock |

## 7. Questions for the owner

None at the moment.
