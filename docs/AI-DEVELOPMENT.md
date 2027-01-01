# AI contributor guide

This is a practical guide for coding agents and people extending neisora. Read it
with the current code; old audit reports and release notes are historical evidence,
not a guarantee about the current tree. User instructions and the task's established
authorization take precedence over this guide.

`AGENTS.md` is the entry point for agents that discover repository instructions
automatically. If your assistant does not read it automatically, explicitly ask it
to read `AGENTS.md` and this document before editing; no specific AI vendor or
plugin is required.

## Start here

Follow the crate map in AGENTS.md. Use the [Qt build guide](../src-tauri/crates/qt-shell/README.md).
The behavioral notes below include historical references to the original Svelte
implementation. Trace current state through qt-shell, app-core and player-core.

## Radio: the easiest place to cause a subtle regression

A manual Next is not the same as natural EOF. Explicit skips carry
`WATCH_NEXT_TYPE_SKIP_VIDEO`, interaction signals and the latest queue context.
Natural EOF advances the existing queue. Repeat-one is applied only at EOF;
manual Next must still advance. Restoring a session is not a skip.

- Do not use a new playlist request to imitate refreshing a supermix. Preserve
  `queueContextParams`; do not reintroduce the initial mix `params` into a skip.
- `refreshChain` serializes skip responses. Even an obsolete response may advance
  the server context, but it must not replace a newer visible queue.
- `QUEUE_UPDATE_SECTION_QUEUE` contains future items. Do not find the first
  matching video ID and slice everything before it: repeated IDs make this wrong.
- A response can echo the current or skipped item or overlap a continuation page.
  Normalize **automatic radio recommendations**, not every playlist. Do not append
  an old page again, discard new items before an overlap, or drop user-added repeats.
- An endpoint's item ID, `queuePosition` reported to YouTube, and a visible row index
  have different lifetimes. Removing/pruning/reordering rows must not rewrite the
  wrong identifier. Keep fresh endpoint IDs for replacement tails.
- Preserve manual/local additions, removal exclusions, their order and current
  playback. Shuffle is for finite queues, not a replacement recommendation algorithm.

Run the queue unit tests and `tools/radio_skip_check.py` in the fixture suite after
changing any of these rules. The latter reproduces initial duplicates, echoed
current/skipped items, overlapping continuation pages, natural EOF and context
continuity through the real UI. A live account still needs separate verification;
synthetic responses do not prove every YouTube response shape.

## Playback and asynchronous work

Use generations/request counters and account epochs already present in the code.
Check them after awaits, not just before starting a request. A logout, new track,
new queue or new lyric choice invalidates relevant old results. Do not let late
cache fills restore a preference that the user reset in the meantime.

The mpv `loadfile` command returning successfully does not prove audio opened.
Keep the entry-ID/file-loaded confirmation and bounded timeouts. Network recovery
must remain limited per playback generation, preserve position and avoid restarting
another track. Treat local file failure separately from remote stream failure.

On Linux, run the backend suite with the optional in-process transport when
changing shared playback behavior:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml --features native-mpv
```

The experimental native YouTube extractor is separate from the playback
backend. Its `native-extractor` feature embeds the pinned yt-dlp-ejs challenge
bundle in QuickJS-NG; JavaScript runs without host I/O bindings and has bounded
input, memory, stack and execution time. Keep yt-dlp as a fallback until the
native path passes real public-player fixtures and disposable-session parity.
For extractor or challenge changes, run:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml --features native-extractor
cargo test --locked --manifest-path src-tauri/crates/youtube-challenge/Cargo.toml
```

