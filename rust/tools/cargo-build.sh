#!/bin/sh
# Called by rust/meson.build: cargo-build.sh <cargo> <output> <profile-dir> <cargo args...>
# Builds the Rust port and copies the binary to the path Meson expects.
set -e
cargo="$1"
output="$2"
profile_dir="$3"
shift 3
"$cargo" build "$@"
cp "$CARGO_TARGET_DIR/$profile_dir/kiwi-calendar" "$output"
