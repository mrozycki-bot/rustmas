# Rustmas Visualizer

## Running

Running the visualizer as a standalone native application is no longer supported.
The recommended way to use the visualizer is to [run is as a part of WebUI](../webapi/README.md#running-webui).
The following instructions are not guaranteed to work.

You can run the visualizer as a native binary with:

```
cargo run [--release] --bin rustmas-visualizer
```

Visualizer needs to be started after WebAPI.

## Controls

You can control the view of the visualizer with your mouse. Scroll to zoom,
move your mouse while holding the middle mouse button to move, move your mouse
while holding the right mouse button to rotate the view.

The mouse position and the left mouse button are passed on to the running
animation, which allows you to, for example, paint on the lights using the
Draw animation.
