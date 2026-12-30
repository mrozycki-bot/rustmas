Rustmas on NixOS
================

The flake in the root of the repository builds Rustmas from source and provides a NixOS module
which runs it natively:

* the web API as the systemd service `rustmas`, listening on `127.0.0.1:54034` by default,
* the web UI as static files served by nginx on its own virtual host, which also passes `/api/`
  on to the web API,
* the 31 bundled animations, ready to be listed in the web UI.

The machine builds everything itself on the first `nixos-rebuild`, which takes a while: the web UI
with its 3D visualizer is the largest part. The packages are made for `x86_64-linux` and
`aarch64-linux`.

Adding it to your configuration
-------------------------------

In the `flake.nix` of your system, add the repository as an input and the module to your machine:

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

    rustmas = {
      url = "github:mrozycki/rustmas";
      # Builds against the nixpkgs of your system rather than the one in Rustmas' flake.lock.
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, rustmas, ... }: {
    nixosConfigurations.my-machine = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ./configuration.nix
        rustmas.nixosModules.default
      ];
    };
  };
}
```

Until the Nix files are on the default branch, name the branch in the URL:
`github:mrozycki/rustmas/feature/nix-support`.

Then enable it, for example in `configuration.nix`:

```nix
{
  services.rustmas = {
    enable = true;

    # Lights reached over Wi-Fi, as in Rustmas.example.yaml. TCP and UDP endpoints need a port:
    # "udp://192.168.0.4:1234" rather than "udp://192.168.0.4".
    lights = [
      { remote = "http://192.168.0.2"; byte_order = "GRB"; }
    ];

    nginx = {
      hostName = "rustmas";     # name of the virtual host and the server name it answers to
      port = 80;                # the default
      openFirewall = true;      # to reach the web UI from other computers
    };
  };
}
```

nginx answers on the virtual host for requests to the name in `nginx.hostName`. If other virtual
hosts share the port, a request to another name, such as the machine's IP address, goes to nginx'
default server, which may be one of them. To have Rustmas answer those, make it the default:
`services.nginx.virtualHosts.rustmas.default = true;`.

Apply it with `sudo nixos-rebuild switch --flake .#my-machine`, and open
`http://<machine>/`. On the first run the list of animations is empty: go to Settings,
Animations, and press *Refresh list*.

To update Rustmas later, run `nix flake update rustmas` in your configuration and rebuild.

Options
-------

All options are under `services.rustmas`.

| Option | Default | Meaning |
|---|---|---|
| `enable` | `false` | Run Rustmas. |
| `lights` | `[ ]` | Light endpoints (`controller.lights` in `Rustmas.example.yaml`): `remote` with `http://`, or `tcp://` or `udp://` with a port, and optionally `byte_order`. With none, the animations show only in the visualizer. |
| `address` | `"127.0.0.1"` | Address the web API listens on. Only nginx reaches it by default; another address, such as `"0.0.0.0"`, also lets other computers in, once you open the port in the firewall. |
| `port` | `54034` | Port the web API listens on. It is not opened in the firewall. |
| `captureIdleTimeout` | `600` | Seconds after which an idle capture session gives the lights back. |
| `timeZone` | `config.time.timeZone` | Time zone of the schedule, such as `"Europe/Warsaw"`. If both are `null`, UTC. |
| `settings` | | The whole `Rustmas.yaml` as Nix values. The options above fill it in; values set here win. |
| `nginx.enable` | `true` | Serve the web UI and `/api/` with nginx. |
| `nginx.hostName` | `"rustmas"` | Name of the virtual host. |
| `nginx.port` | `80` | Port of the virtual host. |
| `nginx.openFirewall` | `false` | Open that port in the firewall. |
| `user`, `group` | `"rustmas"` | Account of the service, created if left at the default. |
| `packages` | the flake's | The packages `rustmas-webapi`, `rustmas-animations` and `rustmas-webui`. |

`Rustmas.yaml` is generated from these options. Further nginx settings of the virtual host, such as
TLS, go to `services.nginx.virtualHosts.rustmas` (or the name you chose), which NixOS merges with the
module's:

```nix
services.nginx.virtualHosts.rustmas = {
  serverName = "rustmas.example.org";
  # The web API itself has no authentication. A file made with htpasswd, outside the Nix store.
  basicAuthFile = "/etc/nixos/secrets/rustmas.htpasswd";
};
```

Where things are
----------------

Everything the service changes is in `/var/lib/rustmas`:

* `Rustmas.yaml`, a link to the generated configuration,
* `db.sqlite`, the light positions in use, the animation list and saved parameters, created from `db.sqlite.example`,
* `animations/`, links to the bundled animations, next to the ones installed through the web UI,
* `captures/`, capture sessions with their pictures. They are never
  removed automatically, and a session can take a few gigabytes.

The bundled animations are linked again at every start of the service. An animation of a newer
version replaces the old one, and a bundled animation removed in the web UI comes back at the next
*Refresh list*.

Logs: `journalctl -u rustmas`.

Capturing light positions
-------------------------

The configurator is not part of the NixOS module. Run it on a computer with a camera and point it at
the web API through nginx:

```
cargo run --release --bin rustmas-configurator -- capture --server http://<machine>/api/
```

Until you apply a capture, an example layout is used. Applying one stores its positions in the database
and starts the running animation again with them; no restart is needed.

Upgrading from a version with `lights.csv`
------------------------------------------

Earlier versions of the module kept the light positions in `/var/lib/rustmas/lights.csv`. The first start
of the new version imports that file as a capture and uses its points. The file is not changed, and not
used afterwards: you can delete it. The module still sets `controller.points_path` for this import, so at
every start the log says that there is no file to import, or that the setting is ignored. Neither needs
anything done.

The option `initialPoints` is gone, and setting it is an error which says so. If you used it for your own
positions, they are in `lights.csv` since the first start, and are imported from there. Before the
upgrade, copy `db.sqlite`: an earlier version doesn't start with a database which a newer one has changed.

Audio and MIDI
--------------

The web API is built with the audio and MIDI events, and its service user is in the `audio` group,
so it can open ALSA devices. Without the ALSA sequencer (`/dev/snd/seq`, kernel module `snd_seq`)
there are no MIDI events, and the log says so once at startup. On a machine with PipeWire or PulseAudio, the default ALSA device
belongs to the session of a logged in user, which a system service cannot reach: if the audio
events get no input, choose a hardware device in the settings of the events in the web UI.

Building the packages by hand
-----------------------------

```
nix build github:mrozycki/rustmas/feature/nix-support#rustmas-webapi
nix build .#rustmas-animations    # in a checkout: one .crab file per animation
nix build .#rustmas-webui
```

The toolchain is Rust 1.90.0 from `rust-overlay`, as in CI and the dockerfiles. When
`animation-template` moves to another revision of this repository, the hash of that checkout in
`nix/packages.nix` changes: set it to the one the failing build reports.
