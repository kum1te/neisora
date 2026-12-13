#!/usr/bin/env bash
# Synthetic audio only. Never connect to the desktop audio server.
set -euo pipefail
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
root=$(mktemp -d /tmp/neisora-audio-XXXXXXXX)
export NEISORA_AUDIO_FIXTURE="$root" HOME="$root" XDG_RUNTIME_DIR="$root"
export XDG_CONFIG_HOME="$root/config" XDG_CACHE_HOME="$root/cache" XDG_DATA_HOME="$root/data"
export PULSE_SERVER="unix:$root/pulse.sock" VESPER_MPV_AO=pulse
unset DBUS_SESSION_BUS_ADDRESS DISPLAY WAYLAND_DISPLAY
cleanup() {
    if [[ -n ${pulse_pid:-} ]]; then
        kill "$pulse_pid" 2>/dev/null || true
        wait "$pulse_pid" || true
    fi
    rm -rf -- "$root"
}
trap cleanup EXIT
args=()
if [[ -n ${PULSE_MODULE_DIR:-} ]]; then args+=("--dl-search-path=$PULSE_MODULE_DIR"); fi
pulseaudio -n --daemonize=no --exit-idle-time=-1 --log-level=error "${args[@]}" \
    --load="module-native-protocol-unix socket=$root/pulse.sock auth-anonymous=1" \
    --load="module-null-sink sink_name=neisora_base" >"$root/daemon.log" 2>&1 &
pulse_pid=$!
for _ in {1..100}; do
    [[ -S $root/pulse.sock ]] && break
    sleep .05
done
[[ -S $root/pulse.sock ]] || { cat "$root/daemon.log"; exit 1; }
python3 - "$root/silent.wav" <<'PY'
import sys, wave
with wave.open(sys.argv[1], 'wb') as f:
    f.setparams((1, 2, 16000, 0, 'NONE', ''))
    f.writeframes(bytes(16000 * 2 * 45))
PY
cargo test --locked --manifest-path src-tauri/Cargo.toml -p neisora-player \
    --features native-mpv,native-only-extractor,linux-mpris --test qt_audio -- --ignored
