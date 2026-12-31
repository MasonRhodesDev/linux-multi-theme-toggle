{
  description = "Fast async theme switching for Hyprland and Wayland";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      lmtt =
        {
          lib,
          rustPlatform,
        }:
        rustPlatform.buildRustPackage {
          pname = "lmtt";
          inherit (cargoToml.workspace.package) version;

          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./lmtt
              ./lmtt-config-tui
              ./lmtt-core
              ./lmtt-modules
              ./lmtt-platforms
              ./config-example.toml
              ./dist
              ./examples
              ./README.md
              ./LICENSE
            ];
          };

          cargoLock = {
            lockFile = ./Cargo.lock;
            outputHashes = {
              "appearance-profiles-0.2.0" = "sha256-555vjEooEReWZyFqsULIwwA5Q9x8kwWFLNS/R1LsZOU=";
              "monitor-profiles-0.1.0" = "sha256-+HojonyJO/0ZfRpX1Lz+To6I4jCv+eEmkkRPm/q8EqQ=";
              "schema-tui-0.1.0" = "sha256-jtJilccvq6Ju+xPsDbM2SfJpnjNWRNX1tCPmJAr0xyY=";
            };
          };

          postInstall = ''
            install -Dm644 config-example.toml $out/share/lmtt/config-example.toml
            install -Dm644 examples/README-modules.md examples/colors-dark.json \
              examples/colors-light.json -t $out/share/lmtt/examples
            install -Dm644 examples/modules/*.toml -t $out/share/lmtt/examples/modules
            install -Dm755 examples/scripts/*.sh -t $out/share/lmtt/examples/scripts
            install -Dm644 LICENSE $out/share/licenses/lmtt/LICENSE
            install -Dm644 README.md $out/share/doc/lmtt/README.md
            install -Dm644 dist/tmpfiles.d/lmtt.conf $out/lib/tmpfiles.d/lmtt.conf
            install -Dm644 dist/lmtt-config.desktop $out/share/applications/lmtt-config.desktop
            install -Dm644 lmtt-config-tui/assets/config-schema.json $out/share/lmtt/config-schema.json
          '';

          meta = {
            description = "Fast async theme switching for Hyprland and Wayland";
            homepage = "https://github.com/MasonRhodesDev/linux-multi-theme-toggle";
            license = lib.licenses.mit;
            mainProgram = "lmtt";
            platforms = lib.platforms.linux;
          };
        };
    in
    {
      overlays.default = final: _prev: {
        lmtt = final.callPackage lmtt { };
      };

      packages = forAllSystems (pkgs: {
        lmtt = pkgs.callPackage lmtt { };
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.lmtt;
      });

      checks = forAllSystems (pkgs: {
        lmtt = self.packages.${pkgs.stdenv.hostPlatform.system}.lmtt;
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.lmtt ];
          packages = [
            pkgs.cargo-deny
            pkgs.clippy
            pkgs.rustfmt
            pkgs.rust-analyzer
          ];
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
