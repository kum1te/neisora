# Native rebuild: status and implementation path

These are historical notes for the earlier Slint migration. The current native UI
is Qt Quick; use [QT-REBUILD-PLAN.md](QT-REBUILD-PLAN.md) and the
[Qt candidate README](../src-tauri/crates/qt-shell/README.md) for current status.

This is an incremental rebuild of neisora, not a replacement product. The current
Tauri/Svelte implementation remains the working reference until each migrated
subsystem meets its behavior and security contracts. Experiments use synthetic
media and isolated profiles. Development and testing currently target the
maintainer's EndeavourOS machine only; no other platform is claimed validated.

## Target architecture

Current candidate checkpoint (2026-11-15): the latest host archive includes the
420px layout and queue filter, passes its checksum, and installs into a temporary
prefix. Its installed binary passed native synthetic playback/seek/EOF, local
index/LRC playback, and a live public YouTube stream with seek; each playback
probe reported zero child processes. The installed UI also registered MPRIS and
shut down normally. Earlier isolated UI checks covered the 420px home, queue and
account-settings screens. Real Google sign-in, signed-in YouTube Music behavior,
all remaining screen/dialog parity, hardware rendering and production-profile
continuity are still open. This is a usable Linux host candidate, not a completed
replacement or a published release.

| Area | Current implementation | Target direction | Migration rule |
| --- | --- | --- | --- |
| Desktop UI | Svelte 5 in Tauri/WebKit | Slint UI calling Rust application services directly | Keep the same flows, visual states, accessibility, queue virtualization and appearance options. Move screens in slices and compare resource use on the same machine. |
| Application/runtime | Rust backend exposed as Tauri commands | Rust application/core crate plus a native UI shell; one application executable | Move domain services out of Tauri state and events before removing Tauri. Keep profile ID `local.kumite.vesper`. |
| Audio | External mpv process over local IPC | System `libmpv` C API embedded in the app process | Preserve EOF ownership, entry IDs, exact seek, output device choice, visualizer and media-key behavior. Do not replace mpv's decoder. |
| YouTube audio | yt-dlp subprocess and JavaScript runtime | Rust networking/parsing plus an in-process JavaScript engine for YouTube's changing signature transforms | Keep yt-dlp as a temporary fallback until direct extraction passes fixture and disposable-session parity checks. Never persist signed media URLs. |
| Network | Production Tauri still uses yt-dlp/external mpv for media; native Slint playback uses Rust extraction plus a same-process Reqwest media relay into embedded libmpv | One Rust-owned media path with bounded range streaming and cancellation | Bind extraction to account/playback generations; keep signed URLs in memory; validate Google hosts, redirect policy, ranges and response sizes. Measure throughput and startup latency before claiming a speedup. |
| Local metadata/images | Rust libraries and platform APIs | Retain native Rust modules where they already fit | Replace only measured subprocess or hook-based paths; do not rewrite working Rust modules for its own sake. |
| Desktop integration | Rust adapters, some platform APIs | Keep OS APIs behind platform adapters | Validate EndeavourOS first. Windows/macOS support remains unverified until their dedicated runners are available. |
| Login | Restricted Tauri webview that collects YouTube session data | A native-compatible login/session bridge with the smallest possible web content dependency | This is an architectural gate: preserve Google login behavior and cookie isolation while measuring whether login still creates a helper process. Do not move credentials into logs or a general browser profile. |

### Technology choices so far

- **Slint is the current UI candidate.** The first-class `neisora-native` Slint
  1.18.1 workspace package builds
  in release mode and has been run under the EndeavourOS Wayland session. Its
  home and search screens now call the Tauri-independent YouTube Music API and
  discard stale search replies. Provider rows now request a server queue and
  pass selected tracks through `QueueOwner`, the in-process extractor and
  embedded playback. The preview uses a `native-only-extractor` feature, so a
  failed extraction cannot launch yt-dlp. It uses its own private
  `neisora-native-preview` directory. Playback checkpoint save/restore uses the
  shared sanitized Rust session store and starts paused; an explicit
  `--production-profile` mode now targets the historical profile ID, but actual
  migration continuity and login are not verified. A local-library slice now calls
  `LocalMusic` for bounded search/index results and routes local playback through
  `QueueOwner` and embedded libmpv. Folder roots can be typed or selected through
  the XDG Desktop Portal, can be removed from the native screen, and artist/album
  filters use indexed metadata facets. Embedded local artwork now loads lazily
  for visible rows; decoded covers outside the visible range are released, and
  the private disk cache is bounded to 256 JPEGs. Full settings parity remains
  pending. Visualizer controls and the measured RMS/peak meter have since been
  migrated. The native shell now persists the classic/translucent-panel style
  and follows supported Linux desktop wallpaper settings in-process. Native
  backdrop blur and the remaining settings parity are still pending.
  Native extraction now shares the bounded API client's in-memory cache of the
  current public player JavaScript asset, avoiding a redundant download on every
  new track while keeping signed media URLs out of that cache. A native
  appearance screen reads and saves the shared Rust palette preferences; the
  production Svelte appearance UI is not migrated yet.
- **GPUI remains an alternative under evaluation.** The published 0.2.2 crate
  currently fails during dependency compilation on this Linux environment because
  transitive `xattr` code expects `libc::ENOATTR`. Do not base the migration on it
  until an upstream or dependency update builds cleanly here.
- **Keep libmpv, embed it.** The system provides libmpv API 2.5.0. A direct C-API
  prototype loaded a synthetic WAV, observed FILE_LOADED, read duration, performed
  an exact seek and paused without launching `mpv` as a child. This avoids the
  Rust `libmpv` wrapper's API-version mismatch with the installed library.
- **Keep Rust `reqwest`/`rustls` for network I/O.** The native playback path now
  uses a dedicated pooled client with redirects disabled and bounded connect/read
  timeouts. A same-process loopback relay passes libmpv's byte-range requests to
  the client, while random expiring tokens keep signed YouTube URLs out of mpv's
  command line and logs. The proxy hop's performance has not been measured yet.
