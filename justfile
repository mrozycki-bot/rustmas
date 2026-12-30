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
ci: fmt-check clippy clippy-webui test test-plugins

# Check formatting
fmt-check:
    cargo fmt --check

# Lint the whole workspace
clippy:
    cargo clippy --workspace {{ client_features }} {{ configurator_exclusion }}

# Lint the WebUI with the embedded visualizer enabled
clippy-webui:
    cargo clippy -p rustmas-webui --features visualizer

# Run tests
test:
    cargo test --workspace {{ client_features }} {{ configurator_exclusion }}

# The tests in webapi/src/hostile_tests.rs, with the real limits for plugins. Needs the target
# wasm32-wasip2. At most four at a time, as they compare times.

# Test that plugins which hang, crash or return nonsense don't break the backend
test-plugins:
    cargo build --release --target wasm32-wasip2 -p rustmas-hostile-plugin
    RUSTMAS_HOSTILE_PLUGIN="${CARGO_TARGET_DIR:-$PWD/target}/wasm32-wasip2/release/rustmas_hostile_plugin.wasm" \
      cargo test -p rustmas-webapi hostile_tests -- --ignored --test-threads=4

# The configurator app (configurator-app/, its own workspace) is not part of `ci`. It needs the
# Rust of its rust-toolchain.toml with the wasm32 target, and `trunk`. `app-android` and `app-ios`
# build for the phones.

# Check the configurator app: formatting, lints, tests, the UI build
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

# Lint the app's core for Android and build an APK for the emulator
# (needs JAVA_HOME with JDK 21, ANDROID_HOME and NDK_HOME)
app-android:
    cd configurator-app && \
      CC_aarch64_linux_android="$NDK_HOME/toolchains/llvm/prebuilt/$(uname -s | tr A-Z a-z)-x86_64/bin/aarch64-linux-android24-clang" \
      AR_aarch64_linux_android="$NDK_HOME/toolchains/llvm/prebuilt/$(uname -s | tr A-Z a-z)-x86_64/bin/llvm-ar" \
      cargo clippy -p rustmas-configurator-app -p tauri-plugin-rustmas-device --target aarch64-linux-android
    cd configurator-app && cargo tauri android build --debug --apk --target aarch64 --ci

# Build the app for the iOS simulator (needs Xcode, CocoaPods and xcodegen)
app-ios:
    cd configurator-app && LANG=en_US.UTF-8 cargo tauri ios build --debug --target aarch64-sim --ci

# Features of the WebUI built by `ui-bundle`; empty for none (`just ui_features= ui-bundle`).
ui_features := "visualizer"
# The path the WebUI is served at; the web API is expected at `api/` under it.
ui_public_url := "/"

# `ui-bundle` writes release files to copy to the web server's root (/var/www/rustmas in
# webapi/deployment/nginx.example), so that the Pi does not have to build them.

# Build the WebUI for deployment into target/ui-bundle and target/ui-bundle.tar.gz
ui-bundle:
    #!/usr/bin/env bash
    set -euo pipefail
    unset RUSTFLAGS

    if ! command -v trunk >/dev/null 2>&1; then
        echo "Error: 'trunk' is not installed. Install it with: cargo install trunk" >&2
        exit 1
    fi

    target="${CARGO_TARGET_DIR:-$PWD/target}"
    out="$target/ui-bundle"
    rm -rf "$out" "$out.tar.gz"
    build=(trunk build --release --public-url "{{ ui_public_url }}" --dist "$out")
    if [ -n "{{ ui_features }}" ]; then
        build+=(--features "{{ ui_features }}")
    fi
    (cd webui && "${build[@]}")
    # No macOS metadata files (._*) in the archive.
    rm -f "$out/.trunk-lock"
    COPYFILE_DISABLE=1 tar -czf "$out.tar.gz" -C "$out" .
    echo
    echo "WebUI bundle (features: {{ if ui_features == "" { "none" } else { ui_features } }}):"
    echo "  $out"
    echo "  $out.tar.gz ($(du -h "$out.tar.gz" | cut -f1))"

