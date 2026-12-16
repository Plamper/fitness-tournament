{
  description = "Fitness Tournament tracker — Rust workers-rs + Askama + HTMX + Cloudflare D1";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs {
          inherit system overlays;
        };
        rustToolchain = pkgs.rust-bin.stable.latest.default.override {
          targets = [ "wasm32-unknown-unknown" ];
        };
      in
      {
        devShells.default = pkgs.mkShell {
          packages = [
            rustToolchain
            pkgs.worker-build
            pkgs.wasm-bindgen-cli_0_2_128
            pkgs.binaryen
            pkgs.wrangler
            pkgs.sqlite
            pkgs.python3
            pkgs.pkg-config
          ];

          WASM_BINDGEN_BIN = "${pkgs.wasm-bindgen-cli_0_2_128}/bin/wasm-bindgen";
          WASM_OPT_BIN = "${pkgs.binaryen}/bin/wasm-opt";

          shellHook = ''
            if command -v git >/dev/null 2>&1 && git rev-parse --git-dir >/dev/null 2>&1; then
              if [ -d .githooks ]; then
                current_hooks="$(git config --local --get core.hooksPath || true)"
                if [ "$current_hooks" != ".githooks" ]; then
                  git config --local core.hooksPath .githooks
                fi
              fi
            fi
          '';
        };
      }
    );
}
