#!/usr/bin/env bash
# Reuse runner prerequisites. Install only missing packages/components.
set -euo pipefail

missing=()
if ! command -v pkg-config >/dev/null 2>&1; then
    missing+=(pkg-config libasound2-dev)
elif ! pkg-config --exists alsa; then
    missing+=(libasound2-dev)
fi
if (( ${#missing[@]} > 0 )); then
    # Avoid an unconditional index refresh. Retry with fresh indexes on failure.
    if ! sudo apt-get install -y --no-install-recommends "${missing[@]}"; then
        sudo apt-get update
        sudo apt-get install -y --no-install-recommends "${missing[@]}"
    fi
fi
pkg-config --exists alsa

if ! rustup run stable rustc --version >/dev/null 2>&1; then
    rustup toolchain install stable --profile minimal --component rustfmt --component clippy
else
    if ! rustup run stable rustfmt --version >/dev/null 2>&1; then
        rustup component add --toolchain stable rustfmt
    fi
    if ! rustup run stable cargo clippy --version >/dev/null 2>&1; then
        rustup component add --toolchain stable clippy
    fi
fi
# Explicitly verify the toolchain used by the acceptance gates.
rustup run stable rustc --version
rustup run stable cargo --version
rustup run stable rustfmt --version
rustup run stable cargo clippy --version