The initial Tauri-independent service crate is a workspace member. Run its
fixtures independently when changing API, model, library, playlist, network or
private-storage behavior:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml -p neisora-core
```

It exercises libmpv through the existing local JSON IPC contract. This feature
embeds audio; it does not make the current Tauri/WebKit desktop shell
single-process.

Rapid seeks are serialized and the newest target wins. Test actual mpv position,
not only the slider. Stream URLs expire; do not persist them in sessions or reuse
one forever. A prefetched URL alone does not implement gapless playback.

Sleep timers run natively. They override repeat/automatic advancement, cancel a
pending load and keep the user's volume. Preserve this when changing EOF handling.
Do not await a player transition while retaining the playback-state lock that the
transition needs. Keep EOF ownership checks and release guards before other awaits.

Audio device changes belong to mpv's native output configuration. Device IDs are
not executable arguments or arbitrary IPC property names. Enumerate actual devices,
validate selection, serialize changes and preserve the desired device across a
temporary fallback. Do not change the system-wide default sink in app tests.

For the Qt client, test the output-bound EQ profile across a default sink
change and restart. Use a private PulseAudio server with two null sinks.
Qt Multimedia only observes the system default. mpv owns audio and the
profile bank owns the selected A/B pair. Keep the saved volume independent
of transition attenuation. Check the actual null-sink monitor with a
synthetic tone, including the first 200 ms after resume. A correct pause
property alone missed an audible fade-out queued for the next resume.

The Qt successor prefetch can cache a bounded media prefix. Validate exact
range and length, retain per-session invalidation, and compare the complete
relayed stream byte-for-byte in the synthetic HTTP test. Never log the source
URL or use a prefetched entry as evidence that playback started.

## YouTube listening feedback

Read [LISTENING-SYNC.md](LISTENING-SYNC.md) before editing the reporter. Listening
comes from native mpv progress bound to both its entry ID and playback generation.
Never count prefetch, seek distance, buffering, paused restoration or local files.
Keep account/preference cancellation, bounded queues, exact stats host/path checks,
no redirects and no signed URLs/cookies in logs or persisted sessions. Sending a
report is distinct from proving a recommendation change. Use the loopback TLS
fixture instead of writing synthetic listens into a real account.

## MultiListening

Read [MULTILISTENING.md](MULTILISTENING.md). The room host is authoritative,
but each participant resolves their own media and keeps local audio preferences.
Never transmit cookies, signed media URLs, paths or audio. Do not persist room
invitations, keys or tokens. Diagnostic export uses an explicit allowlist.

The shared queue owner still owns guest playback. Guest EOF, failed loading,
manual controls and the local banlist must not autonomously choose another room
track. Keep the saved personal queue separate, restore it paused on leave, and
never checkpoint room selections over it. Native sleep expiration and system
pause suspend the follower until explicit resync. Keep local volume and EQ intact.

Bind loads to both room and playback generations and cancel native initialization
cooperatively. Do not abort a worker in the middle of native player initialization.
Keep structured connection traces across leaving a room. Persistent JSONL
journals contain only typed fields, including classified network causes and OS
codes; never turn raw provider/iroh formatting into an exported text log. Validate
imported previous-run records against the same schemas. Preserve bounded rotation
and the explicit clear action.

Direct connections are the default, including migrated profiles. Keep relay
permission separate from the saved list of addresses. Without permission, remove
the relay transport and discard relay addresses from invitations before dialing.
With permission, guests try direct connectivity first and enable relay fallback
only after failure. An unavailable optional relay must not prevent a host from
opening a direct room. Test both a malicious relay address in an invitation and
the no-contact property of a successful direct connection.

Transport frame reads are not cancel safe: preserve the pending read across
heartbeats and state notifications. Closing a room must stop its endpoint and
workers without interrupting the host's ordinary playback.

Run the transport suite and both Qt MultiListening checks. Development audio
substitution and loopback transport require the ui-fixtures feature. Never ship
that feature in a stable bundle. Public-relay tests are opt-in and do not replace
testing between independent physical networks.

## Lyrics and interface behavior

Plain text is a legitimate fallback. Word animation requires real word timestamps.
Do not stretch studio timings over a live/remix version just to increase match rate.
Manual version selection must be bound to the selected track and persist without
allowing an old automatic reply to override it. Keep lyric offset behavior clear
when changing versions and preserve local LRC support.

The user wants Share beside Like in the bottom player, not extra Share buttons on
home/search/mix cards or the ordinary browsing interface. Keep narrow layouts usable
from 420 px, including long metadata. Do not add a row of tiny permanent controls
to each queue item; removal and drag handles appear on hover/focus.

Test scrolling with the wheel as well as the scrollbar. Do not stack a JS smooth
scroll loop on native momentum. Cancel RAF promptly at the target and on interaction.
Release listeners, observers, timeouts and WebGL resources on unmount/hidden views.
A hidden workspace can be compositor-throttled: its FPS is not an active-window
benchmark. Xvfb/software rendering is not proof of hardware acceleration.

The optional frosted interface is scoped by `data-appearance="frosted"` on the
document root in `src/frosted.css`. Classic remains the default for existing
profiles; interface style is independent of the selected/custom/wallpaper palette.
Keep rollback complete and retain responsive player controls and queue virtualization.
Backdrop sampling belongs only to the static shell panels, never each scrolling
card or an animated full-window layer. Verify both styles; WebKit's WebDriver
snapshot can stall on backdrop filters, so use an isolated display capture for previews.

In Svelte components, avoid a local variable named `state` alongside `$state`: the
store shorthand can shadow the rune. Use a descriptive name such as `outputState`.
Use `untrack` for deliberately capturing an initial reactive prop value.

When editing the real Svelte DOM in a test, changing a reactive element's whole
`textContent` can detach nodes Svelte has cached. For long-title geometry tests,
change the existing text node's `nodeValue`, then restore it.

## Security and personal data

Never copy or mutate the maintainer's Google profile to make a test convenient.
Do not print process environments, cookies, network headers, signed stream URLs
or profile dumps. Prefer disposable profiles and public/synthetic test material.
Use a real account only within explicit authorization; do not publish its data.

On Linux use isolated `XDG_CONFIG_HOME` and `XDG_DATA_HOME`. The internal app ID is
`local.kumite.vesper`; changing it breaks profile continuity. Windows resolves its
profile via Known Folders: overriding `APPDATA` alone does not isolate it. The
Windows GUI harness refuses to run outside a disposable GitHub Actions VM.

Provider content is untrusted. Keep response-size/time limits, strict native ID
validation, constrained URL schemes/hosts, structured subprocess arguments and
safe local-root resolution. The main local webview's IPC capability must not be
granted to login/remote origins. Do not weaken CSP to solve a UI issue or use
`{@html}` for titles, lyrics or errors.

Persist private settings through `api::private_write`, which uses a private,
exclusive temporary file and atomic replacement. Respect the Windows ACL adapter.
Do not hide security advisories with exclusions; record the actual mitigation and
remaining risk. Diagnostic exports must use allowlisted fields/enums, not a regex
that attempts to scrub arbitrary raw logs afterward.

## Checks and release

Run the native checks in [.github/workflows/qt-dev.yml](../.github/workflows/qt-dev.yml)
on the target OS. Use disposable profiles and synthetic data for every check.
Keep WebKitGTK separate from the Qt runtime. Verify the actual AppImage and
portable bundle, Windows setup, upgrade and removal, and the mounted macOS DMG.
Preserve the Ubuntu 22.04 baseline and pinned download hashes. See [sources](SOURCES.md).
Keep the source archive and AppImage corresponding-source inventory with binary assets.

Distinguish source version, installed local candidate, CI artifact and public release.
Update version files together when preparing a version; do not retag/publish a
release merely because a local candidate works. Follow the user's actual release
authorization and avoid redundant permission requests when it is already present.

Keep logs, screenshots, audio fixtures, installers, runtime downloads, profiles and
credentials out of Git (`artifacts/`, `release/` and runtime directories are ignored).
Preserve the project's GPL-3.0-only license and bundled dependency notices. Finish with an
accurate summary of behavior, tests and remaining platform/hardware verification.

### Catalog navigation and settings ban search

Keep search filters provider-side and preserve the provider's ranking. Do not
append an independent songs search to unfiltered results. Search continuation
requests belong to `search`, with their query/filter, never `browse`.
Infer album/artist types from browse IDs only, not video-ID prefixes.
Keep visible credit browse IDs through sanitized history/checkpoints, without
persisting arbitrary endpoints. Title/credit navigation must not start audio,
replace the queue or report listening. Missing credit IDs lead to artist search.

The ban picker has its own request/account-bound catalog and native presentation
generation. Do not reuse the feed catalog or trust UI-supplied item metadata.
Run `tools/qt-catalog-check.py` with the ui-fixtures development build for QML,
stale presentation, panel reversal and reduced-motion checks. Its captures use
the complete native scene (including Popup overlays) and await save completion;
capturing `scene` alone omits dialogs. See [SEARCH.md](SEARCH.md).
