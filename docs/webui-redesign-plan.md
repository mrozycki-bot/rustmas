# Plan: the winter-night WebUI and a WebGL2 visualizer

Written 2026-12-21 for implementation agents and the owner. It describes the new design of the
WebUI (`webui`) and how to build it: first the restyled Yew frontend on top of the current Bevy
visualizer, then a new visualizer drawn with WebGL2 in the same `visualizer` crate, then the
removal of Bevy.

The mockups are a design canvas the owner has (private to them):
<https://claude.ai/artifact/A2S56qCcP9G9NS7MZdPWQe>. Pictures of every screen are in
[`webui-redesign/screens/`](webui-redesign/screens), and the prototype code behind them in
[`webui-redesign/reference/`](webui-redesign/reference) (see section 3.4). The mockups are a
design, not code to ship: they are HTML and JavaScript, the WebUI stays Rust and Yew.

## 1. Goal and scope

A WebUI that looks like a winter night: a procedurally grown spruce with the real lights on it,
standing on snow under a starry sky, with the controls on translucent panels around it. It keeps
every use case of today's WebUI:

- switching animations and turning the lights off,
- changing an animation's parameters (live), saving, resetting and reloading them, and sending its
  custom triggers,
- a 3D view of the lights with a camera the user controls, also by touch,
- the settings: event sources (restart, generator parameters) and animations (install, refresh the
  list, remove).

It must work on desktop and on phones. On a phone the default view is the tree alone, and the
controls open in a bottom sheet.

Out of scope then: authentication, capture sessions in the WebUI beyond showing that the lights are
reserved, 5.1 (they came later, in Settings → Captures), several light configurations, the phone configurator app (`configurator-app/`).

## 2. Decisions

From the owner (2026-12-21):

| Topic | Decision |
|---|---|
| Look | The tree is grown like the one on the owner's market poster (its generator is `reference/poster-tree.py`); the background is the early drafts of the second poster: starry night, distant blurred lights, snow on the ground. |
| Phones | Simplified default view, controls revealed by a button. |
| Frontend | Stays Yew, restyled. |
| Visualizer | Replaced by a WebGL2 renderer written in Rust, **in the existing `visualizer` crate** (`rustmas-visualizer`), still behind the WebUI's `visualizer` feature. Bevy is removed. |
| Order | The restyled UI ships first, on the Bevy visualizer; the renderer replaces Bevy afterwards. |

Answers of the owner to the first version of this plan (2026-12-21):

| Topic | Decision |
|---|---|
| Fonts | Bundled into the WebUI (4.1). |
| Docker | `docker/frontend.dockerfile` builds the WebUI with `--release` (5.5). |
| `webui/style.css` | Removed (5.5). |
| Default drag mode | Plugins declare pointer input with an optional manifest field, `"pointer_input": true`; such animations start in "Drag paints" (7). No animation ids in the WebUI. |

Alternatives that were considered and rejected: keeping Bevy (same amount of scene work, plus a
large wasm, slow start on phones, a second app loop and an engine upgrade every few months, and
snow particles would need compute shaders that WebGL2 does not have), three.js (adds a JavaScript
toolchain to a Rust-only build and to Nix), Canvas 2D as in the mockup (only approximate depth,
likely too slow on phones at full density).

## 3. Facts checked while planning

### 3.1 The WebUI today (`webui/src`, Yew 0.21, yew-router 0.18)

- Routes: `/` (animation list, parameters, visualizer), `/settings` and `/settings/:section`
  (`events`, `animations`). `main.rs`, `animations/`, `controls/`, `settings/`.
- Parameters are rendered from the animation's schema (`ValueSchema`: `Number{min,max,step}`,
  `Color`, `Enum{values}`, `Speed`, `Percentage`; each `ParameterSchema` has `name` and an optional
  `description`) by `controls/parameter_control*.rs`. Changes are sent with `set_params`, debounced
  by 100 ms on `input` and forced on `change`; the full set is always sent (`set_parameters` in the
  guest ignores JSON that does not deserialize). Custom triggers come from
  `schema.custom_triggers` and are sent as `Event::CustomTrigger`.
- Speed uses a slider from -2 to 2 mapped to -5x..5x by `raw_to_speed`/`speed_to_raw` in
  `controls/speed_control.rs`; keep that mapping. Colours offer warm whites from
  `lightfx::Color::kelvin(2200..=2800)` in a `<datalist>`.
- Switching with unsaved changes asks with `window.confirm` (`animation_list.rs`).
- Camera views: keys F, R, B, L (ignored while typing in text fields, `is_text_input` in
  `animations/visualizer.rs`) send a `CameraView` through `CameraControl`.
