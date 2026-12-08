Rustmas Docker Deployment
=========================

Prerequisites
-------------

1. A `lights.csv` file with the light positions in the root of the project. The Web API needs one
to start. Use the provided example file [`lights.csv.example`](../lights.csv.example) until you
have [captured your own](#capturing-light-positions).

    ```
    cp lights.csv.example lights.csv
    ```

2. Rustmas configuration file. You can copy the provided 
[`Rustmas.example.yaml`](../Rustmas.example.yaml) file to `Rustmas.yaml` in 
the root directory and tweak the example settings.

    ```
    cp Rustmas.example.yaml Rustmas.yaml
    ```

3. An empty sqlite database file. The Web API runs appropriate migrations 
at startup, so there is no need to run any migrations manually. You can simply
copy the provided [`db.sqlite.example`](../db.sqlite.example) file in the root 
of the project and name it `db.sqlite`.

    ```
    cp db.sqlite.example db.sqlite
    ```

4. A directory for capture sessions. If you don't create it, Docker does, and on Linux it then
belongs to root:

    ```
    mkdir -p captures
    ```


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

* The sessions with all their pictures, and the backups of the points file, are in the `captures`
  directory in the root of the project, which is mounted into the backend container. Keep the default
  `capture.path` in `Rustmas.yaml`: anywhere else, they are lost when the container is recreated. A
  session can take [a few gigabytes](../webapi/DEPLOYMENT.md#disk-space).
* On Linux the backend container runs as root, so everything it creates in `captures` belongs to
  root, even if you created the directory itself. You need `sudo` to remove files there and free
  space (sessions can still be deleted with the configurator while the backend container runs). A
  backend run natively from the root of the project later cannot create sessions or backups there,
  so applying a capture and centering fail. Before running one, make the files yours:

    ```
    sudo chown -R "$USER" captures
    ```

* `lights.csv` is mounted as a single file, which the backend cannot replace by a new one, so applying
  a capture and centering overwrite it in place. The log has a warning about this every time. A power
  loss during that moment can leave the file incomplete: copy the latest backup from
  `captures/backups/` over it and restart the backend.
* If something replaces `lights.csv` outside of the container, rather than changing its content, the
  mount no longer leads to the new file: until the backend is restarted, applying and centering fail.
  On Linux they may instead change the old file: apply then reports success, and the new points are
  lost at the restart (untested on Linux). The configurator replaces the file when it saves to it,
  which is its default when run from the root of the project. Choose another file with `-o`, or
  restart the backend (`docker compose -f docker/compose.yaml restart backend`) before applying or
  centering again.
