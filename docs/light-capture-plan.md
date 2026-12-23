# Plan: light capture in the web backend (step 1)

Written 2026-12-03 for implementation agents. The work is on `feature/configurator-api`, which
branched from `fix/known-issues`.

## 1. Goal and scope

Move light detection and light position computation from `rustmas-configurator` into the WebAPI,
using native Rust image libraries. Clients send pictures over HTTP. The configurator becomes a
thin client that takes pictures and uploads them.

Out of scope: the iOS app, WebUI changes, multiple light configurations, detection improvements
(perspective correction and the like), authentication.

Later goals the design should not block:

- An iOS app replaces the configurator. The HTTP API is its contract.
- The web app will store several light configurations and switch between them.
- The web UI and the phone app will offer reviewing detections and rejecting wrong ones (4.5).
- Authentication will likely be added before the next Christmas deployment.

Threat model (owner, 2026-12-03): access to the machine is already heavily restricted, which is why
there is no authentication. Review and test for **accidentally** broken data that could crash the
software or give wrong results; don't spend much effort on deliberately malicious input.

## 2. Decisions agreed with the owner

| Topic | Decision |
|---|---|
| Camera | The configurator keeps OpenCV for camera capture and preview (iPhone via macOS Continuity Camera). The backend must not depend on OpenCV. |
| Light control | The backend drives the lights, using the endpoints in `Rustmas.yaml`. |
| Animations | A capture session takes over the lights. Animation and parameter changes are rejected. The previous animation resumes on release or timeout. One active session at a time. |
| Pictures | An off/on pair per light. JPEG or PNG. Clients downscale to about 1920 px on the long edge. All pictures are always saved on the backend. |
| Result | Review and download, then an explicit apply that backs up the old points file, writes the new one and reloads without a restart. Light count is set per session. A points file is still required at startup. |
| Features | 3D capture, 2D capture, redo of one side and centering move to the backend. `merge` is covered by sessions. `difference` becomes optional saved debug images. Sessions persist on disk. |
| Algorithm | Faithful port. Fix the known crash and indexing bugs. No other improvements. |
| Rejecting detections | Added 2026-12-03. After capture, a wrong detection can be rejected and later restored, through the HTTP API. The web UI and the phone app will offer it later; the OpenCV configurator does **not** get this feature. The measurement is kept. It replaces the owner's habit of setting confidence to 0 in view CSVs by hand. |
| Hardware | Must run well on a Raspberry Pi 4 dedicated to Rustmas. |
| Test data | The owner will hand historical captures to the implementation agents. |

## 3. Facts checked while planning

These describe the code before the work packages. Several have changed since, see their status
paragraphs in section 5.

- The configurator does **not build** on the development Mac: Homebrew has OpenCV 5.1.0 and the
  locked `opencv` crate 0.95.1 cannot compile against it, even with
  `OPENCV_PKGCONFIG_NAME=opencv5` or with unused modules turned off. The upstream changelog says
  newer releases support OpenCV 5; 0.102.0 supports 4.x and 5.x and needs Rust 1.88. Not yet tried.
- OpenCV 5.1.0 `BGR2GRAY` equals `(R*9798 + G*19235 + B*3735 + 16384) >> 15` (no mismatch on 4
  million random pixels). The `image` crate uses BT.709 weights (differences up to 33 levels), so
  do **not** use `to_luma8`.
- The default OpenCV erosion equals the minimum over the in-bounds 3x3 neighbourhood. From its
  source, `imageproc::morphology::grayscale_erode` with `Mask::square(1)` does the same.
- `minMaxLoc` returns the first maximum in row-major order; an all-zero image gives `(0,0)`, 0.
- `statistical::standard_deviation` asserts at least two values.
- `CombinedLightClient` succeeds if **any** client succeeds, and the visualizer feedback client is
  one of them. With **zero** clients it returns `ProcessExited`.
- `TtyLightClient` returns `Ok` after reopening a port without having sent the frame.
- `HttpLightClient` treats any HTTP response, including 404 or 500, as success.
- `image` 0.25.10 (Rust 1.88) has EXIF orientation support; `imageproc` 0.27.0 declares Rust 1.87
  and needs `image` 0.25.8 or newer. The lock file has `image` 0.25.2. CI pins Rust 1.90.0.
- Points are loaded once at startup and held in three places: `webapi/src/main.rs` (visualizer),
  `AnimationFactory` and the `Controller` render task.

## 4. Design

### 4.1 New crate `light-detection` (`rustmas-light-detection`)

Pure functions, no HTTP, no hardware.

Dependencies: `image` (no default features; `jpeg`, `png`), `imageproc` (no default features),
`nalgebra` 0.31, `itertools` 0.10, `statistical`, `csv`, `serde`, `thiserror`. The older versions
match the configurator so that the math ports unchanged. If `imageproc` or its dependency tree
does not build on Rust 1.90.0, write the erosion and circle drawing by hand and drop it.

Image side:

1. Decode JPEG or PNG, chosen by content, with size limits (max 4096 px per side). Apply EXIF
   orientation. Convert to RGB8.
2. Grayscale with the OpenCV formula in section 3.
3. Absolute difference of off and on pictures.
4. One 3x3 erosion.
5. First maximum in row-major order. `confidence = max / 255`.
6. Marking: circle of radius 20, 2 px thick, green if `confidence > 0.3`, otherwise red.
7. Debug stages, same names as today: `1_base_grayscale`, `2_led_grayscale`, `3_diff`,
   `4_eroded`, `5_eroded_marked`.

Steps 3 to 5 were **replaced on 2026-12-21**: only what gets brighter counts, a 3x3 mean takes the
place of the erosion (and of its name in the debug stages), and the confidence compares the brightest
spot with the second brightest elsewhere, see `light-detection/src/detect.rs`. On the historical
capture, compared with where the other views place each light, 1072 detections are within 30 px
(920 before) and 17 are more than 60 px off (40 before). `imageproc` is gone.

Math side: port `WithConfidence`, `mark_outliers_by_distance`, `normalize`, `merge_point`,
`merge_perspectives`, `interpolate_gaps`, `extrapolate_ends` and the CSV functions from
`configurator/src/capture.rs`, keeping thresholds, integer arithmetic and order of operations.

- 3D: per view `outliers(pixel distance) -> normalize`; then
  `merge -> interpolate -> outliers(3D) -> interpolate -> extrapolate`. **Replaced on 2026-12-21**
  by `light-detection/src/tree.rs`, which finds wrong detections along the whole string and by
  comparing the views, and takes out perspective (described at its top), so parity with the old code, here and in WP6, no
  longer applies to 3D positions. Since 2026-12-23 it finds the camera of every view
  (`light-detection/src/cameras.rs`: rotation, shift, scale and distance), so the sides need not be
  exactly 90 degrees apart, nor the camera straight or always as far away. It also puts views in
  order which were taken in another one than asked for; only the front must be the front, and the
  pictures must not be mirrored. With fewer than 20 lights seen from three sides there is no
  camera to find, and the views are taken as given. Predicting where a light appears in a view from
  the other three is typically off by 7 px instead of 19 on a capture of 400 lights whose right and left were
  swapped, and by 4 px instead of 8 on the historical one.
