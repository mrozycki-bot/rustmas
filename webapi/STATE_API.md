The shared state
================

Several clients can control the lights at once. The websocket at `/state/` tells each of them what
the others changed: the animation playing, its parameters, the playlist it belongs to, the registered
animations, the parameters of the event generators, and that the light positions, the captures or the
playlists have changed. The WebUI follows it. Frames have a websocket of their own,
`/visualizer/frames/`, which carries nothing else, so a lights controller needs only that one.

Messages
--------

The backend sends JSON text messages (`webapi_model::state::StateUpdate`). Clients send nothing;
changes are made with the HTTP API. The first message contains the whole state, the later ones the
parts which changed:

| Field | Content |
|---|---|
| `revision` | Always there. Grows with every change, and starts again when the backend restarts. |
| `playing` | `animation`: the ID, name, schema and values of the animation playing, `null` with the lights off. `unsaved`: whether the values differ from the saved ones. `stopped`: only there while the lights are off because the backend has [stopped an animation](#animations-which-fail). |
| `values` | New `values` (all of them) of the animation `animation_id`, with `unsaved`. Never together with `playing`. |
| `animations` | The registered animations, as in `/animations/list/`. |
| `event_generators` | The event generators with their schemas and values, as in `/events/schema/`. |
| `points` | Other light positions are in use: get them from `/visualizer/points/`. `session` is the capture session they were copied from (it may have been deleted), `null` for the example layout. `revision` is another one whenever a capture is applied, also of the same session, and doesn't start again when the backend restarts. |
| `captures` | The revision in which something in the [list of capture sessions](CAPTURE_API.md#endpoints), or in what it says about one, last changed: get what you show of it again. |
| `program` | What the backend plays by itself. `playlist`: the [playlist playing](#playlists), `null` if none does. |
| `playlists` | The revision in which a playlist, or whether its animations are installed, last changed: get `/playlists/` again. |

```json
{"revision": 12, "values": {"animation_id": "io.rustmas.classic", "values": {"speed_factor": 1.5}, "unsaved": true}}
```

- A client which is slow to read skips states, but always gets the latest one.
- Later versions add fields: ignore the ones you don't know.
- After 30 seconds without changes comes a message with only `revision`. A client which hears
  nothing for much longer should connect again.
- `captures` comes when a session is created, deleted, named, archived or moved by an offset, takes or loses the lights, when a view is
  started or completed, a detection rejected or restored, the trunk marked, positions computed again on
  request, or a session applied (together with `points`). It doesn't come for single pictures: follow a
  capture going on with its status.
- After connecting again, get everything about captures again, as `captures` may be the same number
  after a restart of the backend.

Playlists
---------

A playlist is a list of entries, each with an animation, its values and a length. The backend goes
through them in a loop, with no client connected.

```json
{"revision": 14, "playing": {"animation": {"id": "io.rustmas.classic", "…": "…"}, "unsaved": false}, "program": {"playlist": {"playlist_id": 3, "name": "Evening mix", "entry_id": 17, "position": 2, "entry_count": 6, "seconds_left": 600, "paused": false, "waiting": false}}}
```

- Another entry always comes in the same message as its animation in `playing`.
- `seconds_left` was true when the message was made. Count down yourself, unless it is `paused` or
  `waiting`: there is no message every second. `waiting` means that a capture session has the lights, and
  that the entry goes on afterwards.
- `position` is the place in the list, from 1, also if it plays in random order.
- `unsaved` says whether the values differ from those of the entry, not from the saved ones of the
  animation. They last until the entry ends, unless `PUT /playlists/{id}/entries/{entry}/values/` keeps
  them.
- An entry whose animation is missing or [fails](#animations-which-fail) is skipped until the next round.
  If none can be played, the playlist ends and the lights turn off.

| Request | |
|---|---|
| `GET /playlists/` | All playlists, with their entries. `available` tells whether the animation is installed. |
| `POST /playlists/` | Creates one from `name`, `shuffle` and `entries`. |
| `PUT /playlists/{id}/` | Replaces it. `revision` is the one the change is based on: 412 if someone else has changed it since. Entries with an `id` stay the same ones, so the playlist goes on with the one playing. |
| `DELETE /playlists/{id}/` | If it plays, the lights turn off. |
| `POST /playlists/{id}/entries/` | Adds an entry at the end. Without `values` it gets the saved ones of the animation. |
| `PUT /playlists/{id}/entries/{entry}/values/` | Replaces the values of an entry. |
| `POST /program/play/` | Plays `playlist_id`, from `entry_id` if given. 406 if nothing in it can be played, and what played before goes on. |
| `POST /program/next/`, `…/previous/` | Another entry, which isn't paused. |
| `POST /program/pause/`, `…/continue/` | Stays on the entry, or lets its time go on. |

The requests to `/program/` answer 412 if no playlist plays, and all but pausing answer 409 while a
capture session has the lights. `/animations/switch/` and `/animations/turn_off/` end the playlist.

Animations which fail
---------------------

An animation which takes too long, crashes, needs too much memory or returns nonsense is stopped at
once: the lights turn off, and `playing` tells which one it was and why.

```json
{"revision": 13, "playing": {"animation": null, "unsaved": false, "stopped": {"animation_id": "io.example.broken", "reason": "timed_out"}}}
```

`reason` is `timed_out`, `out_of_memory`, `invalid_data` or `crashed`; treat one you don't know as
`crashed`. `stopped` disappears when an animation is started or the lights are turned off. The animation
stays registered and can be selected again. An animation which fails while it is being selected never
starts: `/animations/switch/` answers 406, and what played before goes on.

After a restart
---------------

The backend keeps `playing` and the parameters of the event generators in its database
(`webapi/src/resume`), at most a second after they change and when it is stopped, and continues with
them after a restart, before it accepts requests. A playlist goes on in the same entry, with the time it
had left; after a power cut, up to five minutes of it are repeated. Values which weren't saved are still `unsaved`
then. If the file of the animation is missing, the lights are off, and the next start tries again, unless
something else has been played or the lights have been turned off since. An animation which
[fails](#animations-which-fail), then or while it played, isn't started by itself again.

Changing parameters
-------------------

- `POST /params/` and `POST /events/values/` change only the parameters in `values`; the others
  keep their values. The answer is `{"revision": …}`: the state of that revision contains the change.
- `POST /params/`, `/params/save/` and `/params/reset/` take an optional `animation_id`, and answer
  412 if another animation is playing by then, or if the animation fails and is stopped. With `entry_id`,
  they also answer 412 if another entry of a playlist is playing by then: two entries may have the same
  animation.