# `animations-bundle` builds every plugin in animations/ with the workspace's own `crabwrap`
# (no `cargo install` needed) and packs the `.crab` files, to copy into the backend's
# `plugin_path` (then Settings → Animations → Refresh list). target/animations is left alone.

# Build all animations into target/animations-bundle and target/animations-bundle.tar.gz
animations-bundle:
    #!/usr/bin/env bash
    set -euo pipefail
    unset RUSTFLAGS

    if ! rustup target list --installed 2>/dev/null | grep -qx wasm32-wasip2; then
        echo "Error: the wasm32-wasip2 target is missing. Add it with: rustup target add wasm32-wasip2" >&2
        exit 1
    fi

    target="${CARGO_TARGET_DIR:-$PWD/target}"
    out="$target/animations-bundle"
    rm -rf "$out" "$out.tar.gz"
    mkdir -p "$out"

    cargo build --release -p animation-wrapper --bin crabwrap
    crabwrap="$target/release/crabwrap"

    count=0
    for dir in animations/*/; do
        [ -f "$dir/manifest.json" ] || continue
        name="$(basename "$dir" | tr - _)"
        echo "==> $name"
        (cd "$dir" && rm -f ./*.crab && "$crabwrap")
        mv "$dir/$name.crab" "$out/"
        count=$((count + 1))
    done

    # No macOS metadata files (._*) in the archive.
    COPYFILE_DISABLE=1 tar -czf "$out.tar.gz" -C "$out" .
    echo
    echo "Animations bundle ($count plugins):"
    echo "  $out"
    echo "  $out.tar.gz ($(du -h "$out.tar.gz" | cut -f1))"

# Local development server (`rustmas-webapi` + `trunk serve` for `rustmas-webui`).
# Requires `trunk` (>= 0.17) and the `wasm32-unknown-unknown` target.
# Copies `Rustmas.example.yaml` and `db.sqlite.example` on first run if missing. Override
# `webui_features` (e.g. `just webui_features=local dev-server`) or `webapi_args`
# (e.g. `just webapi_args=--no-default-features dev-server`), or pass extra flags to `trunk serve`
# (e.g. `just dev-server --open`, `just dev-server --release`).

webui_features := "local,visualizer"
webapi_args := ""

# Run the backend server and the WebUI locally using trunk
dev-server *trunk_args:
    #!/usr/bin/env bash
    set -euo pipefail
    unset RUSTFLAGS

    if ! command -v trunk >/dev/null 2>&1; then
        echo "Error: 'trunk' is not installed. Install it with: cargo install trunk" >&2
        exit 1
    fi

    if [ ! -f Rustmas.yaml ] && [ ! -f Rustmas.yml ] && [ ! -f Rustmas.toml ] && [ ! -f Rustmas.json ]; then
        cp Rustmas.example.yaml Rustmas.yaml
        echo "Created Rustmas.yaml from Rustmas.example.yaml"
    fi
    if [ ! -e db.sqlite ]; then
        cp db.sqlite.example db.sqlite
        echo "Created db.sqlite from db.sqlite.example"
    fi
    mkdir -p target/animations

    cargo build --release -p rustmas-webapi {{ webapi_args }}
    backend_bin="${CARGO_TARGET_DIR:-target}/release/rustmas-webapi"

    backend_pid=""
    trunk_pid=""

    cleanup() {
        trap - EXIT INT TERM
        for pid in $trunk_pid $backend_pid; do
            if kill -0 "$pid" 2>/dev/null; then
                kill "$pid" 2>/dev/null || true
            fi
        done
        for pid in $trunk_pid $backend_pid; do
            wait "$pid" 2>/dev/null || true
        done
    }
    trap cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    "$backend_bin" &
    backend_pid=$!

    sleep 1
    if ! kill -0 "$backend_pid" 2>/dev/null; then
        wait "$backend_pid"
    fi

    trunk_cmd=(trunk serve)
    if [ -n "{{ webui_features }}" ]; then
        trunk_cmd+=(--features "{{ webui_features }}")
    fi
    (cd webui && exec "${trunk_cmd[@]}" {{ trunk_args }}) &
    trunk_pid=$!

    status=0
    wait "$trunk_pid" || status=$?
    exit "$status"