- 2D: `outliers -> normalize`; then `(x, -y, 0) -> interpolate -> extrapolate`.
- Points CSV: `x,y,z`, no header, `-1,-1,-1` for unconfident points.
- View CSV: `x,y,confidence` in pixels, no header, row i is light i.
- Centering: subtract `(x, y, z)` from every point.

Bug fixes (the only intended behaviour changes):

| Bug | Fix |
|---|---|
| A light that fails to turn on is skipped and shifts later indices. | Every index has a row. A skipped light is `(0, 0, 0.0)`. |
| Outlier marking panics with fewer than two distances between confident neighbours. | Return the points unchanged. |
| `normalize` returns an empty list (later panic) with fewer than two confident lights, or divides by zero if all share a pixel. | Typed error naming the view. |
| Extrapolation panics without two consecutive confident points. | Typed error. |
| `difference` writes to the parent of the output directory. | Gone with the command; debug images go inside the session. |

### 4.2 Taking over the lights (`animator`, `light-client`)

- The render task stays the **only writer** to the lights. Reservation and capture frames reach it
  as commands over a channel, so an animation frame can never overwrite a capture frame.
- API shape: `Controller::reserve_lights()` returns a handle that does not need the WebAPI's
  controller mutex. `handle.show(frame)` resolves when the frame is confirmed. Releasing or
  dropping the handle resumes rendering; the animation must not see the paused time.
- While reserved: no animation rendering; incoming events are dropped;
  `switch_animation`, `turn_off` and `set_parameters` return a new
  `ControllerError::LightsReserved` (`turn_off` must now return a `Result`).
- Confirmation: keep physical clients separate from the feedback client. A capture frame is
  confirmed only if **every** configured physical endpoint accepts it; it also goes to the
  visualizer. With no physical endpoints it is confirmed immediately (handle explicitly, see
  section 3). Retry for up to 10 s, which outlasts the 8 s HTTP backoff. Normal rendering keeps
  today's "any client" behaviour.
- Fix `TtyLightClient` to report `ConnectionLost` after reopening the port.
- Make `HttpLightClient` treat a non-2xx status as `ConnectionLost`. This also affects rendering.
- UDP cannot confirm delivery: "confirmed" means "sent". Document it. The same holds for TCP in a
  weaker way: success means handed to the operating system. A closed connection is noticed and
  reopened; a hung or vanished controller is not noticed.
- Confirmation attempts ignore the reconnect backoff and are paced about 500 ms apart.
- Frames are padded with black to at least the active point count, and to the longest frame sent
  since the backend started, so that no pixel past the end stays lit.
- A frame that some endpoint did not accept is resent about once a second while no newer frame is
  due (static animations and "off"), without rendering again.
- Frames use the backend's byte order and gamma. White and gray are unaffected by byte order,
  and the gamma matches today's.

### 4.3 Replacing points at runtime

- New `PointsStore` in `webapi`: the points path plus the current points. It is the only code that
  writes the active configuration, which is the seam for multiple configurations later.
- Make the point count in `Controller` and the points in `AnimationFactory` replaceable.
- Replace sequence: copy the old file to `<capture path>/backups/lights-<timestamp>.csv`; write a
  temporary file and rename it over the points file; if rename fails (Docker bind-mounts the single
  file), overwrite in place; update memory; re-instantiate the running animation with its
  **current** parameter values. If that fails, turn the animation off and say so in the response.
- The browser visualizer needs a page reload to show new positions (it already tolerates a
  changed frame length).

### 4.4 Sessions and storage (`webapi/src/capture/`: `service.rs`, `logic.rs`, `storage.rs`)

New optional config section, so existing `Rustmas.yaml` files keep working:
`capture: { path: captures, idle_timeout_seconds: 600 }`.

```
captures/
  backups/lights-<timestamp>.csv
  sessions/<id>/session.json
  sessions/<id>/<view>/attempt-<n>/
    img/off/000.jpg  img/on/000.jpg  img/marked/000.jpg  debug/000/<stage>.jpg
    reference_raw.jpg  reference.jpg  <view>.csv
```

- Files, not SQLite: no migration and no `.sqlx` changes. Write `session.json` atomically.
- Store uploaded bytes unchanged (`.jpg` or `.png`). Marked pictures may be written after the
  response, but all must exist before the view is reported complete.
- A redo creates a new attempt. The result uses the latest **completed** attempt of each view.
  Nothing is deleted except by deleting the session.
- Rejected light indices are stored in `session.json`, per attempt. They never change the pictures,
  the measurements or the view CSV. A new attempt starts with none.
- Generate session IDs (timestamp based, no colons) and validate them before building paths.
- "Active" and "lights ready" are not persisted. After a restart or timeout, a session has to be
  activated again.
- The idle timeout releases the lights, never the data. Each session request restarts it.
- Run decoding and detection with `spawn_blocking`.

### 4.5 Capture protocol

A view (`front`, `right`, `back`, `left`; 2D uses only `front`) expects one step at a time:
`light {index, off|on}`, then `reference` (all lights on), then `complete`.

1. `aim`: all lights gray(128) so the camera can be positioned.
2. `start`: new attempt; the backend sets the lights for step `light 0 off`.
3. The client waits for the settle delay, takes a picture and uploads it for the expected step.
   - `off` accepted: save, light that LED, expect `on`.
   - `on` accepted: save, detect, turn all off, expect the next `off` (or turn all on and expect
     `reference`).
   - `reference` accepted: save raw and marked reference and the view CSV; view complete.
4. Every upload that is accepted returns 200, even if setting the next lights failed; the response
   then has `lights_ready: false`. Uploads are refused until `sync` succeeds.
5. `skip`: record the current light as not detected and move on.

An upload is accepted only if the session is active, the view is the current one, the step matches
and the lights are ready. Otherwise 409, and the client reads the session status and continues from
there. This also covers lost responses. `aim` and `activate` clear `lights ready`. `skip` and
`sync` need an active session and the current view, but not ready lights. The current view and its
expected step are persisted. Deleting an active session releases the lights first.

**Reviewing detections.** Wrong detections (a reflection, something moving) are easiest to see as
marks far from the tree on the reference picture. Any light of a view's latest completed attempt
can be rejected or restored through the API. There is no client for this yet: the web UI and the
phone app will add it later, and the API must give them everything they need.

- When computing the result, a rejected light gets confidence 0.0 **before** the pipeline in 4.1,
  so it affects neither the bounding box nor outlier marking, and its position is filled in from
  the other views or by interpolation. This is exactly what editing the view CSV by hand did.
- It is a data operation: no active session is needed, the lights are not touched, and it works
  while another session is active.
- Results are computed on request, so a change shows at once. Points already applied stay as they
  are until `apply` is called again.

