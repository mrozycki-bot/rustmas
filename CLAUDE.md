# Rustmas: notes for agents

Rustmas drives addressable Christmas lights placed on a tree. A web app picks an animation,
the backend renders frames from 3D light positions, and sends them to the lights and/or an
in-browser 3D visualizer. Animations are WASM component plugins.

Supported platforms: Linux (including Raspberry Pi, the deployment target) and macOS. Keep
scripts working on both.

## Layout

Cargo workspace (edition 2024, resolver 3). CI and the dockerfiles pin Rust 1.90.0. Dependencies need
at least 1.88.

| Path | Package | Role |
|---|---|---|
| `lightfx` | `lightfx` | `Color`, `Frame`, `Gradient`. |
| `animation-api` | `animation-api` | `Animation` trait, `Event`, parameter schema types, `PluginManifest`. |
| `animation-macros` | `animation-macros` | `#[wasm_plugin]`, `#[derive(Schema)]`, `#[derive(EnumSchema)]`. |
| `animation-utils` | `animation-utils` | Re-exports the macros; `SpeedControlled`, `BrightnessControlled`, `OffSwitch` decorators; geometry helpers. |
| `animation-wasm-bindings` | same | WIT interface (`wit/animation.wit`), `guest` side and `wasmtime` `host` side (features). |
| `animation-wrapper` | same | `.crab` bundle format and the `crabwrap` CLI. |
| `animation-template` | same | Starting point for third-party plugins. Depends on the published API through a pinned git rev. |
| `animations/*` | `rustmas-animation-*` | 31 bundled plugins. `test-*` ones are for calibration/debugging. |
| `animator` | `rustmas-animator` | `Controller` (render loop, event loop, lights reservation) and `AnimationFactory` (plugin discovery/loading, points CSV). |
| `events` | `events` | Event generators: beat and FFT (feature `audio`), MIDI (feature `midi`). |
| `hostile-plugin` | `rustmas-hostile-plugin` | A plugin which hangs, crashes or returns nonsense on demand, for `webapi/src/hostile_tests.rs`. Not bundled with the others. |
| `i18n` | `rustmas-i18n` | Fluent messages: choosing a language, `Translator` with fallback to English, the message names of animation translations (`plugin`), and checks of `.ftl` files (feature `check`; its tests check every `.ftl` of the WebUI and the animations). The phone app has its own copy in `configurator-app/bridge`. |
| `light-client` | `rustmas-light-client` | HTTP/TCP/UDP/USB-serial output, byte order, gamma correction, reconnect backoff. |
| `light-detection` | `rustmas-light-detection` | Picture detection, position math and their CSV files, as pure functions: a native port of the former OpenCV configurator code, except finding the light in the pictures (`detect.rs`) and 3D positions (`tree.rs`), which find wrong detections by themselves, and the camera of every view (`cameras.rs`), which also puts views taken in the wrong order right. Used by `webapi`. |
| `webapi` | `rustmas-webapi` | actix-web backend on `0.0.0.0:8081` by default (`server` in the config), SQLite via sqlx. `src/capture` (light capture sessions, stored as files), `src/points` (the active points, kept in the database), `src/playlists`, `src/schedule` (rules, `rules.rs` is pure) and `src/program` (what plays by itself: follows both). |
| `webapi-model` | `webapi-model` | Request/response types shared by backend and clients (capture API in `capture`). |
| `webapi-client` | `rustmas-webapi-client` | Rust client used by WebUI and visualizer; feature `capture` is the capture API client of the configurator. |
| `webui` | `rustmas-webui` | Yew (CSR) frontend built with `trunk`: the design of `docs/webui-redesign-plan.md` with the "BeOS pixel" look of its section 9, one page (`home.rs`) with the scene behind grey windows with yellow title tabs (`window.rs`), a bottom sheet at 900 px wide or less. Styles in `style.css`; pixel fonts bundled in `webui/fonts/`. Every text is a message of `webui/locales/<language>.ftl` (English and Polish; `build.rs` bundles them all), the language follows the browser or Settings → Language (`i18n.rs`). Playlists are `playlists.rs` and `playlist_edits.rs`, Settings → Schedule is `src/schedule/`. Settings → Captures is `src/capture_settings/` (not `captures`: that name is ignored by git and Docker). |
| `visualizer` | `rustmas-visualizer` | WebGL2 view of the lights, embedded in WebUI (feature `visualizer`), drawn as pixel art at half the CSS size: a spruce grown around the lights (`tree.rs`), orbit camera (`camera.rs`), sky, snow. A library only, no binary. |
| `capture-driver` | `rustmas-capture-driver` | The capture protocol driven from a client (retries, outages, resuming, questions to the user), without terminal or camera library: a frontend implements `Rig` and receives `Event`s. Its `types` need only serde (feature `runtime` off), for WASM UIs. |
| `capture-review` | `rustmas-capture-review` | Yew: a picture to pan and zoom with marks over it, and which light a tap hits. Shared by the WebUI and the phone app, which bring their own texts and styles. |
| `configurator` | `rustmas-configurator` | Terminal frontend of `capture-driver`: takes pictures with a camera (OpenCV, with a preview), uploads them, saves or applies the result. Words of the driver's events in `wording.rs`. |

