Animation template
==================

This is an animation template for a Wasm animation plugin. It will produce
a cross-platform plugin, which can be compiled once and then used on any
deployment of Rustmas WebAPI, regardless of the target machine architecture.

Make a clone of this crate to create your own animation. Everything you
need is provided for you. For a simple animation, you will need to
provide your own implementation of the `new`, `update`, and `render`.

Optionally, you can add support for parameters by adding your own parameters
to the `Parameters` structure. You might add extra logic to `set_parameters`
if you need to do any pre-processing on new parameter values. For some common
paramters, like speed or brightness, you can specify a `Wrapped` type with
appropriate decorators.

You can also handle events by providing your implementation of the `on_event`
method. To add buttons to the animation's controls, set the `CustomTriggers`
type to an enum deriving `EnumSchema`. Pressing a button sends a
`CustomTrigger` event.

If your animation reacts to the pointer (`MouseDown`, `MouseMove` and `MouseUp` events, sent
when the user drags on the tree in the WebUI's visualizer), add `"pointer_input": true` to
`manifest.json`. The WebUI then starts it with dragging set to paint instead of orbiting the
camera. Leave it out otherwise; it defaults to `false`.

The texts of the animation (its name, and the names and descriptions of its parameters, their
options and its triggers) are English in the code. To translate them, add `locales/<language>.ftl`
files ([Fluent](https://projectfluent.org/)); `locales/pl.ftl` shows the names of the messages.
`crabwrap` packs them into the `.crab` file, and the WebUI shows them in the language chosen.

The backend stops an animation which fails, and turns the lights off: when it panics, when a
call takes longer than a second (three for `new`), when it needs more than 64 MB of memory, when its
schema or its parameters are larger than 1 MB, or when its frame rate is negative or not a number.
Frame rates above 60 count as 60, and pixels beyond the number of points are ignored. Keep in mind
that a Raspberry Pi is several times slower than your computer.

In order to build this plugin, you will have to install a `wasm32-wasip2`
Rust target. This requires Rust version 1.85 or newer.

```
rustup target add wasm32-wasip2
```