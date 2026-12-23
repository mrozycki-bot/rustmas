The shared state
================

Several clients can control the lights at once. The websocket at `/state/` tells each of them what
the others changed: the animation playing, its parameters, the registered animations and the
parameters of the event generators. The WebUI follows it. Frames have a websocket of their own,
`/visualizer/frames/`, which carries nothing else, so a lights controller needs only that one.

Messages
--------

The backend sends JSON text messages (`webapi_model::state::StateUpdate`). Clients send nothing;
changes are made with the HTTP API. The first message contains the whole state, the later ones the
parts which changed:

| Field | Content |
|---|---|
| `revision` | Always there. Grows with every change, and starts again when the backend restarts. |
| `playing` | `animation`: the ID, name, schema and values of the animation playing, `null` with the lights off. `unsaved`: whether the values differ from the saved ones. |
| `values` | New `values` (all of them) of the animation `animation_id`, with `unsaved`. Never together with `playing`. |
| `animations` | The registered animations, as in `/animations/list/`. |
| `event_generators` | The event generators with their schemas and values, as in `/events/schema/`. |

```json
{"revision": 12, "values": {"animation_id": "io.rustmas.classic", "values": {"speed_factor": 1.5}, "unsaved": true}}
```

- A client which is slow to read skips states, but always gets the latest one.
- After 30 seconds without changes comes a message with only `revision`. A client which hears
  nothing for much longer should connect again.
- Capture sessions and new light positions are not announced.

After a restart
---------------

The backend keeps `playing` and the parameters of the event generators in its database
(`webapi/src/resume`), at most a second after they change and when it is stopped, and continues with
them after a restart, before it accepts requests. Values which weren't saved are still `unsaved`
then. If the animation cannot be started, the lights are off, and the next start tries again, unless
something else has been played or the lights have been turned off since.

Changing parameters
-------------------

- `POST /params/` and `POST /events/values/` change only the parameters in `values`; the others
  keep their values. The answer is `{"revision": …}`: the state of that revision contains the change.
- `POST /params/`, `/params/save/` and `/params/reset/` take an optional `animation_id`, and answer
  412 if another animation is playing by then.
