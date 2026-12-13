# Native shell candidate

Build a host Linux candidate archive with `python3 tools/package-native.py`.
For direct development runs that need Google login, first build the companion
with `cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-login`
in the same target/profile directory as the native executable.
It builds this package directly and includes the executable, desktop entry,
icon, GPL license, dependency notices and a SHA-256 sidecar under `release/`.
The archive requires host libmpv/libdav1d and includes an optional Python user
installer; it is not a universal Linux release. The build command installs and
publishes nothing. From an extracted bundle, `python3 install.py` installs
`neisora-native` under `~/.local` with versioned directories and atomic symlinks.
Its desktop entry selects the existing production profile by default; pass
`--profile preview` to create a separate preview launcher without replacing the
existing app menu entry, or `--prefix PATH` for another installation root.
Invoking the binary directly retains its normal profile flags.
The installer retains prior versions and never restarts a running process.

Rust/Slint vertical slice for the desktop rebuild, built as the first-class
`neisora-native` workspace package. The home feed
and search call the shared `neisora-core` YouTube Music API and render its Rust
models. Home and search support continuation pages in bounded 300-row batches,
up to 3,000 rows. Repeated tokens stop pagination, failed pages can be retried,
and stale asynchronous responses are discarded when a newer request starts.
Clicking a playable catalog row starts its queue through the native playback
path. Rows with a provider browse endpoint, including artists, albums and
playlists, open their detail feed from home, search and the library. Browsing a
row never substitutes metadata for the active player.
Linux window creation explicitly sets the Wayland app ID and X11 class to
`local.kumite.vesper`, matching the native bundle desktop entry. The app icon is
embedded in the executable. This does not change preview/production profile
selection; compositor grouping still awaits a live desktop check.
Collection Back restores its source list, search text, loaded continuation state
and scroll position. Up to four source lists are retained in memory and bound
to the account session; restored rows receive fresh request keys.
The classic Slint shell uses a borderless 1360×860 startup window with a
420×440 minimum. Navigation collapses to an icon rail at 1000px and remains
scrollable in short windows. The player switches to two rows at 760px and
uses narrower controls at 540px. It keeps the navigation, search, transport,
queue and volume accessible at the minimum size. The expanded player can
display local or provider lyric lines and their timing controls beside the
cover, or below it in a narrow window. The queue overlay uses the same
generation-bound selections and edits as the full queue view.
Browser import uses a selector and explicit action. Local folder controls and
filters occupy their own rows; playlist editing and saving a queue use stacked
fields with an action row instead of fixed-width horizontal forms.
Remote catalog artwork loads through the Rust thumbnail service for visible
rows, with two concurrent fetches, checked HTTPS provider hosts, no cookies or
redirects, bounded responses and decoding, and a 256-image disk cache. Decoded
offscreen thumbnails are released. The queue uses the same loader for local and
remote art, with replies bound to its generation and exact displayed row key.