- Styles: `style_dark.css` (used) and `style.css` (not linked from `index.html`).
- Client calls (`webapi-client/src/lib.rs`): `list_animations`, `switch_animation`,
  `turn_off`, `get_params`, `set_params`, `save_params`, `reset_params`, `reload_animation`,
  `send_event`, `events_schema`, `set_events_params`, `restart_events`, `discover_animations`,
  `install_animation` (form with `file`), `remove_animation`, `get_points`, `frames()` (feature
  `visualizer`).

### 3.2 The visualizer today (`visualizer`, Bevy 0.14, about 500 lines)

- `run_with_camera_control(api, points, receiver)` starts a Bevy app on `<canvas id="visualizer">`.
  Each LED is a sphere (radius 0.025) with its own `StandardMaterial`; positions are
  `(x, y, -z)` of the points file. HDR camera at `(0, 0, 3)` looking at the origin, bloom 0.3,
  linear fog from 2.0 to 3.5, black clear colour.
- Frames: websocket at `visualizer/frames/`; each binary message is the RGB bytes of all LEDs in
  index order; the client answers `[1]` for the next frame (`api.rs`).
- Camera: orbit with the **right** mouse button, pan with the middle one, zoom with the wheel.
  There is **no touch input**, so on a phone the camera cannot be moved.
