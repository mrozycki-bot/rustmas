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
