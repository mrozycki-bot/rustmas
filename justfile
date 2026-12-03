# Checks run by CI, which can also be run locally. `just ci` runs all of them.

# Treat warnings as errors, like CI does.
export RUSTFLAGS := "-Dwarnings"

# Set to "opencv410" if your OpenCV version is older than 4.11.
opencv_features := ""

# Set to "true" to lint without the configurator, if you don't have OpenCV.
skip_configurator := "false"

configurator_exclusion := if skip_configurator == "true" { "--exclude rustmas-configurator" } else { "" }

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
    cargo clippy --workspace --features "{{ opencv_features }}" {{ configurator_exclusion }}

# Lint the WebUI with the embedded visualizer enabled
clippy-webui:
    cargo clippy -p rustmas-webui --features visualizer

# Run tests (the excluded crates have none, and are slow to build)
test:
    cargo test --workspace --exclude rustmas-configurator --exclude rustmas-visualizer --exclude rustmas-webui
