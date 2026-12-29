<div align="center">
  <img src="docs/assets/v2/banner.svg" width="100%" alt="neisora. 2.0" />
  <p><strong>Your YouTube Music, but better.</strong></p>
  <p><a href="#installation">Installation</a>　·　<a href="#gallery">Gallery</a>　·　<a href="#shortcuts">Shortcuts</a>　·　<a href="README.ru.md">Русский</a></p>
</div>

[![Now Playing with artwork for Not Allowed by TV Girl, synchronized lyrics and a live visualizer](docs/assets/v2/play-en.png)](docs/assets/v2/play-en.png)

Start a YouTube Music mix, queue a track from your drive and open Now Playing. The background moves with the music. Click a line in synced lyrics to hear it again. If you have a different recording, pick another set of lyrics or adjust the timing.

**neisora** is an independent music player for Linux, Windows and macOS. Version 2.0 pairs a Qt Quick interface with a Rust core. Native mpv playback keeps the music going without an open YouTube Music tab.

## Installation

**[Download neisora 2.0.3](https://github.com/kum1te/neisora/releases/tag/v2.0.3)**

Under **Assets**, choose one file for your system. For the quickest start, use the AppImage on Linux or the installer on Windows.

| System | Package | How to start |
| --- | --- | --- |
| **Linux** · x64 | AppImage | Allow execution in the file properties, then double-click the file. |
| | Portable · `.tar.gz` | Extract the archive and run `./neisora` from the extracted folder. |
| **Windows 10/11** · x64 | Installer · `-setup.exe` | Follow the installer and open neisora from the Start menu. |
| | Portable · `.zip` | Extract the **entire** archive and run `neisora.exe`. |
| **macOS 15+** · Apple Silicon | Disk image · `.dmg` | Drag neisora into Applications and open it from there. |

<details>
<summary><strong>System requirements and file verification</strong></summary>

- **Linux** requires glibc 2.35 or later, ALSA and libpulse. Without FUSE, run `APPIMAGE_EXTRACT_AND_RUN=1 ./filename.AppImage` from the download folder. Sign-in uses WebKitGTK 4.1 or a bundled fallback that requires user namespaces and OverlayFS.
- **Windows** uses Microsoft Edge WebView2 for sign-in. Windows may show a publisher warning because the app is unsigned.
- **macOS** requires a Mac with Apple Silicon. macOS may block the first launch because the app is not notarized by Apple.

Download packages from the release page. Before opening a file, compare its SHA-256 hash with the entry in `SHA256SUMS`.

</details>

## Gallery

<a href="docs/assets/v2/home-en.png"><img src="docs/assets/v2/home-en.png" width="49%" alt="Home and recommendations" /></a>
<a href="docs/assets/v2/queue-en.png"><img src="docs/assets/v2/queue-en.png" width="49%" alt="Queue and track search" /></a>

**Plan the next few songs.** Search as a guest or sign in for your mixes, playlists and likes. Drag tracks into order, undo a change or slip a local favorite into the queue. When you reopen the player, it waits on pause where you left off.

<a href="docs/assets/v2/eq-en.png"><img src="docs/assets/v2/eq-en.png" width="49%" alt="Eight-band equalizer and A/B controls" /></a>
<a href="docs/assets/v2/stats-en.png"><img src="docs/assets/v2/stats-en.png" width="49%" alt="Listening statistics for the past week" /></a>

**Switch from speakers to headphones.** Compare two EQ settings with A/B, then fine-tune eight parametric bands, preamp gain and the limiter. Link a profile to an output device and neisora recalls it when the device returns.

**See what stayed on repeat.** Turn on local statistics to explore listening time, tracks, artists and genres for today, the past week, month or year. Your stats stay on this computer.

<sub>Now playing <a href="https://music.youtube.com/watch?v=r0xTqwKMOyk">TV Girl — Not Allowed</a>. We handpicked the tracks for these screenshots. Listening figures are illustrative. Click any screenshot to enlarge it.</sub>

<details>
<summary><strong>Lyrics, sharing and Discord activity</strong></summary>

- **Lyrics.** In Now Playing, preview different versions and save the best match for a track. Individual words light up when the source provides word timestamps.
- **Sharing.** Select Share beside the heart to copy a YouTube Music or YouTube link.
- **Discord.** On Linux, enable Discord Rich Presence in Settings. Sharing local tracks requires a separate opt-in. Pausing clears your activity.

</details>

## Shortcuts

| Search | Play or pause | Seek five seconds | Mute | Repeat |
| :---: | :---: | :---: | :---: | :---: |
| <kbd>Ctrl</kbd> + <kbd>K</kbd> | <kbd>Space</kbd> | <kbd>←</kbd>　<kbd>→</kbd> | <kbd>M</kbd> | <kbd>R</kbd> |

On macOS, <kbd>⌘</kbd> + <kbd>K</kbd> also opens search.

<details>
<summary><strong>Build from source</strong></summary>

You need Rust, CMake, a C++17 compiler, Qt 6.10+ and libmpv. Install the [dependencies for your platform](https://github.com/kum1te/neisora/blob/v2.0.3/src-tauri/crates/qt-shell/README.md) first.

```sh
git clone --branch v2.0.3 https://github.com/kum1te/neisora.git
cd neisora
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-qt -p neisora-login
```

[Build and test workflow](https://github.com/kum1te/neisora/blob/v2.0.3/.github/workflows/qt-dev.yml) · [Contributor guide](https://github.com/kum1te/neisora/blob/v2.0.3/docs/AI-DEVELOPMENT.md)

</details>

---

[Report a bug](https://github.com/kum1te/neisora/issues/new/choose) · [Suggest a feature](https://github.com/kum1te/neisora/discussions/new?category=ideas) · [Security](https://github.com/kum1te/neisora/blob/v2.0.3/docs/SECURITY.md) · [GPL-3.0-only](https://github.com/kum1te/neisora/blob/v2.0.3/LICENSE)

Thanks to [@rylaix](https://github.com/rylaix) for reducing disk writes and memory use in [2.0.2](https://github.com/kum1te/neisora/pull/1).

<sub>neisora is independent of Google and YouTube. It uses unofficial YouTube Music endpoints, so changes to the service may affect playback and other features.</sub>