Also: `configurator-app/` (the phone app: **its own Cargo workspace**, outside the table above, with its own lock file and Rust toolchain; see its README and `docs/configurator-app-plan.md`), `migrations/` (sqlx, run at startup), `.sqlx/` (offline query cache), `docker/`,
`flake.nix` and `nix/` (packages and a NixOS module, guide in `nix/README.md`),
`webapi/deployment/` (systemd and nginx examples), `webapi/CAPTURE_API.md` (capture protocol and
API), `docs/light-capture-plan.md` (its design, the choices made and what was verified), `docs/webui-redesign-plan.md` (the WebUI redesign and the WebGL2 visualizer that replaced Bevy, with its status in section 8; mockup pictures and prototype code in `docs/webui-redesign/`).
`captures/` (ignored by git and Docker) is where the backend keeps capture sessions, and may hold
the owner's private pictures: never commit or upload anything from it.

## How it fits together

- **Plugin**: a `.crab` file is a tar of `manifest.json` + `plugin.wasm` (`wasm32-wasip2`), and
  optionally translations `locales/<language>.ftl`.
  `api_version` must be `"0.9"`. Parameters, schema and events cross the WASM boundary as
  JSON strings; points and pixels are typed WIT records. Install accepts only IDs made of ASCII
  letters, digits, `.`, `_` and `-` that do not start with `.`, because the ID becomes the file
  name (`animator/src/factory.rs`).
- **Host compatibility** (`animation-wasm-bindings/src/host.rs`): the linker enables the unstable
  WASI `exit-with-code`, which newer Rust toolchains import, and whole parameter numbers are sent
  without a fraction so that integer fields accept them. After a toolchain or `wasmtime` update,
  build a plugin and load it: apart from the hostile one, unit tests and CI do not build plugins.
- **Broken plugins** (same file, constants at its top): every call of a plugin has a time limit (1 s,
  3 s for instantiating and for the constructor, 10 s for compiling), and gives other tasks a turn every
  10 ms, through wasmtime's epochs; plugins have 64 MB of memory and at most 1 MB of schema or
  parameters, frames are cut to the number of points, frame rates to 60. After any error the plugin is
  unusable: `ControllerState::checked` drops it and turns the lights off, without another try. So a call
  of a plugin must not be cancelled halfway either: run requests which make one in
  `requests::detached`. `animations::publish_failures` (`webapi/src/animations/failures.rs`) publishes
  it as `playing.stopped`, whereupon it isn't restored after a restart. An animation which fails while
  it is selected never replaces the one playing.
  `limit_random_bytes` replaces two functions of WASI, by the version of WASI in `wasmtime-wasi`: after
  an update of it, `just test-plugins` (`update_wants_random_bytes`) tells whether that still works.
- **Writing an animation**: implement `Animation` (`Parameters`, `CustomTriggers`, `Wrapped`,
  `new`, `render`), annotate the state struct with `#[animation_utils::wasm_plugin]`, and choose
  decorators through `type Wrapped = SpeedControlled<BrightnessControlled<Self>>`. Use `()` for
  no custom triggers. Override `get_parameters`/`set_parameters` if you have parameters.
  A new crate under `animations/` needs `Cargo.toml` (`cdylib`), `.cargo/config.toml`,
  `manifest.json`, `src/lib.rs`. The `.crab` file `crabwrap` writes is named after the directory,
  with `_` for `-` (`animations/audio-boom` gives `audio_boom.crab`), not after the manifest `id`.
  The manifest's `tags` give the WebUI's filter chips (`testing` ones are hidden under "All"), and
  `"pointer_input": true` (optional) makes dragging on the tree paint by default (Draw sets it).
  Both reach the WebUI through `/animations/list/`; rows registered before a manifest change keep
  the old values until Settings → Animations → Refresh list.
