Rustmas Docker Deployment
=========================

Prerequisites
-------------

1. Rustmas configuration file. You can copy the provided 
[`Rustmas.example.yaml`](../Rustmas.example.yaml) file to `Rustmas.yaml` in 
the root directory and tweak the example settings.

    ```
    cp Rustmas.example.yaml Rustmas.yaml
    ```

    If you want to use the schedule, set `schedule.time_zone` there, for example to `Europe/Warsaw`:
    in the container the time is in UTC.

2. An empty sqlite database file. The Web API runs appropriate migrations 
at startup, so there is no need to run any migrations manually. You can simply
copy the provided [`db.sqlite.example`](../db.sqlite.example) file in the root 
of the project and name it `db.sqlite`.

    ```
    cp db.sqlite.example db.sqlite
    ```

3. A directory for capture sessions. If you don't create it, Docker does, and on Linux it then
belongs to root:

    ```
    mkdir -p captures
    ```


The light positions are in the database. Until you have
[captured your own](#capturing-light-positions), an example layout is used. The compose file still
mounts `lights.csv`, only for [upgrades](#upgrading-from-a-version-with-a-points-file). If you have no
such file, Docker creates an empty directory with that name, which does no harm. To avoid it, remove
the line from [`compose.yaml`](compose.yaml).

Getting and building the code
-----------------------------

* Install docker and docker-compose

* Navigate to the root directory of the repository and execute the build script:

    ```
    docker/build.sh
    ```

    This takes a while and several gigabytes of memory. The frontend image has been built with
    6.5 GB available to the builder; less has not been tried.

* Image for the Rustmas WebAPI (`localhost:rustmas-backend`) 
and Rustmas Web UI (`localhost:rustmas-frontend`) will be built

* To bring up the Rustmas Web App, execute the following command:

    ```
    docker compose -f docker/compose.yaml up
    ```
    
    Optionally you can use the `-d` flag to run it in the background. 
    
* The app will be running on [`localhost:8080`](http://localhost:8080)

* On the first run the list of animations is empty. To fill it, go to Settings,
Animations, and press *Refresh list*.

Capturing light positions
-------------------------

List your lights under `controller.lights` in `Rustmas.yaml` (the compose file passes no USB devices
into the container, so these have to be lights reached over the network) and run the
[configurator](../configurator/README.md) outside of Docker, on the computer with the camera. Its
default server, `http://localhost:8081/`, is right if that is the computer which runs the containers.
Other clients can use the [capture API](../webapi/CAPTURE_API.md).

* The sessions with all their pictures are in the `captures`
  directory in the root of the project, which is mounted into the backend container. Keep the default
  `capture.path` in `Rustmas.yaml`: anywhere else, they are lost when the container is recreated. A
  session can take [a few gigabytes](../webapi/DEPLOYMENT.md#disk-space).
* On Linux the backend container runs as root, so everything it creates in `captures` belongs to
  root, even if you created the directory itself. You need `sudo` to remove files there and free
  space (sessions can still be deleted with the configurator while the backend container runs). A
  backend run natively from the root of the project later cannot create or change sessions there. Before running one, make the files yours:

    ```
    sudo chown -R "$USER" captures
    ```

Upgrading from a version with a points file
-------------------------------------------

Copy the database first (`cp db.sqlite db.sqlite.old`), with the containers stopped: an earlier version
doesn't start with a database which a newer one has changed.

If you used Rustmas before the light positions were kept in the database, your configuration has a
`points_path` under `controller`, which leads to a `lights.csv`. Keep both for the first start of the
new version: it imports the file as a capture and uses its points, and the log says so. The file is not
changed. From then on it isn't used, changing it has no effect, and you can remove `points_path` from
the configuration (the log reminds you) and then the file. If you remove `points_path` before that
first start, the backend uses the example layout instead: put it back and restart, which works until
you apply a capture.

Also keep the mount of `lights.csv` in `compose.yaml` for that first start. Afterwards, remove it before
you remove the file, as Docker creates a directory in its place otherwise. Recreate the containers
after changing `compose.yaml`, with the `up` command above.