### 4.6 HTTP API

JSON, errors as `{"error": "..."}`, trailing slashes like the rest of the API. Types go in a new
`webapi-model` module. Success bodies must not have a field called `error`
(`ApiResponse` is untagged).

| Method and path | Purpose |
|---|---|
| `GET /capture/sessions/` | List sessions with state and size on disk. |
| `POST /capture/sessions/` | `{kind: "3d"\|"2d", light_count, debug_images}`; creates and activates. |
| `GET /capture/sessions/{id}/` | Status: active, lights ready, number of physical endpoints, current view, per view step and detected/skipped/rejected counts. |
| `POST /capture/sessions/{id}/activate/` | Take the lights again. Idempotent. |
| `POST /capture/sessions/{id}/release/` | Give the lights back. |
| `POST /capture/sessions/{id}/delete/` | Delete the session and its pictures. |
| `POST /capture/sessions/{id}/views/{view}/aim/` | All lights on. |
| `POST /capture/sessions/{id}/views/{view}/start/` | Start or redo a view. |
| `POST /capture/sessions/{id}/views/{view}/sync/` | Set the lights for the expected step again. |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/off/` and `.../on/` | Upload a picture (raw body). |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/skip/` | Skip a light. |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/retake/` | *Added in the WP4 review.* Expect the off picture of this light again. |
| `POST /capture/sessions/{id}/views/{view}/reference/` | Upload the reference picture. |
| `GET` on the picture paths, plus `.../lights/{index}/marked/` and `.../debug/{stage}/` | Fetch saved pictures of the latest attempt. |
| `GET /capture/sessions/{id}/views/{view}/csv/` | View measurements, as measured (rejections not applied). |
| `GET /capture/sessions/{id}/views/{view}/detections/` | `{width, height, detections}` of the latest completed attempt, per light `{index, x, y, confidence, detected, skipped, rejected}`. |
| `POST /capture/sessions/{id}/views/{view}/reject/` and `.../restore/` | `{lights: [index, ...]}`. Idempotent, all or nothing. Returns the detections. |
| `GET /capture/sessions/{id}/views/{view}/reference/raw/` | Reference picture without marks, for a client to draw on. |
| `GET /capture/sessions/{id}/result/` and `.../result/csv/` | Compute from completed views and return points (JSON or CSV). |
| `POST /capture/sessions/{id}/apply/` | Release this session's lights if held, then replace the active points. 409 if another session is active. |
| `POST /points/center/` | `{x, y, z}`; centre the **active** points (backup, write, reload). 409 while a session is active. |

Step responses: `{attempt, step, lights_ready, light_error?, detection?: {index, x, y, confidence}}`.

*Added in the WP4 review:*

- `retake`: like `skip`, it needs an active session and the current view, not ready lights. If the
  expected step is light `index`, `off` or `on`, the step becomes light `index` `off`, the lights are
  set for it and the answer is a step response. Any other step gives 409. Repeating it is harmless.
- `attempt` in step responses is the number of the attempt being captured. The picture uploads,
  `skip` and `retake` take it as an optional query parameter `attempt` and answer 409 if it isn't
  the latest attempt of the view, so that clients sharing a session don't mix attempts. Without it
  they behave as before.

`detected` means confidence above 0.3. `x`, `y`, `width` and `height` are pixels of the picture
with its EXIF orientation applied. `reject` and `restore` give 400 for an index outside the light
count (nothing changes); they and `detections` give 422 for a view without a completed attempt.

Status codes: 400 invalid input; 404 unknown session or picture; 409 wrong step, inactive,
another session active, or lights reserved (also from the existing `/animations/{switch,reload,turn_off}/`
and `/params/`, `/params/reset/`); 413 body too large; 415 not JPEG or PNG; 422 undecodable
picture, dimensions differing from the first picture of the attempt, missing view, or too few
detections; 503 lights not reachable in `start`, `sync` or `aim` (state unchanged).

Limits: body up to 15 MB (set `PayloadConfig`; the actix default is 256 KB). `light_count` from 1
to 21845 (the protocol length is a `u16` byte count).

### 4.7 Configurator

```
capture    [--server URL] [-c CAMERA] [-n 500] [--session ID] [--redo VIEW]... [-o lights.csv]
           [--apply] [--settle-ms 100] [--debug-images]
capture2d  same, default -o lights_2d.csv
center     [--server URL] [-x] [-y] [-z]
apply      --session ID
sessions   list | delete ID
```

- `--server` defaults to `http://localhost:8081/`.
- Per view: `activate`, `aim`, preview until Enter, `activate` again (the preview may outlast the
  timeout), `start`, then the loop in 4.5. `--session` skips completed views unless `--redo`.
- Keep `Camera` (with the grabber task), `Display` and the progress bar. Retry both captures of a
  pair. Downscale if the long edge exceeds 1920 px. Encode JPEG at quality 95.
- `lights_ready: false`: call `sync`. For an `on` step that keeps failing, warn and `skip`. For
  other steps, ask the user to check the lights and press Enter, as today.
- On 409, read the status, activate and sync if needed, then take a new picture.
- Warn if the backend reports no physical endpoints.
- Releases the session at the end and on Ctrl-C, and prints the session ID.
- No reviewing or rejecting of detections: that is for the web UI and the phone app (4.5).
- Removed: `-l`, `-s`, `--left/--right/--front/--back`, `--override`, `merge`, `difference`, and
  the input/output options of `center`. No import of old view CSVs.
- Client calls go in `webapi-client` (new `capture` feature). Remove dependencies the configurator
  no longer needs (`rustmas-light-client`, `lightfx`, `nalgebra`, `statistical`, `csv`).

## 5. Work packages

Each ends with `just skip_configurator=true ci` passing; WP0 and WP4 also need a full `just ci`.
Also check with Rust 1.90.0 (a rustup toolchain on the Mac since the work packages).

WP0, WP1 and WP2 are independent. WP3 needs WP1 and WP2. WP4 needs WP0 and WP3. WP5 and WP6 follow.
WP0, WP1 and WP3 all touch `Cargo.lock`.

### WP0: configurator builds again

Status 2026-12-03: implemented and reviewed. `opencv` 0.102.0 builds against
OpenCV 5.1.0 without `OPENCV_PKGCONFIG_NAME`, and `just ci` passes on the Mac (so the build
failure noted in section 3 is resolved). Also checked in an arm64 Debian 12 container with OpenCV
4.6.0 and Rust 1.90.0: format, workspace and WebUI clippy with `opencv410`, and tests pass;
`difference` agreed with OpenCV 5.1.0 on 30 synthetic PNG pairs. **Not yet verified:** the real CI
run (x86_64 Ubuntu), camera capture and the preview window.

- Upgrade `opencv` to a release supporting OpenCV 4 and 5 (try 0.102.0) with only the needed
  modules (`imgproc`, `imgcodecs`, `videoio`, `highgui`, plus `clang-runtime`). Check whether
  `OPENCV_PKGCONFIG_NAME=opencv5` is needed and document it.