- **Translating an animation**: English stays in the code (`display_name`, `#[schema_field]`,
  `#[schema_variant]`); other languages are `locales/<language>.ftl` in the animation's directory
  (all 31 have Polish), packed by `crabwrap`, which refuses a file with unknown message names:
  `animation-name`, `param-<field>` with an optional `.description`, `param-<field>-<Variant>`,
  `trigger-<Variant>` (`i18n/src/plugin.rs`, example in `animation-template/locales/pl.ftl`).
  Renaming a field or variant needs the same change in the `.ftl` files; nothing checks that the
  names match the schema, a message that matches nothing is just never shown. The backend serves
  them from the `.crab` files (`GET /animations/translations/?language=pl`), the WebUI looks a
  text up in the animation's translation, then in its own messages (the decorators' parameters
  `param-speed_factor` etc., and event sources as `events-<source>-…`), then shows the English.
- **Parameters**: `set_parameters` in the guest silently ignores JSON that does not deserialize,
  so the full set must reach it: the backend adds the current values to partial `POST /params/` requests. Enum values travel as strings, so the field must deserialize from one. Saved values live in SQLite (`animation_parameters`) and are reconciled
  against the current schema on switch (`webapi/src/parameters/logic.rs`). `EnumSchema` values
  are the variant identifiers, so renaming variants or serde-renaming them breaks matching.
- **Frame flow**: `Controller` calls `update` and `render` at the plugin's FPS (re-read after
  every parameter change; 0 means render only on changes), then the combined
  light client sends the frame to each configured output plus a feedback channel that
  `webapi/src/visualizer` broadcasts on a websocket (client replies `[1]` to get the next frame).
- **Shared state** (`webapi/STATE_API.md`): `webapi/src/state` keeps what plays, its values, whether
  they are saved, the registered animations, the event generators, which points are in use and when the
  captures changed, and sends changes to every
  websocket at `/state/`. Whatever changes one of these must publish it to `SharedState` before it
  unlocks the controller, in a `requests::detached` task. The WebUI (`live.rs`, `edits.rs`) shows
  this state, and uses the answers of its own requests only while the websocket is down.
- **Playlists** (`webapi/src/playlists`, `webapi/STATE_API.md`): entries with an animation, their own values
  and a length, in SQLite. `webapi/src/program` is the task which goes to the next entry: it loads the next
  animation while the old one keeps rendering, then replaces it under the controller's lock. An entry
  which fails or isn't installed is skipped. Changed parameters last until the entry ends, unless they are
  saved to it. Picking another animation ends the playlist (its `generation` tells a prepared start
  that it is late), a light capture only stops its clock. Tests set the time through `Clock`.
- **Schedule** (`webapi/src/schedule`, followed by `webapi/src/program/schedule.rs`): rules in order, the first
  one which applies wins, the lights are off outside them; a rule on specific dates replaces the weekly
  ones of the days it starts on, unless it keeps them. It only does something if it is followed and a
  rule is on. What is picked by hand is *held* until the next change. Random times come from a seed in the
  database and the date, so they stay the same after a restart, and rules which meet with the same
  range stay joined. Times are in `schedule.time_zone`, by default the computer's. What is due is compared
  with what plays all the time, so a clock set late does no harm. The WebUI never computes rules: it asks
  `POST /schedule/preview/`, also to check one being edited.
- **Continuing after a restart** (`webapi/src/resume`): a task follows `SharedState` and stores the
  animation playing with its values (`playing_animation`, no row with the lights off) and changed event
  generator parameters (`event_generator_parameters`), at most once a second and on a clean shutdown.
  The playlist with the time its entry has left (`playing_playlist`) and a manual change (`schedule_hold`)
  are stored too. They are restored before the server listens. An animation which hangs the backend
  therefore comes back, also from a playlist or the schedule: stop the backend and run
  `sqlite3 db.sqlite 'DELETE FROM playing_animation; DELETE FROM playing_playlist; UPDATE schedule SET followed = 0'`.
