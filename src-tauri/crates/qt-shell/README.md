# Qt Quick RC11

The planned stable Qt release is **neisora 2.0.0**. Development builds retain the RC11 identity until versioning for release.

The local Linux candidate is `neisora-qt 0.1.0-rc.11`. Its version is independent
of the published Tauri 1.0.0. Check it with `neisora-qt --version` without
opening a profile. RC11 targets CachyOS x86_64 with Qt 6.12.1. Results below for
EndeavourOS refer to earlier preview runs.

## Development after RC11

GitHub Actions has built and linked the Qt client and login helper on
Linux x64, Windows MSVC x64 and macOS arm64. The client starts with
`--version` on all three. Desktop integration, deployment, interactive
Google sign-in and audio hardware still need native acceptance testing.

Use a native C++17 toolchain, CMake 3.21+, a shared Qt 6.10+ installation
with Quick Controls, Multimedia and ShaderTools, Rust and matching libmpv.
Set CMAKE_PREFIX_PATH to the Qt kit prefix and MPV_LIB_DIR to the absolute
library directory if libmpv lives outside the default search paths.
Use an MSVC Qt kit and mpv.lib for Windows MSVC. On macOS use a Qt framework
kit and libmpv.dylib for the build architecture. Linux additionally uses
pkg-config, GIO, dav1d and WebKitGTK 4.1. From the repository root run

```sh
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-qt -p neisora-login
```

Keep both executables together. Runtime Qt libraries, plugins, QML modules,
libmpv and its dependencies must be available. The separate login helper
uses WebView2 on Windows and WKWebView on macOS. Browser import and MPRIS
remain Linux-specific. Run Windows tests in a disposable OS account or VM
because Known Folders can ignore environment overrides.

### GitHub Actions on dev

The Qt desktop workflow runs separate Linux x64, Windows MSVC x64 and macOS
arm64 builds. Each job builds with the workspace lockfile and exercises
the native test suite. Linux also runs the offscreen layout and shutdown
checks. Optimized tester archives expire after 14 days. Unpack the
GitHub download. Keep portable archive contents together.

- Linux x64 provides a portable tarball and a Type 2 AppImage. GTK 3 and WebKitGTK 4.1 are required for
  the separate sign-in window. The desktop supplies graphics and audio drivers.
- Windows x64 provides a portable ZIP and a per-user Inno Setup installer. Sign-in uses WebView2.
- macOS 15+ arm64 provides a DMG. Drag `neisora.app` into Applications. The app is ad-hoc signed for testing.
  It has no Developer ID signature or notarization.

The default preview profile is shared with earlier Qt preview builds on
the same account. Close those builds before testing. Use a disposable OS
account for a clean test. See BUILD.txt in each package for the exact commit.
The packaging job checks QML startup and clean exit on a disposable runner. Real audio devices, authentication,
OS integration and launch after browser download require manual testing.

Linux targets Ubuntu 22.04 as the build baseline. tools/qt-linux-media.sh builds
mpv 0.41 and FFmpeg 8 from pinned sources to preserve volume-gain for fades. The Windows job
uses tools/qt-ci-windows.ps1 on the disposable runner. The workflow has
read-only repository permissions and cannot publish releases.

## Rebuilding the Qt AppImage locally

Use trusted, checksum-verified, extracted Linux x64 and optional Arch tester
bundles from the same commit. The builder requires Python 3, patchelf and
squashfs-tools with Zstd. The optional Arch input supplies a WebKitGTK fallback
for systems with /etc/arch-release. Other distributions need system GTK 3
and WebKitGTK 4.1 for the login window. Example from the repository root:

```sh
python3 tools/qt-appimage.py /path/to/linux-bundle release/neisora-qt.AppImage --arch /path/to/arch-bundle
tools/qt-appimage-container.sh release/neisora-qt.AppImage /path/to/disposable-rootfs
tools/qt-appimage-container.sh release/neisora-qt.AppImage /path/to/disposable-rootfs --playback
```

The rootless bubblewrap check expects a prepared distro tree with desktop
libraries and fonts. It uses extraction, a disposable home, software rendering
and null audio. Check FUSE and device output separately. The Ubuntu 26.04
runtime in 74f29666 requires glibc 2.43. Older distributions need a rebuild
with a lower baseline. This is a local test package, outside the Tauri workflow.

