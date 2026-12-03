# Rustmas: notes for agents

Rustmas drives addressable Christmas lights placed on a tree. A web app picks an animation,
the backend renders frames from 3D light positions, and sends them to the lights and/or an
in-browser 3D visualizer. Animations are WASM component plugins.

Supported platforms: Linux (including Raspberry Pi, the deployment target) and macOS. Keep
scripts working on both.

## Layout

Cargo workspace (edition 2024, resolver 3). CI pins Rust 1.90.0.

| Path | Package | Role |
|---|---|---|
| `lightfx` | `lightfx` | `Color`, `Frame`, `Gradient`. Has the only tests CI runs. |
| `animation-api` | `animation-api` | `Animation` trait, `Event`, parameter schema types, `PluginManifest`. |
| `animation-macros` | `animation-macros` | `#[wasm_plugin]`, `#[derive(Schema)]`, `#[derive(EnumSchema)]`. |
| `animation-utils` | `animation-utils` | Re-exports the macros; `SpeedControlled`, `BrightnessControlled`, `OffSwitch` decorators; geometry helpers. |
| `animation-wasm-bindings` | same | WIT interface (`wit/animation.wit`), `guest` side and `wasmtime` `host` side (features). |
| `animation-wrapper` | same | `.crab` bundle format and the `crabwrap` CLI. |
| `animation-template` | same | Starting point for third-party plugins. **Stale, needs updating** (see below). |
| `animations/*` | `rustmas-animation-*` | 31 bundled plugins. `test-*` ones are for calibration/debugging. |
| `animator` | `rustmas-animator` | `Controller` (render loop, event loop) and `AnimationFactory` (plugin discovery/loading, points CSV). |
| `events` | `events` | Event generators: beat and FFT (feature `audio`), MIDI (feature `midi`). |
| `light-client` | `rustmas-light-client` | HTTP/TCP/UDP/USB-serial output, byte order, gamma correction, reconnect backoff. |
| `webapi` | `rustmas-webapi` | actix-web backend on `0.0.0.0:8081`, SQLite via sqlx. |
| `webapi-model` | `webapi-model` | Request/response types shared by backend and clients. |
| `webapi-client` | `rustmas-webapi-client` | Rust client used by WebUI and visualizer. |
| `webui` | `rustmas-webui` | Yew (CSR) frontend built with `trunk`. Uses `style_dark.css`. |
| `visualizer` | `rustmas-visualizer` | Bevy 0.14 view of the lights, embedded in WebUI (feature `visualizer`). Standalone binary is unsupported. |
| `configurator` | `rustmas-configurator` | OpenCV tool that captures light positions into a CSV. |

Also: `migrations/` (sqlx, run at startup), `.sqlx/` (offline query cache), `docker/`,
`webapi/deployment/` (systemd and nginx examples).

## How it fits together

- **Plugin**: a `.crab` file is a tar of `manifest.json` + `plugin.wasm` (`wasm32-wasip2`).
  `api_version` must be `"0.9"`. Parameters, schema and events cross the WASM boundary as
  JSON strings; points and pixels are typed WIT records. Install accepts only IDs made of ASCII
  letters, digits, `.`, `_` and `-` that do not start with `.`, because the ID becomes the file
  name (`animator/src/factory.rs`).
- **Writing an animation**: implement `Animation` (`Parameters`, `CustomTriggers`, `Wrapped`,
  `new`, `render`), annotate the state struct with `#[animation_utils::wasm_plugin]`, and choose
  decorators through `type Wrapped = SpeedControlled<BrightnessControlled<Self>>`. Use `()` for
  no custom triggers. Override `get_parameters`/`set_parameters` if you have parameters.
  A new crate under `animations/` needs `Cargo.toml` (`cdylib`), `.cargo/config.toml`,
  `manifest.json`, `src/lib.rs`. The `.crab` file is named after the directory.
- **Parameters**: `set_parameters` in the guest silently ignores JSON that does not deserialize,
  so send the full set. Saved values live in SQLite (`animation_parameters`) and are reconciled
  against the current schema on switch (`webapi/src/parameters/logic.rs`). `EnumSchema` values
  are the variant identifiers, so renaming variants or serde-renaming them breaks matching.
- **Frame flow**: `Controller` calls `update` and `render` at the plugin's FPS, then the combined
  light client sends the frame to each configured output plus a feedback channel that
  `webapi/src/visualizer` broadcasts on a websocket (client replies `[1]` to get the next frame).
- **Plugin registry**: the list comes from the `animation_plugins` table, not from the directory.
  It is managed explicitly by design: nothing is discovered at startup, so on a fresh database
  use Settings → Animations → Refresh list (`POST /animations/discover/`). The docs do not
  say this yet.
