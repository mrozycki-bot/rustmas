# The packages of Rustmas: the web API, the bundled animation plugins and the web UI.
{
  lib,
  stdenv,
  rust-bin,
  makeRustPlatform,
  pkg-config,
  alsa-lib,
  udev,
  zstd,
  openssl,
  sqlite,
  trunk,
  wasm-bindgen-cli_0_2_93,
  binaryen,
}:
let
  # The toolchain of CI and the dockerfiles, with the targets of the plugins and the web UI.
  toolchain = rust-bin.stable."1.90.0".minimal.override {
    targets = [
      "wasm32-wasip2"
      "wasm32-unknown-unknown"
    ];
  };
  rustPlatform = makeRustPlatform {
    cargo = toolchain;
    rustc = toolchain;
  };

  # Only what the build reads, so that a change to the Nix files or the documentation does not
  # rebuild everything. Untracked files, such as captures/, never reach a flake's source.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.difference ../. (
      lib.fileset.unions [
        ../flake.nix
        (lib.fileset.maybeMissing ../flake.lock)
        ../nix
        ../docker
        ../docs
        (lib.fileset.maybeMissing ../captures)
        (lib.fileset.maybeMissing ../target)
        (lib.fileset.maybeMissing ../.github)
      ]
    );
  };

  # Every crate of the workspace shares the lock file, so the dependencies are vendored once.
  # animation-template depends on this repository on GitHub at a pinned revision.
  cargoDeps =
    let
      templateDependencyHash = "sha256-8Gs2vhx5NlGuEuCP6g0cXsxsjwyhdVvVchI1G/il9l0=";
    in
    rustPlatform.importCargoLock {
      lockFile = ../Cargo.lock;
      outputHashes = lib.genAttrs [
        "animation-api-0.1.0"
        "animation-macros-0.1.0"
        "animation-utils-0.1.0"
        "animation-wasm-bindings-0.1.0"
        "animation-wrapper-0.1.0"
        "lightfx-0.1.0"
      ] (_: templateDependencyHash);
    };

  version = "0.1.0";

  meta = {
    homepage = "https://github.com/mrozycki/rustmas";
    platforms = lib.platforms.linux;
  };

  rustmas-webapi = rustPlatform.buildRustPackage {
    pname = "rustmas-webapi";
    inherit version src cargoDeps;

    cargoBuildFlags = [
      "--package"
      "rustmas-webapi"
    ];
    # The tests run in CI (`just ci`) and some of them need the network.
    doCheck = false;

    nativeBuildInputs = [ pkg-config ];
    # ALSA for the audio and MIDI events, udev for lights connected over USB, and libraries
    # which dependencies link to.
    buildInputs = [
      alsa-lib
      udev
      zstd
      openssl
      sqlite
    ];

    # Queries are checked against the cache in .sqlx/ instead of a database.
    env.SQLX_OFFLINE = "true";

    meta = meta // {
      description = "Rustmas web API";
      mainProgram = "rustmas-webapi";
    };
  };

  # The crabwrap CLI, which builds an animation and packs it into a .crab file.
  crabwrap = rustPlatform.buildRustPackage {
    pname = "crabwrap";
    inherit version src cargoDeps;
    cargoBuildFlags = [
      "--package"
      "animation-wrapper"
    ];
    doCheck = false;
    meta = meta // {
      description = "Packs Rustmas animation plugins into .crab files";
      mainProgram = "crabwrap";
    };
  };

  # The bundled animation plugins as .crab files, one for each directory in animations/.
  rustmas-animations = stdenv.mkDerivation {
    pname = "rustmas-animations";
    inherit version src cargoDeps;

    nativeBuildInputs = [
      toolchain
      rustPlatform.cargoSetupHook
      crabwrap
    ];

    buildPhase = ''
      runHook preBuild

      # Build all plugins in one go, so that their dependencies are compiled once.
      packages=()
      for dir in animations/*/; do
        packages+=(--package "$(sed -n 's/^name = "\(.*\)"$/\1/p' "$dir/Cargo.toml" | head -n 1)")
      done
      cargo build --offline --release --target wasm32-wasip2 "''${packages[@]}"

      # crabwrap finds the cargo build above up to date, and only packs each plugin.
      for dir in animations/*/; do
        (cd "$dir" && crabwrap)
      done

      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      mkdir -p $out
      mv animations/*/*.crab $out/
      runHook postInstall
    '';

    # Fails the build if a plugin is missing, rather than leaving it out silently.
    doInstallCheck = true;
    installCheckPhase = ''
      expected=$(find animations -mindepth 1 -maxdepth 1 -type d | wc -l)
      actual=$(find $out -name '*.crab' | wc -l)
      if [ "$expected" != "$actual" ]; then
        echo "Expected $expected animations, got $actual" >&2
        exit 1
      fi
    '';

    meta = meta // {
      description = "Animation plugins bundled with Rustmas";
    };
  };

  # The web UI with the 3D visualizer, calling the web API at api/ relative to its own URL, which
  # is what the nginx virtual host of the NixOS module provides.
  rustmas-webui = stdenv.mkDerivation {
    pname = "rustmas-webui";
    inherit version src cargoDeps;

    nativeBuildInputs = [
      toolchain
      rustPlatform.cargoSetupHook
      trunk
      # The version has to match wasm-bindgen in Cargo.lock.
      wasm-bindgen-cli_0_2_93
      binaryen
    ];

    buildPhase = ''
      runHook preBuild
      export HOME=$TMPDIR
      cd webui
      # Offline, trunk uses the wasm-bindgen and wasm-opt found on the PATH.
      trunk build --release --offline --locked --features visualizer --dist $TMPDIR/dist
      cd ..
      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      cp -r $TMPDIR/dist $out
      runHook postInstall
    '';

    meta = meta // {
      description = "Rustmas web UI";
    };
  };
in
{
  inherit
    rustmas-webapi
    rustmas-animations
    rustmas-webui
    crabwrap
    ;
}
