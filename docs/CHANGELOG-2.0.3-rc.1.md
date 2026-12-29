# neisora 2.0.3-rc.1

Local test candidate. [Русский](CHANGELOG-2.0.3-rc.1.ru.md)

- Search reads both grouped shelves and individual ranked YouTube Music results. A separate song search can add up to 40 previously unseen IDs.
- Paste a YouTube track or playlist link or a Music album link into Search. Watch links with both a video and a list open the video. Saving to the library or adding to a playlist requires sign-in.
- The active playlist button pauses and resumes the current entry [#3](https://github.com/kum1te/neisora/issues/3).
- Transient stream startup failures get up to two retries. An interrupted stream retains a separate recovery attempt at its last position. Automatic advancement stops after three consecutive failed opens. Sign-in failures require attention.
- Block tracks from the row menu or Settings. Settings also lets you remove entries and temporarily disable blocking. The device profile holds up to 500 entries. Matching uses the exact ID plus artist and title heuristics for live recordings, remixes and other versions. Inconsistent metadata may cause missed or incorrect matches.
- Listening sync distinguishes start-only registration from interval delivery. Repeated notifications of the same playback position no longer shorten the measurement interval.
- The desktop helper checks for YouTube sessions during intermediate sign-in redirects. Windows phone confirmation still needs validation for [#2](https://github.com/kum1te/neisora/issues/2).
- Copy or save a JSON report to Downloads from Diagnostics. Reports include queue, player and sync state plus up to 256 recent events with millisecond offsets. They exclude titles, searches, paths, URLs, credentials and raw provider messages.

Linux checks used anonymous metadata queries, synthetic audio, loopback HTTPS and offscreen Qt software rendering. Personalized recommendations, live library writes, 2FA, GPU performance and native Windows and macOS packages remain unverified.