## Local Linux candidate

Quit RC10 before launching RC11 so the existing window does not handle activation.
Settings offers Russian and English. Choose a visualizer under Settings → Appearance.
Sensitivity defaults to 45%. At 100% the response matches RC4. Intensity
and speed remain separate controls. For You, Explore, Mixes, Library and
Liked songs reuse the first page in memory for up to five minutes. Refresh
bypasses this cache. Account, language and library changes invalidate it.
Local statistics only commit time and rankings after the play threshold.

RC11 adds optional Discord Rich Presence on Linux. Under Settings → Discord
Rich Presence enable Show on Discord. The default public application ID is
`1581729487677030604`. Application ID expands to allow a custom ID or
restoring the default. No bot token or client secret is needed.

The local Discord desktop app receives a Listening activity with title,
artist and playback timestamps. For valid YouTube IDs the payload also
includes a YouTube Music button and public square artwork from YouTube Music
or the matched catalog release. Video thumbnails are a fallback. A late
cover updates the current activity without restarting the timer.
Local files require separate
opt-in and only send track labels and timestamps. A title can be the file
name if tags are missing. Pausing, stopping and closing clear the activity.
The client retries unavailable IPC while playback is eligible. Discord's
activity privacy settings control who sees the status. The profile stores
the public ID and preferences in `discord.json`.

RC10 lets Qt release scene graph and device resources after four seconds
when a hidden or minimized window is no longer exposed. A compositor that
keeps the window exposed can prevent this. Playback and reporting continue.
On return the UI applies the latest position for the same playback generation.
The queue panel and dialogs load on demand. Qt reads local JPEG thumbnails
from disk directly. See the [RC10 journal](../../../docs/QT-REBUILD-PLAN.md).

RC9 shares immutable queue snapshots, sends selection changes separately for
finite queues and appends local library pages from a revision-checked index.
Position updates use a small private file tied to the saved queue. Earlier
clients can read the queue but resume from the last full checkpoint.
See the [RC9 journal](../../../docs/QT-REBUILD-PLAN.md) for measurements.

RC8 skips automatic Qt FFmpeg video hardware probes on Linux when the
corresponding environment variables are unset. Audio device discovery and
the Qt Quick GPU backend stay active. On glibc the shell bounds arena growth
and returns unused pages after a burst of navigation. The expanded player
releases its large decoded cover and timed lyric delegates when closed.
See the [RC8 journal](../../../docs/QT-REBUILD-PLAN.md) for measurements.

RC7 limits progress reads to the selected occurrence and its playback generations.
The Qt clock updates position bindings without re-running navigation and filter
handlers. Track menus, settings, statistics and EQ load on demand. Covers use
keyed URL notifications and reuse matching sizes within the 512-entry cache.
For the isolated queue read comparison, run from the project root

```sh
cargo test --release --locked --manifest-path src-tauri/Cargo.toml -p neisora-player --features native-mpv,native-only-extractor,linux-mpris measure_progress_reads -- --ignored --nocapture
```

The benchmark uses synthetic rows. It measures read and drop costs only.
See [the RC7 journal](../../../docs/QT-REBUILD-PLAN.md) for UI measurements.

Timed lyrics scale with distance from the active line. Word motion requires provider timing.
Track sharing supports both YouTube Music and YouTube. The lyric source is
in the version picker. Pausing lets the visualizer settle into a static frame.
The player ramps mpv volume-gain on pause, resume and track changes, keeping
user volume separate. At natural EOF only the new track fades in.
The next remote item can also buffer 256 KiB in RAM if the media host supports
the requested range. This is best effort. Opening and decoding still take time.

