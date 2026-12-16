# Checks run by CI, which can also be run locally. `just ci` runs all of them.

# Treat warnings as errors, like CI does.
export RUSTFLAGS := "-Dwarnings"

# Set to "true" to lint and test without the configurator, if you don't have OpenCV.
skip_configurator := "false"

configurator_exclusion := if skip_configurator == "true" { "--exclude rustmas-configurator" } else { "" }

# Enabled by the configurator. Named so that it is checked without the configurator too.
client_features := "--features rustmas-webapi-client/capture"

# List available recipes
default:
    @just --list

# Run all checks
ci: fmt-check clippy clippy-webui test

# Check formatting
fmt-check:
    cargo fmt --check

# Lint the whole workspace
clippy:
    cargo clippy --workspace {{ client_features }} {{ configurator_exclusion }}

# Lint the WebUI with the embedded visualizer enabled
clippy-webui:
    cargo clippy -p rustmas-webui --features visualizer

# Run tests (visualizer and WebUI have none, and are slow to build)
test:
    cargo test --workspace {{ client_features }} --exclude rustmas-visualizer --exclude rustmas-webui {{ configurator_exclusion }}

# The configurator app (configurator-app/, its own workspace): not part of `ci`. Needs the Rust of
# its rust-toolchain.toml with the wasm32 target, and `trunk`. Add `app-android` for Android.
app: app-fmt-check app-clippy app-test app-ui

# Check the formatting of the app
app-fmt-check:
    cd configurator-app && cargo fmt --check

# Lint the app: the core, plugin and bridge on this computer, the UI as WebAssembly
app-clippy:
    mkdir -p configurator-app/ui/dist
    cd configurator-app && cargo clippy --workspace --exclude rustmas-configurator-app-ui --all-targets
    cd configurator-app && cargo clippy -p rustmas-configurator-app-ui --all-targets
    cd configurator-app && cargo clippy -p rustmas-configurator-app-ui --target wasm32-unknown-unknown

# Test the app (the UI's logic on this computer)
app-test:
    mkdir -p configurator-app/ui/dist
    cd configurator-app && cargo test --workspace

# Build the UI of the app
app-ui:
    cd configurator-app/ui && trunk build

# Lint the core of the app and build an APK for the emulator (aarch64). Needs JAVA_HOME (JDK 21),
# ANDROID_HOME and NDK_HOME.
app-android:
    cd configurator-app && cargo tauri android build --debug --apk --target aarch64 --ci