- `send_mouse.rs` sends `MouseDown`, `MouseUp` and `MouseMove { ray_origin, ray_direction }`
  (ray in the points' coordinates, z negated back) to `/events/send/` while the **left** button is
  used, whatever the animation. Interactive animations (Draw, the manual sweep test) use them.
- `src/bin/visualizer.rs` is a native binary that the README says is unsupported.
- `just test` excludes the crate because it is slow to build; it has one test,
  `camera_views_position_and_orient_around_tree`.
- A debug build of the WebUI with the visualizer was 89 MB of wasm (`webui/dist`, 2026-12-20).
  `docker/frontend.dockerfile` runs `trunk build` **without `--release`**; Nix builds with it.

### 3.3 The API

- `webapi_model::Animation` has only `id` and `name`. The plugin manifest (`PluginManifest`, stored
  whole in `animation_plugins.manifest`) also has `tags`. The bundled plugins use `1d`, `2d`, `3d`,
  `rainbow`, `audio`, `midi`, `interactive` and `testing`. Exposing them needs no migration.
- Only Draw handles pointer events (`MouseDown`, `MouseMove`, `MouseUp`). The `interactive` tag is
  also on MIDI Wave and the two test animations, which react to MIDI or triggers, so the tag does
  not tell whether an animation wants the pointer.
- `crabwrap` copies `manifest.json` into the `.crab` file as it is. The backend parses it into
  `PluginManifest` (unknown fields are ignored; there is no `deny_unknown_fields`) and stores that
  struct, serialized, in `animation_plugins.manifest`.
- While a capture session holds the lights, `/animations/{switch,reload,turn_off}/`, `POST /params/`
  and `/params/reset/` answer 409. Today the WebUI only logs that to the console.
- The visualizer needs a page reload after new points (open issue in `CLAUDE.md`).

### 3.4 The reference files (`docs/webui-redesign/reference/`)

| File | What it is |
|---|---|
| `mockup-main.dc.html` | The mockup's markup, CSS and behaviour (all screens, one component; desktop and phone through a container query at 900 px). Source of the exact colours, sizes and wording. Written for the design canvas' template format: `{{...}}` holes, `<sc-if>`, `<sc-for>`. |
| `mockup-scene.js` | The prototype renderer of the mockup, Canvas 2D: tree growth, light colours for a few animations, sky, ground, snow, orbit camera. Port the **algorithms** (tree growth, sky), not its drawing method. It has debug helpers (`stats`, `renderOnce`). |
| `poster-tree.py` | The generator of the poster's tree (numpy, offline, high quality). The reference for the look: whorls, branches, twigs, needles, needle colours, lights lighting the needles near them. |

## 4. Design

### 4.1 Look and tokens

| Token | Value | Use |
|---|---|---|
| Night | `#04081d` | Page background behind the scene. |
| Sky | `#03061a` → `#0b1438` (55 %) → `#1c2a5e` at the horizon | Sky gradient. |
| Panel | `rgba(8,13,38,.76)` + `backdrop-filter: blur(16px)`, border `1px rgba(243,198,107,.2)`, radius 18 px, shadow `0 18px 50px rgba(0,0,0,.35)` | Every panel ("glass"). |
| Text | `#f6ecd6` (cream) | Body text. |
| Muted | `#b9bfd8`, small labels `#9aa1c4` | Secondary text; both pass 4.5:1 on the panel. |
| Gold | `#f3c66b`; hover `#ffd98a`; text on gold `#1b1406`; light gold text `#ffe1a0`; headings `#f6cf7c` | Accent, primary buttons, selection. |
| Selected row | `rgba(243,198,107,.15)` background, `#ffe1a0` text | Lists, tabs, segmented choices. |
| Danger | border `#ff9b8a`, text `#ffc2b8` | Confirming a removal. |
| Display font | Kaushan Script, 400 | Only the "Rustmas" wordmark and panel headings, with a soft gold glow (`text-shadow: 0 0 18px rgba(243,198,107,.45)` on the wordmark). |
| UI font | Nunito 400–800, 15 px base | Everything else. |
| Radii | 12 px controls, 14 px segmented groups, 18 px panels, 24 px phone sheets, 999 px chips | |

Both fonts are under the SIL Open Font License. The WebUI often runs on a home network without
internet, so the font files are **bundled** (owner's decision) (woff2, copied by trunk with `data-trunk rel="copy-dir"` or
`copy-file`) instead of linking Google Fonts, and keep the licence texts next to them.

Controls: buttons at least 44 px high (touch targets); visible focus ring
`outline: 2px solid #f3c66b; outline-offset: 2px`; icons are inline stroke SVGs (power, gear,
search, sliders, chevrons, rotate, plus, minus, upload, trash), never emoji. Sliders use
`accent-color: #f3c66b`. Honour `prefers-reduced-motion` (no auto-rotate, no falling snow, no
transitions; frames from the backend are still shown, they are the content).

### 4.2 Desktop (wider than 900 px) — `screens/desktop-*.jpg`

The scene fills the window; everything else floats on it.

- **Top bar** (no background): left, a gold four-point star and the wordmark "Rustmas" (34 px);
  centre, a pill "● Now playing **Rainbow Spiral**" (the dot glows gold, grey when off, the text
  then reads "Lights off"); right, the buttons "⏻ Off" and "⚙ Settings" (glass, the active one
  highlighted).
- **Animations panel**, left, 300 px wide, from 92 px below the top to 24 px above the bottom:
  heading "Animations"; a search field ("Search 31 animations", the real count); filter chips; the
  list, one row per animation with a dot that glows gold on the one playing (`aria-current`).
  Chips come from the tags (3.3): **All, Rainbow, 3D, Audio & MIDI, Interactive, Testing**. "All"
  hides the `testing` ones unless the search matches them; those rows carry a small "test" label.
  (The mockup's chips Fire, Classic and Calibration were invented before checking the tags; use the
  real ones.)
- **Parameters panel**, right, 348 px: a small "PARAMETERS" label, the animation's name as a
  heading, an "Unsaved" pill while there are unsaved changes; one control per schema parameter
  (4.4); then "Actions" with one button per custom trigger; a footer with **Reload**, **Reset** and
  **Save** (gold). With the lights off: "The lights are off. Pick an animation to turn them on." With
  no parameters: "This animation has no parameters." and no footer.
- **Camera bar**, bottom centre: Front F, Right R, Back B, Left L (the key shown in a small `kbd`),
  a separator, **Auto-rotate** (toggle, on by default), zoom out, zoom in, **Reset**. For an
  animation that takes pointer input it adds a segmented choice **Drag orbits / Drag paints**
  (4.6, 7.1).
- **Settings** replaces the two panels with one glass panel (max 980 px wide, centred, same top and
  bottom): a side navigation (Back, heading "Settings", Events, Animations) and the content. The
  tree stays visible, blurred, behind it.
  - *Events*: heading "Event sources", "Beats, sound and MIDI that animations can react to.",
    a **Restart events** button, then one card per event generator from `events_schema` (its name
    as the card title, its parameters as controls; generators with no parameters are left out, as
    today).
  - *Animations*: "Install an animation" with a drop zone ("Choose a .crab file" / "Drop a file
    here or choose one", accepts `.crab`, also by drag and drop) and an **Install animation** button
    disabled until a file is chosen; "Installed animations" with "N registered." and **Refresh
    list**; a grid of rows with a trash button each. The trash button turns the row into
    **Remove** / **Keep** (no browser dialog).
- **Toasts**: a small glass pill under the top bar for 2.4 s after an action ("Parameters saved",
  "Lights turned off", "Removed Beats", errors). Use `role="status"`; errors use `role="alert"`
  and stay until dismissed.

### 4.3 Phone (900 px wide or less) — `screens/phone-*.png`

- **Default**: the tree fills the screen (centred, about 60 % of the height). Top: star, wordmark,
  and icon buttons for Off and Settings. Bottom: a glass pill with the glowing dot and the current
  animation's name, and a gold **Controls** button. Dragging the tree orbits, pinching zooms.
- **Controls** open a bottom sheet, 66 % of the height, radius 24 px on top, with three tabs
  (Animations, Parameters, View) and a chevron that closes it. The tree moves up into the
  remaining space (top 34 %); the visualizer is told where to frame it (5.2 `set_focus`).
  - Animations and Parameters: the same content as the desktop panels.
  - View: "Camera view" with Front, Right, Back, Left as four equal buttons, then Auto-rotate,
    zoom out, zoom in, Reset, the drag mode for animations that take pointer input, and "Drag the tree to
    orbit, pinch to zoom."
- **Settings** is a sheet from 72 px below the top to the bottom, with the navigation as a row
  (Back, Events, Animations) and the same content in one column.

Use a CSS container query on the app's root (`container-type: inline-size`) or a media query with
the same 900 px breakpoint; one component tree serves both layouts, as in the mockup.

### 4.4 Parameter controls

| Schema | Control | Value shown |
|---|---|---|
| `Speed` | Slider -2..2 step 0.05 with the existing mapping; under it "◀ Reverse", "Paused", "Fast ▶". | `1.00×` |
| `Percentage` | Slider 0..1 step 0.01. | `75%` |
| `Number{min,max,step}` | Slider. | Two decimals (or as many as `step` has). |
| `Enum` with up to 3 options | Segmented buttons (`role="radiogroup"`). | — |
| `Enum` with more | Styled `<select>`. | — |
| `Color` | Round swatches: the warm whites 2200, 2400, 2600, 2800 K (`lightfx::Color::kelvin`), white, red, green, blue; the selected one has a gold ring; then "Custom…" opening the native colour picker. | `#FFA757` |

Each control has its name in bold, the description (if any) in muted 13 px text under it, and a
visible or screen-reader label. Keep the debounce and the full-set sending of 3.1.

### 4.5 Behaviour changes from today

1. Switching with unsaved changes shows an inline prompt in the parameters panel instead of
   `window.confirm`: "Switch to **X**? Your unsaved changes to Y will be lost." with **Switch**,
   **Save, then switch**, **Keep editing**. On a phone it opens the Parameters tab.
2. Removing an animation asks inline (4.2), not with a dialog.
3. Errors are shown (toast or the 409 banner of 5.1), not only logged.
4. Dragging with the left button or one finger orbits the camera. Pointer events are sent only in
   "Drag paints" mode (4.6, 7.1); today they are sent on every left drag.

### 4.6 Scene

- Sky: the gradient of 4.1, about one star per 2,600 px² (some warm, a few brighter four-point
  ones), 70 blurred discs of distant market lights in warm colours (and a few blue and violet),
  mostly near the horizon, and a warm haze at the horizon.
- Ground: snow from just under the tree's base, gently undulating, `#a9b8de` at the edge fading to
  `#1a2146` at the bottom, with a pool of the lights' average colour under the tree.
- The tree: section 5.3. Bulbs: a white-hot core in the LED's colour, a coloured halo, and a faint
  wide glow that tints the needles around them. Off LEDs are dark.
- Falling snow: small flakes drifting down and sideways, in front of everything.
- Camera: orbits the tree's axis; pitch limited to about -8°..35°; zoom 0.6x..2.2x; views Front,
  Right, Back, Left ease to their angle; auto-rotate turns slowly (about 0.12 rad/s) and stops on
  any drag or view button.
- "Drag paints": a drag sends `MouseDown`, `MouseMove` rays and `MouseUp`, like `send_mouse.rs`
  today; the canvas shows a crosshair cursor.

## 5. Implementation

### 5.1 Phase 1: the restyled WebUI (on Bevy)

1. **Tags in the API.** Add `tags: Vec<String>` with `#[serde(default)]` to
   `webapi_model::Animation` and fill it from `db_plugin.manifest.tags` in `list` in
   `webapi/src/animations/logic.rs` (the only place one is built; discover, install and remove
   return `list`'s result). `webapi-model` is
   also used by `configurator-app/`; the default keeps it compatible. Add a test that the list
   carries the tags. In the same change add `pointer_input` (7.1) to `PluginManifest`,
   `webapi_model::Animation` and `animations/draw/manifest.json`, mention it in
   `animation-template`'s README, and test that a manifest without it reads as `false`.
2. **Layout.** One home component with the scene as the full-window background and the panels of
   4.2 and 4.3 as siblings; keep the router (`/`, `/settings/:section`), but render settings inside
   the same page so the scene keeps running. Replace `style_dark.css` with the new stylesheet
   (classes as in `reference/mockup-main.dc.html`: `glass`, `btn`, `btn gold`, `item`, `chip`,
   `panel`, `dock`, `sheet`, …). Bundle the fonts (4.1).
3. **Components** to add or rewrite: animation panel (search, chips, list), parameters panel with the
   inline switch prompt, controls of 4.4 (reuse the existing ones' logic), camera bar, phone sheet
   with tabs, Controls button, toasts, settings with the inline removal and the drop zone.
4. **Lights reserved.** Map a 409 from switch, reload, turn off, `POST /params/` and reset to a
   banner "The lights are in use by a capture session" (with the action that was refused), instead
   of silently ignoring it. Check whether `webapi-client` returns the status in its error; extend
   the error type if not.
5. **The Bevy canvas** fills the window behind the panels: give the window
   `fit_canvas_to_parent: true` and make the canvas `position: absolute; inset: 0`. The camera bar
   in this phase offers only the four views (that is all `CameraControl` can do); auto-rotate,
   zoom buttons, touch and the drag modes come with phase 2. Hide those buttons until then.

Done when: every use case of section 1 works on desktop and in a 390×844 phone viewport against a
backend with `lights: []`; the panels match the screenshots; `just ci` and `just clippy-webui` pass.

### 5.2 Phase 2: the WebGL2 renderer (in `visualizer`)

Crate layout (same package name, `rustmas-visualizer`):

| Module | Content |
|---|---|
| `lib.rs` | The public `Visualizer` type (below). |
| `tree.rs` | Growing the tree from the points (5.3). Pure Rust, no web types; unit tested natively. |
| `camera.rs` | Orbit camera: yaw, pitch, distance, focus, easing to views, auto-rotate, view and projection matrices, `ray(x, y)` for pointer events. Pure Rust, tested. Use `glam` for the maths. |
| `sky.rs` | Painting the sky and ground layer (5.4). |
| `gl/` | Context, shaders, buffers, the draw passes (5.4), context loss. |
| `frames.rs` | The websocket of 3.2 (`ewebsock` can stay, or `web_sys::WebSocket`), decoding RGB frames. |

Public interface (the WebUI's component owns it; no Yew types in the crate):

```rust
pub struct Visualizer { /* Rc<RefCell<Inner>>, runs its own requestAnimationFrame loop */ }

impl Visualizer {
    pub fn new(canvas: HtmlCanvasElement, points: Vec<(f32, f32, f32)>, frames: Url,
               options: Options) -> Result<Self, Error>; // Error if WebGL2 is missing
    pub fn set_points(&self, points: Vec<(f32, f32, f32)>);   // regrows the tree
    pub fn set_focus(&self, focus: Focus);   // where the tree sits in the canvas (fractions)
    pub fn set_view(&self, view: CameraView);
    pub fn orbit(&self, dx: f32, dy: f32);   // in CSS pixels
    pub fn zoom(&self, factor: f32);
    pub fn set_auto_rotate(&self, on: bool);
    pub fn reset_camera(&self);
    pub fn ray(&self, x: f32, y: f32) -> ([f32; 3], [f32; 3]); // origin, direction, points space
    pub fn set_reduced_motion(&self, on: bool);
}
impl Drop for Visualizer { /* stops the loop, closes the websocket, frees GL objects */ }
```

The component handles pointer events itself (one handler for mouse, touch and pen: drag orbits or,
in "Drag paints", sends `MouseDown`/`MouseMove`/`MouseUp` with `ray`; two pointers pinch to zoom;
wheel zooms), the keys F/R/B/L, the camera bar and the phone sheet's focus. It renders only while
the canvas is visible (IntersectionObserver or `document.hidden`) and resizes on a
`ResizeObserver`, with the device pixel ratio capped at 2 (1.5 on large screens).

Remove `src/bin/visualizer.rs`, `bevy`, `bevy_tasks`, `clap`, `tokio` and the `x11`/`ktx2`/`zstd`
features with them. Keep `CameraView` (the WebUI uses it). Port the camera-views test. Remove the
crate from the exclusions of `just test`.

### 5.3 Growing the tree from the points

Inputs: the LED positions (points file, roughly within -1..1). Output: needle segments (two
vertices each, with colour data), branch and trunk segments, and for each LED where it sits. Use a
fixed seed so the same points always give the same tree. Port from `poster-tree.py` /
`mockup-scene.js`:

1. **Frame.** Axis: the vertical line through the mean x, z of the points (the points are usually
   centred). Height: from a little below the lowest LED (base) to a little above the highest (tip).
   Work in tree units, `y = 0` at the base and `1` at the tip.
2. **Envelope.** Radius per height: in bands of about 0.05, the 90th percentile of the LEDs'
   distance from the axis, plus a margin; smoothed and made non-increasing towards the tip. Fall back
   to the poster's cone `R(y) = 0.335 · ((1 - y) / 0.95)^0.92` (in tree units) where a band has too
   few LEDs.
3. **Whorls.** From `y = 0.055` up to 0.975, spaced `0.017..0.026 · (1 - 0.35 y)`; 5–8 branches per
   whorl (3–5 near the top), evenly around with some jitter. Each branch: length
   `R(y) · 0.72..1.15`, rising more near the top (elevation from about 0.05 rad at the bottom to
   0.75 at the top), drooping quadratically (0.32 → 0.12 of its length), with a small curl and
   wobble.
4. **Branches to the lights.** For each LED, find the branch whose outer part passes closest; bend
   that branch, or add a twig from it, so that the LED sits on its outer half. LEDs near the axis
   get short twigs from the nearest branch. This is the difference from the mockup, where the
   lights were placed on generated branches.
5. **Twigs and needles.** Twigs alternate left and right at 40–62° from the branch, shorter towards
   its tip, some with second-order twigs. Needles on twigs and on the outer two thirds of branches:
   short segments (about 0.02 tree units) pointing outward and slightly up. A leader of a few needle
   clusters on top. A trunk from below the ground to about 60 % of the height.
6. **Needle data.** Per needle: base colour from dark old spruce `(0.020, 0.060, 0.026)` to fresh
   tips `(0.075, 0.18, 0.055)` by how far out it is on its twig, with random variation and a little
   blue; ambient occlusion by distance from the axis relative to the envelope
   (`0.04 + 0.96 · clamp(r / R(y) · 1.08)^2.8`); a snow flag for some upward-facing needles on the
   upper side of lower branches (about 13 % of those); the indices and weights of the 2–3 nearest
   LEDs (for 5.4).

Size: about 100,000–150,000 needles on desktop and half on phones (a quality setting). Check the
growth time in release builds; it runs once per points load, and may be spread over a few frames.

### 5.4 Drawing (WebGL2)

1. **Sky and ground**: painted once per resize into an offscreen 2D canvas (`sky.rs`, as
   `paintSky` and the ground in the mockup) and drawn as a full-screen textured quad. The ground's
   edge follows the tree's base on screen, so repaint it (or draw the ground as its own quad) when the
   focus or pitch changes. The light pool under the tree is a soft additive ellipse in the average
   colour of the LEDs.
2. **Tree**: one static vertex buffer of needles (lines, or thin quads for widths over 1 px, as
   WebGL line widths above 1 are not supported everywhere), branches and trunk; depth test and depth
   write on. The vertex shader lights each needle with a fixed moonlight term (from the camera's
   upper left) plus the colours of its nearest LEDs, read with `texelFetch` from an **LED texture**
   (one texel per LED, RGB, updated for every frame) and weighted by distance. This is the effect of
   `poster-tree.py`'s light field and what makes the tree glow in the colours of the animation.
3. **LEDs**: instanced quads facing the camera, colour from the LED texture, additive blending,
   depth test on and depth write off, so needles in front hide them. A white-hot core, a halo, and a
   second, larger and fainter sprite for the glow. Size in world units with a minimum in pixels.
   Optional later: a real bloom pass on an HDR target.
4. **Snow**: a few hundred points in a box around the tree, moved in the vertex shader by a time
   uniform (fall and sway), drawn last; none with reduced motion.
5. **Frames**: on a websocket message, upload the RGB bytes to the LED texture, then answer `[1]`.
   Render on every animation frame while the camera moves or snow falls, otherwise only when a
   frame arrives.
6. **Robustness**: handle `webglcontextlost`/`webglcontextrestored` (rebuild GL objects from the
   kept CPU data); if WebGL2 is unavailable, show the static sky with a short message and keep the
   rest of the UI working.

### 5.5 Phase 3: clean up

- Delete the Bevy code and the binary; update `visualizer/README.md` and the `visualizer` row and
  the visualizer notes in `CLAUDE.md`; delete `webui/style.css` (owner's decision; it is
  not linked from `index.html`).
- CI (`.github/workflows/rust.yml`) installs system libraries partly for Bevy (X11, udev). Check
  which are still needed after the removal (ALSA stays for `events`, OpenCV for the configurator)
  and drop the others only after `just ci` passes without them in a container.
- `docker/frontend.dockerfile`: build with `--release` (owner's decision). After changing it, run
  `docker/build.sh` as `CLAUDE.md` says.
- Nix: `Cargo.lock` changes are picked up; rebuild `nix build .#rustmas-webui` (or the package
  that builds the web UI) in the `nixos/nix` container. If `wasm-bindgen` changes version, update
  the matching `wasm-bindgen-cli` in `nix/packages.nix`.

## 6. Checks

- `just ci` and `just clippy-webui` after every phase; `cargo clippy --all-targets` for the tests.
  Optionally lint the crate for `wasm32-unknown-unknown` too.
- Unit tests (native): tree growth is deterministic; every LED lies within a small distance of a
  branch or twig; the tree stays inside the envelope plus a margin; camera views and easing; rays
  for the centre and corners of the screen; frame decoding (short, long and empty frames).
- In a browser (the built-in one is enough), against `cargo run --release -p rustmas-webapi
  --no-default-features` with `lights: []` and `trunk serve --features local,visualizer`:
  every flow of section 1 at 1440×900 and at 390×844 (mobile emulation, touch), switching with
  unsaved changes, the 409 banner (start a capture session through the API), reduced motion, a lost
  WebGL context (`WEBGL_lose_context`), the Draw animation in both drag modes.
- Measure and report: release wasm size before and after removing Bevy; frame time on desktop and in
  mobile emulation; tree growth time. Target 60 fps on desktop; on phones a quality setting that
  keeps above 30.
- Never exercised by an agent and to be reported as such: a real phone, real lights, a Pi serving
  the WebUI.

## 7. The default drag mode

The owner wants "Drag paints" to be the default for animations such as Draw, without the WebUI
knowing animation ids. Decided by the owner on 2026-12-21:

### 7.1 The plugin declares it in its manifest

- A new optional manifest field, `"pointer_input": true`, meaning "this animation reacts to pointer
  events; dragging on the tree should paint by default". `PluginManifest` gets
  `#[serde(default)] pub pointer_input: bool`, and `webapi_model::Animation` gets the same field
  (also `#[serde(default)]`), filled in `list`.
- `animations/draw/manifest.json` sets it. The template's README mentions it for third-party
  plugins. No change to the WIT interface or the guest API, so no plugin needs rebuilding beyond
  Draw's manifest, and `animation-template`'s pinned rev need not move.
- Compatibility: older backends ignore the field; manifests without it mean `false`. Rows already
  in the database were stored without it and read as `false` until Settings → Animations →
  Refresh list re-reads the manifests; the pull request that adds the field must say so.
- The WebUI shows the **Drag orbits / Drag paints** choice only for animations with
  `pointer_input`, and starts them in "Drag paints". The user's last choice per animation is kept
  in `localStorage` and wins over the default.

Rejected: the `interactive` tag (3.3: it is on animations that ignore the pointer); a new tag such
as `pointer` (tags are for filtering and display, and a typo would fail silently); asking the
plugin at run time through its schema (changes the guest API, needs every plugin rebuilt and the
template's rev moved, for a fact that never changes while the plugin runs).

## 8. Status on 2026-12-21

All three phases are implemented in one change (not yet committed), with these deviations:

- **The lights on the tree.** Each light gets a twig from the nearest branch whose outer half
  passes within 0.12 tree units, or a branch of its own from the trunk; branches are not bent.
  A light far from the others (the first point of `lights.csv.example`, at `(-1, -1, -1)`) so gets
  one long branch.
- **Width.** The camera also backs off until the crown (98 % of the needles) fits in 72 % of the
  canvas's width, or the tree would fill a phone's width.
- **Needles** are instanced quads (48 bytes each) with a minimum width of 0.9 device pixels; wood
  uses the same pass. 131,500 needles around the example points at desktop density, 68,000 at
  phone density; growing takes 88 and 50 ms natively in release.
- **Ground.** The snow's edge passes under the front of the lowest branches (the base offset by
  0.3 tree heights towards the camera), not under the base itself.
- **Drag modes** are kept in `localStorage` under `rustmas.drag-mode.<animation id>`.
- The fonts are Google Fonts' Latin and Latin Extended woff2 subsets (Nunito as one variable
  font, 400–800), four files of 13–39 KB in `webui/fonts/` with their licences and a README.

Checked in the built-in browser against `rustmas-webapi --no-default-features` with `lights: []`
and `trunk serve --features local,visualizer`: at 1440×900 and 390×844, switching animations,
changing parameters (sent to the backend), the "Unsaved" pill and the inline switch prompt with
"Save, then switch", settings (events, the inline removal), the 409 banner (a capture session
created through the API), the WebGL2 scene with live frames, orbit by dragging, zoom buttons,
auto-rotate stopping on a drag, Draw in both drag modes (`MouseDown`, `MouseMove`, `MouseUp` sent
only in "Drag paints"), a lost and restored WebGL context, the phone sheet moving the tree up.
Frame times in a debug build on the owner's Mac: 8.3 ms median, 10.3 ms at the 95th percentile,
at 1440×900 (canvas 2160×1350) and 390×844 (780×1688), i.e. the display's 120 Hz. A debug build
of the WebUI with the visualizer is 7.4 MB of wasm (89 MB with Bevy); a release build 1.3 MB
(0.5 MB gzipped). The release size with Bevy was not measured.

Not checked: reduced motion in a browser (the camera's handling is unit tested), uploading a
`.crab` file through the drop zone, the CI workflow's system libraries without Bevy (still
installed), the Nix and Docker builds, a real phone, real lights, a Pi serving the WebUI.

## 9. The BeOS pixel look (2026-12-21)

The owner chose the "BeOS pixel" theme from the theme mockups (the canvas's "Theme ideas" page)
to **replace** the winter-night look. The layout, behaviour and API of sections 4.2–4.6 and 5 are
unchanged; only the look is. Where sections 4.1 and 5.4 describe colours, fonts, glass panels or
glowing bulbs, this section wins.

**Windows** (`webui/style.css`, which replaces `style_dark.css`; `webui/src/window.rs`):

- Each panel is a grey (`#dcdcdc`) window with a 1 px frame, a bevel lit from the top left
  (`--raised`; pressed things use `--sunken`) and a hard 3 px drop shadow. On top of it, at its
  left, sits the yellow (`#ffcb00`) BeOS title tab with the window's name: Animations,
  Parameters, Camera, Settings; on a phone the controls sheet has one tab, "Controls". The panels'
  own tabs are desktop-only (`window::panel_tab`).
- Windows that can close have a close box in their tab, a real button with a 44 px touch area:
  the phone's controls sheet (it replaces the chevron) and Settings (it goes back to the tree).
  The others have none. The CSS class of a window is `window` (it was `glass`).
- Buttons are bevelled grey; the default button (`btn gold`) is yellow with a 2 px black outline;
  a button that is on, a selected row or tab is pale blue (`#c8d4f0`) with dark blue text and, for
  rows, a dotted outline. Fields and the search box are sunken white. Every corner is square,
  including the list's dots. Focus rings are blue (`#2f5fb8`), as are sliders.
- The wordmark is Silkscreen 700 in yellow with a hard black shadow, beside a pixel sparkle;
  headings are Silkscreen, everything else Pixelify Sans, both bundled (`webui/fonts/README.md`).
- The keys F, R, B, L are no longer printed in the camera bar (they are in the buttons' titles),
  so that it stays on one line between the panels.

**Scene** (`visualizer`):

- The picture is drawn at half the CSS size (`Options::pixel_size`, 2 CSS pixels per pixel; it
  replaces `dpr_max`) without antialiasing, and the page enlarges the canvas with
  `image-rendering: pixelated`. The WebUI uses needle densities of 0.45 (desktop) and 0.3 (phone).
- The sky (`sky.rs`) is pixel art: nine hard bands from `#080c28` to `#30468c`, single-pixel
  stars, seven five-pixel sparkles, a moon with two craters (at 68 % of the width, between the
  tree and the parameters on a desktop) and two layers of stepped hills. Textures use `NEAREST`.
- The snow (`background_fs`) has a stepped edge (four-pixel steps), a white top row and six bands
  getting darker; under the tree, a stepped pool tints the snow towards the lights' hue.
- The ground and the tree are dithered (`DITHER` in `gl/shaders.rs`: ordered Bayer 4×4, in a
  gamma of 2 so that the dark tree keeps its shades) to 9 and 12 levels per channel.
- Each light is a cluster of whole pixels (`LIGHTS_FS`): a 3×3 core with a white highlight on
  brighter lights, a seven-pixel cross at 55 % and a 5×5 square at 30 %, added to the picture.
  There is no wider glow pass any more. Snowflakes are squares of one or two pixels.

Checked in the built-in browser against the owner's running `rustmas-webapi` (`lights: []`) and
`trunk serve --features local,visualizer`: the desktop (1440×900) with Rainbow Spiral and the
manual sweep test, the phone (390×844) with the controls sheet and its close box, settings on both
with Settings' close box. `cargo fmt`, `just clippy-webui`, clippy and the tests of the
visualizer pass. Not measured: frame times and the release wasm size with the new look; not
checked: Firefox and Safari (`image-rendering: pixelated`, the variable pixel font), a real phone.