- **Light capture**: a session reserves the lights (`Controller::reserve_lights`; the render task
  stays the only writer, nothing is rendered and events are dropped), accepts pictures from a
  client, detects with `light-detection` and computes positions on request. A mark on the trunk in
  a view (`Attempt::trunk`, `/views/{view}/trunk/`, set in the phone app or the WebUI) makes the trunk the origin of
  x or z, instead of the middle of the outermost lights. `apply`
  copies the positions through `PointsStore` into the table `applied_points` (the newest row is in use, the
  example layout without one), then starts the running animation again with them. A points file of
  earlier versions (`controller.points_path`) is imported once, as a session with `source: imported`
  which has positions but no views (`webapi/src/capture/import.rs`), and never written.
  `light-detection` has version numbers (`DETECTION_VERSION`, `POSITIONS_VERSION`): bump them when its
  results change, which `light-detection/tests/versions.rs` checks; sessions made with older ones are
  shown as outdated, and can be recalculated (`webapi/src/capture/recalculation.rs`) from their
  detections or, in the background, from their pictures. Such measurements go to new files
  (`front-2.csv`), and `session.json` switches to them at once. A rejection stays if the light is found
  nearly in the same place (`SAME_PLACE`), otherwise the light is "to check". Changing a capture never
  changes the points in use: only `apply` does.
  A client must watch a capture which holds the lights through the **list** only: every request to its own
  address restarts its idle timeout. The progress of a recalculation isn't sent over `/state/`: poll the
  list.
- **Plugin registry**: the list comes from the `animation_plugins` table, not from the directory.
  It is managed explicitly by design: nothing is discovered at startup, so on a fresh database
  use Settings → Animations → Refresh list (`POST /animations/discover/`).
- **HTTP API** (trailing slashes matter): `/animations/{list,switch,reload,turn_off,discover,install,remove,translations}/`,
  `/params/`, `/params/{save,reset}/`, `/events/{schema,values,send,restart}/`,
  `/playlists/` (`{id}/`, `{id}/entries/`, `{id}/entries/{entry}/values/`), `/program/{play,next,previous,pause}/`,
  `/schedule/`, `/schedule/{follow,return,preview}/` (playlists and schedule: `webapi/STATE_API.md`),
  `/state/`, `/visualizer/{frames,points}/`, `/capture/sessions/...` (described in
  `webapi/CAPTURE_API.md`). While a capture session holds the lights,
  `/animations/{switch,reload,turn_off}/`, `/program/{play,next,previous}/`, `POST /params/` and
  `/params/reset/` answer 409; so does deleting a playlist which the schedule uses, always. No authentication; CORS is permissive.

## Running locally

```
cp db.sqlite.example db.sqlite          # must exist; it is not created automatically
cp Rustmas.example.yaml Rustmas.yaml    # no physical lights are configured by default
rustup target add wasm32-wasip2 wasm32-unknown-unknown
cargo install --path animation-wrapper  # provides crabwrap
(cd animations && ./build_all.sh)       # output in target/animations/
cargo run --release -p rustmas-webapi   # add --no-default-features to drop audio and MIDI
(cd webui && trunk serve --features local,visualizer)   # trunk >= 0.17
```

`just ui-bundle` builds the WebUI for deployment (release, `visualizer` on, API at `api/`) into
`target/ui-bundle` and `target/ui-bundle.tar.gz`; `webapi/DEPLOYMENT.md` says how to install it.

