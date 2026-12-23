Rustmas Configurator
====================

Rustmas Configurator captures the positions of the lights on your Christmas tree. This is
a necessary step if you want to run Rustmas on actual physical lights.

This process takes a while and requires some technical knowledge, but it only needs to be done once,
when the lights are first set up.

The configurator takes the pictures and nothing else: it uploads them to the Rustmas backend, which
turns the lights on and off, stores the pictures, finds the lights in them and computes their
positions (see the [capture API](../webapi/CAPTURE_API.md)).

Building
--------

The configurator needs OpenCV (version 4 or 5), which it uses for the camera and the preview window,
and clang to generate the bindings. The `opencv` crate looks for OpenCV with pkg-config first, trying
the package names `opencv5`, `opencv4` and `opencv` in that order (with CMake and vcpkg as
fallbacks), so a standard install needs no environment variable:

- macOS: `brew install opencv`.
- Ubuntu and similar: `sudo apt install libopencv-dev clang libclang-dev`.

Set `OPENCV_PKGCONFIG_NAME` to choose a version when several are installed (for example
`OPENCV_PKGCONFIG_NAME=opencv4`), or if your package has another name. Set `PKG_CONFIG_PATH`
if pkg-config cannot find the `.pc` file.

The configurator runs on the computer the camera is connected to. The backend does not need OpenCV
and can run elsewhere, for example on a Raspberry Pi.

Before you start
----------------

You need:

- A running Rustmas backend (see [local setup](../webapi/README.md), [Docker](../docker/README.md)
  or the [deployment guide](../webapi/DEPLOYMENT.md)) whose `Rustmas.yaml` lists your lights under
  `controller.lights` (see [the example](../Rustmas.example.yaml)). The configurator warns if the
  backend has no lights configured.
- A camera connected to the computer which runs the configurator: built in, USB, an iPhone used as
  a Continuity Camera on macOS, or a phone with an IP camera application.
- A way to look at your tree from four sides: move the camera around the tree, or rotate the tree.

The commands below are run like this:

```
cargo run --release --bin rustmas-configurator -- <command> [options]
```

If the backend isn't on the same computer, add `--server http://<address>:8081/` to every command.
With the nginx setup from the [deployment guide](../webapi/DEPLOYMENT.md), the address ends in
`/api/`, for example `--server http://rustmaspi.local/api/`. The default is
`http://localhost:8081/`.

### Choosing the camera

The `-c` option takes the index of a camera of the computer, or the URL of a video stream (or the
path of a video file). Without it, camera 0 is used. If that is not the one you want (which can
happen with several cameras, for example a built-in one and an iPhone), try `-c 1` and so on: there
is no way to list the cameras. The preview shows which one has been opened. Which camera has which
index can change when one of them disconnects, so look at the preview. On macOS, the terminal
application needs permission to use the camera.

For an IP camera application, give the full URL of its live video, with the user name and password
if it needs them, for example `http://admin:admin@<address>:<port>/video`. You can test the URL by
opening it in your web browser. **The stream must be MJPEG.** Other streams, such as H.264 (usual
for `rtsp://` addresses), are refused: their pictures can arrive late in a way which cannot be
noticed, which would record lights in the wrong places.

A picture is only used if it has certainly been taken after the lights were set, which is told by
the configurator having to wait for it. This needs a camera which delivers at most 60 pictures per
second. A network which is slower than the stream, so that the picture falls further and further
behind, cannot be noticed this way: if lights are found in wrong places over a network, lower the
resolution or frame rate of the stream.

A video file can be given for testing. It is slow (several seconds for every picture), as its
frames cannot be told apart from delayed ones.

Capturing light positions
-------------------------

The lights are captured from four directions, called "front", "right", "back" and "left". Which side
of your setup is the "front" is up to you, but for each following direction you will need to move 90
degrees counterclockwise around your tree (or rotate your tree by 90 degrees clockwise). About 90
degrees is enough, and if you go the other way around, the sides are put right when the positions
are computed.

```
cargo run --release --bin rustmas-configurator -- capture -n <count> -c <camera>
```

where `<count>` is the number of lights (500 by default).

For each direction, all lights are turned on and a preview window shows what the camera sees. Position
the camera so that all lights are in the shot, then press Return in the terminal (or any key in the
preview window) and wait for the lights to be captured. For the best results, make sure there are no
other bright light sources visible (including reflections), avoid any movement in the background, and
fix the exposure, white balance and focus of the camera if it allows it. **Keep the camera still**
until the direction is complete.

After each direction, the configurator tells how many lights were found and which ones were skipped.
A light is skipped if the lights can't be set for its "on" picture in three attempts.

When all directions are done, the lights are given back to the animation and the positions are saved
to `lights.csv` (choose another file with `-o`). If there already is such a file, it is first copied
to a new file next to it, such as `lights.backup-20261204-183012.csv`.

Saving the file doesn't make the positions the active ones of a running backend:

* add `--apply` to make the result the active one right away, or
* run `rustmas-configurator apply --session <ID>` later.

Applying backs up the previous points file on the backend, writes the new one and restarts the running
animation, so no restart of the backend is needed. A visualizer open in a browser needs a page reload.

