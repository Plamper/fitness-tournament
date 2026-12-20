{
  description = "Fitness Tournament tracker — Rust workers-rs + Askama + HTMX + Cloudflare D1";

  nixConfig = {
    extra-substituters = [ "https://nix-community.cachix.org" ];
    extra-trusted-public-keys = [
      "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
    ];
  };

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    rustowl-flake.url = "github:nix-community/rustowl-flake";
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay, rustowl-flake }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs {
          inherit system overlays;
        };
        rustToolchain = pkgs.rust-bin.stable.latest.default.override {
          extensions = [
            "rust-src"
            "rust-analyzer"
            "clippy"
            "rustfmt"
          ];
          targets = [ "wasm32-unknown-unknown" ];
        };
        ciRustToolchain = pkgs.rust-bin.stable.latest.default.override {
          extensions = [
            "clippy"
            "rustfmt"
          ];
          targets = [ "wasm32-unknown-unknown" ];
        };
        rustowlPkg = rustowl-flake.packages.${system}.default;
      in
      {
        devShells.default = pkgs.mkShell {
          packages = [
            rustToolchain
            rustowlPkg
            pkgs.worker-build
            pkgs.wasm-bindgen-cli_0_2_130
            pkgs.binaryen
            pkgs.wrangler
            pkgs.sqlite
            (pkgs.python3.withPackages (ps: [
              ps.google-genai
              ps.python-dotenv
              ps.pillow
            ]))
            pkgs.pkg-config
            pkgs.nodejs
          ];

          RUST_SRC_PATH = "${rustToolchain}/lib/rustlib/src/rust/library";
          WASM_BINDGEN_BIN = "${pkgs.wasm-bindgen-cli_0_2_130}/bin/wasm-bindgen";
          WASM_OPT_BIN = "${pkgs.binaryen}/bin/wasm-opt";

          shellHook = ''
            if command -v git >/dev/null 2>&1 && git rev-parse --git-dir >/dev/null 2>&1; then
              git_dir="$(git rev-parse --git-dir)"
              if [ -d .githooks ] && [ -w "$git_dir/config" ]; then
                current_hooks="$(git config --local --get core.hooksPath || true)"
                if [ "$current_hooks" != ".githooks" ]; then
                  git config --local core.hooksPath .githooks
                fi
              fi
            fi
          '';
        };

        devShells.ci = pkgs.mkShell {
          packages = [
            ciRustToolchain
            pkgs.worker-build
            pkgs.wasm-bindgen-cli_0_2_130
            pkgs.binaryen
            pkgs.wrangler
            pkgs.pkg-config
            pkgs.nodejs
          ];

          WASM_BINDGEN_BIN = "${pkgs.wasm-bindgen-cli_0_2_130}/bin/wasm-bindgen";
          WASM_OPT_BIN = "${pkgs.binaryen}/bin/wasm-opt";
        };
      }
    );
}