By default the preview creates a private `neisora-native-preview` profile in the
platform's config directory. `--production-profile` selects the historical
`local.kumite.vesper` directory for a candidate continuity run. Use that option
only deliberately; tests should override `XDG_CONFIG_HOME` with a disposable
directory. Settings can open Google login through the separate `neisora-login`
helper. Its ephemeral GTK/WebKit surface has restricted Google/YouTube navigation
and no application IPC. It exports only filtered YouTube cookies through a bounded
private pipe; the parent closes its process group after export or timeout. Login
can also be cancelled from Settings; closing the main window signals the same
cancellation before shutdown, and cancelled results are not imported. Extra
processes are allowed during this explicit login action; ordinary playback stays
in the native process. The flow compiles but has not yet been verified with Google.
Settings can also explicitly import YouTube cookies from Firefox's default Linux profile or from a
Chromium-family browser. Firefox and Chromium SQLite stores are opened read-only;
Chromium v11 secrets are requested from Secret Service, and cookie values never
leave memory except through the shared private session store. The imported
session is stored only in the isolated preview profile. Its sign-out action
clears that cookie file, playback queue and checkpoint. Successful imports also
stop prior playback, clear the prior queue/checkpoint and invalidate old account
views. Import and logout operations cannot overlap.
Provider rows with a valid watch
endpoint can request a server queue, then play through the Rust `QueueOwner`, the
in-process extractor and embedded system `libmpv`. This preview enables
`native-only-extractor`: a failed extraction
does not spawn yt-dlp. Radio refresh is request-bound. After a remote track
starts, the native queue resolves the next
remote URL in the background and reuses the bounded stream cache on selection;
local rows are skipped, and no media file is downloaded speculatively. Queue
playback sends remote audio through the in-process Rust `reqwest` relay into
embedded libmpv. mpv receives an opaque loopback token, and its byte-range reads
and exact seeks are forwarded to the checked Google media URL without storing
that signed URL in player commands or logs. Both the synthetic WAV integration
test and a public YouTube playback/seek run passed through the installed native
candidate on EndeavourOS, with zero child processes during playback. Comparative
throughput is not measured. Queue
checkpoints use the shared private Rust session store; a
restored queue stays paused until Play, radio queues refresh before resuming, and
local IDs resolve through the bounded native music index. Account login and
Svelte-to-Slint queue parity are not complete. The "Медиатека" page reads bounded
pages from the Rust local index, filters them through the same service and starts
local tracks through `QueueOwner` and embedded libmpv. Folder roots can be typed
or selected through the XDG Desktop Portal; both paths use the same bounded
`LocalMusic` service. The first 100 matching tracks are shown, and the "Ещё
треки" button loads the next bounded page asynchronously. Text search combines
with native artist and album selectors backed by the index's metadata facets.
Connected roots appear in a compact list and can be disconnected; this removes
their index entries without deleting music files. Local embedded artwork loads
on demand for visible rows; decoded covers outside the visible range are
released, and the existing private disk cache is capped at 256 JPEGs. The History
page records a track only after five seconds of unpaused,
unbuffered playback from the active player generation; it lists the last 500
entries, can replay and has a two-step clear action. Catalog rows can append
manual queue occurrences; the queue page selects, removes or reorders upcoming
items while the Rust owner keeps current playback and recommendation context
intact. Reordering is bound to the displayed queue generation and retains the
original queue position when the loaded queue is filtered by title/artist/album.
The filter changes only the visible model; row actions retain exact occurrence
keys, and artwork replies also check the filter identity. Reordering retains the
provider endpoint while marking the moved occurrence as manual. The queue can
select multiple occurrences and remove them in one generation-bound operation,
with Undo while the queue and playback remain unchanged. The current occurrence
cannot be selected for removal. The queue can also
clear all upcoming rows and continuation pages; a generation-bound Undo restores
the prior queue only while playback and queue edits have not changed.
Finite queues can be shuffled after loading their continuation pages (up to 100);
the current track stays selected and the original order can be restored. Dynamic
YouTube radio queues keep their provider-controlled order.
The "Настройки" page selects and persists built-in palettes using the shared
Rust appearance service. It also loads libmpv output devices on demand, persists
the selected device through the native player service and reports temporary
fallback when a saved device is disconnected. Sleep timer presets and
"after track" use the shared Rust timer and player expiration events. Custom
palettes can be created from four validated `#RRGGBB` colors, applied and
deleted; the shared private settings file persists the result. Wallpaper
following reads supported Linux desktop settings in-process and watches for
changes without polling; it applies a generated palette without storing it as a
custom theme. Wallpaper color extraction supports AVIF in-process through the
candidate's `native-avif` feature and libdav1d. Visualizer controls now expose off/ribbon/rings/waves,
intensity and response speed; the player feeds measured RMS and peak levels to
the native footer. This is a level meter, not a frequency-spectrum analyzer.
The interface-style preference now persists in the native shell: classic keeps
the original layout, while "Матовые панели" adds separated, translucent native
surfaces. Wallpaper following now runs through native Linux settings discovery
and change notifications. Slint does not currently provide the backdrop blur
used by the production Svelte interface.

The native library now has YouTube Music playlist, album and liked-track
categories in addition to the local index. Playlist and album rows open their
native detail feed, where account sessions can save or remove a collection from
the library. Mutations use the initiating account generation and update visible
state only after the provider accepts the write. Continuation pages use bounded batches, reject stale
responses, and stop on repeated continuation tokens or after 3,000 rows. The
queue page can create a YouTube Music playlist from its currently loaded YouTube
tracks through the shared typed playlist API after a session is imported. Track
order and deliberate repeats are preserved; local files and unloaded queue
continuations are called out and excluded. Editable playlist detail pages can
update title, description and privacy; the shared API verifies ownership again
before writing and the native request is bound to the account generation that
opened the editor. Editable playlist rows can move tracks up/down and remove an
exact playlist occurrence by its server `setVideoId`, including repeated video
IDs. The list reloads after an accepted mutation. The add-tracks panel searches
YouTube Music, filters duplicate/local/non-song results, and writes through the
session-bound playlist API before refreshing the detail feed. Whole-playlist
deletion uses a two-step confirmation, revalidates server ownership and reloads
the library after the service confirms deletion.

