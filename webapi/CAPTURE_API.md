Light capture API
=================

This is the HTTP API for finding the positions of the lights from pictures. A client (the
configurator, a phone app, the web UI) takes the pictures. The backend drives the lights, stores
the pictures, finds the lights in them, computes their positions and, on request, makes those the
active ones.

* [Overview](#overview)
* [Conventions](#conventions)
* [Pictures](#pictures)
* [The capture protocol](#the-capture-protocol)
* [Endpoints](#endpoints)
* [Reviewing detections](#reviewing-detections)
* [Results](#results)
* [Errors](#errors)
* [Writing a client](#writing-a-client)
* [Stored data and configuration](#stored-data-and-configuration)

Overview
--------

A **session** captures one set of lights. A `3d` session consists of four **views**, the pictures
taken from the `front`, `right`, `back` and `left` of the tree. A `2d` session, for a flat layout,
has only the `front` view.

Every try at a view is an **attempt**. For each light, an attempt needs two pictures taken from
the same spot: one with all lights **off** and one with only that light **on**. It ends with a
**reference** picture with all lights on.

At most one session is **active**, which means it holds the lights: no animation is rendered,
events are dropped, and changing the animation or its parameters (`/animations/switch/`,
`/animations/reload/`, `/animations/turn_off/`, `/params/`, `/params/reset/`) is answered with
409. The animation resumes when the session releases the lights, is deleted, or has been idle for
too long (10 minutes by default). Sessions and their pictures stay on the backend until deleted.

Looking at a session and reviewing its detections never needs it to be active.

Conventions
-----------

* All paths below are relative to the backend, for example `http://localhost:8081`. Behind the
  nginx setup from [DEPLOYMENT.md](DEPLOYMENT.md) they start with `/api`.
* **Trailing slashes matter.**
* Send `Content-Length: 0` with a `POST` which has no body (with curl: `-d ''`, as in the examples).
  Over HTTP/1.0 the backend answers 400 without it, and a proxy may talk HTTP/1.0 to the backend:
  nginx 1.26 and 1.27 do, unless configured as in [`nginx.example`](deployment/nginx.example).
* Requests and responses are JSON, except for pictures and CSV files. JSON requests need
  `Content-Type: application/json`.
* Errors have a status code and the body `{"error": "message"}`. A successful response never has
  a field called `error`.
* Light indices start at 0.
* There is no authentication.

The examples use these variables:

```sh
SERVER=http://localhost:8081
```

Pictures
--------

* Upload a picture as the **raw request body** (not as a form). The `Content-Type` is ignored: the
  format is told by the content.
* **JPEG or PNG.**
* At most **15 MB** (15 × 1024 × 1024 bytes) and at most **4096 pixels** on each side. Clients should
  downscale to about **1920 pixels on the long edge**, which is enough for detection and much
  faster on a Raspberry Pi.
* The EXIF orientation is applied. All pixel coordinates and picture sizes in this API refer to the
  picture **after** that.
* All pictures of an attempt, the reference included, must have the **same size** as its first one.
  The next attempt can use another size.
* The backend stores uploaded pictures unchanged.
* Keep the camera still for the whole view, and fix exposure, white balance and focus if the
  camera allows it: the light is found as the largest difference between the two pictures of a
  pair.
* Take a picture only after the response which set the lights has arrived, and then wait a moment
  (the configurator uses 100 ms by default) for the lights and the camera to catch up. Make sure
  that the camera really delivers a picture taken after that, and not one which has been waiting in
  a buffer.
* Take the two pictures of a light shortly after each other. If much time has passed since the off
  picture, or the camera or anything else may have changed, [retake](#retake) both.

The capture protocol
--------------------

A view expects one **step** at a time:

| `step` | Meaning | The lights show |
|---|---|---|
| `{"type": "light", "index": 3, "picture": "off"}` | the off picture of light 3 | nothing |
| `{"type": "light", "index": 3, "picture": "on"}` | the on picture of light 3 | light 3, white |
| `{"type": "reference"}` | the reference picture | all lights, gray (128) |
| `{"type": "complete"}` | nothing, the view is complete | |

Steps run from light 0 to the last light, off before on, then the reference.

1. Create a session, which also activates it.
2. For every view:
   1. `activate` the session (the previous steps may have taken longer than the idle timeout).
   2. `aim`: all lights turn gray, so that the camera can be positioned.
   3. When the camera is in place, `activate` again, then `start`. This creates a new attempt, and
      the lights show its first step.
   4. Repeat until the step is `complete`: take a picture and upload it for the expected step.
      * `off` accepted: the backend turns the light on and expects `on`.
      * `on` accepted: the backend finds the light, turns it off and expects the next light, or
        turns all lights on and expects the reference.
      * `reference` accepted: the view is complete.
3. Read the result and `apply` it.
4. `release` the session (`apply` does this too).

### `lights_ready`

An upload (or skip) which is accepted is **always answered with 200**, because the picture has
been saved and the step has advanced. If the lights couldn't be set for the new step, the answer
has `"lights_ready": false` and a `light_error`. Uploads are then refused until `sync` succeeds.
`aim` and `activate` also clear `lights_ready`.

"Ready" means that every light controller of the backend has accepted the frame. For UDP that only
means that it was sent, and for TCP that it was handed to the operating system. With no light
controllers configured (`"physical_endpoints": 0`) the lights are ready at once, and nothing lights
up: clients should warn about this.

### When an upload is accepted

All of these must hold, otherwise the answer is 409 and nothing changes:

* the session is active,
* the view is the current one (the one started last),
* the attempt, [if the request names it](#naming-the-attempt), is the latest one of the view,
* the step matches the expected one,
* the lights are ready.

Starting a view while another one is unfinished is allowed. The unfinished attempt is kept but
ignored: going back to that view needs a new `start`.

### Naming the attempt

The answers to `start`, `sync`, uploads, `skip` and `retake` give the number of the `attempt` being
captured. Uploads, `skip` and `retake` take it as the query parameter `attempt`, for example
`.../lights/3/off/?attempt=2`. If it isn't the latest attempt of the view, the answer is 409 and
nothing changes: the view has been started again, for example by another client sharing the
session, and pictures of the two attempts must not be mixed. The parameter is optional, without it
a change applies to the latest attempt, but clients should send it.

Endpoints
---------

| Method and path | Purpose |
|---|---|
| `GET /capture/sessions/` | [List sessions](#list-sessions) |
| `POST /capture/sessions/` | [Create a session](#create-a-session) |
| `GET /capture/sessions/{id}/` | [Session status](#session-status) |
| `POST /capture/sessions/{id}/activate/` | [Take the lights](#activate-release-delete) |
| `POST /capture/sessions/{id}/release/` | [Give the lights back](#activate-release-delete) |
| `POST /capture/sessions/{id}/delete/` | [Delete the session](#activate-release-delete) |
| `POST /capture/sessions/{id}/details/` | [Name and describe the session](#name-and-description) |
| `POST /capture/sessions/{id}/archive/` | [Archive the session](#archiving) |
| `POST /capture/sessions/{id}/unarchive/` | [Take it back](#archiving) |
| `POST /capture/sessions/{id}/offset/` | [Move the positions](#offset) |
| `POST /capture/sessions/{id}/pictures/delete/` | [Delete the pictures](#deleting-the-pictures) |
| `POST /capture/sessions/{id}/views/{view}/aim/` | [All lights on](#aim) |
| `POST /capture/sessions/{id}/views/{view}/start/` | [Start or redo a view](#start-and-sync) |
| `POST /capture/sessions/{id}/views/{view}/sync/` | [Set the lights again](#start-and-sync) |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/off/` | [Upload the off picture](#uploads) |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/on/` | [Upload the on picture](#uploads) |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/skip/` | [Skip a light](#skip) |
| `POST /capture/sessions/{id}/views/{view}/lights/{index}/retake/` | [Take both pictures of a light again](#retake) |
| `POST /capture/sessions/{id}/views/{view}/reference/` | [Upload the reference picture](#uploads) |
| `GET /capture/sessions/{id}/views/{view}/lights/{index}/off/` | [Saved picture](#saved-pictures) |
| `GET /capture/sessions/{id}/views/{view}/lights/{index}/on/` | [Saved picture](#saved-pictures) |
| `GET /capture/sessions/{id}/views/{view}/lights/{index}/marked/` | [Saved picture](#saved-pictures) |
| `GET /capture/sessions/{id}/views/{view}/lights/{index}/debug/{stage}/` | [Saved picture](#saved-pictures) |
| `GET /capture/sessions/{id}/views/{view}/reference/` | [Saved picture](#saved-pictures) |
| `GET /capture/sessions/{id}/views/{view}/reference/raw/` | [Reference without marks](#reviewing-detections) |
| `GET /capture/sessions/{id}/views/{view}/detections/` | [Detections](#reviewing-detections) |
| `POST /capture/sessions/{id}/views/{view}/reject/` | [Reject detections](#reviewing-detections) |
| `POST /capture/sessions/{id}/views/{view}/restore/` | [Restore detections](#reviewing-detections) |
| `POST /capture/sessions/{id}/views/{view}/trunk/` | [Mark the trunk](#marking-the-trunk) |
| `GET /capture/sessions/{id}/views/{view}/csv/` | [Measurements as CSV](#reviewing-detections) |
| `GET /capture/sessions/{id}/result/` | [Positions as JSON](#results) |
| `GET /capture/sessions/{id}/result/csv/` | [Positions as CSV](#results) |
| `POST /capture/sessions/{id}/recalculate/` | [Use the current algorithms](#recalculating) |
| `POST /capture/sessions/{id}/recalculate/cancel/` | [Stop finding the lights again](#recalculating) |
| `POST /capture/sessions/{id}/apply/` | [Make them the active ones](#apply) |

`{view}` is `front`, `right`, `back` or `left`. A `2d` session only has `front`.

### Create a session

```sh
curl -X POST $SERVER/capture/sessions/ \
  -H 'Content-Type: application/json' \
  -d '{"kind": "3d", "light_count": 500, "debug_images": false}'
```

* `kind`: `"3d"` or `"2d"`.
* `light_count`: from 1 to 21845. It can differ from the number of active points.
* `debug_images` (optional, default `false`): also keep the intermediate pictures of every
  detection. This needs much more disk space.
* `name` (optional): see [Name and description](#name-and-description).

The new session is active. The response is its [status](#session-status); keep the `id`.
Answers 409 if another session is active.

### Session status

```sh
curl $SERVER/capture/sessions/$ID/
```

```json
{
  "id": "20261204-183012-417",
  "name": "Living room 2026",
  "description": null,
  "archived": false,
  "usage": "unused",
  "offset": {"x": 0.0, "y": 0.0, "z": 0.0},
  "source": "captured",
  "kind": "3d",
  "light_count": 500,
  "debug_images": false,
  "created_at": "2026-12-04T18:30:12Z",
  "active": true,
  "lights_ready": true,
  "physical_endpoints": 1,
  "current_view": "right",
  "views": [
    {
      "view": "front",
      "latest": {"attempt": 1, "step": {"type": "complete"}, "detected": 471, "skipped": 0, "rejected": 2, "to_check": 0, "outdated": false, "pictures": true},
      "completed": {"attempt": 1, "step": {"type": "complete"}, "detected": 471, "skipped": 0, "rejected": 2, "to_check": 0, "outdated": false, "pictures": true}
    },
    {
      "view": "right",
      "latest": {"attempt": 1, "step": {"type": "light", "index": 17, "picture": "off"}, "detected": 16, "skipped": 0, "rejected": 0, "to_check": 0, "outdated": false, "pictures": true},
      "completed": null
    },
    {"view": "back", "latest": null, "completed": null},
    {"view": "left", "latest": null, "completed": null}
  ],
  "outdated": {"detections": false, "positions": false},
  "pictures": true
}
```

* `name` and `description` are `null` without one, see
  [Name and description](#name-and-description).
* `usage` tells whether the active points were copied from this session: `unused`, `in_use`, or
  `in_use_changed` if applying it again would give others, because a detection was rejected, the trunk
  marked, the offset set, a view redone or the positions recalculated since.
* `current_view` is `null` until a view has been started. The expected step is `latest.step` of the
  entry in `views` whose `view` equals `current_view`.
* `light_error` is present if setting the lights failed.
* `latest` is the newest attempt of a view, `completed` the newest completed one, which results and
  reviewing use. They differ while a view is being redone.
* `detected` counts the lights found with a confidence above 0.3, rejected ones included. Show it
  to the user: a result can be computed from as few as two detections per view, so a very low
  number usually means that something went wrong (for example the lights didn't light up).
* `outdated` tells what was made by an older algorithm than the current one: the detections of at
  least one completed view, and the stored positions, see [Recalculating](#recalculating).
  `outdated` of an attempt is about its detections, and only `true` for a completed one.
* `pictures` is `false` for an imported session and after [deleting](#deleting-the-pictures) them,
  until a view is captured again. That of an attempt is about its own pictures.
* If the stored measurements of an attempt cannot be read, its `detected` is `null` and `problem`
  says why.

### List sessions

```sh
curl $SERVER/capture/sessions/
```

```json
{
  "sessions": [
    {
      "id": "20261204-183012-417",
      "state": "active",
      "name": "Living room 2026",
      "description": null,
      "archived": false,
      "usage": "unused",
      "source": "captured",
      "kind": "3d",
      "light_count": 500,
      "created_at": "2026-12-04T18:30:12Z",
      "completed_views": ["front"],
      "complete": false,
      "size_bytes": 612345678,
      "outdated": {"detections": false, "positions": false},
      "pictures": true,
      "to_check": 0
    }
  ]
}
```

Oldest first. `state` is `active`, `inactive` or `damaged`. The stored data of a damaged session
cannot be read (`problem` says why, the other optional fields are `null`): it can only be released
and deleted. If the reason is that its files cannot be accessed at all (permissions, a failing
disk), deleting fails too, with 500. `complete` means that every view has a completed attempt.
`source` is `captured`, or `imported` for one [without views](#imported-sessions), which is always
`complete`.
`name`, `description`, `archived`, `usage`, `outdated` and `pictures` are as in the status. Archived sessions are
listed like others; clients hide them. `size_bytes` is kept in memory until the backend changes the
session, so files which something else changes may go unnoticed.

### Activate, release, delete

```sh
curl -X POST -d '' $SERVER/capture/sessions/$ID/activate/
curl -X POST -d '' $SERVER/capture/sessions/$ID/release/
curl -X POST -d '' $SERVER/capture/sessions/$ID/delete/
```

* `activate` takes the lights and answers with the session status. It can be repeated. It always
  leaves `lights_ready: false`. Answers 409 if another session is active.
* `release` gives the lights back to the animation. Releasing a session which doesn't hold them
  does nothing. The response is `null`.
* `delete` releases the lights if needed and removes the session with all its pictures. The
  response is `null`. There is no undo. Answers 409 while the session is [in use](#session-status):
  apply another one first.

If the files of a session cannot be accessed, its requests answer 500 and an active session keeps
the lights until the idle timeout; `release` still works. Only a session which is gone answers 404
(and gives the lights back, if it held them).

A session also has to be activated again after the idle timeout or a restart of the backend.
**Every request about a session restarts its idle timeout**, reading its status too. Listing the
sessions doesn't.

### Name and description

```sh
curl -X POST $SERVER/capture/sessions/$ID/details/ \
  -H 'Content-Type: application/json' \
  -d '{"name": "Living room 2026", "description": "Before moving the tree"}'
```

Both are optional: one which isn't given stays, and `null` removes one. They are trimmed. A name has
from 1 to 100 characters, no line breaks or other control characters, and needs not be unique. A
description has up to 2000 characters. The response is the session status.

### Archiving

`archive` puts a session away: nothing of it is removed, but until `unarchive` every change of it is
answered with 409, and so are `activate` and `apply`. It can still be read and deleted. Both answer
with the session status and can be repeated.

`archive` answers 409 while the session is in use or holds the lights.

### Offset

```sh
curl -X POST $SERVER/capture/sessions/$ID/offset/ \
  -H 'Content-Type: application/json' -d '{"x": 0.05, "y": 0, "z": -0.1}'
```

The offset is subtracted from the positions when the [result](#results) is read or applied, for example
to center them by hand: give the coordinates which are to become 0. It replaces the previous one and is
always about the computed positions, so it can be repeated safely, and zeros take it back. Lights without
a position stay at `(-1, -1, -1)`. All three numbers are needed, from -1000 to 1000. The response is the
session status. The active points don't change until the session is applied.

### Deleting the pictures

```sh
curl -X POST -d '' $SERVER/capture/sessions/$ID/pictures/delete/
```

Removes all pictures of the session, which take nearly all of its space, and keeps the rest: the
positions, the measurements, the rejected detections, the marks of the trunk, the name. Detections can
still be rejected and restored, but there is nothing to judge them by, and the lights can't be looked
for again. There is no undo. A view can be captured again afterwards, and then has pictures. An
unfinished attempt at redoing a view is removed. The response is the session status.

Answers 422 unless every view has a completed attempt, and 409 while the session holds the lights, is
archived or is imported. It can be repeated.

### Aim

```sh
curl -X POST -d '' $SERVER/capture/sessions/$ID/views/front/aim/
```

Turns all lights of the session gray. Needs an active session. Leaves `lights_ready: false` and
doesn't change the current view. The response is the session status. 503 if a light controller
didn't accept the frame.

### Start and sync

```sh
curl -X POST -d '' $SERVER/capture/sessions/$ID/views/front/start/
curl -X POST -d '' $SERVER/capture/sessions/$ID/views/front/sync/
```

```json
{"attempt": 1, "step": {"type": "light", "index": 0, "picture": "off"}, "lights_ready": true}
```

* `start` begins a new attempt at the view, also if it was complete or unfinished, and makes it the
  current view. Earlier attempts are kept. Needs an active session. If the lights can't be set, the
  answer is 503 and no attempt is created.
* `sync` sets the lights for the expected step of the current view again. Needs an active session.
  503 if the lights can't be set, 409 if the view is complete or isn't the current one.

### Uploads

```sh
VIEW=$SERVER/capture/sessions/$ID/views/front
curl -X POST --data-binary @off.jpg "$VIEW/lights/0/off/?attempt=1"
curl -X POST --data-binary @on.jpg  "$VIEW/lights/0/on/?attempt=1"
curl -X POST --data-binary @all.jpg "$VIEW/reference/?attempt=1"
```

The answer to the on picture of a light:

```json
{
  "attempt": 1,
  "step": {"type": "light", "index": 1, "picture": "off"},
  "lights_ready": true,
  "detection": {"index": 0, "x": 812, "y": 433, "confidence": 0.84}
}
```

`step` is the step expected now. `detection` is only present for on pictures; a confidence of at
most 0.3 means the light wasn't found. The confidence tells how much the light stands out: it is 1
if nothing else got brighter between the two pictures, 0.5 if something elsewhere got brighter by
half as much, and 0 if by as much. A dim light can have a high confidence. `light_error` is present if `lights_ready` is `false`.

The answer to the reference picture comes once all pictures of the attempt are safely on disk,
which takes longer than other uploads, the more so the more lights there are.

### Skip

```sh
curl -X POST -d '' "$SERVER/capture/sessions/$ID/views/front/lights/17/skip/?attempt=1"
```

Records light 17 as not detected and moves on, for example when it fails to light up. The index
must be the one of the expected step (off or on). Needs an active session and the current view, but
not ready lights. The response is a step response as above.

### Retake

```sh
curl -X POST -d '' "$SERVER/capture/sessions/$ID/views/front/lights/17/retake/?attempt=1"
```

Makes the off picture of light 17 the expected step again, so that both its pictures are taken
anew, and sets the lights for it. For when the off picture which has been uploaded shouldn't be
compared with an on picture taken now: much time has passed, or the camera has been restarted or
touched. The index must be the one of the expected step (off or on), otherwise the answer is 409.
Repeating it is harmless. Needs an active session and the current view, but not ready lights. The
response is a step response as above: like an upload, an accepted retake is answered with 200 even
if the lights couldn't be set.

### Saved pictures

`GET` on the paths of the uploads returns the pictures of the **latest** attempt of a view. The marks
are drawn when asked for, from the current detections:

* `lights/{index}/off/`, `lights/{index}/on/`: as uploaded.
* `lights/{index}/marked/`: the on picture with a ring around the detection, green if the light
  was found (confidence above 0.3), otherwise red. JPEG.
* `reference/`: the reference picture with a ring around every detection of the view, except for
  skipped lights. JPEG.
* `lights/{index}/debug/{stage}/`: only with `debug_images`. Stages: `1_base_grayscale`,
  `2_led_grayscale`, `3_diff`, `4_blurred`, `5_blurred_marked`. JPEG.

404 if there is no such picture, 422 if the stored file is empty, which a power loss during a view
can cause. While a view is being redone, these are the pictures of the new attempt: compare
`latest.attempt` and `completed.attempt` in the status.

404 also once the pictures have been [deleted](#deleting-the-pictures), and for a marked picture of a
skipped light.

All of them, and `reference/raw/`, take an optional `?attempt=`, which
may name the latest attempt or the latest completed one, so that a client reviewing detections
gets the pictures they belong to even while the view is being redone. Any other attempt gives 409. With `?attempt=` a picture never
changes, so browsers may cache it for a day, except for the ones with marks.

Reviewing detections
--------------------

Wrong detections (a reflection, something which moved) are easiest to see as marks far from the
tree on the reference picture. Any light of the latest **completed** attempt of a view can be
rejected, and restored later. A rejected detection is treated as not found when positions are
computed: its position comes from the other views, or is interpolated from its neighbours.

Rejecting only changes which measurements are used. The pictures, the measurements and the view CSV
stay as they are. It needs no active session, never touches the lights, and works while another
session is active. The next result takes a change into account; points which have
been applied stay as they are until `apply` is called again. Redoing a view starts without
rejections.

Look at the detections:

```sh
curl $SERVER/capture/sessions/$ID/views/front/detections/
```

```json
{
  "attempt": 1,
  "width": 1920,
  "height": 1080,
  "detections": [
    {"index": 0, "x": 812, "y": 433, "confidence": 0.84, "detected": true, "skipped": false, "rejected": false, "to_check": false},
    {"index": 1, "x": 1790, "y": 21, "confidence": 0.41, "detected": true, "skipped": false, "rejected": false, "to_check": false},
    {"index": 2, "x": 0, "y": 0, "confidence": 0.0, "detected": false, "skipped": true, "rejected": false, "to_check": false}
  ]
}
```

* One entry for every light. `x` and `y` are pixels of the pictures (`width` × `height`, with the
  EXIF orientation applied).
* `detected`: the confidence is above 0.3. It stays `true` for a rejected light.
* `attempt` changes when the view is redone. Send it along when rejecting or restoring, so that
  indices chosen for one attempt are never applied to another.

Get the reference picture without marks, to draw on:

```sh
curl -o reference.jpg $SERVER/capture/sessions/$ID/views/front/reference/raw/
```

It belongs to the same attempt as the detections. It is the picture as uploaded, so its format is
told by the `Content-Type` of the response, and a client has to honour its EXIF orientation. A
picture with all marks already drawn is at `reference/`, and a single light can be checked with
`lights/1/marked/`.

Reject lights 1 and 57 of the front view, then take back the rejection of light 57:

```sh
curl -X POST $SERVER/capture/sessions/$ID/views/front/reject/ \
  -H 'Content-Type: application/json' -d '{"lights": [1, 57], "attempt": 1}'

curl -X POST $SERVER/capture/sessions/$ID/views/front/restore/ \
  -H 'Content-Type: application/json' -d '{"lights": [57], "attempt": 1}'
```

Both answer with the detections, as above, and both can safely be repeated. Either all lights of a
request are changed or none: an index beyond the light count gives 400. They, and `detections/`,
give 422 for a view without a completed attempt.

`attempt` is optional. If it is given and isn't the latest completed attempt of the view, the answer
is 409 and nothing changes: the view has been redone, so read `detections/` and look again. Without
it, the change applies to whichever attempt is the latest completed one.

The measurements of a view as a CSV file, one `x,y,confidence` row per light, **without**
rejections applied:

```sh
curl -o front.csv $SERVER/capture/sessions/$ID/views/front/csv/
```

Marking the trunk
-----------------

The middle of the result is halfway between the outermost lights, which is rarely where the trunk
is. Mark the trunk in a view, as a pixel of its pictures, and the trunk is the middle instead:

```sh
curl -X POST $SERVER/capture/sessions/$ID/views/front/trunk/ \
  -H 'Content-Type: application/json' -d '{"trunk": {"x": 940, "y": 1010}, "attempt": 1}'
```

* Any height will do. If the trunk is hidden and the tree stands straight, take its tip.
* A mark in the front or back view gives `x`, one in the right or left view gives `z`, so two marks
  are enough. With both of a pair marked, the mean counts. An axis without a mark stays centered on
  the outermost lights. Heights and the size of the tree don't change.
* Perspective and crooked pictures are taken out of the marks like out of the detections.

The answer has the detections of the view, where `trunk` is the mark (left out if there is none).
`{"trunk": null}` removes it; `trunk` has to be given. Both can safely be repeated. As with
rejecting, only the latest completed attempt is changed, `attempt` is optional and gives 409 if it
is another one, no active session is needed, points which have been applied stay as they are until
`apply` is called again, and redoing a view starts without a mark. 400 for a pixel outside of the
pictures, 422 for a view without a completed attempt or a 2D session.

Results
-------

```sh
curl $SERVER/capture/sessions/$ID/result/
curl -o lights.csv $SERVER/capture/sessions/$ID/result/csv/
```

```json
{
  "points": [[0.12, -0.98, 0.43], [0.1, -0.87, 0.51]],
  "trunk": {"x": true, "z": false},
  "versions": {"positions": 1, "detections": {"front": 1, "right": 1, "back": 1, "left": null}}
}
```

`trunk` tells which axes are centered on the [marked trunk](#marking-the-trunk). `versions` are those
of the algorithms which computed the positions and found the lights of every view, `null` if they are
older than the first numbered version.

The positions are stored. They are computed when they are read for the first time, and again when they
are read after something they depend on has changed: a view has been completed, a detection rejected or
restored, or the trunk marked. A newer algorithm alone changes nothing, see
[Recalculating](#recalculating). A light without a position is at `(-1, -1, -1)`.

The position of every light, computed from the latest completed attempt of every view, with
rejected detections left out. Detections which don't fit the other lights or the other views are
left out too, without being rejected: `detections/` doesn't show which. The CSV has one `x,y,z` row
per light, in the format of the points file. The detected positions are scaled to about [-1, 1], with y pointing up; positions which are
extrapolated at the ends of the chain of lights, or seen from one side only, can lie outside of
that, as can all of them once the trunk is marked.

The views of a 3D session need not be exactly 90 degrees apart or taken from the same distance. If
right, back and left were taken in another order than asked for (for example the other way around the
tree), the computation puts them right, given enough lights, and the log says so. The front must be the front, as it decides
which way the tree faces, and the pictures must not be mirrored: from those the tree comes out mirrored, and
nothing can tell.

422 if a view is missing, or if there are too few detections to compute positions (each view needs
two found lights on different pixels, among other things); the message names the problem. When views
are missing, the error object also includes a machine-readable `code` and the missing `views`:

```json
{"error": "missing completed views: right, back, left", "code": "missing_views", "views": ["right", "back", "left"]}
```

### Recalculating

An update of the backend can bring better algorithms. `outdated` in the status and in the list tells
whether a session was made by older ones: `detections` by an older way to find the lights, `positions`
by an older computation. Use the current ones:

```sh
curl -X POST $SERVER/capture/sessions/$ID/recalculate/ \
  -H 'Content-Type: application/json' -d '{"from": "detections"}'
```

* `"detections"` computes the positions from the measurements of the views as they are, with the current
  rejections and trunk marks. The answer is the session status, once the positions are stored.
  Changing anything the positions depend on also brings them to the latest version.
* `"pictures"` finds the lights again in the off and on pictures of every view, then computes the
  positions. That takes minutes, so it goes on in the background, and the answer is the session status
  when it has started.

The active points stay as they are until `apply`. Answers 409 if the session holds the lights, is
archived or imported, 422 unless every view has a completed attempt.

For `"pictures"` the status and the list have `recalculation` while it is running, which counts pairs of
pictures, or after it has failed. It is absent otherwise:

```json
{"state": "running", "done": 812, "total": 2000}
{"state": "failed", "reason": "the on picture of light 5 in the left view cannot be used: …"}
```

* Only one runs at a time. Starting another one, for any session, gives 409, and so it does for a session
  whose pictures have all been deleted.
* Meanwhile the session can be read, but every change of it and `apply` give 409, except for `delete`,
  which stops it first.
* All views change together at the end. If a picture can't be read, it fails, and nothing changes. The
  failure is told until the next one starts, or until the backend is restarted. A restart also ends one
  which is running: nothing has changed then, and it has to be started again.
* Views without pictures keep their measurements, skipped lights stay skipped, marks of the trunk stay.
* A capture which is going on takes turns with it, and waits for one pair of pictures at most.
* Clients of [`/state/`](STATE_API.md) are told when it starts and ends, but not about its progress:
  poll the list or the status for that.

```sh
curl -X POST -d '' $SERVER/capture/sessions/$ID/recalculate/cancel/
```

stops it, and answers with the status when it has ended. If none is running, that is no error. If it was
just about to finish, it may have done so.

What happens to a rejected detection depends on where the light is found now:

| Found | Rejected | To check |
|---|---|---|
| within 1 % of the longer side of the picture | still | no |
| somewhere else | not anymore | yes |
| not at all | not anymore | no |

`to_check` is in the detections for every light, and counted for every attempt and in the list.
[Rejecting or restoring](#reviewing-detections) the light clears it.

### Apply

```sh
curl -X POST -d '' $SERVER/capture/sessions/$ID/apply/
```

```json
{
  "point_count": 500,
  "animation": {"state": "reloaded", "animation_id": "io.rustmas.classic"}
}
```

Makes the [result](#results) the active points: the session releases the lights if it holds
them, a copy of the positions is stored in the database, and the
running animation is started again with the new points and its current parameter values. No
restart is needed. Clients of
[`/state/`](STATE_API.md) are told, so open browsers show the new positions by themselves.

`animation.state` is one of

* `no_animation`: none was running,
* `reloaded`,
* `turned_off`: the animation couldn't be started with the new points, `reason` says why.

409 if another session is active. 422 if the result can't be computed, in which case nothing
changes. 500 if the points can't be stored: the backend keeps using the previous ones, but the
session may already have released the lights.

The active points are a **copy**. Changing or deleting the session later doesn't change them, until it
is applied again. Applying twice does no harm.

Errors
------

| Status | Meaning |
|---|---|
| 400 | Invalid input: bad JSON or query, a light index beyond the light count, a view the session doesn't have, a light count out of range, an upload which arrived incomplete. |
| 404 | No such session, picture or endpoint. |
| 409 | The request doesn't fit the state: wrong step, view, light or attempt; session not active; lights not ready; another session active; the lights are reserved; another request changed the lights while this one was waiting for them; `reject` or `restore` for another attempt than the latest completed one; views of an imported session; a change of an archived session; archiving or deleting the one in use. |
| 413 | The body is larger than 15 MB. (A reverse proxy can have a lower limit.) |
| 415 | The upload is neither JPEG nor PNG. |
| 422 | A picture which cannot be decoded, is larger than 4096 pixels on a side or differs in size from the attempt; a missing view; too few detections; damaged data stored on the backend. |
| 500 | The backend failed, typically because it can't read or write: for example a full disk. The message says what failed. |
| 503 | The lights could not be set (`start`, `sync`, `aim`). The stored state is unchanged. |

A request which is refused changes nothing stored. After a failed upload (500), the expected step is
still the same, so the picture can be uploaded again.

Writing a client
----------------

* **Use generous timeouts**, at least 20 seconds. Setting the lights can take up to 11 seconds while
  the backend retries an unreachable light controller, and a request may wait for an earlier one.
  The reference upload (which waits for the disk) and `apply` (which loads the animation)
  can take longer on a Raspberry Pi: allow a minute or more.
* **After a 409, or after a lost response**, read the session status and continue from there. Never
  resend an old picture without checking the step.
  1. `activate` if the session isn't active.
  2. While uploading, skipping or retaking: `current_view` must be the view being captured, and
     `latest.attempt` of its entry in `views` the attempt you started. If so and `latest.step` is
     `complete`, the view is done. If not so, the attempt is no longer being captured: `start` again.
  3. After a `start` whose response was lost, or which answered 409 because another request changed
     the lights, the new attempt may or may not exist. It does if `current_view` is the view,
     `latest.attempt` is higher than it was before the `start` (so note it before) and `latest.step`
     isn't `complete`. Otherwise `start` again, or you would carry on with an earlier, unfinished
     attempt, taken from another camera position. After a `start` which was answered, carry on only
     if `latest.attempt` is the `attempt` of that answer.
  4. Otherwise `sync` if the lights aren't ready, and take a **new** picture for the expected step.
* A lost response to **creating** a session leaves an active session behind, and creating another
  one answers 409. Find it in the list.
* A request which the backend has received is carried out completely, even if the client
  disconnects.
* After `lights_ready: false`, call `sync`. If it keeps failing for an `on` step, `skip` that light.
  For other steps, ask the user to check the lights.
* [Name the attempt](#naming-the-attempt) in every upload, `skip` and `retake`.
* Before uploading an `on` picture, [retake](#retake) the light if its off picture is old (the
  configurator allows 60 seconds), if the camera has been restarted since, if the user has had to do
  something in between, or if you don't know how the off picture was taken. Count the failures to set
  the lights of an `on` step per light, so that retaking doesn't start the count over.
* All pictures of a view must be taken by the same camera from the same place. If the camera has been
  restarted, have the user confirm that before going on.
* 413 from a reverse proxy means that its limit for request bodies is too low. Nothing has changed:
  the attempt can be continued once the limit is raised.
* If `on` answers 422 because the stored off picture can't be used, `skip` the light or `start` the
  view again.
* Release the session when done or when the user cancels, so that the animation resumes at once.

A complete 2d session of two lights, with the pictures already at hand:

```sh
ID=$(curl -s -X POST $SERVER/capture/sessions/ -H 'Content-Type: application/json' \
  -d '{"kind": "2d", "light_count": 2}' | jq -r .id)
VIEW=$SERVER/capture/sessions/$ID/views/front

curl -X POST -d '' $VIEW/aim/    # position the camera
curl -X POST -d '' $VIEW/start/
for i in 0 1; do
  curl -X POST --data-binary @off_$i.jpg $VIEW/lights/$i/off/
  curl -X POST --data-binary @on_$i.jpg $VIEW/lights/$i/on/
done
curl -X POST --data-binary @all.jpg $VIEW/reference/

curl $SERVER/capture/sessions/$ID/result/
curl -X POST -d '' $SERVER/capture/sessions/$ID/apply/
```

Stored data and configuration
-----------------------------

The optional `capture` section of `Rustmas.yaml`:

```yaml
capture:
  path: captures              # relative to the working directory
  idle_timeout_seconds: 600
```

```
captures/
  sessions/<id>/session.json
  sessions/<id>/positions.json         the computed positions
  sessions/<id>/<view>/attempt-<n>/
    img/off/000.jpg  img/on/000.jpg  debug/000/<stage>.jpg
    reference_raw.jpg  <view>.csv
    debug-<n>/  <view>-<n>.csv         after finding the lights again
```

Uploaded pictures keep their format (`.jpg` or `.png`). Nothing is removed except by deleting a
session or its pictures, so watch the disk space; the session list shows the size of each.

The active points are not here but in the database, in the table `applied_points`: the lights work
without the captures, which may be on another drive. The newest row is used, or the example layout if
there is none. To go back to earlier positions, apply their session again, or if it is gone, stop the
backend and delete the newest row:

```sh
sqlite3 db.sqlite 'DELETE FROM applied_points WHERE id = (SELECT MAX(id) FROM applied_points)'
```

### Imported sessions

Earlier versions kept the active points in a file, `controller.points_path` in the configuration. If
that is configured and no points have been stored yet, the backend imports the file when it starts:
it becomes a session with `"source": "imported"`, and its points the active ones. After that the
setting is ignored and can be removed. The file is never changed. If it is missing, the example layout
is used and the file looked for again at the next start; if it can't be read, the backend doesn't
start.

An imported session has positions but no views. Its result can be read and applied. `activate`,
`recalculate` and everything about views answer 409.

`session.json`, `positions.json` and the view CSV files are on disk when the request which writes them is
answered. The pictures of a view are synced together when it is completed. A power loss during a
view can therefore leave some of its pictures empty (the measurements are kept): they are reported
as damaged. `positions.json` notes which state of the session it belongs to: if it is missing, damaged or
of an earlier state, the positions are computed again.