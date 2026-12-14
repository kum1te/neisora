# neisora 2.0.1

- The Linux sign-in window checks for a blank viewport twice over three seconds. Navigation cancels pending checks. A manual restart remains available after the single automatic retry.
- The window distinguishes loading errors from WebKit crashes. Restart opens the original sign-in page with software rendering.
- Firefox messages now distinguish a busy store from errors opening or reading it.
- The AppImage keeps the two xkbcommon libraries together for X11 and XWayland.
- No changes to playback or Windows and macOS sign-in.

[2.0.0](CHANGELOG-2.0.0.md)
