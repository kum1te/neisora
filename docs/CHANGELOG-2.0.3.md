# neisora 2.0.3

[Русский](CHANGELOG-2.0.3.ru.md)

## Finding music

- Home and Explore show more YouTube Music shelves, categories and filters. Scroll down for more recommendations. Dedicated music video shelves are hidden on Home. Mixed recommendations and playlists stay intact.
- Listen Again combines YouTube Music picks and recent account history. Refreshing rotates available choices across up to three pages. Page transitions respect reduced motion.
- Search preserves the order of YouTube Music results and adds distinct song matches. Paste a YouTube or YouTube Music link to open a track, album or playlist. Links with both a video and a playlist open the track.
- Track lists use a single column. Visible video thumbnails can be replaced with matching catalog artwork before playback.

## Playback and account

- Block a track or its primary artist from the track menu. Settings lets you block individual credited artists on the current track, remove entries or temporarily disable the list. The local list holds up to 500 entries. Title and artist matching can miss alternate spellings or affect namesakes.
- The player retries temporary failures, tries alternate formats and can recover an interrupted stream at the last position. It limits consecutive automatic skips to protect the queue during an outage.
- Pressing Play on the active playlist now pauses and resumes it [#3](https://github.com/kum1te/neisora/issues/3).
- Sign-in detects completed YouTube sessions during intermediate confirmation screens [#2](https://github.com/kum1te/neisora/issues/2). The Windows ZIP includes local Qt platform plugins. The installer offers an optional desktop shortcut.
- Account settings distinguish start registration, listening intervals and unconfirmed responses. Check the current track against recent YouTube Music history. History can update with a delay, and changes do not prove an effect on recommendations.
- Settings → Diagnostics exports a JSON report with player, queue and synchronization state and up to 256 recent events. Review it before sharing.
