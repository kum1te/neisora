# neisora 2.0.3 RC3

Includes [RC2](CHANGELOG-2.0.3-rc.2.md).

- Evict a failed stream from cache and use a second resolved audio format on the next attempt when available. The alternate stays local to the current load.
- For connected accounts, use the Music web client after public player rejection or missing audio. Reserve the mobile fallback for retries following a web player error.
- Support up to two HTTPS redirects to Google Video playback endpoints. Diagnostics distinguish alternate audio, selected HTTP statuses, network failures, timeouts and audio open errors.
- After three failed tracks, a network or audio open failure gets one more load cycle on the same track after eight seconds. Changing tracks cancels the wait. Persistent errors stop the queue.

Local server and synthetic audio tests do not establish availability for a particular account.