- If that fails, stop and ask the owner about installing OpenCV 4 instead.
- Done when: the current configurator builds on the Mac and CI (Ubuntu, OpenCV 4) passes.

### WP1: `light-detection`

Status 2026-12-03: implemented and reviewed. Deviations from section 4.1: `imageproc` is 0.25.1
(0.27.0 forces a newer `wasm-bindgen` than `docker/frontend.dockerfile` pins) and is used for the
erosion only; the marking ring is drawn by hand. Beyond the bug table, these are errors now: views
of different lengths, pixel coordinates above 65535, blank lines inside a CSV file, a view file
whose last row has no line break, and a truncated JPEG. Commit `e34c619` was checked in an arm64
Debian 12 container with OpenCV 4.6.0 and Rust 1.90.0: format, workspace and WebUI clippy, tests
and a `wasm32-unknown-unknown` build of the WebUI with the visualizer pass. Not yet verified: the
real CI run (x86_64 Ubuntu), `trunk` bundling and the WebUI in a browser, real captures and the Pi.

- Create the crate as in 4.1; add it to the workspace.
- Tests: small PNG fixtures whose expected grayscale, erosion and maximum come from OpenCV
  (generate with Python `cv2`, commit pictures and numbers); ties, all-black and border cases; EXIF
  orientation; every row of the bug table; merge, interpolation and extrapolation on hand-computed
  inputs.
- Done when: tests pass and results on lossless input match OpenCV exactly.

### WP2: lights reservation and replaceable points

Status 2026-12-03: implemented and reviewed. API: `Controller::reserve_lights()` gives a
`LightsReservation` with `show(frame)`, `endpoint_count()` and `release()`;
`Controller::set_point_count`; `AnimationFactory::set_points`;
`Controller::without_event_generators` for tests. Added after review: the TCP, redirect, backoff,
padding and resend behaviour in 4.2. Playback with healthy lights sent the same frames as before
over mock HTTP, TCP and UDP lights. Not verified: Rust 1.90.0, Linux, CI, real lights, USB serial.
Known and left alone: two UDP endpoints cannot work, because both bind source port 1234.

- Implement 4.2 and the `animator` part of 4.3. Make `Controller` constructible in tests without
  audio or MIDI devices.
- Map `LightsReserved` to 409 in the existing services.
- Tests: no animation frame while reserved; resume without a time jump; events dropped; changes
  rejected; confirmation with zero, one and two endpoints, one failing (local mock servers); HTTP
  500 is a failure; point count change.
- Done when: behaviour without a session is unchanged apart from the two light client fixes.

### WP3: capture API

Status 2026-12-04: implemented and reviewed. Built: `webapi/src/capture/` (sessions, protocol,
review, results), `webapi/src/points/` (replacing and centring the active points),
`webapi-model::capture`, the `capture` config section and `webapi/CAPTURE_API.md`. Added after
review: the backup path and the state of the points file in write errors; overwriting in place only
for errors which mean the file cannot be replaced; skipping temporary files left by a crash; I/O
errors on a session give 500 instead of 404 and keep the lights; pictures are synced before a view
is complete and empty ones count as damaged; an optional `attempt` on `reject` and `restore`.
Verified on macOS: `just ci`, clippy on all targets (without the configurator) and the webapi tests
with Rust 1.90.0, and repeated test runs, also at background priority. The tests drive full sessions
over HTTP with synthetic pictures, with no lights and with mock HTTP lights. Not verified: Linux, CI,
the Pi 4 (including how long the picture sync takes there), a points file mounted into a container,
real lights and real pictures. The choices left open by this plan are in section 7.

- Implement 4.3 to 4.6; register services in `main.rs`; add the config section and show it in
  `Rustmas.example.yaml`.
- From the WP1 review: write view CSVs atomically and check their row count against `light_count`;
  show detected counts per view (two noise detections are enough to compute); run one detection at
  a time (peak memory about 130 to 175 MB for 12 to 17 megapixel pairs with debug stages).
- From the WP2 review:
  - Persist the step and `lights_ready: false` before awaiting `show`, and run accept, show and
    persist in a spawned task: a connection reset drops the handler future mid-way. Serialize
    requests per session.
  - Never hold the controller mutex across `show` (up to 11 s; clients need longer timeouts).
    Create the `show` future under the session lock and await it outside. `release(self)` takes
    ownership.
  - An older `show` that already succeeded can race a newer state change: keep a generation counter
    before setting `lights_ready`. `Released` and `Superseded` map to 409, `NotConfirmed` and
    `RenderTaskStopped` to 503 or `lights_ready: false`.
  - Apply and centre hold the controller mutex across the whole sequence. To reload, read the id and
    current values, and set them on the new plugin **before** `switch_animation` (not through
    `Logic::switch`, which restores saved values). `/animations/remove/` stays allowed, so the reload
    can fail.
  - `AnimationFactory` is private in `animations::Logic`, and the visualizer's points are an
    immutable `web::Data`.
  - A controller with no endpoint and no observer stops its render task on the first frame: tests
    with `lights: []` need an observer, as `main.rs` has.
- Rejecting and restoring (4.4 to 4.6). Tests: a rejection gives the same result as setting that
  confidence to 0.0 in the view; restoring gives the original result back byte for byte;
  rejections survive a restart; a redo starts clean; one bad index changes nothing; works without
  an active session; rejecting too many lights gives 422 on the result, not a crash.
- Write `webapi/CAPTURE_API.md` for the iOS app and the web UI: protocol, endpoints, picture rules
  and examples, including `curl` calls for reviewing and rejecting (there is no client for it yet).
- Integration tests with synthetic pictures: full 3D and 2D runs, redo, skip, wrong step, restart,
  timeout, second session rejected, path traversal, oversized and corrupt uploads, apply with
  backup and animation reload, centering, rename fallback.
- Done when: a full session can be driven with only HTTP calls, with `lights: []`.

### WP4: configurator rewrite

Status 2026-12-04: implemented and reviewed. Built: the new `configurator` (commands of 4.7,
OpenCV for the camera and the preview only), `webapi-client::capture` behind the `capture` feature,
no more `opencv410` or `opencv_features`; `just ci` now also tests the configurator, and
`skip_configurator=true` still leaves it out. Added after review: MJPEG streams are read undecoded
and other streams refused (decoding inside the grab made old frames look new); the preview and a
confirmation after the camera has been opened again; pictures of a light retaken when they don't
belong together, with the new `retake` operation and the `attempt` parameter in the capture API;
output files backed up and replaced through a temporary file; Ctrl-C while a stream is being opened;
and asking instead of stopping on HTTP 413. Verified on macOS: `just ci`,
`just skip_configurator=true ci`, clippy on all targets and the tests of the configurator,
`webapi-client` and `webapi` with Rust 1.90.0, the wasm32 build of the WebUI, repeated test runs,
and the configurator tests against OpenCV 5.1.0 and 4.14.0. Also end to end against the real backend
with a mock HTTP light and a simulated camera on 127.0.0.1: full 3D and 2D captures, apply,
centring, session commands, output backups, Ctrl-C (also while a stream is being opened) and resume,
redo, failing lights, a backend restart or long outage, a short idle timeout, lost requests and
answers, 413 from a proxy, broken, stalled, jittery (also with large noisy pictures, with both
OpenCV versions), too fast and non-MJPEG streams, and a camera which comes back with another size.
**Not verified:** a real camera (including Continuity Camera and how fresh its frames are), an MJPEG
application on a real phone, the look and focus of the preview window, real lights, x86_64, a Linux
host and CI. The choices left open by this plan are in section 7.

