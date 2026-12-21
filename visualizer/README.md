# Rustmas Visualizer

The 3D view of the lights in the WebUI (feature `visualizer` of `rustmas-webui`): a spruce grown
procedurally around the lights, standing on snow under a starry sky, drawn with WebGL2. The design
and the choices behind it are in [`docs/webui-redesign-plan.md`](../docs/webui-redesign-plan.md)
(sections 4.6 and 5.2 to 5.4).

It is a library: the WebUI creates a `Visualizer` on its canvas with the positions of the lights
and the URL of the frames websocket, and drives the camera through its methods. There is no
standalone binary.

| Module | Content |
|---|---|
| `tree.rs` | Growing the tree from the lights (whorls, branches, twigs, needles, a twig to every light). Pure Rust, tested natively. |
| `camera.rs` | The orbit camera: views, easing, auto-rotate, zoom, rays for pointer events. Pure Rust, tested natively. |
| `sky.rs` | Painting the sky into a 2D canvas. |
| `gl/` | WebGL2: shaders, buffers and the draw passes. |
| `frames.rs` | The websocket of frames (RGB bytes of every light), with reconnection. |

## Controls (in the WebUI)

Drag the tree to orbit (left mouse button or one finger), scroll or pinch to zoom. The camera bar
has the four views (also the keys F, R, B and L), auto-rotate, zoom and reset. For an animation
whose manifest sets `"pointer_input": true`, such as Draw, dragging paints instead: the WebUI sends
`MouseDown`, `MouseMove` (a ray in the points file's coordinates) and `MouseUp` events; the camera
bar switches between "Drag orbits" and "Drag paints".

## Tests

```
cargo test -p rustmas-visualizer
cargo test --release -p rustmas-visualizer reports_the_size -- --ignored --nocapture
```

The second one reports the number of needles grown around `lights.csv.example` and how long it
took.
