Rustmas Webapp Deployment
=========================

Prerequisites
-------------

1. Lights connected through [pico-w-neopixel-server](http://github.com/krzmaz/pico-w-neopixel-server)
2. A computer with a camera and OpenCV for [capturing the light positions](#capturing-light-positions)
   once the application runs. It doesn't have to be the one running Rustmas
3. (recommended) Raspberry Pi to control the lights. You can use any computer to run Rustmas,
   but the instructions below were written with a Raspberry Pi running Raspbian in mind.

Getting and building the code
-----------------------------

* Install cargo through rustup. The dependencies of Rustmas need at least Rust 1.88 (CI uses
  1.90.0), so run `rustup update` if you have an older installation:
  ```
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  source "$HOME/.cargo/env"
  ```

* Install tools and dependencies:
  ```
  sudo apt install git build-essential pkg-config libssl-dev libudev-dev libasound2-dev
  ```

* Clone the repository:
  ```
  git clone https://github.com/mrozycki/rustmas
  cd rustmas
  ```

Database setup
--------------

Similarly to local development setup, you will need to provide an empty SQLite 
database file. One has been provided in the repository as [`db.sqlite.example`](../db.sqlite.example) 
in the root of the project. You just need to make a copy named `db.sqlite`.

```
cp db.sqlite.example db.sqlite
```

Alternatively, you can just use the `db.sqlite` file from your local development setup.
Make sure to copy it into the project root directory.

Animation plugin setup
----------------------

Before starting the service you will need to build animations and add your animations
to the plugins directory. Instructions can be found in the [animations directory](../animations/README.md).

In short, you can build the animations with:

```
rustup target add wasm32-wasip2
cargo install --path animation-wrapper
cd animations
./build_all.sh
```

This script put the animations in the directory where WebAPI will be looking for them.


WebAPI service
--------------

Copy the [`service.example`](deployment/service.example) file to `/etc/systemd/system/rustmas.service`.

```
sudo cp webapi/deployment/service.example /etc/systemd/system/rustmas.service
```

Make sure all the settings in that file are correct. If you're running the application on
a Raspberry PI, you will likely only need to modify the WorkingDirectory and ExecStart paths to
point to the right place (the example file assumes the repository is located at `/home/pi/rustmas`).

Create a `Rustmas.yaml` file in the working directory specified in the service configuration file.
You can copy the [`Rustmas.example.yaml`](../Rustmas.example.yaml) file and adjust it as needed.

```
cp Rustmas.example.yaml Rustmas.yaml
```

The example does not configure any physical lights, so make sure to add yours to the
`lights` list.

Until you [capture your light positions](#capturing-light-positions), WebAPI uses an example layout. If
you are upgrading and have a `lights.csv`, see
[Upgrading from a version with a points file](#upgrading-from-a-version-with-a-points-file).

> [!NOTE]
> In previous versions of Rustmas we suggested providing the configuration in a TOML file,
rather than a YAML file. These should still work, but the use-case is no longer actively supported.

The schedule (Settings → Schedule in the web UI) uses the time zone of the computer, which the log names
at the start. `timedatectl` shows it, and whether the clock is synchronized: a Raspberry Pi has no
clock which runs while it is off, so it needs the network for the right time. To change the time zone,
run `sudo timedatectl set-timezone Europe/Warsaw`, or set only that of Rustmas in `Rustmas.yaml`:

```yaml
schedule:
  time_zone: Europe/Warsaw
```

Before running the service, you will need to build the WebAPI:

```
cargo build --bin rustmas-webapi --release
```

Enable the service with:

```
sudo systemctl start rustmas
sudo systemctl enable rustmas
```

This will start the service automatically every time you start the machine.

You can verify that the service started successfully with journalctl:

```
journalctl -f -u rustmas
```

If there are no errors, and the logs end with a message similar to this:

```
[INFO] Actix runtime found; starting in Actix runtime
```

Everything is working fine.

WebUI
-----

Build the WebUI on another computer: installing [trunk](http://trunkrs.dev) on a Raspberry Pi
is slow, and the output is the same wherever it is built. With [just](https://just.systems),
`trunk` and the `wasm32-unknown-unknown` target, run this from the repository's root:

```
cargo install trunk
rustup target add wasm32-unknown-unknown
just ui-bundle
```

It writes the release files to `target/ui-bundle`, and the same files to
`target/ui-bundle.tar.gz`. The WebUI includes the 3D visualizer of the tree by default; to leave it
out, run `just ui_features= ui-bundle`. If the WebUI is not served at the root of the server, give
its path with `just ui_public_url=/rustmas/ ui-bundle` (the web API is then expected at
`/rustmas/api/`).

> [!IMPORTANT]
> This needs `trunk` in version 0.17.0 or newer. Earlier versions ignore the `--features` flag.

Copy the archive to the Pi, for example with
`scp target/ui-bundle.tar.gz pi@rustmaspi.local:`; it is unpacked into the web server's directory
below.

Reverse proxy
-------------

We recommend using nginx to proxy the traffic of both WebAPI and WebUI through a single port.
You can install it with:

```
sudo apt install nginx
```

In order to configure the proxy, copy the [`nginx.example`](deployment/nginx.example) file to
`/etc/nginx/sites-available/rustmaspi.local`. You will need to modify the line starting with
`server_name` to include your server's local IP address and (optionally) its hostname.

After that, you will need to enable the configuration with:

```
sudo ln -s /etc/nginx/sites-available/rustmaspi.local /etc/nginx/sites-enabled/
```

You will also need to put the WebUI files in `/var/www/rustmas`. On the Pi, from the directory
where you copied `ui-bundle.tar.gz`:

```
sudo mkdir -p /var/www/rustmas
sudo rm -rf /var/www/rustmas/*
sudo tar -xzf ui-bundle.tar.gz -C /var/www/rustmas
sudo chown -R www-data /var/www/rustmas
```

Removing the old files first matters when updating: the names of the built files change with
every build.

After that is done, you need to restart nginx:

```
sudo systemctl restart nginx
```

All done! You can now navigate to your machine's address (as specified in the nginx configuration)
and see if it's working. On the first run the list of animations is empty. To fill it, go to
Settings, Animations, and press *Refresh list*.

> [!IMPORTANT]
> The web API has no authentication, accepts plugin uploads and listens on port 8081 of all
> interfaces, also behind nginx. Don't expose the machine to networks you don't trust.

### Upload limits and other proxy settings

WebAPI accepts pictures of up to 15 MB (15 × 1024 × 1024 bytes) and 4096 pixels on each side.
nginx limits request bodies to 1 MB unless told otherwise, so [`nginx.example`](deployment/nginx.example)
sets `client_max_body_size 15m;` for `/api/`. It also sets `proxy_read_timeout 300s;`, as completing
a view or applying a capture may take longer on a slow computer than the 60 s nginx waits by
default, and `proxy_http_version 1.1;`: over HTTP/1.0, which nginx may talk to WebAPI otherwise,
WebAPI refuses every `POST` without a `Content-Length` with 400.

If you configured nginx from an earlier version of the example, add these three lines to the
`location /api/` block and run `sudo systemctl reload nginx`:

```
proxy_http_version 1.1;
client_max_body_size 15m;
proxy_read_timeout 300s;
```

The example also passes requests to `http://127.0.0.1:8081/` rather than to `localhost`, which nginx
may try as `[::1]` first although WebAPI listens on IPv4 only. Changing this in an existing
configuration too avoids errors in the nginx log.

Any other proxy in front of WebAPI needs the same limit and timeout, and has to talk HTTP/1.1 to it.

Capturing light positions
-------------------------

Run the [configurator](../configurator/README.md) on the computer with the camera and point it at
your deployment, for example:

```
cargo run --release --bin rustmas-configurator -- --server http://rustmaspi.local/api/ capture -n 500 --apply
```

where `500` is the number of your lights. WebAPI drives the lights, stores the pictures and computes
the positions, and with `--apply` starts using them without a restart. To go back, apply an earlier
capture again. The [capture API](CAPTURE_API.md) which the configurator uses is open to other clients.

### Disk space

Captures are kept in the `captures` directory in the working directory of the service (with the
example service file, `/home/pi/rustmas/captures`). To use another place, such as a USB drive, set
`capture.path` in `Rustmas.yaml`; the user of the service has to be able to write there.

```
captures/
  sessions/<id>/    pictures and measurements of one capture
```

For every light and view a session keeps two pictures, as they were uploaded, and one reference picture
for each view. A 3D session of 500 lights therefore has about 4000 pictures.

In a real 3D capture of 350 lights in 1920x1080 pictures, saved as JPEG with the settings which the
configurator uses, they were 0.44 MB each on average. That makes 1.2 GB (3.5 MB per light), and scaled
to 500 lights 1.8 GB, so **allow about 2 GB per 3D session**, and a quarter of that for a 2D one. (Up to
December 2026 a third picture was kept for each, with the detection marked, which added half as much.
Those are not used anymore, and only go with the other pictures.) `--debug-images` (five more pictures
for every light and view) added another 1.7 GB for the 350 lights.

The size grows with the number of lights, and depends on what the client uploads: the configurator
encodes the pictures itself, as JPEG of quality 95 and at most 1920 pixels on the long edge, and how
large they get depends on the camera and on how much detail and noise they have. Clients which upload
PNG pictures need several times as much (not measured). Redoing a view keeps the earlier attempt.

Nothing is removed automatically. Check the free space with `df -h` before capturing, and delete
sessions you no longer need. A session can also lose
[only its pictures](CAPTURE_API.md#deleting-the-pictures), and keep the positions. The list shows the
size of each:

```
cargo run --release --bin rustmas-configurator -- --server http://rustmaspi.local/api/ sessions list
cargo run --release --bin rustmas-configurator -- --server http://rustmaspi.local/api/ sessions delete <ID>
```

The points in use are a copy in the database, so the lights keep working when their capture is deleted
or its disk is missing. If the disk fills up during a capture, requests fail with a message saying what
couldn't be written.

### Upgrading from a version with a points file

Stop the service and copy the database first (`cp db.sqlite db.sqlite.old`): an earlier version doesn't
start with a database which a newer one has changed.

If you used Rustmas before the light positions were kept in the database, your configuration has a
`points_path` under `controller`, which leads to a `lights.csv`. Keep both for the first start of the
new version: it imports the file as a capture and uses its points, and the log says so. The file is not
changed. From then on it isn't used, changing it has no effect, and you can remove `points_path` from
the configuration (the log reminds you) and then the file. If you remove `points_path` before that
first start, the backend uses the example layout instead: put it back and restart, which works until
you apply a capture.

Backups which earlier versions made in `captures/backups` are not used anymore, and are left alone.

### Processing speed

To see how long WebAPI takes for the pictures on your computer, run this benchmark in the root of the
repository, on that computer. It compiles in release mode first, which takes a while.

```
cargo test --release -p rustmas-webapi --no-default-features benchmarks_uploads \
    -- --ignored --nocapture
```

It starts a backend of its own on a free local port, without lights, and uploads synthetic 1920x1080
pictures to it, with and without debug images. It prints the median and the worst time of an off and
of an on upload, compared with the target of under 500 ms. It also captures a whole view of 500
lights and prints how long the reference picture takes which completes it. That upload takes much
longer than the others, as WebAPI then waits until all pictures of the view are on disk; the target
isn't about it. With real light controllers every off and on upload also takes as long as setting the
lights for the next picture. The benchmark touches neither the lights nor a running WebAPI, but if
that is rendering an animation at the same time, the times get longer.

It writes into `target/private-capture-run`, about 1 GB at most, and removes it at the end. The
release build of the tests needs disk space too: 1.5 GB for a fresh one, measured on macOS. Every
upload waits until the session file is on disk, so if your captures are on another disk, set
`LIGHT_CAPTURES_WORK_DIR` to the absolute path of an existing directory on that one; the benchmark
then writes into `private-capture-run` there. If you interrupt it, that directory stays: the next run
removes it, or delete it yourself, for example with `rm -rf target/private-capture-run`.

To time a pair of real pictures too, set `LIGHT_CAPTURES_DIR` to the absolute path of a directory of
historical captures, as described in [the test](src/capture/tests/historical.rs). Copies of them are
then in that directory while the benchmark runs, which only your user can read. If it cannot be made
so, as on filesystems without permissions, nothing is copied and the benchmark fails.
