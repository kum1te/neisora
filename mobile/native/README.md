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

The link test uses the SHA-256 pinned arm64-v8a audio JAR from
[media-kit v1.1.9](https://github.com/media-kit/libmpv-android-audio-build/releases/tag/v1.1.9).
The test extracts only libmpv.so into temporary storage. Do not ship the
test output. Packaging still needs a corresponding-source inventory and
notices for all linked binaries.

The macOS CI job targets aarch64-apple-ios with the iPhoneOS SDK and checks
the Rust archive symbol. It does not link an iOS mpv framework.

## Host integration

Run the backend once per process on a dedicated thread. Only the trusted
native host may dispatch JSON. Keep remote login pages isolated. Copy every
event before returning and handle playback generations as decimal strings.
Use catalog keys from the backend for playback. Never send a stream URL.
The host must keep its service alive across UI recreation and stop dispatch
before returning from the serve callback. A new process is needed to restart
the backend after shutdown.

Device UI integration, mobile file import, sign-in, background services,
audio interruptions and physical audio output still require platform testing.