Capturing positions needs a running backend and
`cargo run --release --bin rustmas-configurator -- capture` (OpenCV; camera 0 by default, so don't
run it without the owner's say). For HTTP-only tests of the capture API use `lights: []`.

Config is read from `Rustmas.{yaml,toml,...}` in the working directory, overlaid with
`RUSTMAS_*` environment variables. Without the `local` feature WebUI calls `api/` relative to
its own URL (the nginx setup).

## Checks

The checks are recipes in the `justfile`, which CI (`.github/workflows/rust.yml`) also uses, so
add or change checks there. Warnings are errors.

```
just ci                              # fmt-check, clippy, clippy-webui, test, test-plugins
just skip_configurator=true ci       # without OpenCV
```

- Two ignored tests in `webapi/src/capture/tests/` are run by hand, in release mode, and are not
  part of `just ci`. The replay needs the private historical captures (never commit or upload them,
  and don't open their pictures); the benchmark of uploads works without them, and times a real
  pair too if `LIGHT_CAPTURES_DIR` is set:

  ```
  LIGHT_CAPTURES_DIR="$PWD/captures" cargo test --release -p rustmas-webapi \
      --no-default-features replays_a_historical_capture -- --ignored --nocapture
  cargo test --release -p rustmas-webapi --no-default-features benchmarks_uploads \
      -- --ignored --nocapture
  ```

  Both write into `target/private-capture-run` (mode 0700; `LIGHT_CAPTURES_WORK_DIR`, an existing
  absolute path, puts it elsewhere), not into `TMPDIR`: the replay about 1.2 GB (3 GB with
  `LIGHT_CAPTURES_DEBUG_IMAGES=1`), the benchmark about 1 GB, and a fresh release build of the
  tests 1.5 GB more (on the Mac). It is removed at the end. An interrupted run leaves it, with
  copies of the private pictures in the case of the replay and of the benchmark with real ones:
  the next run of either removes it, or delete it with `rm -rf target/private-capture-run`.
- `just test-plugins` builds `hostile-plugin` for `wasm32-wasip2` and runs the ignored tests of
  `webapi/src/hostile_tests.rs` (about a minute, some of which wait for time limits).
- `just clippy` doesn't lint test code: use `cargo clippy --all-targets` for that.
- `just app` checks the phone app (`configurator-app/`, not part of `ci`: it has its own workspace and
  toolchain): fmt, clippy for the host and `wasm32`, tests, the `trunk` build. `just app-android` and
  `just app-ios` build for the phones (JDK 21, Android SDK and NDK; Xcode). It needs `trunk` and
  `cargo tauri` (tauri-cli 2.13).
- The capture logic of the configurator is the `capture-driver` crate (its 52 tests run in `just ci`,
  with a fake backend and camera, also exported as `capture_driver::testing`); the configurator and the
  phone app are frontends which implement its `Rig`.
- The configurator's tests need OpenCV but no camera. `skip_configurator=true` still lints and
  tests `webapi-client` with the `capture` feature.
- CI does not build the Docker images: after changing the dockerfiles or the toolchain, run
  `docker/build.sh`, then check that every animation made it into the backend image: one which fails
  to build there is silently left out.
- The pre-commit hook (`git config core.hooksPath .githooks`) only checks formatting.
- A full build needs system libraries (OpenCV, ALSA, udev, X11; see the CI workflow).
- `animation-template` is a workspace member that depends on this repository on GitHub at
  rev `1d54de9`, so resolving the workspace needs that checkout (a cold `--offline` build fails).
  After changing the guest-facing API (`animation-api`, `animation-utils`, `lightfx`, the
  guest bindings), bump that rev to a published commit and update the template to match.
- Status on 2026-12-08, Nix: in the `nixos/nix` container on arm64 (aarch64-linux, nixpkgs 26.11),
  the three packages build (31 animations), a NixOS system with the module evaluates and builds,
  and its generated service (pre-start script and binary) and nginx configuration, run by hand,
  served the web UI, which a browser loaded and switched animations in, with the visualizer.
  Not run under systemd, on NixOS or on x86_64.
- Status on 2026-12-04: `just ci` passes on macOS (Rust 1.100.1, not CI's 1.90.0; Homebrew OpenCV
  5.1.0, `opencv` 0.102.0, no `OPENCV_PKGCONFIG_NAME` needed, see `configurator/README.md`). The
  configurator has run end to end against the backend, also through nginx with the example
  configuration, with a simulated camera and a mock light. In Docker on arm64 (Rust 1.90.0) both
  images build, the 31 bundled animations are in the backend image and could be switched to, and a
  capture with synthetic pictures was applied and survived recreating the container. A real
  350-light capture replayed through the API gave the positions of the old code within 0.006 units
  (with the same detections rejected). Since 2026-12-21 3D positions are computed differently: on
  that capture 30 of the 32 detections which the owner had rejected by hand are left out by
  themselves. The detection changed too, and no longer finds 22 of the 32; its confidence says how
  much a light stands out, not how bright it is. On Linux, only
  in containers on the Mac (Debian 12 arm64, OpenCV 4.6.0, Rust 1.90.0): `just ci` passes with
  `CARGO_BUILD_JOBS=1` (with the default, the linker was killed for lack of memory in Docker's
  7.75 GiB), and the configurator has run end to end against a `--no-default-features` backend with
  a simulated camera, a mock light and its preview window on a virtual X server. OpenCV 4.6.0 names
  an MJPEG stream over HTTP `mjpe`, later versions `MJPG`. On 2026-12-03
  all bundled animations and the template built for `wasm32-wasip2`, loaded in the WebAPI, rendered,
  and accepted changes to every parameter.
- After changing a `sqlx::query!` call, regenerate `.sqlx/` (`cargo sqlx prepare --workspace`).
  Parameter storage uses unchecked `sqlx::query`.
- Do not edit or rename applied migrations (including the `intial-db` typo).
- Nix (`flake.nix`, `nix/packages.nix`): CI does not build it. It builds with Rust 1.90.0 from
  `rust-overlay` and vendors from `Cargo.lock`. A new native library behind a `-sys` crate goes into
  `buildInputs` of `rustmas-webapi` (they link to the system's: zstd, OpenSSL, SQLite). Updating
  `wasm-bindgen` needs the matching `wasm-bindgen-cli_X_Y_Z` of nixpkgs in the web UI package, and
  moving `animation-template` to another rev needs the new hash in `nix/packages.nix`. To check
  without NixOS, run `nix build .#rustmas-webapi` (and the other packages) in the `nixos/nix`
  container. Uncommitted changes to tracked files are built; new files must be `git add`ed first.

## Open issues and unverified areas

As of 2026-12-04.

- Several `.crab` files can share an id (the newest by modification time wins on discovery).
  Removing the animation deletes only the registered file, so a later refresh brings back an
  older one. Rows whose file has disappeared are never pruned.
- The web API has no authentication, listens on all interfaces, accepts plugin uploads and lets
  anyone replace the active points.
- The Moon animation's default `noise_amplitude` (1.0) is outside its schema range (0 to 0.5),
  so selecting it a second time restores a clamped 0.5 and it looks different. Whether the
  default or the range is wrong is the owner's call.
- A plugin that rejects parameters does so silently; the WIT interface cannot report it.
- Capture sessions and earlier rows of `applied_points` are never removed automatically.
- Playlists and the schedule were tried on the Mac only (2026-12-30: the release backend with all bundled
  animations and `lights: []`; going to another entry took about 50 ms, at most 147, with the old animation
  rendering meanwhile). On a Pi, with a playlist playing, measure it with
  `curl -s -o /dev/null -w '%{time_total}\n' -X POST -d '' http://localhost:8081/program/next/`. The schedule
  hasn't run for days, over a real change of the clocks, or with the Nix or Docker time zone setting.
- Stopping the backend cleanly takes up to 30 s while a browser has its websockets open (the default of actix).
- Rejecting detections: the phone app and the WebUI have it; the configurator never will. Captures are
  managed in the WebUI only (names, archive, offset, deleting pictures, recalculating), and made with the
  phone app only.
- The limits of plugins were only tried on the Mac (2026-12-30: `just test-plugins` passes, all 31
  bundled animations play, the slowest switch took 0.1 s), not on a Raspberry Pi, nor with audio or MIDI
  events. Compiling a plugin can't be interrupted: after its time limit it goes on in a thread of its own.
- UDP lights cannot confirm a capture frame, TCP lights only weakly, and two UDP endpoints cannot
  work, as both bind source port 1234.
- Docker still mounts `lights.csv`, for the import only (`docker/compose.yaml`). Without the file it
  creates an empty directory there, which the backend ignores.
- Status on 2026-12-16, phone app: built and run on the Android emulator (API 37) against a backend on
  the Mac with `lights: []` (2D and 3D captures, apply, review, stop, kill and resume, backend
  restart, background and back), and its UI run on the iOS simulator. See
  `docs/configurator-app-notes.md` for the findings and deviations from the plan.
- The phone app has two cameras, chosen on its first screen: the web view's and a native one in the
  device plugin (Camera2 run on the emulator; AVFoundation compiled for the simulator only).
- Never exercised by an agent: the phone app on a real phone (camera locks, frame timing, iOS camera
  access from `tauri://localhost`, the iOS orientation lock), USB serial output on real hardware, real lights, the configurator with
  a real camera, its preview window on a real screen, the WebUI in a browser other than through the
  Nix setup, the NixOS module under systemd or on NixOS, anything on x86_64 or
  a Linux host (containers only), the deployment guide or `build_all.sh` on a Raspberry Pi or other
  Linux, capturing on a Pi 4, the upload benchmark on a Pi 4 (the owner's to run), the replay of the
  historical captures on Linux, and CI on the capture work.