Linux, 2026-12-04, in a Debian 12 arm64 container (OpenCV 4.6.0+dfsg-12, FFmpeg 5.1.9, Rust
1.90.0): MJPEG streams over HTTP were refused as not MJPEG (codec `mjpe`), which the test
`a_stalling_mjpeg_stream_never_gives_an_old_picture` showed; fixed (section 7). Verified there with
the fix: `just ci`; the configurator tests more than ten times; and end to end, all inside the
container, with the release configurator (its preview window on a virtual X server, Return given on
standard input), a release `--no-default-features` backend, a mock HTTP light and a simulated
camera: everything listed above for macOS, with 48 of 48 pairs right in the noisy jitter scenario (51 bursts
of up to 49 held back frames), and also MJPEG parts without `Content-Length`. Refused: raw video
(y4m), raw H.264, H.264 in an MPEG transport stream, MPEG-4 in AVI and raw MPEG-4. As a control, a
configurator changed to decode inside the grab got 46 of those 48 pairs wrong, and failed the
stalling stream test.

- Implement 4.7. Delete `capture.rs` math and `cv.rs` detection.
- Remove the `opencv410` feature, `opencv_features` in the `justfile` and the CI argument (the
  version-dependent `cvt_color` call is gone). `skip_configurator` stays.
- Done when: it builds on Mac and CI, and runs against a local backend with a camera or video file.

### WP5: deployment and documentation

Status 2026-12-04: implemented. Both dockerfiles use Rust 1.90.0, `compose.yaml` mounts `captures`,
`.dockerignore` excludes `captures` at any depth, the nginx example allows 15 MB uploads and slow
answers, and the READMEs, `DEPLOYMENT.md` and `CLAUDE.md` describe capturing. Two changes to the
frontend image were needed which have nothing to do with capturing: `trunk` is installed with
`--locked`, as without it its dependency `lightningcss` no longer compiled, and the build tools are
compiled with less memory (section 7). Verified on the Mac: `just ci`; and with Docker Desktop
(arm64), `docker/build.sh` builds both images (through a separate builder with a memory limit); the
backend image holds all 31 animations, and each could be switched to; with `compose.yaml` (ports
changed, temporary files, `lights: []`) a 3D session with synthetic pictures over HTTP, rejecting and
restoring, apply (the rename over the mounted points file fails with `EBUSY`, it is overwritten in
place and the animation reloaded) and centering; sessions, backups, applied points and the animation
list survived restarting and recreating the container; the frontend image serves its files. Behind
nginx 1.27.3 and 1.26.3 a 4 MB upload got 413 with the old example and was accepted with the new
one, which lets a body of exactly 15 MiB through to the backend and not one byte more. **Not
verified:** x86_64, a Linux host (ownership of the mounted directory, SELinux), the Pi,
`proxy_read_timeout` with a slow backend, the deployment guide followed from start to end, the WebUI
in a browser and CI. The choices left open by this plan are in section 7.

Fixed after review, 2026-12-04: a capture through the nginx example failed, as nginx talked HTTP/1.0
to the backend, which refuses the `POST`s without a body which the capture client sent without
`Content-Length` (both sides changed, section 7); the root ownership of `captures/` on Linux is
documented; and smaller corrections of the documentation and the example. Verified with the release
configurator and a native `--no-default-features` backend, through nginx 1.26.3 in a container with
the example configuration (only the upstream host changed), a mock HTTP light and a simulated camera
on 127.0.0.1: 2D and 3D captures with `--apply`, with failing lights (`sync`, `skip`) and an
interrupted camera (`retake`), `apply --session`, `center`, `sessions list` and `delete`. The same
passed with the client change reverted and with the configuration without the fix; with neither,
`activate`, `release` and `delete` got 400. On nginx 1.26.3 and 1.27.3 `curl -X POST` without `-d ''`
got 400 through the configuration without the fix. With the existing backend image and volumes in
Docker Desktop's Linux VM (not a Linux host): another user could neither remove nor create files in
the `sessions/` and `backups/` which the container had made, a backend run as that user answered 500
to creating a session, applying and centering until `chown -R`; nginx tried `localhost` as `[::1]`
first; and after a points file mounted by itself had been replaced, centering reported success and
the new points were gone after a restart.

- `webapi/deployment/nginx.example`: `client_max_body_size 15m` for `/api/` (nginx default is 1 MB).
- `docker/compose.yaml`: volume for the captures directory. Both dockerfiles: pin the builder to an
  explicit Rust version of at least 1.88 (`image` 0.25.10 needs it). `rust:alpine3.20` is no longer
  in the official image list but ships Rust 1.94.1 (Docker Hub, 2026-12-03), so this is not
  urgent. Verify with `docker/build.sh`.
- Update the root, configurator, webapi and docker READMEs, `DEPLOYMENT.md` (disk space, captures
  path) and `CLAUDE.md` (layout, HTTP API, checks, open issues).

### WP6: verification with real data

Historical captures are private pictures of the owner's home: **never commit or upload them**.
Pass their location in an environment variable; keep these tests `#[ignore]`.

Status 2026-12-03: items 1 and 2 done by hand on all four sides of a 350-light capture (1400
pairs). No historical `lights.csv` exists; references were regenerated from the saved JPEGs with
the pre-migration code (commit `91a2ca2`, OpenCV 4.14.0) into `captures/reference-opencv4/` (see
its `README.txt`).

- Detection, Rust against that code: same verdict for all 1400 detections (350 lights, 4 views);
  1207 of 1210 confident positions within 3 px (99.75%), maximum 5.8 px; confidence within one
  level.
- The configurator of that day (`opencv` 0.102.0, before WP4) against that code, both on OpenCV
  4.14.0: identical.
- Positions: `compute_3d` output is byte identical to the old `merge` on the same view files.
- The original view CSVs differ from the regenerated ones because they were computed before the
  pictures were saved as JPEG, and they contain hand edits (below). Not an exact reference.

The owner set 32 wrong detections to confidence 0 by hand in these view CSVs; the rows are listed
in the `README.txt` of the reference folder. Without those edits, positions change by up to 0.15
units (94 of 350 lights by more than 0.05), which is why detections can be rejected (4.5).