- **Embed a JavaScript engine; use `rquickjs`/QuickJS-NG for the native-extractor
  experiment.**
  Current yt-dlp delegates YouTube's signature and `n` challenges to its separate
  `yt-dlp-ejs` solver scripts and a supported JS runtime; the old built-in
  interpreter is no longer its YouTube path. Full extraction without a JS engine
  is expected to lose format support. The EJS provider API is public, while the
  hooks into its solver scripts are explicitly internal and unstable. The
  optional `native-extractor` feature embeds the current yt-dlp-pinned EJS 0.8.0
  core/library in QuickJS-NG; it has no host I/O bindings and enforces input,
  memory, stack and execution limits. It has only synthetic challenge parity so
  far. Do not leave a Node/Deno subprocess in the final architecture.

  **Additional extraction gate (reviewed 2026-11-10):** the former native
  request used YouTube Music's `WEB_REMIX` client, which current yt-dlp policy
  marks as requiring GVS proof-of-origin tokens for HTTPS/DASH streams. Neisora
  does not obtain that token. The native extractor now requests the public
  `VISIONOS` client first, matching yt-dlp's no-JavaScript unauthenticated
  client strategy, with no account cookies sent. Its upstream GVS policy does
  not declare a required token, but actual format availability and media access
  still require a reachable-network playback check. This client can have
  narrower format coverage; signature/`n` transform support remains enabled.
  The documented `tv` client can be DRM-limited without cookies and may expose
  only SABR formats; `web_embedded` is restricted to embeddable videos. See the
  [upstream client policies](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/youtube/_base.py)
  and [PO Token guide](https://github.com/yt-dlp/yt-dlp/wiki/Po-Token-Guide).

### Login architecture constraint

Google's desktop OAuth flow requires an installed-app OAuth client and the
system browser; Google policy forbids directing OAuth into an embedded
user-agent controlled by the application. The supported YouTube Data API uses
Bearer OAuth for its documented resources, but neisora's account library,
recommendations and playlist endpoints are YouTube Music's internal InnerTube
API. The current `ytmusicapi` upstream reports that OAuth Bearer requests to
those internal endpoints are rejected, while ordinary YouTube Data API calls
still accept the token. This is evidence that desktop OAuth alone cannot
replace the current YTM cookie session without losing account behavior. The
native login design must either bridge a system-browser session into the app
without reading a general browser profile, or deliberately replace the
account-backed feature surface with supported APIs; the former embedded-login restriction was revised by the maintainer: additional
processes are explicitly allowed during login. A separate ephemeral GTK/WebKit
helper is now implemented for that action (item 93), with runtime verification
still pending.

References: [Google OAuth for desktop apps](https://developers.google.com/identity/protocols/oauth2/native-app),
[Google OAuth policy](https://developers.google.com/identity/protocols/oauth2/policies),
[YouTube Data API authorization](https://developers.google.com/youtube/data/guides/authentication),
and the [ytmusicapi OAuth/InnerTube compatibility report](https://github.com/sigma67/ytmusicapi/issues/813).

## Work completed

1. Read the repository guidance and current playback, API, packaging and UI code;
   record the current implementation as the compatibility reference.
2. Added isolated UI experiments under `experiments/native-ui/` and
   `experiments/gpui-ui-spike/`. The Slint release build passed. The GPUI build
   stopped in a Linux dependency before compiling the spike itself.
3. Added `src-tauri/crates/mpv-engine`, a reusable safe Rust wrapper over the
   libmpv C API, with typed playback events, recursive property values and
   structured property writes. `--features native-mpv` now routes the existing
   `Player` through an in-process Unix-domain JSON IPC adapter backed by libmpv;
   the default build still selects the external mpv process for side-by-side
   comparison. The shared library is exercised by
   `experiments/mpv-embed-spike/`. On EndeavourOS, synthetic tests covered load,
   playlist-entry identity, FILE_LOADED confirmation, observed duration,
   property writes, exact seek and pause. During the short inspection window it
   had no child process and used 40.6 MiB PSS (debug build). This is not a
   full-app memory measurement. Tauri/WebKit and the external extractor remain,
   so the whole application is not single-process yet.
4. Added a Rust parser for YouTube audio formats. It rejects non-audio/untrusted
   URLs, sorts audio formats and keeps encrypted signature / `n` challenges
   explicitly unresolved. Synthetic parser tests pass.
5. Added a gated native extraction attempt in `Player`. Set
   `VESPER_EXPERIMENTAL_NATIVE_EXTRACTOR=1` to request a player response and use a
   ready direct audio URL. With `native-extractor`, signature and throttling
   challenges are solved in-process. Unsupported or failed extraction falls back
   to yt-dlp. Both the Cargo feature and environment gate are development-only;
   the current packaging still includes yt-dlp/Node.
6. Reviewed yt-dlp's current EJS documentation and challenge-provider design.
   This updates the extractor plan: the maintained challenge scripts are a
   separate component and their runtime integration is not a stable public API,
   so a Rust port must either adapt the public challenge-provider contract or
   own a small compatibility layer that is pinned and covered by sanitized
   fixtures. Do not treat the old `jsinterp.py` path as the current YouTube
   implementation.
7. Added `src-tauri/crates/youtube-challenge/` using `rquickjs` 0.14.0
   (QuickJS-NG), embedding the yt-dlp-pinned EJS 0.8.0 bundle. Synthetic tests
   verify both sig and n transforms, no exposed `fetch`/`process`, interrupt-based
   timeout, and input-size/count rejection. `native-extractor` now requests only
   an allowlisted YouTube player JS asset through a redirect-restricted client,
   bounds its response, applies transforms, and validates the final googlevideo
   URL. Its errors still fall back to yt-dlp, and the feature is not enabled by
   default.
8. Added `experiments/quickjs-spike/examples/ejs_probe.rs` to run the same solver
   against a developer-supplied public player JS fixture. A live public script
   request timed out on this machine, so real-player challenge parity remains
   unverified; no real account or cookies were used.
9. Measured the standalone release probe after a synthetic transform: 2.21 MB
   executable, 6.0 MiB peak RSS and 3.6 MiB PSS after the QuickJS realm was
   dropped. This is a lower-bound feasibility measurement; parsing real player
   JS and full-app memory remain unmeasured.
10. Tightened extraction result ownership: both native and yt-dlp success/retry
    paths now recheck the account generation before accepting results, so an
    in-flight response from a previous login cannot populate the stream cache.
    Stabilized the embedded seek fixture to resume the null audio output before
    asserting its playback clock, which can otherwise expose the prior buffered
    timestamp while paused.
11. Started the service-layer migration by moving YouTube API/session state,
    provider response models, library and playlist operations, bounded HTTP
    helpers, private filesystem primitives, lyrics/catalog/KRC caches, safe
    share-link construction, diagnostics, history/checkpoint stores, local music
    indexing, appearance preferences, and wallpaper palette sampling into
    `crates/app-core`. Common raster images are decoded in-process with file,
    dimension and allocation bounds. AVIF decoding is available through the
    opt-in `native-avif` feature and libdav1d; a size/time-bounded ImageMagick
    fallback remains for compatibility builds without that feature. Wallpaper
    discovery remains platform-specific. The crate
    has no Tauri dependency; the existing Tauri executable consumes these
    services through adapters. Local index updates use a framework-neutral
    broadcast; folder selection, wallpaper discovery and event forwarding remain
   in the Tauri shell. Playback and other desktop integration still live in the
   Tauri package. The Slint spike now
    consumes `neisora-core::model::Item` directly and builds in release mode
    without Tauri or WebKit dependencies.
12. Wired the Slint preview's home and search to `neisora-core::api::Api`. It
   renders bounded feed items and uses request generations so a late home/search
   response cannot replace a newer query. Selection updates the track label.
   Its profile path is separate from `local.kumite.vesper`.
13. Added a framework-neutral playback event hub. Player state and visualizer
   level updates use latest-value watch channels to coalesce UI updates; critical
   EOF/error/audio-device events retain order in a single-owner channel. The
   Tauri shell maps these events to the existing frontend event names.
14. Moved playback, stream extraction, timers, listening reporting, process
   helpers and audio output into the standalone `crates/player-core` package
   (`neisora-player`). Removed `AppHandle`, `Emitter` and Tauri state lookups
   from those modules. Hotplug reconciliation and sleep expiry use framework-
   neutral events/tasks; the shell adapts them to the existing Svelte contract.
   The Slint shell can now link the player crate directly.
15. Connected the Slint preview to `neisora-player`. The test-tone action plays a
   generated WAV through embedded libmpv, and the preview forwards state, pause
   and seek. A no-window probe verified advancing playback, a seek to 1.0 s and
   zero child processes using a disposable preview subdirectory and null audio
   output. Provider result rows still do not start playback.
16. Added framework-neutral queue transformations to `neisora-core`, including
   bounded radio history, radio refresh/deduplication, manual occurrence
   preservation, endpoint/listening-position separation, finite-queue shuffle and
   bulk edits. Extended the Rust models to retain `queueKey`, `queuePosition`,
   `shuffleOrder`, `manual`, `excluded` and `shuffled`. The Rust transformations
   pass focused tests alongside the existing TypeScript queue regression suite;
   they are not yet the production queue owner.
17. Added `QueueOwner` to `neisora-player` and routed the Slint preview's
   synthetic local item and EOF event through it. It keeps explicit Skip separate
   from natural EOF, supports repeat-one/repeat-all rules and continuation request
   tokens, and ignores EOF events from a stale libmpv generation. The local
   playback probe now waits for real libmpv EOF and confirms the generation is
   accepted by the one-item Rust queue. Queue ownership in the Tauri production
   shell still resides in Svelte.
18. Connected provider-row playback in the Slint preview. A selected item's
    validated watch endpoint requests a YouTube Music queue; playback and explicit
    skip/natural EOF transitions are handled by the Rust `QueueOwner`. Radio skip
    refresh is serialized and only applies context to the queue generation that
    requested it. UI row keys are per-feed occurrences, so repeated video IDs keep
    their own endpoints. The preview opts into native-only extraction and maps failures
    to generic UI text; no yt-dlp fallback is used by that binary. Live extractor
    resolution remains unverified because outbound TCP to `music.youtube.com`
    timed out before connecting on the development machine.
19. Added bounded checkpoint construction to `neisora-core::session` and wired it
    to the Slint preview. Finite queues save a bounded window around the current
    occurrence; radio queues save the current occurrence plus deliberate manual
    and local additions. Startup restores paused, keeps the saved seek position,
    refreshes a restored radio before resuming, resolves local IDs through the
    native index, and refuses a late radio replacement if the queue generation
    changed. A no-window session probe verified private save/read, restore and
    paused startup with zero child processes.
20. Added manual enqueue and a queue page to the Slint preview. Feed occurrences
    retain per-row keys, including repeated video IDs; queue actions resolve a
    generation-bound visible key before selecting or removing an item. Selecting
    a row uses `QueueOwner` and the shared playback path; removing is limited to
    future rows. Manual repeats remain separate occurrences. Queue-owner tests
    cover repeated additions and invalidation of stale row keys after dynamic
    compaction. The UI rendered in a smoke test, but pointer/keyboard interaction
    with these controls has not yet been exercised in an isolated session.
21. Connected the Slint "Медиатека" screen to the Rust local music index. It can
    add a root from an entered path, filter indexed results, react to the indexer's
    broadcast updates and start local rows through the native queue/player path.
    Playback queues the currently displayed rows. Folder removal, artist and
    album filters, artwork and the native OS folder chooser were initially
    outstanding; the chooser and filters were added in later items. Pagination
    was added in item 24.
22. Added an in-memory cache for the allowlisted YouTube player JavaScript used
    by native sig/n challenge solving. It holds one source up to 4 MiB for at
    most 30 minutes, keys it by the player asset URL, validates the final URL
    after redirects and coalesces concurrent fetches. URL allowlist/size checks
    have synthetic tests. No signed stream URL or account data is cached. This
    removes repeated script downloads; end-to-end speedup remains unmeasured
    because YouTube connectivity timed out on this host.
23. Added the native preview's appearance screen and moved the six built-in
    palettes into `neisora-core::appearance`. Palette selection applies to the
    native window and persists with the existing private atomic settings writer;
    save/reload and palette validation have core tests. At that point the preview
    did not expose wallpaper following, the frosted style or visualizer settings;
    visualizer settings were migrated in item 55 and translucent style panels in
    item 59. Wallpaper following remains pending; custom palette editing is
    recorded in item 37.
24. Added paged loading to the native local-library screen. It reads the next
    bounded page on a blocking worker, appends rows without replacing the
    existing page, prevents duplicate load requests and binds replies to the
    active request so search, navigation or a library update invalidates stale
    results. Strict Clippy and release compilation pass. A no-focus GUI launch
    on workspace 6 confirmed the process remained on workspace 1 and measured
    84.9 MiB PSS / 158.4 MiB RSS; the page control itself has not been clicked
    because the maintainer's desktop must not change focus during GUI checks.
25. Made `native-only-extractor` a compile-time boundary: that build now omits
    the yt-dlp command, Node runtime resolution, cookie snapshot and subprocess
    fallback code. The ordinary player build still compiles with its existing
    fallback, and the experimental `native-extractor` fallback build still
    checks successfully. Release size fell from 27,158,840 to 27,076,792 bytes.
    Native-only player tests passed (37, one local TLS-fixture test ignored),
    and the release audio probe passed with exact seek, natural EOF and zero
    child processes. The rebuilt UI opened on workspace 6 while workspace 1
    remained active; it measured 84.7 MiB PSS / 158.2 MiB RSS and had no child
    processes. A public extractor probe remained blocked by outbound
    YouTube connectivity and failed closed with zero child processes.
26. Added native settings controls for libmpv output devices. The list is loaded
    only when Settings opens, device changes use the existing validated player
    service and persistence, and the screen reports a temporary system-output
    fallback when the saved device is absent. Existing player tests for device
    persistence and hotplug fallback pass. The output list itself has not been
    selected interactively, to keep the maintainer's desktop unfocused during
    GUI checks. Lazy loading kept idle memory at 84.8 MiB PSS / 158.1 MiB RSS
    with zero child processes on workspace 6 while workspace 1 stayed active.
27. Added sleep-timer controls to native Settings: six minute presets, stop
    after a natural track end, and cancel. It uses the shared Rust timer, its
    player-side expiration gate and framework-neutral timer events; there is no
    UI polling timer. The existing service tests cover preset bounds, deadline
    expiry, natural EOF and suppression of automatic replay. The screen builds
    cleanly, but pointer interaction has not been tested under the no-focus GUI
    constraint. Release smoke on workspace 6 left workspace 1 active, measured
    84.9 MiB PSS / 158.3 MiB RSS and found zero child processes.
28. Migrated local listening history into the native shell. A player-generation-
    bound tracker records a track after five seconds of unpaused, unbuffered
    playback, once per generation; pausing, buffering, stale queue ownership and
    generation changes do not count old time. The History screen lists persisted
    entries, replays selected tracks and requires confirmation before clearing.
    Two tracker tests and the `neisora-core::history` persistence/privacy test
    pass. Release smoke stayed on workspace 6 while workspace 1 remained active,
    measured 84.7 MiB PSS / 158.2 MiB RSS and found zero child processes. The
    History controls were not clicked under the no-focus desktop constraint.
29. Added the native lyrics screen using the existing Rust lyric, recording and
    explicit-choice stores. Local tracks read their adjacent LRC through the
    local-music service; network tracks use the shared API-backed lyric cache
    and respect a previously selected version. The current line follows only
    provider timestamps, while plain text stays untimed. Replies are bound to
    both the active UI request and player generation. This slice has compile and
    synthetic timestamp checks. The isolated local-library probe also read a
    generated adjacent LRC and verified both timestamps. The native page now
    searches LRCLIB versions, previews a bounded text sample, persists a chosen
    version, and can reset to automatic selection. These account-free UI actions
    compile and use the same generation guards as lyric loading; live provider
    retrieval and pointer interaction remain unverified. The release window
    smoke stayed on workspace 6 while workspace 1 remained active.
30. Added native library categories for YouTube Music playlists, albums and
    liked tracks beside the local library. Playlist and album rows browse their
    detail feed, and subsequent pages are fetched through the shared Rust API in
    bounded batches. Request IDs and selected category/page guard asynchronous
    updates; repeated continuation tokens and a 3,000-row limit stop pagination.
    This is read-only while the isolated native preview has no login/session
    bridge. Account-backed browsing, playlist writes and pointer interaction have
    not been tested; account-backed checks need native login and a disposable
    account. Release UI smoke opened on workspace 6 while workspace 1 remained
    active, with no child processes.
31. Moved the restricted login URL allowlist and YouTube-only web-cookie
    serialization into the framework-neutral `neisora-core::auth` module. The
    current Tauri login adapter now calls these shared rules, which reject
    non-HTTPS or foreign origins, unrelated cookie domains and cookie-file row
    injection. Synthetic unit tests and both Tauri and Slint compile checks pass.
    This does not migrate Google login into the native shell: production still
    uses its isolated WebKit login surface, while Slint has no login bridge. Its
    helper-process behavior remains an explicit architecture gate for the
    single-process target.
32. Added a native folder chooser to the Slint local-library flow using `rfd`
    with its XDG Desktop Portal backend. The selected path returns to the UI
    event loop and goes through the same `LocalMusic::add_folder` validation,
    private index and watcher as typed paths; the dialog runs asynchronously.
    The desktop portal services were active on this EndeavourOS session. Debug
    tests (5 passed), Clippy, formatting, release build and the synthetic
    local-library playback probe pass; that probe reports zero child processes.
    The release binary is 31,970,648 bytes and links `libmpv.so.2` and
    `libdbus-1.so.3`, with no WebKitGTK/GTK dependency. Interactive selection
    with a synthetic folder is still pending.
33. Added explicit Firefox session import and sign-out actions to native
    Settings, and routed the existing Linux Tauri Firefox-import action through
    the same Rust service. Sign-out clears private cookies, playback, queue
    generations and checkpoint; a `QueueOwner::clear` test proves late
    continuation and player-generation events cannot restore the queue.
    It selects Firefox's default profile from `profiles.ini`, opens the bounded
    YouTube cookie query read-only, rejects symlink/path escapes and saves the
    filtered jar through the existing session-generation guard. Synthetic
    SQLite fixtures confirm that only YouTube rows are returned and external
    databases are rejected. Native UI and Tauri compile; the full app-core suite
    passes. No real Firefox profile was read. The release window was opened on
    workspace 6 while workspace 1 stayed active. Its PSS
    measured 139.0 MiB PSS / 220.3 MiB RSS after startup with zero child
    processes. The binary is 34,262,512 bytes. `ldd` shows no GTK, WebKitGTK or
    dynamic SQLite dependency. Other browser imports and the Google webview
    still use their existing paths.
34. Moved Unix profile write ownership into `neisora-core::platform::ProfileLock`
    and made both the Tauri Unix adapter and Slint shell use the shared lock.
    It opens `instance.lock` without following symlinks, rejects foreign or
    multiply-linked files, enforces mode 0600 and holds a non-blocking `flock`
    without unlinking the inode. Synthetic tests cover exclusive ownership,
    reuse after release and symlink/hardlink rejection. Tauri retains its fixed
    local activation socket; at this point the native shell rejected a
    concurrent same-profile launch. The activation endpoint added afterward is
    recorded in item 36.
35. Added an explicit `--production-profile` candidate mode that selects
    `local.kumite.vesper`, while ordinary development continues to use
    `neisora-native-preview`. This allows compatibility checks against the
    correct profile path with a disposable `XDG_CONFIG_HOME`; it does not copy,
    migrate or inspect the maintainer's existing profile. The actual stored
    settings, account session and queue still need a disposable-format migration
    check before this mode can become the default. A release run of the local
    library probe created its lock under the isolated production-ID directory,
    played synthetic audio and exited with zero children. A synthetic cookie
    jar also survived closing and reopening `Api`, confirming the shared
    persisted session format without touching real account data.
36. Added `neisora-core::platform::ProfileInstance`, which combines the shared
    profile lock with a private Unix datagram endpoint. A second launch sends
    one fixed activation byte to the existing owner and exits successfully;
    the native shell restores a minimized window on the Slint event loop. The
    Tauri Unix adapter now uses the same core implementation. Synthetic tests
    verify activation delivery, endpoint permissions/cleanup and one owner. On
    EndeavourOS, a second same-profile invocation exited 0, left one app process
    with no children, and did not change active workspace 1 while the app window
    remained on workspace 6. The first close attempt used a malformed
    dispatcher command and did not exercise normal window-close behavior;
    later verification is recorded in item 52. The current release binary is 34,286,448 bytes; the
    latest activation smoke measured 138.9 MiB PSS / 220.7 MiB RSS.
37. Extended native appearance settings to create, apply and delete custom
    palettes. The Slint form accepts a name and four hex colors; the existing
    Rust `Appearance::save` validates colors, bounds the list to 40 entries and
    persists atomically. Palette updates share a serialized async gate and
    generation check, so late writes cannot replace a newer selection. A core
    regression test verifies reload persistence and rejects invalid colors and
    more than 40 palettes. Native UI tests and strict Clippy pass. Wallpaper
    following and native frosted-style rendering remained outstanding at that
    point; visualizer controls were migrated later in item 55 and translucent
    panels in item 59. The updated release binary is 34,397,040 bytes;
    pointer interaction with the new form has not been tested.
38. Re-ran the public player extractor probe from a disposable XDG profile with
    no cookies. It failed closed as `network_or_http` and reported zero child
    processes, so this remains evidence about the host's current network path,
    not extractor parity. The probe deletes its isolated profile after running.
39. Wired native playback to resolve the next remote queue item in the background
    after the current item has reached confirmed playback. It reuses the existing
    generation-bound extraction/cache path, skips local files and does not
    download media speculatively. A UI-core test verifies that local occurrences
    are skipped and the next remote occurrence is selected; all 7 native UI
    tests and strict Clippy pass. This reduces extraction delay at transition;
    real-network latency improvement remains unmeasured. Release build is
    34,416,752 bytes and links system libmpv/D-Bus without GTK or WebKitGTK.
    Its release local-library probe played generated audio, observed EOF, parsed
    two synthetic LRC lines and reported zero child processes.
40. Added bounded in-process AVIF decoding to the shared appearance service via
    the `native-avif` feature (`image` + libdav1d). The Slint candidate enables
    this feature, and the Tauri package exposes it for builds that opt in; those
    builds use the existing image byte, dimension and allocation limits and skip
    the ImageMagick helper. A 299-byte synthetic AVIF fixture decodes and produces
    a non-default wallpaper palette. The dedicated core test and the Tauri
    `--features native-avif` check pass on EndeavourOS. The updated native
    release binary is 35,145,968 bytes and links `libdav1d.so.7` in-process,
    alongside `libmpv.so.2`; `ldd` shows no GTK, WebKitGTK or dynamic SQLite.
    Its synthetic local-library release probe still reports zero child
    processes. Other platform packaging and a user-facing wallpaper-following
    control remain unverified.
41. Connected local artist and album facet selectors in Slint to the existing
    `LocalMusic::page` filters. Search text, selected facets and pagination share
    one filter snapshot; changing a facet starts a new generation-bound first
    page, artist changes reset the album facet, and index refreshes preserve the
    current filters. The native UI test suite (7 tests), strict all-target
    Clippy, and release build pass. A release-window smoke mapped the candidate
    on workspace 6 while workspace 1 remained active, observed 181,488 KiB RSS
    and no child processes. The release local-library probe indexed and played
    a synthetic WAV, observed EOF and two LRC lines, and reported zero children.
    Pointer/keyboard interaction with the selectors and folder removal remain
    outstanding.
42. Added a compact native list of indexed music roots with an "Отключить"
    action. It calls the shared `LocalMusic::remove_folder` service on a blocking
    worker; the service removes only the root and its index rows, not any audio
    files. The refreshed root list and current facet filters are generation-bound.
    Native UI tests and strict all-target Clippy pass. The release candidate
    rebuilt to 35,505,136 bytes; its workspace-6 smoke mapped while workspace 1
    remained active, used 181,632 KiB RSS and had zero child processes. The
    synthetic release library/playback probe still passes with no children.
    Pointer interaction with the removal action is not yet verified.
43. Switched the native result and queue rows to Slint `ListView` and connected
    local cover loading to its visible scroll range. Workers send only cached
    file paths to the UI event loop, so Slint image handles stay on that thread.
    The UI retains covers for the visible range plus a small lead-in and releases
    decoded covers outside it. The shared local-art service limits parallel work
    to two decodes and its generated JPEG disk cache to 256 files. Native UI tests
    (7), strict Clippy, release build and `git diff --check` pass. The release
    playback, local-library and session probes pass with zero child processes;
    an initial playback probe reported an error, while an immediate standalone
    rerun passed. The current release binary is 36,882,672 bytes. Interactive
    scrolling and cover rendering have not been verified with pointer input.
44. Corrected the artwork range calculation to use the actual 56 px track-row
    height and to scale the retained range with the current window height. This
    prevents scroll drift from releasing a visible cover and handles tall
    windows while keeping offscreen image handles bounded. Added range tests for
    scrolling, viewport size and list boundaries. All 9 native UI tests, strict
    Clippy, release build and `git diff --check` pass. The updated release window
    opened on workspace 6 while workspace 1 remained active; it used 184,988 KiB
    RSS and had no child processes. It was then terminated cleanly. A fresh
    public extractor probe again reported `network_or_http`; direct curl requests
    to YouTube timed out during connect, and no proxy environment variables are
    configured, so this run cannot distinguish extractor parity from host
    network reachability. The final release local-library probe indexed and
    played its synthetic WAV, observed EOF and parsed two LRC lines with zero
    child processes. Current release binary: 36,882,928 bytes.
45. Migrated the account-level listening-sync switch and delivery status from
    the Tauri event adapter to the native Slint shell. It calls the existing
    `Player::listening` service, persists through the shared private settings
    file and consumes the framework-neutral `ListeningSync` player event. The
    existing generation, privacy and local-file exclusions are unchanged. Added
    native status-message tests; all 9 native UI tests and strict native UI
    Clippy pass. Full workspace tests pass (131 passed, 3 ignored), as does
    strict workspace Clippy with native mpv and extractor features. The release
    window mapped on workspace 6 while workspace 1 stayed active; it used
    182,348 KiB RSS and had no child processes. It was terminated cleanly.
    Pointer interaction with the switch is not yet verified. Current release
    binary: 36,944,880 bytes.

## Resource measurements (local, indicative)

- Existing release Tauri application: approximately 248–251 MiB process-tree PSS
  in one idle sample, including WebKit helper processes.
- Slint release UI preview with queue, paged local-library, appearance, lyrics,
  playlist and album browsing screens, checkpoint restore, local index, Firefox
  import and sign-out controls plus shared Unix profile locking: an earlier
  activation sample measured 138.9 MiB PSS / 220.7 MiB RSS (`smaps_rollup`)
  on workspace 6,
  with zero child processes;
  workspace 1 remained active. This is still not a full-app comparison. Login
  and interactive visual verification are outstanding.
- Current Slint release binary: 36,944,880 bytes. `ldd` shows system libraries
  including `libmpv.so.2` and `libdav1d.so.7`, without GTK, WebKitGTK or dynamic
  SQLite.
  The initial startup sample was about 60.3 MiB PSS before linking playback; the
  post-link sample is recorded above.
- Embedded libmpv debug spike: approximately 40.6 MiB PSS, one process. Its audio
  and video outputs were null and it played only a generated WAV.
- Standalone release EJS probe: 2,208,848 bytes, 6.0 MiB peak RSS for a tiny
  synthetic challenge, and 3.6 MiB PSS after the solver returned. This does not
  measure a full-size YouTube player script or the full application.
- Combined release application with `native-mpv` and `native-extractor`: the Slint
  binary links system `libmpv.so.2` and no Tauri/WebKit libraries. The debug
  playback probe exercised the player and exact seek with zero child processes;
  the current release shell also launches without child processes. A public
  extractor probe was attempted but network access timed out before connection,
  and the failure path reported zero child processes. EJS player-script fetch
  and real-player transform parity remain unverified.

Repeat these measurements with equivalent features loaded before setting a RAM
target or claiming a production improvement. Hidden-workspace rendering can be
throttled and is not an FPS benchmark.

## Stages and exit conditions

1. **Baseline and prototypes** — done for the initial Linux baseline. Preserve the
   old app and record behavior, startup, steady-state PSS, thread/process count,
   network throughput and playback latency with disposable data.
2. **Core extraction** — move queue, player orchestration, session, library,
   lyrics, history, appearance and settings behind Tauri-independent Rust
   services. Keep Tauri adapters compiling while the native shell is developed.
3. **Embedded audio** — implement a safe libmpv owner and event bridge, then
   exercise synthetic fixtures and the existing playback invariants. Retain the
   external backend until seek/recovery/output/visualizer parity is demonstrated.
4. **Native extraction** — build fixtures from sanitized response shapes; add
   bounded in-process JS challenge transforms; compare format selection and errors
   against yt-dlp. Exercise rate limits, expiry, cancellation, 403s and account
   changes using public or disposable test data. Keep signed URLs and cookies out
   of logs and snapshots. Remove yt-dlp/Node only after parity and packaging checks.
5. **Native UI** — migrate shell, browsing, queue, player, lyrics and settings in
   slices. Reuse the Rust service layer and preserve visual quality and
   accessibility. Benchmark PSS and responsiveness with equivalent data.
6. **Single-process and packaging** — remove Tauri/WebKit and subprocess playback
   and extraction paths only when no longer needed. Verify proxy/VPN routing,
   process tree, startup, shutdown cleanup, clean install and profile continuity.
7. **Platform validation** — first stabilize EndeavourOS/Linux; then run platform
   adapters, native CI, clean packaging and the dedicated Windows Known Folders
   disposable-runner checks before making any cross-platform claim.

## Current verification and open work

- `cargo test --locked --manifest-path src-tauri/Cargo.toml --workspace --features 'native-mpv native-extractor'`:
  131 passed, 3 ignored across workspace crates. The ignored tests require a live
  public lyrics probe, an explicit disposable cookie copy, or the isolated local
  TLS fixture; none were run. Breakdown: Tauri adapters 6, `neisora-core` 82,
  `neisora-player` 39, embedded mpv engine 1, and challenge solver 3.
- Native player requests now take `signatureTimestamp` from the homepage's
  `STS` configuration and omit it when unavailable; the previous Unix-day guess
  was not a player signature timestamp. Added synthetic coverage for numeric and
  string `STS`, absent/invalid values, and payload omission. The upstream yt-dlp
  extractor falls back to parsing player JS when page `STS` is absent; neisora
  now follows that fallback, reissues the player request, and reuses the fetched
  script for challenge solving ([upstream implementation](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/youtube/_video.py#L2185-L2216)).
- Current native-shell tests: `cargo test --locked --manifest-path src-tauri/Cargo.toml -p neisora-native`
  passes 9 tests; strict all-target Clippy passes. `neisora-core` alone passes
  82 tests with 2 ignored. Strict Clippy passes for `neisora-core` and
  `neisora-player` with native AVIF, extractor and mpv features. Formatting for
  both Rust trees, `git diff --check`, and notice-generator Python compilation
  pass. The full workspace also passes strict Clippy with `native-mpv` and
  `native-extractor`; an unused Tauri test import and a nonminimal test assertion
  were removed after the lint run exposed them.
- An earlier locked Slint release measured 35,145,968 bytes. Its synthetic
  local-library probe indexed and played a generated WAV through the native
  queue/libmpv path, observed EOF, parsed two adjacent LRC lines, and reported
  zero child processes. `ldd` shows no GTK, WebKitGTK or dynamic SQLite library.
  The final UI smoke opened on workspace 6, left workspace 1 active, measured
  138.9 MiB PSS / 220.7 MiB RSS (`smaps_rollup`) after startup and had no child
  processes. A second instance activated the owner. Normal close cleanup was
  subsequently verified; see item 52. Controls were not exercised via
  pointer/keyboard. After adding the local artist/album selectors and folder
  manager, the current release was launched on workspace 6; workspace 1 stayed
  active, the mapped process used 181,632 KiB RSS and had no child processes.
  The release local-library probe passed again with zero child processes.
- Native session probe: checkpoint save/read/restoration passed with a preserved
  12.5-second resume position, paused startup, and zero child processes. This is
  a no-window core probe. Restored play-button interaction and live radio refresh
  still need an isolated-session check.
- GPUI prototype: dependency compilation failed on `xattr`/`ENOATTR` in this Linux
  environment.
- `neisora-mpv-engine`: synthetic unit test passed; the app also passes its full
  Rust tests with `--features native-mpv`. The release app binary links
  `libmpv.so.2`, and `--native-mpv-probe` initialized it in-process. The native
  feature now uses embedded playback in `Player`, but it has not yet been
  exercised through the full desktop UI or clean installed packaging.
- Still required before broader migration: migrate production queue/session
  ownership from Svelte and compare the Slint restore flow against its UI fixture;
  finish appearance/platform adapters;
  migrate and exercise the actual Slint screens; real public-player and disposable session parity for EJS
  transforms, native network throughput/cancellation and
  expired URL handling; full app comparison of both appearance
  modes and playback behavior, libmpv event/output parity, extractor challenge
  runtime, login process-tree design, and native UI implementation of the
  existing screens. No full rebuild or cross-platform validation is complete.

46. The Slint queue page can create a YouTube Music playlist from the loaded
    queue using `app-core::playlists::Change::Create`. It preserves the loaded
    track order and explicit repeated tracks, maps native privacy choices to the
    shared API enum, and reports that local tracks or an unloaded continuation
    were excluded. It rejects empty and over-2,000-track payloads before I/O.
    Existing playlist editing and per-track playlist actions remain to be
    migrated. On EndeavourOS, the native UI suite passed (9 tests), strict
    Clippy passed, the app-core playlist order/limit test passed, and a release
    build (37,077,104 bytes) opened on workspace 6 without changing the active
    workspace or starting child processes. The form itself was not exercised
    with pointer input and no account mutation was attempted.

47. Editable Slint playlist detail pages now expose metadata editing for title,
    description and privacy. The page only enables it from the shared parser's
    editable server header; `playlist_change_for_generation` preserves the
    initiating account epoch, rechecks ownership and rejects stale session
    writes. Playlist entry addition, deletion and the native login flow remain
    outstanding. On EndeavourOS, all 9 native UI tests and 6 playlist
    core tests passed; strict Clippy passed for both crates. The release binary
    (37,211,120 bytes) opened on workspace 6 while workspace 1 stayed active,
    with no child processes. No account playlist was changed during testing.

48. Native editable playlist rows now expose move-up, move-down and exact-entry
    removal. Mutations use YouTube's per-occurrence `setVideoId`, reject stale
    catalog row keys and session generations, and reload the playlist after the
    server confirms the write. The controls stay disabled at an unloaded tail
    where the next position is unknown. On EndeavourOS, 9 native UI tests and 6
    playlist core tests pass, both crates pass strict Clippy, and the release
    binary (37,316,080 bytes) opens on workspace 6 without changing workspace 1
    or starting child processes. No live playlist mutation was performed.

49. The native editable-playlist page now has an add-tracks search panel. It
    shows only unique valid YouTube song IDs (up to 30 results), binds search
    replies to the open playlist, search generation and account generation,
    writes through `Change::Add`, then refreshes the detail feed. The added
    filtering has a synthetic unit test. On EndeavourOS, 10 native UI tests and
    6 playlist core tests pass; strict Clippy passes for both crates. Release
    binary (37,585,776 bytes) opens on workspace 6 with workspace 1 still
    active and no child processes. No live account mutation was performed.

50. Native playlist details now offer whole-playlist deletion behind an explicit
    confirmation describing its cross-device and irreversible effect. The
    request uses the account-bound typed API, which re-fetches the playlist
    header and confirms ownership before deletion; success returns to and
    reloads the library. The destructive request itself will only be exercised
    against a disposable account fixture, never the maintainer's personal
    profile. On EndeavourOS, 10 native UI tests and 7 playlist core tests pass,
    both crates pass strict Clippy, and the release binary (37,697,264 bytes)
    opens on workspace 6 without changing workspace 1 or starting child
    processes. No playlist was deleted during testing.

51. A source build and isolated XDG smoke exposed a preexisting startup panic in
    the Tauri shell: `LocalMusic::start` called `tokio::spawn` from synchronous
    `setup`. It now starts via `tauri::async_runtime::spawn`; two local-music
    core tests passed and the rebuilt app opened in the disposable profile.
    The release comparison on this EndeavourOS session measured Slint at
    165,720 KiB RSS / 87,273 KiB PSS in one process. Tauri used 227,004 KiB /
    114,053 KiB in the main process plus WebKit children at 64,944 / 32,545 KiB
    and 172,204 / 125,780 KiB (RSS / PSS), for 464,152 KiB RSS and 272,378 KiB
    PSS across three processes. Both windows were isolated and placed on
    workspace 6 while workspace 1 stayed active; no account was used.

52. Repeated the native release UI lifecycle check using Hyprland's Lua window
    close dispatcher and an isolated XDG profile. The window was on workspace 6,
    workspace 1 remained active, and the process exited within four seconds
    after the graceful close request; no forced signal was used. This verifies
    the Slint close path and existing checkpoint/player shutdown sequence on
    this EndeavourOS session. The earlier close result was a malformed test
    command, not an application hang.

53. Re-ran the release public-player extractor probe with isolated XDG paths,
    no cookies and a public video ID. It failed as `network_or_http`, resolved
    no stream and reported zero child processes. A direct HEAD request to
    `https://www.youtube.com/` also timed out before TCP connect (`time_connect`
    was 0). The disposable profile was removed. This confirms the current host
    cannot reach YouTube; extractor parity and network speed remain unverified.

54. Reviewed the installed yt-dlp 2026.08.19 implementation and current upstream
    PO Token policy while investigating the native extractor's actual playback
    requirements. The current neisora request uses `WEB_REMIX`, whose upstream
    GVS policy requires a proof-of-origin token for HTTPS/DASH streams; native
    extraction has no provider or token field. Signature/`n` challenge tests do
    not cover this gate. Upstream lists `tv` as no-token but notes DRM/SABR
    limitations; `web_embedded` only serves embeddable videos. No network-
    dependent behavior was changed because
    direct YouTube connectivity is unavailable on this host. The next extractor
    slice must implement a provider-free supported client strategy or a native
    PO Token path, then verify the returned URL by opening media.

55. Migrated the native visualizer controls and measured-level footer display.
    The settings offer off/ribbon/rings/waves, bounded intensity and response
    speed, persisted through the shared appearance service. The display uses
    real embedded-mpv RMS/peak events and makes no frequency-spectrum claim.
    Enabling this filter exposed an EOF classification bug: mpv resets `time-pos`
    before its EOF event, so the player treated a normally completed short track
    as truncated. The player now uses the last positive position observed for
    that file, reset on load/seek, and retains the early-EOF and error checks.
    On EndeavourOS, the workspace tests passed (6 shell, 86 core, 1 mpv engine,
    40 player and 3 challenge tests; network-dependent lyric, disposable-TLS and
    cookie-fixture tests were ignored). Native UI tests passed (11), and strict
    native-UI Clippy passed. The synthetic playback probe reported nonzero audio
    levels, exact seek to 1.0 s, natural EOF generation 1 and zero child
    processes. Live YouTube extraction remains unverified due to the host's
    outbound connection failure described above.

56. Rebuilt the Slint release binary on EndeavourOS (37,854,704 bytes) and opened
    it under an isolated XDG profile on workspace 6; workspace 1 remained
    active. In this run, Hyprland's graceful close dispatcher did not close the
    preview window or exit the process, unlike the earlier check in item 52. A
    second release with the callback changed to Slint's direct `HideWindow`
    response behaved the same, so that unverified edit was reverted. Both test
    processes were cleaned up with SIGTERM and their disposable profile was
    removed. Release startup placement passed; graceful close is inconsistent
    and needs a focused lifecycle investigation before claiming it verified.

57. Changed the native extractor's first player request from authenticated
    `WEB_REMIX` to a separate public `VISIONOS` request matching the installed
    yt-dlp 2026.08.19 no-JavaScript client profile. It validates the 11-character
    video ID, uses client id 101/version 1.02 and the matching Safari user agent,
    sends no cookies or authorization headers, disables redirects and bounds the
    JSON response. The non-native-extractor build retains its previous player
    request. On EndeavourOS, the full Rust workspace passed (6 shell, 87 core,
    1 mpv engine, 40 player and 3 challenge tests; 2 network/account fixture
    tests ignored), the workspace also checked without optional features, native
    UI strict Clippy passed, and the Slint release build linked successfully.
    An isolated public-player probe used zero child processes but still ended as
    `network_or_http`; YouTube media playback remains unverified on this host.

58. Factored the VISIONOS request builder and added a request-level regression
    test. It verifies the exact POST endpoint, Origin, client id/version, Safari
    user agent, matching JSON context and absence of Cookie, Authorization and
    X-Origin headers. On EndeavourOS, `neisora-core` passed with the
    `native-extractor` feature (86 passed, 2 integration tests ignored), strict
    Clippy passed, and the native UI release binary relinked successfully.

59. Migrated the shared `interfaceStyle` preference to the native settings page.
    Classic preserves the existing layout; "Матовые панели" adds separated,
    translucent sidebar/content panels, accent-tinted selection and a rounded,
    inset player bar. Selection loads from and saves through the shared Rust
    `Appearance` service with the existing generation and write gate. This is a
    native translucent-surface treatment; Slint currently has no backdrop blur
    in this shell, so the dynamic wallpaper blur from Svelte is not claimed.
    On EndeavourOS, all 11 native UI tests passed, strict Clippy passed, and the
    optimized release binary linked (37,938,800 bytes). An isolated launch with
    `interfaceStyle=frosted` created a window on workspace 6 with workspace 1
    still active and zero child processes. The style was loaded from the seeded
    disposable profile; no screenshot or pointer interaction was captured.
    Hyprland graceful close again left the window open, so test cleanup used
    SIGTERM and removed the disposable profile. Actual backdrop blur remains
    pending.

60. Migrated wallpaper-following into the native Rust/Slint preview. Linux path
    discovery reads the existing Hyprland/illogical-impulse, KDE and GSettings
    sources in-process; `notify` watches the containing settings directory so
    atomic config replacements remain observable. The Settings page can enable
    or disable following, and the existing bounded image decoder applies the
    extracted palette without adding it to saved custom themes. Desktop path
    parsing is covered with synthetic Hyprland and Plasma settings. On
    EndeavourOS, the core suite passed (86 passed, 2 ignored), native UI tests
    passed (11), `cargo check`, strict Clippy and the optimized release build
    passed (38,976,496-byte binary). Runtime settings interaction and
    wallpaper-change observation have not yet been smoke-tested in a disposable
    desktop session; Windows wallpaper discovery is also not migrated into this
    native path.

61. Kept the VISIONOS extractor's signature-timestamp retry on the same public,
    uncredentialed player endpoint. Previously this one retry used the shared
    authenticated YouTube Music API client, changing client context and allowing
    account cookies onto a request intended to remain public. The existing
    request-builder regression test confirms no Cookie/Authorization/X-Origin
    headers. On EndeavourOS, the full workspace with `native-mpv` and
    `native-extractor` passed sequentially (6 shell, 88 core, 1 mpv engine,
    40 player and 3 challenge tests; 2 core tests (live lyric and account
    library) and 1 player TLS test ignored). A parallel run first hit the
    existing profile-lock fixture race; the sequential rerun passed.

62. Added an in-process Rust media relay for native-mpv builds. It accepts only
    validated HTTPS `googlevideo.com` stream URLs, stores signed URLs in bounded
    memory behind random six-hour loopback tokens, forwards only bounded safe
    headers and single byte ranges, uses a pooled rustls client with redirects
    disabled, caps active connections at eight, and returns only the local token
    URL to libmpv. Range seeks work through the bridge. On EndeavourOS, a
    synthetic WAV was opened through the relay by embedded libmpv, exact-seeked
    to 1 s, and completed without an external mpv process; relay header/range
    tests passed. The complete native
    feature workspace passed sequentially (6 shell, 88 core, 1 mpv engine, 45
    player and 3 challenge tests; 2 core tests and 1 player TLS test ignored),
    strict Clippy passed, the non-native workspace checked, and the native Slint
    release binary linked (39,077,360 bytes). This proves the local transport
    path, not live YouTube playback or a network speedup. Production Tauri still
    uses its old media path until the native shell replaces it.

63. Simplified the Slint close handler to return its normal `HideWindow` response
    synchronously instead of queuing `quit_event_loop` while rejecting the close
    request. The EndeavourOS release build, all 11 native UI tests, and strict
    Clippy passed. An isolated release process opened on Hyprland workspace 6
    while workspace 1 stayed active. The Hyprland close dispatcher returned
    success but left the window mapped, and a temporary callback trace stayed
    empty, so this did not prove that a close event reached Slint. The test
    process was stopped directly. Graceful close remains unverified.

64. Ported Linux Chromium-family session import from the Python/yt-dlp cookie
    helper into `neisora-core`. Chrome, Chromium, Brave and Vivaldi profile roots
    are constrained beneath the home directory; the selected `Cookies` database
    is opened read-only, bounded to 128 MiB and 512 exact YouTube-domain rows,
    with no database copy. Linux v10 cookies use Chromium's fixed PBKDF2/AES-CBC
    compatibility key; v11 uses the browser's Safe Storage secret retrieved
    through Secret Service after an explicit import action. Chromium hash-prefix
    validation is applied for cookie schema version 24 and newer. Results go
    through the shared YouTube-only Netscape serializer and generation-checked
    session store. The production Linux command no longer launches Python/yt-dlp
    for Chromium imports, and the native Settings page offers the same browser
    choices. EndeavourOS checks passed: core tests (89 passed, 2 ignored), native
    UI tests (11 passed), root Tauri strict Clippy and native UI strict Clippy.
    Synthetic fixtures cover v10/v11 decryption, hash-prefix validation,
    YouTube-only SQLite filtering, and rejection of profile-directory symlinks.
    Profile traversal is capped at 4096 entries and Secret Service lookup times
    out after 30 seconds. No real browser profile or keyring was read;
    a live Secret Service interaction remains unverified. Windows and other
    non-Linux imports still use the existing helper, and the Google login webview
    remains Tauri-owned.

65. Promoted the Slint candidate from a standalone experiment into the Rust
    workspace as `neisora-native` under `src-tauri/crates/native-shell`. Its
    source now shares the workspace lockfile and depends on the app/player crates
    through normal workspace paths; native build, test and probe commands target
    the workspace package. The prior 26 GB ignored experiment build cache was
    left in place and is no longer an active source/build tree. This makes the
    native shell a first-class candidate, but it does not yet replace the shipped
    Tauri executable or its packaging pipeline. On EndeavourOS, 11 package tests,
    strict Clippy and the 42,153,072-byte optimized release build passed. The
    release window opened on Hyprland workspace 6 while workspace 3 stayed
    active; the process had no children and was stopped directly after the smoke
    check. Its isolated release playback probe played synthetic audio through
    embedded libmpv, exact-seeked to 1.0 s, observed EOF and a measured audio
    level, and reported zero children. This verifies the native candidate launch
    and playback path, not production-profile continuity, close behavior or the
    final installer.

66. Extended the public native extractor probe through actual playback. It now
    resolves a no-cookie `VISIONOS` stream, opens it through the Rust media relay
    and embedded libmpv, waits for the playback position to advance, and checks
    an exact seek to 1 s. On EndeavourOS, the public probe passed with duration
    213.061 s, seek position 1.049 s, resolve time 1746 ms, first position
    advance 643 ms and zero child processes. It prints no signed URL and uses an
    isolated temporary profile. This proves one public stream's end-to-end
    playback; it does not establish extractor parity for other videos or a
    speedup over yt-dlp.

67. Added `tools/benchmark-native-extractor.py` for repeatable side-by-side
    checks. It runs the app-pinned yt-dlp 2026.08.19 command and native playback
    probe alternately, uses disposable XDG directories without cookies, captures
    yt-dlp JSON only in memory, and rejects any native run that spawns a child.
    On EndeavourOS, three public-video samples measured yt-dlp URL resolution at
    a 3,672 ms median. Native extraction had a 1,563 ms median; the native path
    reached advancing playback position in 2,056 ms median including extraction.
    That is 1.79x faster than yt-dlp's resolution-only time in this small sample,
    before counting the old path's player startup. The benchmark does not measure
    full-track throughput and one video/network period does not establish a
    general speedup.

68. Compared idle release memory on the maintainer's EndeavourOS Wayland session
    using `tools/resources.py`, isolated XDG profiles and 10-second samples. The
    native Slint candidate stayed in one process at 150.8 MiB PSS. The current
    Tauri/WebKit app used three processes and 259.2–264.4 MiB PSS; the native
    candidate used about 42% less process-tree PSS in this idle comparison. Both
    windows were placed on workspace 6 while workspace 3 remained active, then
    stopped directly. No account or playback was used. This excludes GPU memory
    outside process PSS and does not measure memory while decoding audio or
    browsing a populated account.

69. Added bottom-player track likes and sharing to the native shell. Like status
    loads for the active remote track and rejects stale replies after a track or
    account change; mutations update the visible state only after the API accepts
    them. Local tracks are excluded. Share links are built through the shared
    validated YouTube Music URL service; the Slint dialog copies through the
    system clipboard and opens through XDG Desktop Portal. No helper process is
    launched. The native package compiles with the controls, and the shared link
    validation test passes. Actual clipboard and portal interaction has not yet
    been exercised from the live window.

70. Ported the agreed diagnostics workflow to native settings: refresh a report,
    inspect its JSON, copy it through the native clipboard, or clear the bounded
    event log. The report is built from fixed platform/build descriptors, three
    player booleans and the shared allowlisted diagnostic enums; it does not
    include raw provider errors, current track data, cookies, stream URLs or
    file paths. The native package compiles with the controls. The clipboard
    interaction has not yet been exercised from the live window.

71. Added Linux MPRIS directly to the native executable with a D-Bus worker
    thread and an in-process command channel. Metadata and status come from the
    current queue/player snapshot; media controls cover play/pause, next,
    previous, seek, volume and repeat. Natural EOF uses the same repeat mode as
    the native UI, while explicit Next remains an explicit skip. A live isolated
    EndeavourOS session registered the service, exposed the expected controls,
    accepted Next/Previous with an empty queue, changed LoopStatus to Track and
    back, and ran its window on workspace 6 while workspace 3 remained active.
    MPRIS Quit is intentionally not advertised: attempts did not complete the
    native shutdown path, so `CanQuit` is false for now. No media playback or
    personal account was used in this D-Bus smoke.

72. Added finite-queue shuffle controls to the native queue page. Before
    shuffling, the native shell follows up to 100 continuation pages so the
    entire queue is represented; incomplete, dynamic YouTube radio queues are
    rejected. The current occurrence stays in place, intentional duplicate
    entries are retained, and toggling again restores the original order. Queue
    and playback generations guard every page and the final shuffle against
    stale responses. `cargo check -p neisora-native` and the two focused
    `QueueOwner` shuffle tests pass. Pointer interaction and a live continuation
    response have not yet been exercised.

73. Added native move-up/move-down actions for upcoming queue rows. The Rust
    queue owner rejects stale displayed generations and attempts to move the
    current or a played row; accepted moves preserve the exact provider endpoint,
    mark that occurrence as manual, and invalidate older continuation requests.
    `cargo check -p neisora-native` passes. The new owner regression test and
    interactive row behavior are pending the functional pass before the broader
    test run.

74. Added "clear upcoming" to the native queue and a generation-bound Undo.
    Clearing leaves the current track, discards future rows and continuations,
    and ends dynamic radio context as an explicit finite queue. Undo restores the
    previous queue only if neither playback nor queue state changed in between.
    The native package compiles; focused queue tests and pointer interaction are
    deferred until the requested functional pass is complete.

75. Removed the native prototype banner and test-tone button from the home and
    search screens. The app no longer creates a synthetic WAV on every normal
    startup; generated audio remains available to isolated playback probes. The
    real feed and search results now occupy the content area directly. The
    native package compiles; no application tests or performance measurements
    were run for this cleanup.

76. Replaced the prototype row-selection action with real catalog activation.
    Clicking a playable row now uses the existing native queue/playback action;
    browsable rows (including artists, albums and playlists) open their detail
    feed from home and search as well as the library. Removed the action that changed bottom-player metadata
    without starting audio. Interactive playback and collection navigation still
    need the deferred functional test pass.

77. Added the missing bottom-player volume slider with a percentage label.
    Changes use the existing Rust player controls; obsolete slider requests are
    rejected and persistence is coalesced after 250 ms. Startup restores the
    saved value, player state events reflect external volume changes, and normal
    shutdown saves the final value. Native compilation passes; pointer/audio
    verification is pending the deferred functional pass.

78. Removed optimistic toggling of the native Play button: its icon now follows
    actual player state and shows buffering. Added elapsed/duration labels beside
    the exact-seek control, with finite bounded time formatting and an hours
    format for long recordings. Seeking is disabled without a known duration.
    Native compilation is checked; interactive playback remains pending the
    deferred functional test pass.

79. Added native lyric offset controls (half-second steps, reset, ±30 seconds)
    and seeking by a timed lyric line. The shared private store persists offsets
    per track and selected recording, with a separate automatic-match key, bounded
    storage and validation. A version change rejects a pending adjustment for
    another recording; UI replies are bound to the lyric request and playback
    generation. Highlighting and line seeks apply the same offset. The native
    package compiles; interactive verification and migration of old WebKit
    local-storage offsets remain pending.

80. Fixed native session-import cleanup: accepted imports invalidate pending
    playback, feed, lyric and like requests, stop the old player, clear the Rust
    queue and library continuation, reset restored positions and remove the old
    checkpoint. The visible player/catalog/lyric state is cleared on success.
    Import and logout actions share an operation guard so they cannot overlap.
    Checkpoint deletion failure is reported explicitly. Native compilation is
    checked; no real browser profile was accessed during development and the
    interactive authentication pass remains pending.

81. Added a host-Linux native candidate packaging command,
    `python3 tools/package-native.py`. It builds only `neisora-native` in release
    mode, generates notices from its reachable Rust dependency graph, and bundles
    the executable, preserved application-ID desktop entry/icon, GPL license and
    instructions with a SHA-256 sidecar. The EndeavourOS build and archive
    generation completed. No installer was run and nothing was published. Host
    libmpv/libdav1d are still required; this is not a universal Linux package or
    proof of installed-artifact playback. The archive is ignored under `release/`.

82. Added remote artwork for native catalog lists (home, search, collections and
    remote library). The Rust service accepts only HTTPS YouTube thumbnail and
    Google user-content hosts, sends no cookies, follows no redirects, bounds
    responses to 2 MiB and decoding to 4096px/32 MiB, and limits concurrent loads
    to two. It caches 128px images with a 256-file cap. The existing viewport
    loader now releases remote offscreen images and rejects obsolete row replies
    as it does for local art. Native compilation passes; network/UI verification,
    queue artwork and rebuilding the candidate archive remain pending.

83. Connected native queue artwork to the bounded thumbnail loader. Its source
    model and row keys now come from the Rust queue snapshot, including manual
    and local occurrences. Catalog and queue image requests use separate
    generation identities; obsolete replies cannot fill another model or clear
    its pending work. Opening the queue, editing it and scrolling request only
    the visible region. Native compilation passes; interactive image/scroll
    checks and rebuilding the candidate archive remain pending.

84. Added native queue selection mode with checkboxes, selected count and bulk
    removal. The current occurrence is excluded. Rust validates the entire
    displayed generation before removing exact positions, retaining intentional
    repeated tracks that were not selected. Bulk removal supports generation-
    bound Undo and checkpoint saving; any queue refresh clears old selections.
    Single-row removal now uses the same atomic generation guard and Undo. Compilation
    is checked; interactive selection/Undo verification remains pending.

85. Added home/search continuation loading to the native shell. The "more"
    action uses the provider's browse/search route, appends rows in order and
    retains catalog keys for earlier rows. Requests are bound to the active page
    and generation; failed pages remain retryable, used continuation tokens
    cannot loop, and the list is capped at 3,000 rows in 300-row batches. Native
    compilation is checked; live provider pagination and interactive scrolling
    remain pending, as does rebuilding the candidate archive.

86. Replaced the collection page's hard-coded "Back to library" with source-list
    restoration. Opening a browsable row keeps a bounded four-entry in-memory
    history of source items, query, scroll, continuation and collection metadata.
    Back checks the account generation, invalidates pending requests and rebuilds
    row keys for the new request so playlist editing can still target exact
    entries. Native compilation is checked; nested navigation and continuation
    interaction remain pending the deferred UI pass.

87. Added a native compact shell below 1100px: section selector instead of the
    sidebar, full-width multi-row player, smaller content padding and a bounded
    share dialog width. Controls still call the same player/queue services. The
    native package compiles; the 760px minimum remains until remaining forms can
    support the agreed 420px layout. Live resizing and compact interaction are
    pending the deferred UI pass, as is rebuilding the candidate archive.

88. Adapted several wide native forms: browser selection plus an explicit import
    action replaces the five-browser button row; folder path/actions and local
    facets have separate rows outside the page header; playlist editing and
    queue saving use stacked fields and a shared action row. Native compilation
    is checked. The minimum remains 760px pending the rest of the 420px layout
    work and live compact verification; the archive is not yet rebuilt.

89. Implemented the native MPRIS Quit method through Slint's normal last-window
    hide path, allowing `window.run()` to reach checkpoint/volume persistence and
    embedded player shutdown. CanQuit is enabled in source; DesktopEntry now
    matches the preserved local.kumite.vesper desktop artifact. Native compilation
    passes. This replaces the earlier disabled implementation from item 71;
    isolated D-Bus quit, process exit and checkpoint verification are still
    pending, so runtime shutdown success is not yet claimed.

90. Set the Linux native window's Wayland app ID and X11 class explicitly to
    local.kumite.vesper through the pinned Slint/winit window-creation hook, and
    embedded the existing application icon. This aligns window identity with
    the native desktop entry and MPRIS metadata without changing profile paths
    or renderer selection. The pinned winit integration feature required a
    lockfile refresh. Compilation is checked; compositor grouping/icon behavior
    and a rebuilt archive remain pending.

91. Added an optional native user installer to the packaging source. It copies
    the extracted binary, icon, license and notices into versioned directories,
    switches `current` and the direct executable symlink atomically, and writes
    the preserved-ID desktop entry with production/preview profile selection.
    Previous versions remain available and running processes are not restarted.
    Argument/syntax checks are separate from actual installation: no maintainer
    prefix was changed. Archive rebuilding, disposable-prefix installation and
    installed-artifact launch remain pending.

92. Connected collection save/remove to the native detail page. The shared API
    now provides a generation-bound variant that binds both the ownership/target
    fetch and the mutation to the initiating session. Native replies also check
    the page request and collection identity before updating saved state. Native
    compilation is checked; no live account mutation was attempted and the UI
    flow remains pending functional verification.

93. Implemented a separate Linux Google-login helper after the maintainer
    explicitly allowed additional processes during login. Settings launches an
    ephemeral GTK/WebKit surface with the shared Google/YouTube navigation
    policy and no app IPC. Filtered YouTube cookies travel through a length-
    bounded private stdout pipe into the existing generation-bound session import
    and queue reset path. The parent limits login duration and kills the isolated
    process group before reaping its leader, including on cancellation/drop.
    Normal playback does not link GTK/WebKit. Packaging/installer sources now
    include the helper and its notices; no real profile was accessed. Both native
    packages compile. Real Google sign-in, child cleanup, rebuilt archive and
    installed end-to-end behavior remain unverified.

94. Added explicit Google-login cancellation in Settings and cancellation on
    main-window exit. The login task always terminates its process group and
    waits for the helper before returning; cancelled results are rejected before
    session import. Both packages compile. Rebuilt the EndeavourOS release
    archive with both executables, installer and separate helper notices, and
    checked archive components/checksum. Dynamic dependency inspection shows
    GTK/WebKit on neisora-login and neither on neisora-native. No installation,
    real Google sign-in, live descendant cleanup or UI test was performed;
    one-process playback and login lifecycle still need runtime verification
    against this latest artifact.

95. Ran the latest release UI inside headless gamescope with its own D-Bus and
    disposable XDG profile, software rendering and null audio output. A synthetic
    WAV/local index and paused checkpoint resumed from 2 seconds through MPRIS
    Play; observed position advanced to 2.8692 s, a +3 s seek reached 5.8711 s,
    Pause reported Paused, and Quit exited the runner with code 0 and persisted
    5.8711158 s. The native process had no child processes during playback; no
    native/login process remained afterward. An earlier empty-profile launch
    also accepted Quit and exited normally. No personal profile, desktop focus
    change or personal playback was used. This verifies the normal runtime
    checkpoint/playback/MPRIS shutdown path with synthetic audio, not pointer
    interaction, GPU rendering, Google login or real YouTube playback.

96. Exercised real pointer activation inside an isolated headless gamescope/X11
    session, using the disposable synthetic local queue and software renderer.
    Play and queue navigation worked. Screenshots exposed a collapsed seek row
    in the wide footer; assigned explicit transport/seek heights and rebuilt the
    native release binary. A second screenshot showed the seek slider/time
    labels, and pointer seeking plus Pause persisted 10.537536 s of the 20 s WAV
    on normal exit. No native/login process remained. This verifies these UI
    actions, not Google login or real YouTube playback. Screenshots/logs remain
    outside Git under the disposable test directory; the previously packaged
    archive still predates this footer fix and needs rebuilding.

97. Live isolated settings/login inspection exposed hidden catalog layouts
    reserving a large empty region above Settings. Replaced those visibility-only
    layouts with conditional elements (also for Lyrics and non-local library
    controls), rebuilt the native release and confirmed the corrected Settings
    screenshot. The login helper and two WebKit processes launched in one group;
    main-app shutdown removed them. A separate run terminated only the exact
    test helper PID: the app reported cancellation, re-enabled account controls,
    removed its WebKit descendants and created no cookies file. Synthetic
    pointer cancellation while the helper owned focus did not establish that
    button's behavior and is not counted as passed. Real Google authentication,
    direct cancel-button verification and rebuilding the archive remain pending.

98. Exercised a three-occurrence synthetic local queue through real pointer
    controls in the isolated headless X11 session. Selection plus bulk removal
    left the current occurrence only; Undo restored all three original queueKey
    values in order. Moving occurrence 3 above 2 persisted [1,3,2]; shuffle
    preserved current occurrence 1 and toggling it off restored [1,3,2]. The
    checkpoint matched each operation. All 15 QueueOwner tests also passed,
    including radio/EOF distinctions, stale requests, repeats and shuffle/Undo
    guards. No account or personal playback was used. This verifies loaded
    finite-queue operations, not a live YouTube radio or continuation response.

99. Attempted latest-release public extraction/playback without cookies in a
    disposable XDG profile with null audio output. Resolution stopped with the
    allowlisted network_or_http class and zero child processes. Independent
    requests to both music.youtube.com and www.youtube.com also timed out at
    connection establishment with HTTP 000, so this run does not establish an
    extractor parsing failure or successful live playback. VPN/routing settings
    were not changed; the candidate executable name is neisora-native. Continue
    offline integration work while live-provider verification remains pending.

100. Resized the latest native window to 900px in the isolated display and found
     that the compact footer's seek row extended beyond its bottom edge. Added
     explicit metadata, transport and seek row heights, rebuilt the native
     release and inspected new 900px and 760px screenshots: transport, volume,
     seek/time and compact section navigation fit without clipping. The app
     closed normally afterward. This verifies the software-rendered layout at
     those widths, not 420px support or all compact pointer actions. The archive
     still needs rebuilding with these UI corrections.

101. Rebuilt the complete native archive with current UI fixes and installer.
     Installer validation now requires helper notices/inventory too. Extracted
     the archive into a disposable directory and installed twice under a prefix
     containing a space, using preview mode. The archive checksum, binary identity,
     quoted desktop command, helper colocating and single version directory were
     checked. The installed command then resumed synthetic local playback, sought
     forward three seconds, paused and accepted MPRIS Quit with runner exit 0;
     it had no child processes during playback. The maintainer's ~/.local and
     real profile were untouched. This proves the temporary installation/local
     runtime path, not full installed authentication, public YouTube, GPU or
     other-platform compatibility.

102. Implemented the 420px native minimum with a separate stacked narrow header,
     flexible search, compact collection actions and library category selector,
     stacked share/delete dialogs and shorter queue selection actions. Bounded
     Settings/Lyrics scroll content to the actual window width after a 420px
     screenshot exposed offscreen import controls. Debug builds complete without
     the deprecated viewport property. Isolated 420px screenshots confirm home,
     queue/navigation and account settings fit, including the import button and
     wrapped descriptions. The remaining dynamic forms/dialog actions are still
     pending; release/archive artifacts have not yet been rebuilt for this work.

103. Added native queue filtering by title, artist and album, with a bounded
     query, result count and reset. Visible rows retain their full-queue index
     and generation key; reorder/removal actions do not reinterpret filtered
     positions. Artwork now uses the filtered queue model and rejects replies
     for another filter. An isolated pointer run filtered three intentional
     local occurrences to one, moved that exact occurrence, removed it, undid
     removal and reset the filter. Checkpoints and screenshots confirmed all
     three distinct keys and final order. Debug build and UI run passed; the
     release/archive remain behind the new 420px and filtering changes.

104. Built the current EndeavourOS x86_64 release archive with the 420px layout,
     queue filtering, native player and login helper; verified its SHA-256 and
     package contents, then installed it under a temporary prefix containing a
     space with the preview profile. Fixed row classification so a song without
     a watch endpoint is not presented as a collection; all 11 native-shell unit
     tests now pass, including artist/album/playlist detail rows. The packaged
     preview installer creates its own menu entry and preserved a pre-existing
     launcher in a sentinel test. The installed binary passed synthetic
     play/seek/EOF and local-index/LRC probes, each with zero child processes. A
     public YouTube video resolved, opened through the native relay, advanced and
     sought successfully, also with zero child processes. The UI registered MPRIS
     and exited cleanly via Quit. No account cookies or personal profile were
     used. Google sign-in and account-backed YTM features remain unverified; this
     is a local host candidate, not a published release.

### Extractor references

- [yt-dlp EJS setup and supported runtimes](https://github.com/yt-dlp/yt-dlp/wiki/EJS)
- [yt-dlp EJS challenge-provider API](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/youtube/jsc/README.md)
- [yt-dlp/ejs bundle and licensing](https://github.com/yt-dlp/ejs)
- [yt-dlp PO Token guide](https://github.com/yt-dlp/yt-dlp/wiki/Po-Token-Guide)
- [rquickjs QuickJS-NG embedding and runtime limits](https://docs.rs/rquickjs/0.14.0/rquickjs/)
