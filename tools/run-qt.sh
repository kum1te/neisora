#!/bin/sh
# Qt Quick preview: --release embeds QML; development reads it from the tree.
set -eu
project_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
profile=debug
if [ "${1:-}" = "--release" ]; then
    profile=release
    shift
    cargo build --locked --release --manifest-path "$project_root/src-tauri/Cargo.toml" -p neisora-qt -p neisora-login
else
    cargo build --locked --manifest-path "$project_root/src-tauri/Cargo.toml" -p neisora-qt -p neisora-login
fi
exec "$project_root/src-tauri/target/$profile/neisora-qt" "$@"