1. Math parity: old view CSVs through the new 3D computation must reproduce the matching old
   `lights.csv` within 1e-9 (only if that file was not centred or edited afterwards, and all four
   view files have the same number of rows: unequal views are now an error).
2. Detection parity: run each saved off/on pair through the new code and, as a reference, through
   a Python `cv2` version of the old pipeline on the same files. Proposed bar: for at least 99% of
   lights the confident/unconfident verdict agrees, and confident positions are within 3 px. Differences
   are expected only from the JPEG decoders; investigate and report every outlier. The bar may
   fail without any bug: on synthetic 1080p pairs with large clipped glows, a one-level decoder
   difference moved the first maximum by more than 3 px in 8 of 150 cases (up to 52 px), while
   confidence differed by at most one level and no verdict changed.
3. Compare with the old view CSVs for information only: they were computed before the pictures
   were saved as JPEG, and the indexing bug may have left rows missing. Check row counts first.
4. Replay a complete historical capture through the HTTP API, then reject the hand-edited rows
   through the API. The result must stay within 0.01 units per light of
   `lights-with-hand-edits.csv` (0.006 measured with the new detection and math, outside the API).
5. Report picture sizes and disk use per session.
6. Provide a release-mode benchmark of one off/on upload at 1920x1080 for the owner to run on the
   Pi 4. Target: under 500 ms of backend processing per upload.

Status 2026-12-04: items 3 to 6 implemented, as two ignored tests in `webapi/src/capture/tests/`:
`replay.rs` (items 3 to 5) and `benchmark.rs` (item 6); the commands are in their module comments
and in `CLAUDE.md`. Results are below. Measured on macOS (M1 Pro, Rust 1.100.1, release). Verified
there: `just ci` and `just skip_configurator=true ci`, which skip the two tests and need no
captures; with Rust 1.90.0, clippy on all targets and the tests of `webapi` and `light-detection`
(`--no-default-features`). **Not verified:** the benchmark on a Pi 4 (the owner's to run, so the
500 ms target is open), running the replay on Linux or with Rust 1.90.0, and CI. The benchmark has
since run on Linux (below).

Both tests write into `target/private-capture-run`, which only the user can read, and remove it at
the end. An interrupted run leaves it, in the case of the replay with copies of the pictures, until
the next run of either removes it. Checked on the Mac by interrupting a replay with `SIGINT`: the
directory stayed (mode 0700), a benchmark started meanwhile waited without touching it, and the next
replay removed it. A fresh release build of the tests takes another 1.5 GB there.

- Item 3: all four original view CSVs have 350 rows, so none is missing. Against the measurements
  of the replay (1400 detections: 350 lights in 4 views): 1174 detections found by both and 189 by
  neither, 1 only in the original and 36 only now, 32 of which are the hand edits. Of those found by
  both, 1113 are within 3 px (median 0, maximum 35.4 px); confidence differs by up to 8 levels of
  255, hand edits aside.
  Positions with the hand edits rejected differ from `lights-from-original-csvs.csv` by up to 0.155
  units (median 0.011, 195 of 350 lights by more than 0.01). The old code alone differs as much
  between that file and `lights-with-hand-edits.csv` (0.154, 0.011, 197), so this comes from the
  measurements (camera frames then, saved pictures now), not from the new code.
- Item 4: met. After rejecting the 32 rows through the API, the positions are within 0.0059 units
  of `lights-with-hand-edits.csv` (median 0.00014, no light above 0.01). The measurements agree
  with the reference views as in item 2 (same verdict for all 1400, 1207 of 1210 within 3 px,
  maximum 5.8 px, confidence within one level). Without rejections the positions differ from
  `lights.csv` by up to 0.050 units (median 0.0002, 2 of 350 lights above 0.01). Both of those have
  the same pixel positions as the reference in every view: with the 3 detections which are more
  than 3 px apart taken from the reference views instead, the maximum is 0.0058 and no light is
  above 0.01 (checked once with temporary code). So a few pixels in one light can move others,
  presumably through the outlier limits, which are computed from all lights. A replay of 2800
  uploads and 4 reference pictures takes under 2 minutes without debug images, 3 with them.
- Item 5, 1920x1080 pictures, sizes in MB of 10^6 bytes:

  | Pictures of the 350-light session | Count | Mean size |
  |---|---|---|
  | off, on (uploaded, 4:2:0 JPEG of quality 95) | 1400 each | 0.44 each |
  | marked (written by the backend, 4:4:4) | 1400 | 0.49 |
  | reference as uploaded, and marked | 4 each | 0.61, 0.79 |
  | debug stages 1 to 5, if on | 1400 each | 0.39, 0.39, 0.23, 0.08, 0.12 |

  The session takes 1.91 GB (5.5 MB per light), with debug images 3.62 GB (10.3 MB per light);
  scaled to 500 lights 2.7 GB and 5.2 GB, a quarter of that for 2D. The view CSVs and
  `session.json` are negligible. The replay uploads the saved JPEGs. The configurator encodes its
  own from the camera frames (scaled down to 1920 px on the long edge, OpenCV, quality 95), which
  are the settings the saved ones have; other cameras and scenes give other sizes.
  `DEPLOYMENT.md` now gives the measured figures instead of the estimate.
- Item 6, **on the Mac, not Pi numbers**: milliseconds from sending an upload to its answer, over
  loopback, without lights, median / worst of 20:

  | Pictures | off | on | off, debug images | on, debug images |
  |---|---|---|---|---|
  | synthetic, 432 KB each | 18 / 20 | 54 / 55 | 19 / 20 | 96 / 99 |
  | one real pair, about 0.4 MB each | 17 / 18 | 52 / 59 | 17 / 24 | 105 / 107 |

  All are far below 500 ms here, which says little about a Pi 4. The reference upload, which syncs
  all files of the view and which the target isn't about, is the slowest: completing a view of 500
  synthetic lights took 1.9 and 2.4 s (0.65 GB on disk), with debug images 3.6 and 2.2 s (1.03 GB),
  in two runs. The exact command is in `DEPLOYMENT.md` (Processing speed).

Owner only (agents cannot do these): a full capture with real lights and the iPhone over
Continuity Camera; USB serial if used; the Pi 4 benchmark; centering with `Testing: Manual Sweep`.

### Linux checks, 2026-12-04

The final checks, all in Docker on the Mac (arm64), so on neither a Linux host nor x86_64:

- Debian 12 with OpenCV 4.6.0 and Rust 1.90.0: `just ci` passes with `CARGO_BUILD_JOBS=1` (with the
  default number of jobs the linker was killed for lack of memory in Docker's 7.75 GiB), as do
  clippy on all targets of the capture crates and a wasm32 build of the WebUI. The configurator
  needed a fix for MJPEG streams (WP4 and section 7).
- The upload benchmark of WP6 with synthetic pictures, in a container: off about 17 ms, on 86 ms,
  on with debug images 152 ms; the reference upload of a view of 500 lights 1.0 to 1.8 s. **These
  are not Pi numbers.**
- `docker/build.sh` rebuilt both images; the backend image listed all 31 animations and switched to
  each.

CI itself has not run on the capture work.

## 6. Risks

| Risk | Mitigation |
|---|---|
| Newer `opencv` crate still fails with OpenCV 5.1.0 | WP0 runs first and stops to ask. |
| Dependencies exceed Rust 1.90.0 | Check early; pin older versions or drop `imageproc`. |
| Disk fills on the Pi (about 2.7 GB per 3D session of 500 lights, 5.2 GB with debug images, measured in WP6) | Show size per session, delete endpoint, clear write errors. |
| Camera lag longer than the settle delay | `--settle-ms`; same 100 ms default as today. |
| WebUI actions fail during a session with only a console message | Accepted for this step (no WebUI changes). |
| Unauthenticated uploads on all interfaces | Accepted (see the threat model in section 1); size limits and strict path handling. Keep the design open to adding authentication. |

## 7. Assumptions to review

Choices made during implementation which this plan left open.

### WP3

- Starting a view while another is half done abandons the unfinished one: it stays on disk, but going back needs a new `start`.
- `create`, `status`, `activate` and `aim` answer with the session status; `release` and `delete` with `null`; the list is `{sessions}`.
- `apply` and `center` answer `{point_count, backup, animation: {state, ...}}`; `result` answers `{points}`; a step is `{type: "light", index, picture}`, `{type: "reference"}` or `{type: "complete"}`.
- `detections` include the number of the `attempt` they belong to.
- `reject` and `restore` take an optional `attempt` and answer 409 if it isn't the latest completed one.
- `reference/raw/` serves the latest completed attempt; the other picture `GET`s serve the latest attempt.
- A view without a completed attempt gives 422; a missing picture gives 404.
- The lights stay gray after the reference picture.
- `start` creates the attempt only once the lights have confirmed the first frame.
- Every request about a session, status polls included, restarts its idle timeout; listing does not.
- Damaged stored data gives 422, and such sessions can still be released and deleted.
- If the files of a session cannot be accessed, requests give 500 and keep the lights; `release` still works.
- Pictures are synced to disk together when a view completes, so that upload is slower; a power loss mid-view can leave pictures empty (422).
- A linked points file stays a link and keeps its permissions; replacing it fails if the old file is missing (no backup possible).
- The points file is overwritten in place only if replacing fails with `EBUSY`, `EXDEV`, `EPERM`, `EACCES` or `EROFS`.
- `apply` releases the lights before writing, so a failed write leaves them released.
- Marked pictures are written before the response.
- Uploads shorter than their `Content-Length` are rejected with 400 (actix treats an early close as the end of the body).
- `idle_timeout_seconds: 0` is a startup error.
- `POST /points/center/` is not safe to retry blindly: every call moves the points again.

### WP4

- Resuming captures an unfinished view again from its first light, as the camera may have moved.
  Within one run the same attempt is continued after trouble which leaves its pictures valid. A redo
  which was started but not finished is captured on resume even without `--redo`.
- A fresh frame is taken so: wait for the lights to be confirmed plus the settle delay, drop the
  first frame grabbed after that, then take the first one whose grab had to wait at least 15 ms (a
  frame from a buffer doesn't). If none does within 3 s, a video file gives its next frame, while a
  camera or stream fails (for example one faster than about 65 frames per second). A network which
  is permanently slower than the stream cannot be noticed this way.
- Streams are only read if they are MJPEG: with the FFmpeg backend they are not decoded while
  grabbing, and the JPEG pictures are decoded afterwards; one without start and end markers is a
  camera failure. Other codecs are refused rather than warned about, as delayed pictures (H.264
  frame threading) cannot be noticed and would give wrong positions without any sign. Anything that
  isn't an existing regular file or a `file:` URL counts as a camera or stream.
- A stream is MJPEG if OpenCV names its codec `MJPG` (in either case) or `mjpe`. The latter was
  found on Linux: OpenCV 4.6.0 (Debian 12; Ubuntu 24.04 has the same
  `modules/videoio/src/cap_ffmpeg_impl.hpp`) answers `CAP_PROP_FOURCC` with the codec tag of the
  container, and without one, as over HTTP, with the first four letters of FFmpeg's name of the
  codec, here `mjpeg`. For such a stream 4.7.0 and later give `MJPG`, as they look up a tag for a
  name which isn't four characters long (read in the sources of 4.7.0 to 4.11.0, 4.14.0 and 5.0.0).
  Of the codecs of FFmpeg 5.1.9, only `mjpegb` has another name which begins with `mjpe`. A stream
  of it without a tag would be accepted, and then each of its packets refused as a broken picture,
  as they don't start like JPEG (read in FFmpeg's decoder; no such stream was tried). `jpeg`, which
  4.6.0 gives for JPEG-LS, whose pictures start and end like JPEG ones, stays refused. With 4.6.0
  `CAP_PROP_FORMAT=-1` works: the packets of a stream over HTTP were byte for byte the pictures
  which had been sent.
- No picture is taken during the first second after the camera has been opened.
- Camera failures are retried; after three in a row the camera is opened again (three failed
  openings ask the user), the lights are turned gray, and the preview is shown until Return, which
  only counts while a picture is shown. If the camera now delivers frames of another size, or a frame
  of another size arrives at any time, the view is captured again from its first light after asking,
  and the camera is opened once more first. Another camera of the same size is for the user to notice
  in the preview.
- Both pictures of a light are taken again (`retake`) if, since the off picture was taken, more than
  60 s have passed, the camera was opened again or the user was asked something. While the lights
  for an on picture aren't ready, age alone doesn't retake, so that a failing light reaches the skip.
  After three retakes of one light for age alone the user is asked.
- The "three failed attempts" before skipping a light are three `sync` calls answered with 503
  (each about 10 s of retrying in the backend), after the upload answer which reported that the
  lights weren't ready. They are counted per light: neither a success in between nor a retake starts
  the count over. Requests without an answer don't count.
- Other light failures (`aim`, `start`, other steps) ask the user after three attempts.
- Uploads, `skip` and `retake` name the attempt. After an answered `start`, only the attempt of that
  answer is captured.
- An unreachable backend is retried for as long as it takes (pauses up to 5 s; Ctrl-C stops).
  Before anything is captured, three attempts are made. If uploads or syncs keep getting no answer
  from a backend which otherwise answers, the user is asked after ten.
- Three refused requests in a row for a light step (400, 415, 422) ask the user, who can retry or
  type `s` to skip the light. Backend failures (500) and eight conflicts (409) in a row ask too. A
  picture refused as too large (413, usually a proxy) asks at once, and the same attempt goes on.
- When there is a question and standard input is closed, the capture stops with a resume hint.
- Ctrl-C waits up to 15 s for a request which is on its way, then releases. A second Ctrl-C quits
  at once. Streams and video files are opened off the main thread, so Ctrl-C works meanwhile;
  cameras of the computer are opened on the main thread, as macOS requires. Exit codes: 130 after
  Ctrl-C, 1 after a failure.
- The camera is opened, and has to deliver a frame, before a session is created. A session found
  after a lost answer to creating it is only used if no view has been started in it.
- With `--session`, a given `-n` has to match and `--debug-images` only warns. `--redo` needs
  `--session`. `--server` works before and after the command.
- At the end the lights are released, then the result is computed. With `--apply` it is applied
  before the output file is written, so that the backend's backup has the old content even if that
  file is the active points file. An existing output file is first copied to
  `<name>.backup-<date>-<time>[-n].<extension>` next to it (before applying), and the new one is
  written to a temporary file which is renamed over it; a link stays a link. A read-only file, one
  which isn't a regular file, or a directory in which no file can be created is refused before
  anything is captured. If applying fails, the file is written anyway; if both fail, both are told.
- Skipped lights are listed from the detections of the view. Fewer than half of the lights
  detected gives a warning.
- `center` refuses an offset of zero. It is never repeated: after a lost answer the active points
  are read to tell whether it has happened.
- Client timeouts: 30 s, uploads of lights 60 s, the reference picture, `apply`, `center`, listing
  and deleting 5 minutes. Redirects are not followed.
- The `justfile` enables `rustmas-webapi-client/capture` itself, so that the client is linted and
  tested without the configurator too.
- Uploads are scaled down with OpenCV's area interpolation.
- Added to the capture API in review (4.6): the `retake` operation, the optional `attempt` query
  parameter of uploads, `skip` and `retake`, and `attempt` in step responses.

### WP5

- The images use `rust:1.90.0-alpine3.20`: the version CI pins, on the Alpine release used before.
  The runtime stage of the backend image keeps using the same image as its builder. `wasm-bindgen-cli`
  and `wasm-opt` are still installed without `--locked`, as they built.
- The build tools of the frontend image are compiled with `CARGO_PROFILE_RELEASE_LTO=false` and
  `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`: they only run while the image is built. Measured with the
  builder limited to 3.5 GB of memory and 4 CPUs: the `trunk` crate, with the settings of its own
  release profile (fat LTO, one codegen unit), stayed at about 3.3 GB, thrashing at the limit, and
  had not finished after more than two hours. With more memory those settings were not tried. With
  the new ones the three tools were installed in about 8 minutes, with the limit raised to 6.5 GB and
  6 CPUs; the builder reached that limit (which counts the file cache) without anything being killed
  for lack of memory. Less memory was not tried with the new settings. The backend image built within
  3.5 GB and 4 CPUs.
- The captures volume is a bind mount of `captures/` in the root of the repository, like the other
  mounts, rather than a named volume: backups and pictures are at hand on the host.
  `capture.path` has to keep its default.
- The backend container still runs as root. On Linux everything it creates in `captures/` therefore
  belongs to root, even below a directory made with `mkdir -p captures`: the user needs `sudo` to
  remove files there, and a backend run natively from the root of the repository, which uses the same
  directory, cannot create sessions or backups, so apply and centering fail until
  `sudo chown -R "$USER" captures`. `docker/README.md` says so; the user the container runs as is
  left as it was.
- The points file stays mounted by itself, so apply and centering overwrite it in place. The backups
  are on the captures volume, so they survive the container. If the file is replaced on the host, the
  backend needs a restart; this is documented, not changed.
- nginx: `client_max_body_size 15m` (the limit of the backend) and `proxy_read_timeout 300s` (the
  longest timeout of the configurator), both for `/api/` only. Request buffering stays on. The limit
  covers all of `/api/`, so plugin installs through nginx, which its default of 1 MB limited before,
  now reach the backend's own limit of 10 MB for `/animations/install/`.
- A `POST` without `Content-Length` over HTTP/1.0 is refused by actix with 400, and the example
  configuration let nginx 1.26 and 1.27 talk HTTP/1.0 to the backend. Both sides are changed: the
  example sets `proxy_http_version 1.1`, and the capture client sends an empty body with
  `Content-Length: 0` (reqwest 0.11.27 leaves the header out even for an empty body), so that it also
  works behind an older configuration or another such proxy. The backend is unchanged.
  `CAPTURE_API.md` tells other clients to send the header, and its `curl` examples do.
- The example passes requests to `127.0.0.1:8081` instead of `localhost:8081`, as the backend listens
  on IPv4 only and nginx tries `[::1]` first.
- The disk space in `DEPLOYMENT.md` repeats the estimate of section 6, checked against the sizes of
  synthetic 1080p pictures only. WP6 measures real ones.

### WP6

- The replay and the benchmark are ignored tests of `webapi`, which has no library, so that they
  use the test backend. They are run with `cargo test --release`; there is no `just` recipe, as
  they are not checks of CI.
- The captures are named by `LIGHT_CAPTURES_DIR` (not `RUSTMAS_*`, which the backend reads as
  configuration), an absolute path. The directory of a view is the one with its view CSV. Without
  the variable, or with one which names no captures, the replay fails with a message; the
  benchmark then times synthetic pictures only, and fails only for a wrong directory.
- The hand-edited rows are those in which `views/` and `views-with-hand-edits/` of the reference
  folder differ; the test requires each difference to be a confidence set to 0. They are the 32
  which the `README.txt` there lists.
- A distance is the Euclidean one between the rows of two points files. Only the bound of item 4
  and the steps of the protocol make the replay fail; the other comparisons are printed.
- The saved reference pictures have the old marks (no unmarked one was kept) and are uploaded as
  they are. Positions don't depend on them.
- Both tests write into `private-capture-run` below `target/` of the repository, not into the
  temporary directory, which on Linux may be shared or in memory; `LIGHT_CAPTURES_WORK_DIR` (an
  existing directory, absolute) puts it elsewhere, such as on the disk of the captures. It has mode
  0700, and a run which copies real pictures fails if that cannot be set. A run holds a lock on a
  file next to it, so a second one waits; whoever gets the lock removes a directory of that name
  left by an interrupted run, and nothing else. Nothing removes it after an interruption until then.
  A directory left in another place stays until a run uses that place again.
- `LIGHT_CAPTURES_DEBUG_IMAGES=1` turns debug images on in the replay. Sizes are sums of file sizes,
  as the session list reports them.
- Failures of the two tests don't quote detections or rows of the captures.
- The benchmark times the whole request as its client sees it. It creates a 2D session of 500
  lights, uploads one pair 21 times as lights 0 to 20 and leaves out the first. With real light
  controllers the time to set the lights comes on top. With the synthetic pictures it then uploads
  the other lights of the view and times the reference picture once, without a verdict; not with the
  real pair, to copy it no more than needed. Exceeding 500 ms is reported, not a failure. A debug
  build is refused. The tests' client now waits 5 minutes for an answer (before: 2), as the
  configurator does for that upload.
- Its synthetic pictures are made to have about the size of real ones. They keep the full colour
  resolution (the `image` encoder has no 4:2:0), unlike uploads of the configurator; on the Mac the
  times are close to those of the real pair.
