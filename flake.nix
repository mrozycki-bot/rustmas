{
  description = "Rustmas: animated Christmas lights, with a web UI";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
    # Provides the pinned Rust toolchain with the WebAssembly targets, which the toolchain of
    # nixpkgs lacks.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f (pkgsFor system));
      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          rustmas = pkgs.callPackages ./nix/packages.nix { };
        in
        rustmas
        // {
          default = rustmas.rustmas-webapi;
        }
      );

      nixosModules.default =
        { pkgs, lib, ... }:
        {
          imports = [ ./nix/module.nix ];
          services.rustmas.packages = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system};
        };

      formatter = forAllSystems (pkgs: pkgs.nixfmt-rfc-style);
    };
}
