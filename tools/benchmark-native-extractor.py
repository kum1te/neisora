#!/usr/bin/env python3
"""Compare native stream startup with the app's pinned yt-dlp resolution path.

Both paths use the same public video, no account cookies, and temporary XDG
profiles. yt-dlp JSON stays in memory and is discarded; signed stream URLs are
never printed or written to disk.
"""
import argparse
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
RUNTIME = ROOT / "src-tauri/resources/runtime"
VIDEO_ID = re.compile(r"^[A-Za-z0-9_-]{11}$")


def isolated_env(directory: Path) -> dict[str, str]:
    env = os.environ.copy()
    for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"):
        path = directory / key.lower()
        path.mkdir()
        env[key] = str(path)
    return env


def yt_dlp_sample(binary: Path, node: Path, video_id: str, sample: int) -> dict:
    with tempfile.TemporaryDirectory(prefix="neisora-ytdlp-bench-") as raw_dir:
        args = [
            str(binary),
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-remote-components",
            "--no-playlist",
            "--skip-download",
            "--no-warnings",
            "--no-progress",
            "--socket-timeout",
            "12",
            "--retries",
            "1",
            "--no-js-runtimes",
            "--js-runtimes",
            f"node:{node}",
            "-f",
            "bestaudio/best",
            "--dump-single-json",
            f"https://music.youtube.com/watch?v={video_id}",
        ]
        started = time.perf_counter()
        try:
            result = subprocess.run(
                args,
                cwd=ROOT,
                env=isolated_env(Path(raw_dir)),
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                timeout=35,
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            raise RuntimeError(f"yt-dlp sample {sample} timed out") from error
        elapsed_ms = round((time.perf_counter() - started) * 1000)
        if result.returncode != 0:
            raise RuntimeError(f"yt-dlp sample {sample} failed (exit {result.returncode})")
        try:
            payload = json.loads(result.stdout)
        except (UnicodeDecodeError, json.JSONDecodeError) as error:
            raise RuntimeError(f"yt-dlp sample {sample} returned invalid JSON") from error
        if not isinstance(payload, dict) or not isinstance(payload.get("url"), str):
            raise RuntimeError(f"yt-dlp sample {sample} returned no direct stream")
        return {"elapsed_ms": elapsed_ms, "json_bytes": len(result.stdout)}


def native_sample(binary: Path, video_id: str, sample: int) -> dict:
    with tempfile.TemporaryDirectory(prefix="neisora-native-bench-") as raw_dir:
        started = time.perf_counter()
        try:
            result = subprocess.run(
                [str(binary), "--native-extractor-probe", video_id],
                cwd=ROOT,
                env=isolated_env(Path(raw_dir)),
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                timeout=90,
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            raise RuntimeError(f"native sample {sample} timed out") from error
        outer_ms = round((time.perf_counter() - started) * 1000)
        if result.returncode != 0:
            raise RuntimeError(f"native sample {sample} failed (exit {result.returncode})")
        try:
            payload = json.loads(result.stdout.decode("utf-8").strip().splitlines()[-1])
        except (UnicodeDecodeError, json.JSONDecodeError, IndexError) as error:
            raise RuntimeError(f"native sample {sample} returned invalid probe output") from error
        required = ("resolve_ms", "first_position_ms", "seek_position", "child_processes")
        if payload.get("probe") != "native-extractor-playback" or payload.get("opened") is not True:
            raise RuntimeError(f"native sample {sample} did not open the stream")
        if any(key not in payload for key in required) or payload["child_processes"] != 0:
            raise RuntimeError(f"native sample {sample} failed its process or timing checks")
        payload["outer_process_ms"] = outer_ms
        return payload


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("video_id", nargs="?", default="dQw4w9WgXcQ")
    parser.add_argument("--samples", type=int, default=3)
    parser.add_argument(
        "--native-binary", type=Path, default=ROOT / "src-tauri/target/release/neisora-native"
    )
    parser.add_argument("--yt-dlp", type=Path, default=RUNTIME / "yt-dlp")
    parser.add_argument("--node", type=Path, default=RUNTIME / "node")
    args = parser.parse_args()
    if not VIDEO_ID.fullmatch(args.video_id):
        parser.error("video_id must be an 11-character YouTube ID")
    if not 1 <= args.samples <= 5:
        parser.error("--samples must be between 1 and 5")
    for binary in (args.native_binary, args.yt_dlp, args.node):
        if not binary.is_file():
            parser.error(f"required executable not found: {binary}")

    yt_version = subprocess.run(
        [str(args.yt_dlp), "--version"], capture_output=True, text=True, check=True
    ).stdout.strip()
    expected_version = json.loads((ROOT / "tools/runtime-manifest.json").read_text())["yt-dlp"]["version"]
    if yt_version != expected_version:
        parser.error(f"yt-dlp version mismatch: expected {expected_version}, got {yt_version}")

    baseline = []
    native = []
    for sample in range(1, args.samples + 1):
        baseline.append(yt_dlp_sample(args.yt_dlp, args.node, args.video_id, sample))
        native.append(native_sample(args.native_binary, args.video_id, sample))

    ytdlp_median = statistics.median(item["elapsed_ms"] for item in baseline)
    native_resolve_median = statistics.median(item["resolve_ms"] for item in native)
    native_first_position_median = statistics.median(item["first_position_ms"] for item in native)
    native_total_median = statistics.median(
        item["resolve_ms"] + item["first_position_ms"] for item in native
    )
    report = {
        "video_id": args.video_id,
        "samples": args.samples,
        "yt_dlp_version": yt_version,
        "yt_dlp_resolve_ms": [item["elapsed_ms"] for item in baseline],
        "yt_dlp_resolve_median_ms": ytdlp_median,
        "native_resolve_ms": [item["resolve_ms"] for item in native],
        "native_resolve_median_ms": native_resolve_median,
        "native_first_position_ms": [item["first_position_ms"] for item in native],
        "native_first_position_median_ms": native_first_position_median,
        "native_total_to_first_position_median_ms": native_total_median,
        "baseline_resolve_over_native_first_position_ratio": round(ytdlp_median / native_total_median, 2),
        "native_seek_positions": [item["seek_position"] for item in native],
        "native_child_processes": [item["child_processes"] for item in native],
        "note": "Conservative comparison: yt-dlp stops after returning JSON; native timing includes playback advancing.",
        "signed_urls_printed_or_saved": False,
    }
    print(json.dumps(report, separators=(",", ":")))


if __name__ == "__main__":
    try:
        main()
    except RuntimeError as error:
        raise SystemExit(f"benchmark failed: {error}") from None
