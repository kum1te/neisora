# Mobile playback adapter

The Android and iOS static library uses the desktop command parser, queue
owner, player events, session checkpoints and embedded mpv transport. The
mobile entry point accepts a private app directory and two native callbacks.
See [neisora.h](neisora.h) for lifetime and thread requirements. The HTML
preview still runs independently.

On Linux x86-64 install JDK 17, Rust with the aarch64-linux-android target, libclang,
the Android NDK, curl and unzip. Set ANDROID_NDK_HOME to the NDK root and run
from the repository root

```sh
bash mobile/native/tests/check-jni.sh
bash mobile/native/check-android.sh
```

The first command exercises JNI on a host JVM with a threaded echo fixture.
The second compiles NativePlayer.java and links the Android JNI bridge to the
Rust archive and mpv. Keep the Java class name and native methods when using
an Android code shrinker. NativePlayer.start takes the application files
directory and a process-scoped listener. It queues initialization itself.

## Android

The link test uses SHA-256 pinned arm64-v8a or x86_64 audio JARs from
[media-kit v1.1.9](https://github.com/media-kit/libmpv-android-audio-build/releases/tag/v1.1.9).
Only libmpv.so is extracted. Set ANDROID_HOME to an SDK with Android 35
and build tools 35.0.0, then run the following with Python 3 available.

```sh
bash mobile/native/android/build-debug.sh
```

The local candidate is artifacts/mobile-android/neisora-arm64-debug.apk.
The debug key stays in the ignored output directory unless NEISORA_DEBUG_KEY
selects another private debug keystore. Keep that key to install updates.
Do not use production signing keys. No artifacts are published by CI.

For emulator testing add the x86_64-linux-android Rust target and set
ANDROID_ABI=x86_64. This variant enables run-as. Use an empty disposable
Android 15 AVD called neisora, serial emulator-5586 on ADB server port 5049.
Run `python3 mobile/native/tests/android-smoke.py` after boot. The test
refuses an existing package and creates silent WAVs only in the emulator.

## iPhone

On macOS with Xcode and the aarch64-apple-ios Rust target, run
`bash mobile/native/ios/build-unsigned.sh`. The build uses the iPhoneOS
SDK and the SHA-256 pinned audio XCFrameworks from
[media-kit Darwin v0.7.5](https://github.com/media-kit/libmpv-darwin-build/releases/tag/v0.7.5).
The output is an unsigned development bundle under artifacts/mobile-ios.
Device provisioning and signing are separate steps.

Both platforms need the corresponding-source inventory and dependency
notices before distribution. These development builds are for private tests.

## Host integration

Run the backend once per process on a dedicated thread. Only the trusted
native host may dispatch JSON. Keep remote login pages isolated. Copy every
event before returning and handle playback generations as decimal strings.
Use catalog keys from the backend for playback. Never send a stream URL.
The host must keep its service alive across UI recreation and stop dispatch
before returning from the serve callback. A new process is needed to restart
the backend after shutdown.

The native UIs copy selected files into private Music storage and leave the
originals intact. Imports are limited to 100 files per batch, 512 MiB each.
To import timed lyrics, select the audio file and a UTF-8 .lrc with the
same stem in one batch. The sidecar limit is 512 KiB. Tap a timed line to
seek or use the half-second adjustment controls. Plain text stays untimed.
Long-press a song to enqueue it, or an upcoming row to move or remove it.
The native queue owner checks the displayed generation before editing.
The mobile command list deliberately excludes desktop login helpers. Mobile
sign-in is not implemented. Device audio, interruption handling, background
playback and real provider responses still need physical-device testing.

## Account integration gap

The current development priority is the signed-out mobile player. Account
integration is deferred by maintainer choice. Local playback, import, queue,
lyrics, system media controls and signed-out catalog browsing remain in scope.
OAuth configuration is not a prerequisite for developing or testing these
features. Authenticated library and recommendation parity remain future work.

The shared Api currently authenticates with a YouTube cookie session through
save_cookies_if_current and SAPISIDHASH headers. It has no OAuth access-token
adapter. A Google Sign-In token cannot be passed to the existing cookie store.
The desktop login helper is a separate executable and is not launched by the
mobile command adapter.

Google's OAuth policy prohibits authorization in developer-controlled embedded
user agents. A mobile OAuth implementation must use the supported external
authorization flow and a separately verified API adapter. Account credentials
and API compatibility must be established before marking mobile sign-in ready.
See [Google OAuth policies](https://developers.google.com/identity/protocols/oauth2/policies)
and [installed-app authorization](https://developers.google.com/identity/protocols/oauth2/native-app).

The Android 15 x86_64 emulator run used an empty AVD and silent WAVs.
It covered clean installation, JNI initialization, the two player swipes,
seek, next, natural EOF, background pause/resume, the Android document
picker and paused session restoration. A signed-out search returned catalog
metadata. The expanded run also covered LRC import, timing adjustment,
line seeking, manual duplicates, queue movement and undo.
Stopping the playback service removed its MediaSession and active Android
audio configuration while retaining the track and paused position. The
smoke test includes this check and verifies that the app process survives.
No online track was played. ARM64 package verification checks
the signature, alignment and libraries only. iOS compilation and runtime
behavior remain unverified.
