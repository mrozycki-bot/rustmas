# NixOS module: the Rustmas web API as a systemd service, and the web UI served by nginx, which
# also passes /api/ on to the web API.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.rustmas;
  settingsFormat = pkgs.formats.yaml { };

  configFile = settingsFormat.generate "Rustmas.yaml" cfg.settings;
  pluginDir = "${cfg.stateDir}/animations";

  # Where nginx reaches the web API: a wildcard address listens on loopback too.
  proxyHost =
    if cfg.address == "0.0.0.0" then
      "127.0.0.1"
    else if cfg.address == "::" then
      "[::1]"
    else if lib.hasInfix ":" cfg.address then
      "[${cfg.address}]"
    else
      cfg.address;
in
{
  imports = [
    (lib.mkRemovedOptionModule [ "services" "rustmas" "initialPoints" ] ''
      The light positions are kept in the database now. An example layout is used until a capture is
      applied. An existing lights.csv in the state directory is imported at the first start.
    '')
  ];

  options.services.rustmas = {
    enable = lib.mkEnableOption "Rustmas, animated Christmas lights with a web UI";

    packages = lib.mkOption {
      type = lib.types.attrsOf lib.types.package;
      description = ''
        The packages of Rustmas: `rustmas-webapi`, `rustmas-animations` and `rustmas-webui`.
        The module of the flake sets them to the packages of the flake.
      '';
    };

    stateDir = lib.mkOption {
      type = lib.types.path;
      default = "/var/lib/rustmas";
      readOnly = true;
      description = ''
        Directory with the database, the animation plugins and the capture sessions.
      '';
    };

    address = lib.mkOption {
      type = lib.types.str;
      default = "127.0.0.1";
      example = "0.0.0.0";
      description = ''
        Address the web API listens on. By default it accepts local connections only, and is
        reached through nginx at `/api/`. Its port is not opened in the firewall.
      '';
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 54034;
      description = "Port the web API listens on.";
    };

    lights = lib.mkOption {
      type = lib.types.listOf (lib.types.attrsOf lib.types.str);
      default = [ ];
      example = [
        {
          remote = "udp://192.168.0.4";
          byte_order = "GRB";
        }
        { remote = "http://192.168.0.2"; }
      ];
      description = ''
        Light endpoints to send frames to, as `controller.lights` in `Rustmas.example.yaml`. With
        none, the animations can only be seen in the visualizer of the web UI.
      '';
    };

    captureIdleTimeout = lib.mkOption {
      type = lib.types.ints.positive;
      default = 600;
      description = ''
        Seconds after its last request an active capture session gives the lights back to the
        animation.
      '';
    };

    timeZone = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = config.time.timeZone;
      defaultText = lib.literalExpression "config.time.timeZone";
      example = "Europe/Warsaw";
      description = ''
        Time zone of the times in the schedule. UTC if it is `null`.
      '';
    };

    settings = lib.mkOption {
      type = settingsFormat.type;
      default = { };
      description = ''
        Contents of `Rustmas.yaml`. The other options fill it in; set values here to override
        them or to add others.
      '';
    };

    user = lib.mkOption {
      type = lib.types.str;
      default = "rustmas";
      description = "User the web API runs as. It is created if it is `rustmas`.";
    };

    group = lib.mkOption {
      type = lib.types.str;
      default = "rustmas";
      description = "Group the web API runs as. It is created if it is `rustmas`.";
    };

    nginx = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Whether to serve the web UI, and the web API at `/api/`, with nginx.";
      };

      hostName = lib.mkOption {
        type = lib.types.str;
        default = "rustmas";
        description = ''
          Name of the nginx virtual host, and the server name it answers to. Further settings of
          it go to `services.nginx.virtualHosts.<hostName>`.
        '';
      };

      port = lib.mkOption {
        type = lib.types.port;
        default = 80;
        description = "Port the virtual host listens on.";
      };

      openFirewall = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = "Whether to open the port of the virtual host in the firewall.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    services.rustmas.settings = {
      database_path = lib.mkDefault "${cfg.stateDir}/db.sqlite";
      server = {
        address = lib.mkDefault cfg.address;
        port = lib.mkDefault cfg.port;
      };
      controller = {
        # Earlier versions kept the light positions there. The web API imports the file once, and
        # does without if there is none. Goes away together with the import.
        points_path = lib.mkDefault "${cfg.stateDir}/lights.csv";
        plugin_path = lib.mkDefault pluginDir;
        lights = lib.mkDefault cfg.lights;
      };
      capture = {
        path = lib.mkDefault "${cfg.stateDir}/captures";
        idle_timeout_seconds = lib.mkDefault cfg.captureIdleTimeout;
      };
      schedule.time_zone = lib.mkDefault (if cfg.timeZone == null then "UTC" else cfg.timeZone);
    };

    users.users = lib.mkIf (cfg.user == "rustmas") {
      rustmas = {
        isSystemUser = true;
        group = cfg.group;
        home = cfg.stateDir;
      };
    };
    users.groups = lib.mkIf (cfg.group == "rustmas") { rustmas = { }; };

    systemd.services.rustmas = {
      description = "Rustmas Lights Web API";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      restartTriggers = [ configFile ];

      # Runs in the state directory, which StateDirectory= creates for the service user.
      preStart = ''
        # The web API reads Rustmas.yaml from its working directory.
        ln -sfn ${configFile} Rustmas.yaml

        # It needs the file to start, and changes it later.
        if [ ! -e db.sqlite ]; then
          install -m 600 ${../db.sqlite.example} db.sqlite
        fi

        # The bundled animations are linked into a directory of the state, so that plugins
        # installed through the web UI can be added next to them. Links of an older version are
        # replaced, which also brings back a bundled animation removed in the web UI.
        mkdir -p animations captures
        find animations -maxdepth 1 -type l -lname '${builtins.storeDir}/*' -delete
        for plugin in ${cfg.packages.rustmas-animations}/*.crab; do
          link="animations/$(basename "$plugin")"
          if [ ! -e "$link" ] && [ ! -L "$link" ]; then
            ln -s "$plugin" "$link"
          fi
        done
      '';

      serviceConfig = {
        ExecStart = lib.getExe cfg.packages.rustmas-webapi;
        User = cfg.user;
        Group = cfg.group;
        # The audio and MIDI events read from ALSA devices.
        SupplementaryGroups = [ "audio" ];
        StateDirectory = "rustmas";
        StateDirectoryMode = "0750";
        WorkingDirectory = cfg.stateDir;
        Restart = "on-failure";
        RestartSec = 5;
        IPAccounting = true;

        # Hardening. Devices stay visible for ALSA.
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        RestrictNamespaces = true;
        RestrictRealtime = false;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
          "AF_NETLINK"
        ];
        SystemCallArchitectures = "native";
        UMask = "0027";
      };
    };

    services.nginx = lib.mkIf cfg.nginx.enable {
      enable = true;
      virtualHosts.${cfg.nginx.hostName} = {
        serverName = lib.mkDefault cfg.nginx.hostName;
        listen = [
          {
            addr = "0.0.0.0";
            port = cfg.nginx.port;
          }
          {
            addr = "[::]";
            port = cfg.nginx.port;
          }
        ];
        root = cfg.packages.rustmas-webui;

        # The web UI routes in the browser, so its paths all lead to index.html.
        locations."/".tryFiles = "$uri $uri/ /index.html";

        locations."/api/" = {
          proxyPass = "http://${proxyHost}:${toString cfg.port}/";
          # HTTP/1.1, which the web API needs for POST requests without a Content-Length, and
          # the upgrade to a websocket for the shared state and the visualizer.
          proxyWebsockets = true;
          extraConfig = ''
            proxy_set_header Host $host;
            proxy_buffering off;
            proxy_redirect off;

            # Pictures of the light capture API are up to 15 MB.
            client_max_body_size 15m;
            # Completing a view or applying a capture can take longer than the default of 60 s.
            # The configurator waits up to 5 minutes.
            proxy_read_timeout 300s;
          '';
        };
      };
    };

    networking.firewall.allowedTCPPorts = lib.mkIf (cfg.nginx.enable && cfg.nginx.openFirewall) [
      cfg.nginx.port
    ];
  };
}