The native "Текст" page uses the shared lyric and recording caches, honors a
persisted explicit version choice, and reads local LRC sidecars. Remote lyric
lines support a persisted offset from −30 to +30 seconds, scoped to
the track and chosen recording, with half-second steps and a reset. Clicking a
timed line seeks to its timestamp plus the offset. Existing WebKit local-storage
offsets are not imported by this candidate.
The page highlights the current line from provider timestamps and displays unsynchronized text
without invented timing. Late replies are rejected when the active page request
or player generation changes. The version panel searches LRCLIB, previews the
candidate text, saves an explicit choice for the track, or restores automatic
selection. Live provider retrieval has not been verified in this preview.

The account settings expose the shared Rust listening-sync preference and its
delivery state. Reports still come only from real unpaused YouTube playback;
local audio is excluded. The native shell writes the existing private
`listening-sync.json` setting and handles player status events in-process.

The bottom player exposes track likes and sharing for remote YouTube Music songs.
Its volume slider calls the native player directly, restores the private saved
volume at startup, and coalesces persistence after adjustment. Native player
events also keep it synchronized with changes from system media controls.
Play/pause and buffering indicators follow the actual player state. The seek
control shows elapsed time and duration, including hours for long recordings,
and stays disabled when the duration is unknown.
Like status and mutations are bound to the active track, playback generation and
account session; local tracks do not make provider requests. Share links are
constructed from validated song IDs, copied through the system clipboard, and
opened through the Linux desktop portal without an app-owned helper process.
Settings also expose the shared bounded diagnostic event log. Its native report
contains only player state, platform/build descriptors and allowlisted event
enums; the UI can refresh, copy or clear it. Raw errors, track metadata, cookies,
stream URLs and local paths are never added to the report.

On Linux, the native executable also serves MPRIS directly over session D-Bus.
Desktop media controls route play/pause, next/previous, seek, volume and repeat
to the in-process player and queue owner. MPRIS `Quit` hides the last window so
the normal checkpoint/player shutdown path can run. The new Quit handler is
compiled but still awaits isolated live shutdown verification.

Run the isolated audio probe without opening a window:

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p neisora-native -- --native-playback-probe
```

To test public-player extraction without opening a window or using cookies, run:

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p neisora-native -- --native-extractor-probe dQw4w9WgXcQ
```

The native player request uses YouTube's public `VISIONOS` client and sends no
account cookies. The probe resolves the stream, opens it through the bounded
Rust relay and embedded libmpv, waits for playback position to advance, and
checks an exact seek to 1 s. It prints the host and timing measurements, never
the signed URL. These timings are a single-run smoke result, not a comparative
network-speed benchmark.

This probe uses the isolated preview profile and prints only the media host,
fixed failure class, bounded timings and playback state. It never prints or
stores the signed media URL. A live run requires access to YouTube; a network
failure is not evidence of extractor parity.

For a conservative timing comparison against the pinned yt-dlp version used by
the current app, first build the optimized native candidate, then run:

```sh
cargo build --locked --release --manifest-path src-tauri/Cargo.toml -p neisora-native
python3 tools/benchmark-native-extractor.py --samples 3
```

yt-dlp is timed through direct-URL JSON resolution only; the native measurement
includes stream opening and playback-position advance. Both use temporary XDG
profiles without cookies, and the benchmark keeps signed URLs in memory only.

The no-window checkpoint probe exercises private save, read, queue restoration,
resume position and paused startup without network access:

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p neisora-native -- --native-session-probe
```

The probe generates synthetic audio, routes it to libmpv's null output, checks
that playback advances, an exact seek lands, nonzero RMS/peak events arrive, and
a natural EOF carries the active libmpv generation through the Rust queue owner.
It also verifies that playback did not spawn a child process. It removes its own
temporary probe directory.

The local-library probe creates a disposable profile and synthetic WAV, indexes
it through `LocalMusic`, resolves its opaque local ID, and plays it through
`QueueOwner` and embedded libmpv. It checks natural EOF and zero child processes,
reads an adjacent synthetic LRC and checks the parsed timestamps, then removes
the probe profile and media folder:

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p neisora-native -- --native-library-probe
```

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p neisora-native
cargo build --locked --release --manifest-path src-tauri/Cargo.toml -p neisora-native
```

Candidate profile mode is opt-in:

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p neisora-native -- --production-profile
```

Keep the default preview profile separate from production. The app's historical
profile ID remains `local.kumite.vesper`; candidate runs select it explicitly
with `--production-profile`. All tests must use an isolated config directory so
they cannot read or modify an existing account session.
