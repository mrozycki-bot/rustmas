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
| `lightfx` | `lightfx` | `Color`, `Frame`, `Gradient`. |
| `animation-api` | `animation-api` | `Animation` trait, `Event`, parameter schema types, `PluginManifest`. |
| `animation-macros` | `animation-macros` | `#[wasm_plugin]`, `#[derive(Schema)]`, `#[derive(EnumSchema)]`. |
| `animation-utils` | `animation-utils` | Re-exports the macros; `SpeedControlled`, `BrightnessControlled`, `OffSwitch` decorators; geometry helpers. |
| `animation-wasm-bindings` | same | WIT interface (`wit/animation.wit`), `guest` side and `wasmtime` `host` side (features). |
| `animation-wrapper` | same | `.crab` bundle format and the `crabwrap` CLI. |
| `animation-template` | same | Starting point for third-party plugins. Depends on the published API through a pinned git rev. |
| `animations/*` | `rustmas-animation-*` | 31 bundled plugins. `test-*` ones are for calibration/debugging. |
| `animator` | `rustmas-animator` | `Controller` (render loop, event loop) and `AnimationFactory` (plugin discovery/loading, points CSV). |
| `events` | `events` | Event generators: beat and FFT (feature `audio`), MIDI (feature `midi`). |
| `light-client` | `rustmas-light-client` | HTTP/TCP/UDP/USB-serial output, byte order, gamma correction, reconnect backoff. |
| `light-detection` | `rustmas-light-detection` | Native port of the configurator's picture detection and position math (see `docs/light-capture-plan.md`). Not used by anything yet. |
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
- **Host compatibility** (`animation-wasm-bindings/src/host.rs`): the linker enables the unstable
  WASI `exit-with-code`, which newer Rust toolchains import, and whole parameter numbers are sent
  without a fraction so that integer fields accept them. After a toolchain or `wasmtime` update,
  build a plugin and load it: unit tests and CI do not build plugins.
- **Writing an animation**: implement `Animation` (`Parameters`, `CustomTriggers`, `Wrapped`,
  `new`, `render`), annotate the state struct with `#[animation_utils::wasm_plugin]`, and choose
  decorators through `type Wrapped = SpeedControlled<BrightnessControlled<Self>>`. Use `()` for
  no custom triggers. Override `get_parameters`/`set_parameters` if you have parameters.
  A new crate under `animations/` needs `Cargo.toml` (`cdylib`), `.cargo/config.toml`,
  `manifest.json`, `src/lib.rs`. The `.crab` file is named after the directory.
- **Parameters**: `set_parameters` in the guest silently ignores JSON that does not deserialize,
  so send the full set. Enum values travel as strings, so the field must deserialize from one. Saved values live in SQLite (`animation_parameters`) and are reconciled
  against the current schema on switch (`webapi/src/parameters/logic.rs`). `EnumSchema` values
  are the variant identifiers, so renaming variants or serde-renaming them breaks matching.
- **Frame flow**: `Controller` calls `update` and `render` at the plugin's FPS (re-read after
  every parameter change; 0 means render only on changes), then the combined
  light client sends the frame to each configured output plus a feedback channel that
  `webapi/src/visualizer` broadcasts on a websocket (client replies `[1]` to get the next frame).
- **Plugin registry**: the list comes from the `animation_plugins` table, not from the directory.
  It is managed explicitly by design: nothing is discovered at startup, so on a fresh database
  use Settings → Animations → Refresh list (`POST /animations/discover/`).
- **HTTP API** (trailing slashes matter): `/animations/{list,switch,reload,turn_off,discover,install,remove}/`,
  `/params/`, `/params/{save,reset}/`, `/events/{schema,values,send,restart}/`,
  `/visualizer/{frames,points}/`. No authentication; CORS is permissive.

## Running locally

```
cp db.sqlite.example db.sqlite          # must exist; it is not created automatically
cp Rustmas.example.yaml Rustmas.yaml    # no physical lights are configured by default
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

The checks are recipes in the `justfile`, which CI (`.github/workflows/rust.yml`) also uses, so
add or change checks there. Warnings are errors.

```
just ci                              # fmt-check, clippy, clippy-webui, test
just skip_configurator=true ci       # without OpenCV
just opencv_features=opencv410 ci    # OpenCV older than 4.11 (what CI runs)
```

- The pre-commit hook (`git config core.hooksPath .githooks`) only checks formatting.
- A full build needs system libraries (OpenCV, ALSA, udev, X11; see the CI workflow).
- `animation-template` is a workspace member that depends on this repository on GitHub at
  rev `1d54de9`, so resolving the workspace needs that checkout (a cold `--offline` build fails).
  After changing the guest-facing API (`animation-api`, `animation-utils`, `lightfx`, the
  guest bindings), bump that rev to a published commit and update the template to match.
- Status on 2026-12-03 (macOS, Rust 1.100.1, not CI's 1.90.0): `fmt`, WebUI clippy,
  `clippy --workspace --exclude rustmas-configurator` and
  `cargo test --workspace --exclude rustmas-configurator` pass. All bundled animations and the
  template built for `wasm32-wasip2`, loaded in the WebAPI, rendered, and accepted changes to
  every parameter. The configurator builds with Homebrew OpenCV 5.1.0 (`opencv` 0.102.0, no
  `OPENCV_PKGCONFIG_NAME` needed; see `configurator/README.md`); its capture commands were not run.
- After changing a `sqlx::query!` call, regenerate `.sqlx/` (`cargo sqlx prepare --workspace`).
  Parameter storage uses unchecked `sqlx::query`.
- Do not edit or rename applied migrations (including the `intial-db` typo).

## Open issues and unverified areas

As of 2026-12-03.

- Several `.crab` files can share an id (the newest by modification time wins on discovery).
  Removing the animation deletes only the registered file, so a later refresh brings back an
  older one. Rows whose file has disappeared are never pruned.
- The web API has no authentication, listens on all interfaces and accepts plugin uploads.
- The Moon animation's default `noise_amplitude` (1.0) is outside its schema range (0 to 0.5),
  so selecting it a second time restores a clamped 0.5 and it looks different. Whether the
  default or the range is wrong is the owner's call.
- A plugin that rejects parameters does so silently; the WIT interface cannot report it.
- Never exercised by an agent: USB serial output on real hardware, the WebUI in a browser, the
  configurator, and the deployment guide or `build_all.sh` on a Raspberry Pi or other Linux.