Note that `lights.csv` is also the name of the points file in the
[example configuration](../Rustmas.example.yaml). If the configurator saves to the very file the
backend reads, for example when both are run from the root of the repository, the backend uses the
new positions from its next restart on, whether or not they have been applied. Choose another file
with `-o` if that is not what you want. With the [Docker setup](../docker/README.md#capturing-light-positions),
if the configurator has saved to the mounted file, restart the backend before applying or centering
again.

### Options of `capture` and `capture2d`

| Option | Meaning |
|---|---|
| `-c`, `--camera` | Camera index, video stream URL or video file. Default: 0. |
| `-n`, `--number-of-lights` | Number of lights. Default: 500. |
| `-o`, `--output` | Where to save the positions. Default: `lights.csv`, or `lights_2d.csv` for `capture2d`. An existing file is replaced, after copying it to a backup next to it. |
| `--apply` | Also make the result the active points of the backend. |
| `--session <ID>` | Resume a session. |
| `--redo <VIEW>` | With `--session`: capture `front`, `right`, `back` or `left` again. Can be repeated. |
| `--settle-ms` | How long to wait after setting the lights before taking a picture. Default: 100. Raise it if the camera lags behind, for example over a slow network: if many lights are not found or end up in the wrong places, try 500. |
| `--debug-images` | Keep the intermediate pictures of every detection on the backend. Needs much more space. Only when creating a session. |

### Flat layouts

For lights which are arranged on a flat surface, `capture2d` takes pictures from one side only:

```
cargo run --release --bin rustmas-configurator -- capture2d -n <count> -c <camera>
```

### When something goes wrong

The configurator waits out passing trouble, such as the backend being restarted or unreachable for a
while, or the idle timeout of the backend, and carries on where it was. Where something needs to be
fixed, for example when the lights can't be reached, it says so and waits for you to press Return.
Don't move the camera while fixing things; if you have to, press Ctrl-C and resume, which captures
the unfinished direction again.

The two pictures of a light are compared with each other. If more than a minute passes between them,
the camera is opened again or you are asked something in between, both are taken again.

If the camera stops delivering pictures, it is opened again, and the preview is shown once more:
check that it is the right camera in the same place, then press Return. If it now delivers pictures
of another size, the direction has to be captured again from its first light.

If uploading fails because the pictures are too large (HTTP 413), a reverse proxy in front of the
backend has too low a limit: for nginx set `client_max_body_size 15m;` (as the
[example configuration](../webapi/deployment/nginx.example) does), reload it and press Return.

Ctrl-C stops the capture, gives the lights back and prints the ID of the session. This can take a
moment: a request which is on its way is waited for up to 15 seconds, and while a camera of the
computer is being opened, nothing else happens. Press Ctrl-C twice to quit at once, which leaves the
lights taken until the idle timeout of the backend (10 minutes by default).

### Resuming and redoing

Everything is kept on the backend in a session, whose ID is printed at the start and at the end. To
continue a capture which has been stopped:

```
cargo run --release --bin rustmas-configurator -- capture --session <ID> -c <camera>
```

Completed directions are kept. A direction which was not finished is captured again from its first
light, as the camera may have moved. To capture a completed direction again, for example because the
camera was bumped, add `--redo`:

```
cargo run --release --bin rustmas-configurator -- capture --session <ID> --redo back -c <camera>
```

The result is computed from the latest completed capture of every direction.

### Wrong detections

A reflection or something moving can be mistaken for a light. All pictures are saved on the backend,
including a reference picture of every direction with all found lights marked:
`http://localhost:8081/capture/sessions/<ID>/views/front/reference/`. Single detections can be
rejected through the [capture API](../webapi/CAPTURE_API.md#reviewing-detections), which fills in
their positions from the other directions; the configurator has no command for that. Run `apply`
again afterwards.

### Managing sessions

Sessions and their pictures stay on the backend until deleted, and can take
[a few gigabytes](../webapi/DEPLOYMENT.md#disk-space) each:

```
cargo run --release --bin rustmas-configurator -- sessions list
cargo run --release --bin rustmas-configurator -- sessions delete <ID>
```

Deleting cannot be undone.

Centering the lights
--------------------

Light positions are normalized to fall between -1 and 1 on each axis, which should put the center
of the coordinate system in the center of all the lights. However, since the lights will likely
not be located perfectly symmetrically on the tree, their center does not necessarily have to align
with the center of the tree.

For a 3D capture the phone app does this best: *Mark the trunk* on the result screen, then apply (see
`webapi/CAPTURE_API.md`). The rest of this section does it by hand.

In order to align the center of the lights with the center of the tree, apply the captured positions,
use the `Testing: Manual Sweep` animation to find the alignment, and then run the `center` command:

```
cargo run --release --bin rustmas-configurator -- center -x 0.08 -z -0.12
```

The coordinates passed as arguments are where the center of the tree is currently located in the
lights coordinate system. This means you can just provide the values found using Manual Sweep.
You can omit an axis, if the alignment in that direction already matches.

`center` changes the **active** points of the backend (after backing them up). Every run moves the
points again.
