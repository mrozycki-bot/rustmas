Rustmas WebAPI
==============

Rustmas WebAPI is the backend of the webapp that controls the Rustmas lights. The frontend is
provided by [Rustmas WebUI](../webui/README.md).

How several clients stay in sync is described in [STATE_API.md](STATE_API.md), capturing light
positions in [CAPTURE_API.md](CAPTURE_API.md).

Local development with Docker (recommended)
-------------------------------------------

You can use our provided [Docker build scripts](../docker/README.md) to develop
Rustmas or animations for it. Alternatively, you can follow the instructions
below to set up a local development environment from scratch.


Local development without Docker
--------------------------------

### Installing necessary tools

The dependencies of Rustmas need at least Rust 1.88 (CI uses 1.90.0). If you don't already have a
Rust toolchain installed, you can install it using rustup:

```
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

Then you will need to install `trunk` to serve the frontend code and add
a WASM target for Rust to compile the frontend. This can be done with:

```
cargo install trunk
rustup target add wasm32-unknown-unknown
```

You may also need to install additional dependencies. For example on ubuntu:

```
sudo apt install libxinerama-dev libxcursor-dev xorg-dev libgl1 libgl1-mesa-dev libudev-dev clang libclang-dev
```

Optionally, if you want to use animations with audio or MIDI support:

```
sudo apt install libasound2-dev
```

And if you want to run the configurator:

```
sudo apt install libopencv-dev
```

### Database

Rustmas WebAPI uses an SQLite database to store animation parameter values, and what plays, to
continue with it after a restart.
It runs appropriate migrations at startup, so for an initial run you only need
to provide an empty SQLite database file. One has been provided in the repository
as [`db.sqlite.example`](../db.sqlite.example) in the root of the project.
You just need to make a copy named `db.sqlite`.

```
cp db.sqlite.example db.sqlite
```

### Configuration file

In order to run WebAPI locally, you need to create a Rustmas.yaml file.
You can find an example with options explained in the [Rustmas.example.yaml](../Rustmas.example.yaml)
file. Simply make a copy of it and adjust it however you need.

```
cp Rustmas.example.yaml Rustmas.yaml
```

The light positions are in the database. Until you apply a [capture](CAPTURE_API.md), WebAPI uses the
layout of [`lights.csv.example`](../lights.csv.example), which is compiled into it.

### Upgrading from a version with a points file

If you used Rustmas before the light positions were kept in the database, your configuration has a
`points_path` under `controller`, which leads to a `lights.csv`. Keep both for the first start of the
new version: it imports the file as a capture and uses its points, and the log says so. The file is not
changed. From then on it isn't used, changing it has no effect, and you can remove `points_path` from
the configuration (the log reminds you) and then the file. If you remove `points_path` before that
first start, the backend uses the example layout instead: put it back and restart, which works until
you apply a capture.

### Building animations

Animations are WebAssembly plugins, which have to be built and packaged
separately. Add the WASM target they are compiled for, install the `crabwrap`
packaging tool, and run the build script:

```
rustup target add wasm32-wasip2
cargo install --path animation-wrapper
cd animations
./build_all.sh
```

This puts all the provided animations in `target/animations/`, which is the
plugin directory set in the example configuration file. See the
[animations directory](../animations/README.md) for more, including how to
create your own.

WebAPI does not scan the plugin directory on its own, so on the first run the list
of animations is empty. Once the app is running, press the *Refresh list* button
on the *Animations* page of the WebUI settings. Do the same whenever you add more
animations to the directory. If you rebuild an animation that is already on the list and running,
you can load the new version by clicking the *Reload* button at the bottom
of the parameters list on the right.

### Running WebAPI

Once everything is set up, you can start the WebAPI by running the folowing command
from the project root:

```
cargo run --release -p rustmas-webapi
```

WebAPI uses audio by default, to provide data to audio-enabled animations.
You can turn off that support by running the WebAPI without the additional
features:

```
cargo run --release -p rustmas-webapi --no-default-features
```

### Running WebUI

Once the WebAPI is running, you can start WebUI using [trunk](https://trunkrs.dev/).
In order to do that, run trunk serve from `webui` directory:

```
cd webui
trunk serve --features local,visualizer
```

> [!IMPORTANT]
> For this to work, you need `trunk` version 0.17.0 or newer. Earlier versions
> ignore the `--features` flag.

The `local` feature will cause WebUI to connect to a locally running WebAPI.

The `visualizer` feature will include an embedded visualizer in the app.
This is particularly useful for animation development, since it allows you to
run the entire system without physical lights. It also is the most convenient
way to produce mouse events for animations that make use of them (like Draw).

However, the visualizer is quite resource intensive, especially in a debug build,
so for testing on less powerful devices and/or with physical lights available,
you may choose to omit it:

```
trunk serve --features local
```

Capturing light positions
-------------------------

WebAPI also finds the positions of the lights: a client takes pictures, and WebAPI drives the lights,
stores the pictures, computes the positions and, on request, makes them the active ones without a
restart. The client for this is the [configurator](../configurator/README.md); the HTTP API is
described in [CAPTURE_API.md](CAPTURE_API.md). While a capture session holds the lights, changing the
animation or its parameters is refused. Sessions are stored in the `captures` directory, which the
optional `capture` section of `Rustmas.yaml` can change.

Deployment
----------

If you want to use Rustmas to control your Christmas lights, we recommend that you follow
the [deployment](DEPLOYMENT.md) instructions instead.