Open EQ in Now Playing or under Settings → Audio output. The eight bands each
have a bypass, filter type, frequency (20–20000 Hz), gain (±18 dB) and Q
(0.1–12). Drag a point or enter values directly. The curve models the biquads
at 48 kHz before preamp and limiting. Actual response depends on the source
sample rate. Profiles → Create copies both A and B. Each of up to twelve named
profiles and the default profile remembers both slots. Edits save automatically
in eq-profiles.json. The legacy equalizer.json seeds the default on first use.
Link to output recalls the profile when the selected mpv device returns.
For System default, Qt Multimedia observes desktop output changes. If no device
ID is available the system route shares one binding. Presets replace the selected slot. The default bypass leaves the
audio path unchanged. DSP runs in native mpv and never modifies system audio.
Enable [local statistics](../../../docs/STATISTICS-PLAN.md) under Collection →
Statistics. The preview profile shares totals across accounts. This setting
is independent of listening reports to YouTube Music.

RC2 introduced animated page changes, a volume percentage tooltip, faster mouse wheel
scrolling and arrow buttons for overflowing shelves. The visualizer uses bundled
Inter Variable, with soft highlighting and smooth scrolling for timed lyrics.


The player reconnects a paused station on Play, Next or queue selection. It restores
the provider endpoint and listening position, retains manual repeats and ignores
late replies after account, queue or playback changes. A failed request keeps
the saved queue available for retry. The playlist dialog counts the same
YouTube occurrences as the Rust export and warns about incomplete checkpoints.
Launching the same profile again requests activation of the existing window.

The host installation can use a private WebKitGTK 4.1 runtime for login. The
archive contains the application and notices. A fresh standalone installation
requires system WebKitGTK or `python3 install.py --login-libs PATH`, where PATH
is a trusted tree of unpacked, checksum-verified libraries under usr/lib with
regular files for the SONAMEs and the webkit2gtk-4.1 subprocess directory.
This option requires /usr/bin/bwrap with read-only overlay support. Only the
login helper sees this overlay. System WebKitGTK takes precedence once installed.
Update the private runtime by rerunning the installer with a refreshed tree.

## Implementation and verification history

A Linux Qt Quick candidate over `neisora-core`, `QueueOwner` and embedded
libmpv. The port now includes provider feeds/search/collections, local folder
indexing and playback, history, settings, queue editing, paused session restore,
MPRIS, expanded player/lyrics and account/playlist controls. It remains an
unfinished replacement; see the verified scope and limitations below.

Implementation plan and acceptance criteria: [QT-REBUILD-PLAN.md](../../../docs/QT-REBUILD-PLAN.md).

From the repository root:

```sh
./tools/run-qt.sh           # development; reads QML directly from the source tree
./tools/run-qt.sh --release # optimized binary; QML embedded in Qt resources
```

After installing the host candidate, launch with `~/.local/bin/neisora-qt`
or the **neisora (Qt RC11)** menu entry. The existing launcher is retained.

The extracted archive also supports `python3 install.py --primary`: it switches
the `neisora` command/menu entry to Qt with the existing application profile and
saves the previous launchers. Close the other shell before using that profile.
`python3 install.py --restore-previous` restores those launchers without deleting
profiles or installed Qt versions. Use the same `--prefix` for a custom prefix.
Both operations refuse to replace launchers subsequently edited elsewhere.
This optional switch does not imply completion of the remaining acceptance checks.
The actual archive passed launch through the primary wrapper with the shared
disposable profile and rollback through its permanently installed helper. File/link
backups, original modes, argument forwarding and edited-launcher refusal were checked.

QML changes in development take effect on restart without rebuilding Rust.
Only debug and explicit UI fixture builds using the preview profile accept
`--qml-dir DIRECTORY` with a local `Main.qml`. Use trusted QML only, since it
can issue native commands. Ordinary release builds and the primary profile
use embedded QML and reject this option before touching the profile.

### Short Linux regression checks

Run from the repository root with the usual Qt development dependencies.
The audio test also needs PulseAudio, pactl and Python. It starts a private
server with two virtual sinks and exercises device loss and return during
silent playback. The exit test requires dbus-run-session and a debug binary.
It uses an offscreen Qt window, a disposable profile and a stalled loopback
proxy. It checks seven window sizes on the Russian and English UI, the play
button geometry, queue layout, search focus and the sleep timer. It then
closes the window ten times during pending requests. Set QT_SCALE_FACTOR=1.25
to repeat at fractional scale. Neither check requires a Google account.

```sh
bash tools/qt-audio-check.sh
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-qt
python3 tools/qt-exit-check.py src-tauri/target/debug/neisora-qt
```

