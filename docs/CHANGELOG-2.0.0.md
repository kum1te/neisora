# neisora 2.0.0

Changes since 1.0.0 · [Русский](CHANGELOG-2.0.0.ru.md) · [Downloads](https://github.com/kum1te/neisora/releases/tag/v2.0.0)

## Desktop and navigation

- Rebuilt the desktop interface in Qt Quick on top of the Rust core. Audio plays through embedded libmpv. Google sign-in opens in a separate window.
- Added English alongside Russian. Changing the interface language leaves song titles, artist names and lyrics untouched.
- Added page transitions, a volume indicator and arrow buttons for browsing horizontal shelves. Mouse wheel scrolling covers more ground.
- Frequently visited pages can reopen from memory for up to five minutes. Refresh still fetches new data.

## Sound and playback

- Added an eight-band parametric equalizer with adjustable frequency, gain, Q, filter type and bypass per band. Drag points on the graph or enter values directly. A preamp and limiter control overall level.
- Save up to 12 named profiles in addition to the default. Each stores two settings for A/B comparison. Link profiles to output devices to switch automatically.
- Volume fades out on pause and manual track changes, then fades in on start or resume. The volume you set stays the same.
- When the server supports it, neisora buffers the beginning of the next online track. This can shorten the wait between songs. Playback is not guaranteed to be gapless.

## Now Playing

- Expanded the search for timed lyrics and improved matching across recordings. The version picker shows the source. Word highlighting still requires timestamps from the provider.
- Added smoother scrolling, a soft glow on the current line and the Inter typeface.
- Added two visualizers, Orbits and Dunes. Adjust sensitivity, intensity and speed independently in Settings. On pause the animation settles into a still frame.
- Share a YouTube Music track as a link to either YouTube Music or YouTube.

## Listening and privacy

- Optional local statistics show listening time, unique tracks, plays, top artists, tracks and known genres for today or the last 7, 30 or 365 days. Plays count after 30 seconds or halfway through a shorter track.
- A separate setting lets signed-in users report playback to YouTube Music for history and recommendations. Local tracks are excluded.
- Optional Discord Rich Presence shows the current song, artist and playback progress in the desktop app. Local files require separate permission. Pausing or closing the player clears the status.

## Performance

- Changing tracks in a fixed queue updates the selection without resending the full list. Saving playback progress no longer rewrites the entire queue on each update.
- The local library reuses search indexes and loads rows in batches. The queue and dialogs load on demand.
- Closing Now Playing releases large artwork and lyric views. Hidden windows can release graphics resources when the desktop stops displaying them.

## Packages

- **Linux x64** ships as an AppImage and a portable archive. Both require glibc 2.35+, ALSA and libpulse. Sign-in uses WebKitGTK 4.1 when available. The bundled fallback requires user namespaces and OverlayFS.
- **Windows 10/11 x64** adds a portable ZIP alongside the per-user installer. Playback components are bundled. Sign-in uses Microsoft Edge WebView2. Both packages launch through `neisora.exe`.
- **macOS 15+** debuts with a DMG for Apple Silicon. Sign-in uses WKWebView.

[Compare source changes on GitHub](https://github.com/kum1te/neisora/compare/v1.0.0...v2.0.0)