- **HTTP API** (trailing slashes matter): `/animations/{list,switch,reload,turn_off,discover,install,remove}/`,
  `/params/`, `/params/{save,reset}/`, `/events/{schema,values,send,restart}/`,
  `/visualizer/{frames,points}/`. No authentication; CORS is permissive.

## Running locally

```
cp db.sqlite.example db.sqlite          # must exist; it is not created automatically
cp Rustmas.example.yaml Rustmas.yaml    # then set `lights: []` unless you have hardware
cp lights.csv.example lights.csv        # 500 points
rustup target add wasm32-wasip2 wasm32-unknown-unknown
cargo install --path animation-wrapper  # provides crabwrap
(cd animations && ./build_all.sh)       # output in target/animations/
cargo run --release -p rustmas-webapi   # add --no-default-features to drop audio and MIDI
(cd webui && trunk serve --features local,visualizer)   # trunk >= 0.17
```

Config is read from `Rustmas.{yaml,toml,...}` in the working directory, overlaid with
`RUSTMAS_*` environment variables. Without the `local` feature WebUI calls `api/` relative to
its own URL (the nginx setup).

## Checks

CI (`.github/workflows/rust.yml`) runs with `RUSTFLAGS=-Dwarnings`:

```
cargo fmt --check
cargo clippy --features opencv410
cargo clippy -p rustmas-webui --features visualizer
cargo test -p lightfx
```

- The pre-commit hook (`git config core.hooksPath .githooks`) only checks formatting.
- A full build needs system libraries (OpenCV, ALSA, udev, X11; see the CI workflow).
  Omit `--features opencv410` if OpenCV is 4.11 or newer.
- `animation-template` is a workspace member that depends on this repository on GitHub at
  rev `835ad9e`, so resolving the workspace needs that checkout (a cold `--offline` build fails).
- Status on 2026-12-03 (macOS, Rust 1.100.1, not CI's 1.90.0): `fmt`, `test -p lightfx`, WebUI
  clippy, `clippy --workspace --exclude rustmas-configurator` (without `-Dwarnings`; cargo
  warns that `glob` is unused in `animator`) and
  `cargo test --workspace --exclude rustmas-configurator` pass. CI runs only the `lightfx`
  tests, so run the workspace tests yourself. The configurator was not built (no OpenCV).
  WASM plugins were not built (target not installed).
- After changing a `sqlx::query!` call, regenerate `.sqlx/` (`cargo sqlx prepare --workspace`).
  Parameter storage uses unchecked `sqlx::query`.
- Do not edit or rename applied migrations (including the `intial-db` typo).

## Known problems

As of 2026-12-03. **[reproduced]** was observed by running it; the rest comes from reading code.

Docs, scripts and examples:

- `animation-template` is stale: it pins the Dec 2024 API (`835ad9e`) and lacks
  `type CustomTriggers`. It should be updated to the current API.
- `webapi/README.md`: `cargo build --release -p animations` names no package **[reproduced]**,
  and the described `plugin` directory with manifests and symlinks does not exist. Follow
  `animations/README.md`. The "Refresh list" button is under Settings → Animations.
- `Rustmas.example.yaml` as shipped enables every light output. `tty: detect` without the
  device panics at startup, and an explicit `tty: <path>` hits `unimplemented!()`
  **[both reproduced]**.
- `webapi/DEPLOYMENT.md` omits the `wasm32-wasip2` target and audio/MIDI system libraries,
  mentions a lights URL in `service.example` (there is none), and says `ServerName` where the
  nginx file has `server_name`.
- `visualizer/README.md` controls differ from the code: right drag orbits, middle drag pans,
  scroll zooms, left button sends mouse events to the animation.
- `configurator/README.md` says nothing intermediate is saved without `-s`; the per-side CSV and
  reference image are always written, `-s` adds the per-light pictures.

Bugs:

- Several `.crab` files can share an id (the newest by modification time wins on discovery).
  Removing the animation deletes only the registered file, so a later refresh brings back an
  older one. Rows whose file has disappeared are never pruned.
- `/animations/install/` moves the upload with `rename`, which fails if the temp directory is on
  another filesystem.
- `Controller` reads FPS only when switching animations, so changing speed (or restoring saved
  parameters) does not change the frame rate.
- `webui/src/controls/parameter_control_list.rs`: the debouncer condition looks inverted.
- `animation-wasm-bindings/src/host.rs` uses `unwrap` on instantiation and schema parsing, so
  some bad plugins would panic (unparseable WASM does return a clean error **[reproduced]**).