If CARGO_TARGET_DIR is set, pass its debug/neisora-qt to the last command.

Host dependencies on Arch/EndeavourOS: Rust, GCC, CMake, pkgconf, Qt 6.10 or
newer (qt6-base, qt6-declarative, qt6-svg, qt6-multimedia, qt6-shadertools and qt6-wayland), glib2
and mpv. Rendering requires desktop OpenGL 3.3, OpenGL ES 3.0 or a supported
RHI backend such as Vulkan. Qt is dynamically linked. No Qt WebEngine,
WebView, Slint, Node or yt-dlp is used by this executable. The backend remains
Rust; `native/bridge.cpp` supplies a small QObject adapter over an in-process C
ABI. It is not a CXX-Qt binding. Commands and presentation updates carry bounded
JSON, and Qt queued connections deliver worker events on the GUI thread. Qt
Quick Controls owns input/focus/button/slider behavior. The queue uses a
QAbstractListModel and a virtual ListView. Artwork comes from the bounded Rust
thumbnail service rather than QML network requests. There is no UI polling timer.
Text keeps Qt Quick's rendering path with grayscale antialiasing to match the
reference CSS, including native font fallbacks; an explicit
`QSG_DISTANCEFIELD_ANTIALIASING` override is retained for renderer debugging.
The five application dialogs share border/padding and narrow-window geometry.
Initial focus matches the original close/search control, and real keyboard checks
confirmed Enter/Escape, direct search input and focus restoration at 1360/420 px.

The preview uses a separate `neisora-qt-preview` config directory and preserves
the `local.kumite.vesper` desktop identifier. `--production-profile` explicitly
selects the existing `local.kumite.vesper` config directory; close the previous
shell first. Both shells share its exclusive lock. This option is separate from
installation and is rejected with `--capture-dir`. On Linux, repeat, lyric visibility and lyric offsets are imported once from the
application’s own WebKitGTK storage. Existing native preferences win. The shared
Rust checkpoint and this import passed a disposable-profile check; the old WebKit
database remained unchanged. No personal profile is used for automatic tests.
It never imports browser cookies without an explicit action in Settings. The runner also builds `neisora-login`:
only explicit Google sign-in starts that separate ephemeral GTK/WebKit helper.
Ordinary networking, decoding, playback and rendering remain inside the Qt app.
The helper needs WebKitGTK; Qt itself does not link Qt WebEngine or WebKit.

YouTube and indexed local audio, advancing position, exact seek, pause/resume,
natural EOF and local filtering have passed disposable-profile runs on
EndeavourOS. A separate restart check confirmed paused restoration and resuming
from the saved position. Public YouTube checks used Rick Astley and Adele;
the extractor makes one uncredentialed IOS_PRODUCER alternative request when
VISIONOS returns bot-verification rejection. If the public response cannot open
a track and the user explicitly connected an account, extraction can retry through
the same session-bound YouTube Music transport. Media requests use the issuing
client’s user agent. Account-restricted playback still needs live verification;
provider restrictions still apply.

