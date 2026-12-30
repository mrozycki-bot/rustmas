Rustmas
=======

*Santa Crab is coming to town!*

Utilities for putting smart Christmas lights on your Christmas tree, written in Rust, inspired by
[Matt Parker's xmastree](https://github.com/standupmaths/xmastree2020).

The interface for controlling lights is provided by [pico-w-neopixel-server](https://github.com/krzmaz/pico-w-neopixel-server/),
which is meant to be installed on a RaspberryPi Pico W. You can use local visualizer
for testing purposes.

## Web UI preview
![Web UI Preview](./WebUI.png)

## Demo (YouTube) - old version lacking newer features
[![Demo](https://img.youtube.com/vi/UKONMvyDPdw/sddefault.jpg)](https://www.youtube.com/watch?v=UKONMvyDPdw)

Local development setup
-----------------------

### Running the project locally

For instructions on how to build and run Rustmas, see [webapi/README.md](webapi/README.md).

### Setting up your lights

If you are using physical lights, you need to connect them to a Raspberry Pi Pico W running
[pico-w-neopixel-server](http://github.com/krzmaz/pico-w-neopixel-server) or
[pico-usb-neopixel-driver](https://github.com/krzmaz/pico-usb-neopixel-driver), and capture their
positions with [our configurator](configurator/README.md). It takes pictures with a camera and
uploads them to the running Rustmas backend, which drives the lights, finds them in the pictures and
computes their positions, which the backend can start using right away. Other clients can do the same through the
[capture API](webapi/CAPTURE_API.md). Until you apply a capture, the backend uses an
example layout of 500 lights, which is enough to try the animations in the visualizer.

### Running checks

The checks run by CI are defined in the [`justfile`](justfile), so you can run them
locally with [just](https://github.com/casey/just). After installing it (for example
with `cargo install just`), run all of them with:

```
rustup target add wasm32-wasip2  # for the tests which build a plugin
just ci
```

Run `just` without arguments to list the individual checks. Linting everything
requires the system libraries listed in the [CI workflow](.github/workflows/rust.yml),
including OpenCV (version 4 or 5). If you don't have it, leave out the configurator:

```
just skip_configurator=true ci
```

### Git hooks

This repository has git hooks prepared that check simple conditions that might otherwise trip up
the CI setup. We recommend that you use them. In order to set them up, run the following command
inside the repository:

```
git config core.hooksPath .githooks
```

Deployment
----------

If you would like to use Rustmas to control your Christmas lights, you will first need to
[deploy our web application](webapi/DEPLOYMENT.md) to a local server and then
[capture the positions of your lights](configurator/README.md) with it.

Attribution
-----------

* [Christmas lights icons created by BomSymbols - Flaticon](https://www.flaticon.com/free-icons/christmas-lights)
* [Settings icons created by Freepik - Flaticon](https://www.flaticon.com/free-icons/settings)