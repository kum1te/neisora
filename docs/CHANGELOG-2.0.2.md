# neisora 2.0.2 · release candidate

- Fixed a crash when opening Now Playing while Qt was unloading a scrolled shelf.
- New opaque remote covers use JPEG. Transparent covers and existing PNG files remain supported. The cache prunes both formats together.
- Switching tracks in an unchanged playlist window now saves a small position file. On clean exit, the selection is also written to the main checkpoint for older versions.
- Reduced mpv's configured back buffer to 8 MiB. Seeking far back in a long stream may require another network request.
- Regenerable cache entries and the playback clock no longer request a separate file sync. A power loss may discard recent progress.

Thanks to [@rylaix](https://github.com/rylaix) for [PR #1](https://github.com/kum1te/neisora/pull/1).