Account controls, playlist writes and lyrics are connected to the shared
services. The native login helper opened and cancellation terminated its observed
descendants in an isolated run; successful Google sign-in and account writes remain
unverified. A disposable helper stub verified successful bounded IPC transfer,
process cleanup and navigation during login. Homepage failure after that transfer
now finishes with a retry state; it preserves the session and a later navigation
cannot be replaced by the failed retry. This is not a real Google sign-in test.
Firefox import and a read-only authenticated library request have been
verified on EndeavourOS. Import finds the single signed-in Firefox profile across
installation defaults and excludes partitioned/container cookies; it refuses to
mix multiple signed-in profiles. The login helper applies the shared NVIDIA/WebKit
DMABUF compatibility policy before GTK starts, without changing Qt rendering.
Independent X11 and Wayland clients received the copied diagnostic report.
In a private Qt Wayland session, `wl-paste` received the exact report and public
YouTube Music Share URL after clicks on the real application buttons. The same
run checked maximize/restore geometry, interactive move/resize and closing the
window. The minimize request reached the compositor; actual minimization remains
compositor-dependent. This isolated protocol check used software buffers and is
not a GPU/performance measurement.
The portal success/cancellation handshake passed an isolated service fixture;
cancellation keeps the Share dialog open. The installed build's actual Share
button also passed the real desktop portal/GTK/GIO launch path: a separate
Firefox window opened the matching public URL, with its disposable profile and
current page independently verified. Personal browser profiles/defaults were not
used as fixtures. MPRIS pause,
seek, volume, stop/resume and next/previous have passed a disposable private-bus
run against real libmpv. Queue drag/undo and three GPU visualizer modes have
passed Qt runs; LRC text and the visualizer use real file timestamps and mpv
levels. Local LRC offsets and lyric visibility survive restart. History waits for
five seconds of actual playback; seeking alone does not create an entry.
Missing/corrupt local files and a refused network connection leave the native
engine idle, show an actionable error and allow another track to play. A delayed
proxy failure after cancellation did not overwrite newer local playback. MPRIS
now resets playback status for a new attempt of the same ID, preserves the
restored checkpoint/volume through settings and queue edits, and clears metadata
on the application's account reset. These checks used private profiles, native
mpv IPC and an independent D-Bus client; no live account writes were performed.
Interrupted public streams now recover from the last position before mpv resets
its clock. A real HTTPS tunnel interruption confirmed that the same queue entry
resumed near 31 seconds, a repeated failure stopped after the bounded attempt,
explicit retry worked, and selecting local audio cancelled a delayed recovery.
Qt shows recovery progress and a scoped failure message. A protocol-level
regression test covers time-pos reset before end-file and obsolete entry events.
Listening reports were disabled for the live tunnel check.
Back/forward navigation retained scrolling in a live public search.
Before RC4, custom palette save/delete and frosted selection passed a
disposable profile check. Atomic wallpaper changes update the Qt palette, while
an explicitly selected palette remains selected. Audio settings preserve the
original expanding device list, busy/error/retry states and silent-output warning;
real device enumeration and a rejected selection were checked with null audio.
An installed-candidate run against a private PipeWire/Pulse server confirmed
actual stream routing for selection, disconnect fallback, reconnect restoration
and Auto following a changed server default. WirePlumber's MPRIS Pause on output
removal is respected; playback resumes on explicit Play. Physical USB/Bluetooth
hotplug remains unverified. Mixed card shelves now
expose play-next/append actions through the real queue owner; context menus close
on scroll/resize. Liked music uses its own `VLLM` route rather than the library's
Songs tab; navigation/refresh/back were checked on a disposable account-free backend.
Without a session, Library and Likes lead to Settings, matching the reference;
installed native input checks cover Back, refresh and an obsolete redirect.
Artist/album pages and circular artist cards were compared at 1360/420 px.
Card titles have their own hover/focus state, and focus anywhere inside a card
reveals Play. Search retains native text input with a clipped placeholder;
real Ctrl+K, typing and clearing passed in the installed archive.
Card image zoom, Play reveal and shared hover colors passed native pointer checks,
including an image-crop regression after the shader change.
Track heights, spacing and action placement now follow the rendered Svelte
reference, including local filter wrapping and queue geometry. Native clicks
checked selection, playback of the filtered occurrence and remove/Undo; a
1000-track feed retained bounded delegates during deep scrolling.
Missing-art placeholders now follow the original per context: cards, hero,
remote/local rows and both players. Empty, loading and error views were compared
at 1360/420 px; short pages no longer reserve an unused scrollbar gap. A focused
Qt check covered artwork arrival/failure and decorative backgrounds; pending or
failed feeds hide stale sections and continuation controls.
Local-library snapshot chunks now commit together and reconcile stable row keys.
Two pagination clicks on 255 indexed WAV files and a rescan retained scroll and
existing delegates. Playback from the final appended page and resetting to the top
for a new filter passed native input checks.
Local keyboard controls passed real XTest input with a disposable indexed WAV
collection and libmpv: playback/5-second seeks/repeat/mute, Ctrl/Meta+K, text
editing, focused buttons, modal dialogs, Escape and queue row navigation/play.
Focused sliders use the original 0.1-second/1-percent steps and support
Home/End/Page Up/Page Down and all arrow keys. This does not verify physical
desktop media keys or compositor-specific bindings.
Seek commands carry the playback generation; the Rust transition gate rejects
stale requests, including repeats of the same track ID, and retains the latest
rapid seek. Paused checkpoints accept position edits without opening audio;
editing, restarting and resuming from the edited position passed disposable runs.
Queue row requests are validated before cancelling pending playback. A disposable
libmpv run confirmed that stale/out-of-range clicks cannot cancel a valid choice,
rapid selections open the final selected file, and two consecutive Next commands
retain both skips. The remote smoke scenario also sends stale/out-of-range clicks
immediately after a valid selection during extraction.
Expanded playback hides the browsing scene and keeps its Tab cycle inside the
visible player, restores the opener's focus and reveals focused controls in
short windows. Footer cover/title are native buttons; Enter activation also works
inside dialogs. Queue filters/selection, settings scroll/disclosures and pending
local search survive temporary hiding of the browsing scene.
Finite-queue continuation passed an installed native run with 255 WAV files and
an intentional repeat: page append preserved paused playback/volume and viewport,
shuffle loaded the entire queue, and unshuffle restored its order. Real EOF and
explicit Next crossed page boundaries, including repeat-one. A public YouTube radio
run retained manual local/remote additions through skips and local EOF without
automatic duplicates. Content overflow is now measured after layout, breaking a
width/content-height binding cycle seen when opening that local page beside the queue.
Radio now exposes the same explicit More action as finite queues. An installed
run appended 53→102 entries while preserving pause/clock, viewport and manual
repeats. EOF and manual page loading share a fetch lock and reject obsolete replies.
Radio normalization keeps fresh items preceding an old-tail echo; finite playlists
preserve distinct provider occurrences of the same song, including their view identity.
The immediate remote successor is prefetched through the native Player resolver.
Queue changes cancel obsolete work, while selecting the warmed target joins its
flight. A cookie-free installed run observed extractor traffic before Next while
local playback continued, then opened the remote track. The player suite passed
63 tests (one ignored), Qt five; the original radio-skip UI fixture also passed.
Radio playback retains at most 40 played rows on selection, Next and EOF, without
rewriting endpoint/listening positions or discarding future manual additions.
Previous follows the bounded actual playback path across selections and queues;
after three seconds it resets the clock, including an unopened paused checkpoint.
Installed native checks cover these transitions, repeat-one and the visible queue
selection. A real public extraction also survives a no-op Previous on its first item.
Sanitized native-extractor failures now retain their access/unavailable/component
classification in diagnostics. An unauthenticated recommendation requiring session
verification was confirmed separately; no cookies, media URLs or provider strings
are added to reports. The core suite passed 96 tests with two explicitly ignored.
Word fill interpolates the native playback clock only when real word timestamps
are present, capped at half a second without a fresh sample. Controlled timestamp
checks cover pause/buffering, seek/offset and stopping on hidden window/lyrics.
The clock also follows native surface exposure, including an independently unmapped
X11 window whose Qt visible property remains true.
Word fills now include the reference's outer halo and vertical clip allowance.
Comparisons cover partial fill and wrapping at 1360/541/420 px in both styles.
Initial virtual-row height refinement re-centres the active lyric; the lifecycle
check also confirms hidden lyrics release their word effect delegates.
An installed-candidate public playback run automatically received 75 KuGou lines
with real word timestamps; clicking a native lyric row sought the actual track.
The sleep dialog follows the original spacing and equal preset columns, including
short-window scrolling. Its native SpinBox passed real pointer/keyboard input and
1–1440-minute submission checks. Disposable libmpv runs confirmed manual-skip
retention, EOF suppression of repeat-one, cancellation, explicit resume and a real
one-minute expiration without changing volume. A private stalled proxy also kept
remote extraction pending across the real deadline: loading stopped, the player
stayed paused and the timer notice appeared before an audio entry was bound.
Lyric version search/preview use independent loading indicators and clear the old
preview when a new search starts. Fifteen wide/narrow dialog states were compared
with the original Svelte component. Public LRCLIB search, preview, local choice
save/reset and keyboard access to the footer passed in a disposable profile.
Custom ScrollView bars now have explicit geometry in lyric preview, playlist
descriptions and diagnostic reports, eliminating stray short marks above content.
Playlist create/edit/delete/queue dialogs now follow the original field sizes,
privacy spacing and top-of-form errors. Native input checks cover title Enter,
radio arrows/Space, description wheel/resize and reset on reopening. A rejecting
local proxy with a synthetic session confirmed a burst submits once, a later retry
works and a late failure cannot overwrite a newer page; no Google write reached
the network. This does not verify successful live account mutations. Disabled
buttons composite their contents as a group to match the original CSS opacity.
Playlist pick/search matches the original row typography, empty/loading/error
states, clear action, added check/count and separate add button. Creation replaces
the picker; a context token rejects an old popup's close/create after a newer pick.
Native pointer/keyboard checks and a synthetic-session rejecting proxy passed;
successful account writes still need manual verification. Dialog scrollports now
include padding, keeping scrollbars at the frame and focus rings visible. Reference
pages use production standards mode; its corrected playlist form has no extra
16-pixel quirks-mode margin.
Delayed playlist-create transport failures cannot affect a newer picker or page;
navigation also closes obsolete playlist dialogs. The appearance editor matches
wide/narrow color-field placement and saves with Enter. Its in-process Qt color
chooser follows the application palette and blocks player shortcuts while open;
cancel/accept and persisted custom colors passed disposable native input checks.
Responsive footer controls now align with the original second grid row instead
of sitting near the bottom edge; desktop columns also follow the original
responsive grid. Long metadata cannot displace Like/Share. Expanded playback
keeps equal mobile columns, wraps its existing buttons and limits the cover to
its column/510 px. Resize retains keyboard focus. Transport uses Qt 6.10+
[FlexboxLayout](https://doc.qt.io/qt-6/qml-qtquick-layouts-flexboxlayout.html),
an upstream technology preview; current host checks use Qt 6.12.
Earlier classic/frosted native checks covered remote/local control visibility, reflow and
Share opening/focus return; hidden controls do not retain an extra wrapped row.
Whole-page reference comparisons also corrected whole-sidebar scrolling, its logo
action, classic content width beside the queue and centered expanded-player columns.
The installed archive passed sidebar wheel/keyboard input and responsive focus checks.
Live radio continuation at natural EOF retained manual occurrences and rejected
automatic duplicates; a restricted next recording showed the session requirement,
and selecting a manual local track recovered playback.
Settings use the original disclosure markers,
44×26 listening switch, 18×18 wallpaper checkbox and miniature style previews.
Native input verified switch changes and clicking the wallpaper label/Space;
expanded-player focus and retained settings state were also checked again.
The shared wallpaper watcher now ignores reads and unrelated files in the watched
directory. This prevents a read/refresh feedback loop from flooding the UI;
real filesystem checks retain direct writes and atomic replacement notifications.
Collection bookmarks update in place with their own busy/error state, preserving
loaded rows, continuation and scrolling instead of completing a playlist dialog.
Public album loading and an account-free rejected save passed native input checks;
successful Google writes remain unverified. Library tabs, collection actions,
pagination indicators and footer spacing were compared at 1360/420 px.
Dialogs scroll within short windows and reveal focused controls;
the long Share case passed at 420×500. No personal
Google profile is a test fixture. A 50-capture presentation pass covers the main
pages, dialogs, lyrics and responsive states; this is not complete visual acceptance.
Generated YouTube mix images (`music.youtube.com/image/`) and static Google
artwork (`www.gstatic.com`) use the same bounded, cookie-free image loader as
the existing image CDNs; a live sample loaded 50/50 after fixing these origins.
The extracted and installed host archive passed the local/public playback smoke
run on NVIDIA, including the three original visualizer modes. Ordinary playback had one
application process. A visible-window control run on the maintainer's i7-12650H /
RTX 3060 at 1360×860 measured about 270 MiB PSS idle and 314–326 MiB with playback,
expanded player and visualizer (RSS 399–460 MiB). Music used about 2.5% of one
logical CPU, ribbon visualization 8.2%. Background measurements explicitly hid
the window: this Hyprland session declined minimize requests. A later isolated
Weston GL comparison used release builds with in-process libmpv, identical local
music, 1360×860 at 60 Hz and configured wallpaper observation. Qt/Tauri PSS was
227/260 MiB idle, 317/302 MiB playing and 322/464 MiB with ribbon visualization;
ordinary playback memory is comparable. Qt had one process, Tauri six. Completed
Tauri phases were retained across collector corrections; its visualizer FPS remains
unmeasured. A separate desktop-shell pass verified real minimization from Weston's
scene graph: Qt/Tauri used 322/428 MiB PSS and 0.92/4.55% of one core while playing,
323/429 MiB and 0.28/0.52% while paused. Both stopped drawing. WebKit's
`document.hidden` remained false despite the compositor hiding the window.
An eight-second bootstrap pass held the first homepage TLS response to compare
initialization without provider data: observed peak PSS was 200/236 MiB. This is
not homepage-ready latency; first-buffer observation is not usable-UI readiness.
The newer Qt candidate has separate hashes and scoped regression references in
the local supplement; original phase measurements retain their original hashes.
These are controlled host observations, not universal budgets or foreground
Hyprland results. Full visual acceptance and live account operations remain pending.
Account reset clears continuation/Undo, exported counts, collection and lyric
presentation with the new generations in one event. The real logout button
passed a disposable synthetic-session check with a paginated local queue and
LRC; old Undo cannot restore it, and its checkpoint is removed. A separate
fixture verified rejection of late account/playback/page events. Google sign-in
and successful account writes remain separate manual checks.
Button-opened menus align with their trigger and stay inside the window; queue
actions match the original 220×166 panel. Wide/narrow comparisons corrected
fonts, colors, icons, separators and shadows. The track-menu reference normalizes
the original section layout containment that offsets its fixed popup. Native
keyboard selection, outside click, Escape and 420×440 bounds passed on a real
local queue. SF Pro Display uses the nearest static weight, fixing long heading
wraps caused by rounding 630 up to Bold.
Listening-preference writes expose busy/error state and retain the saved value
after failure; retry clears the inline error. A disposable native input check
verified failure/retry, independently read the allowlisted diagnostic report
from X11 clipboard after real local playback, and cleared the report. Narrow
report preview and keyboard-help disclosures also passed.
A controlled NVIDIA scene-graph invalidation/reinitialization check restored
cover textures, word effects and the three original visualizer modes. Shared decorative
gradients/rings/dashed borders now use small Qt ShaderEffects, avoiding fills
and strokes disappearing from the host CurveRenderer after scene recreation.
Disclosure markers use the geometry renderer. This verifies surface recreation,
not recovery from a physical GPU reset. Live public Overview navigation, wheel
scrolling over covers and Back/Forward retention also passed; guest Mixes shows
the explicit account-required provider error.
Native word lyrics use the shared karaoke service;
live KuGou and LRCLIB paths have been checked. Windows/macOS have not
been validated. Keep the existing shells while evaluating this candidate.

## Disposable smoke run

Use a temporary XDG profile and `VESPER_MPV_AO=null` before passing
`--capture-dir DIRECTORY`. This explicit mode captures home, queue, public
search, synthetic local playback and the expanded player. It checks advancing
position, exact seek via the Qt slider, pause/resume via the Qt button and
natural EOF through the real Qt/Rust/mpv
path, then opens a public video (`--smoke-video ID`, default Rick Astley), pauses,
seeks and resumes it. It exits after about 87 seconds and
returns failure if the local or public playback checks fail. It generates a synthetic WAV
only in this mode. Screenshots, profiles and logs must remain outside Git.

On the maintainer's Hyprland session run test windows on workspace 6 without
switching focus, as required by the repository's AGENTS.md.


## Host candidate archive

`python3 tools/package-qt.py` builds an optimized archive under the ignored
`release/` directory. Extract it and run `./neisora-qt`, or run `python3 install.py`
for a separate Qt-preview menu entry and `~/.local/bin/neisora-qt`. The installer
retains the original launcher and previous Qt versions; `--prefix` supports a
disposable installation. It refuses to overwrite an unmanaged Qt command or menu
entry. The archive uses matching host Qt/audio libraries, lists its requirements
and includes dependency notices. It is not a universal Linux package.
