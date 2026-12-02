#!/bin/sh
# Builds or serves the interface with Trunk. The WebAssembly target is installed with
# rustup (`rustup target add wasm32-unknown-unknown`); a distribution's own rustc may
# lack it, so rustup's compiler is used when rustup is there.
set -e
cd "$(dirname "$0")"
if command -v rustup >/dev/null 2>&1; then
  RUSTC="$(rustup which rustc)"
  export RUSTC
fi
exec trunk "$@"
