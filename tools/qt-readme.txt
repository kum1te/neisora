neisora 2.1.0-alpha.8
Close the old player before upgrading. Keep your existing profile.
Закройте старый плеер перед обновлением. Сохраните прежний профиль.

Windows x64 — run neisora.exe after extracting the ZIP. Sign-in requires Edge WebView2.
macOS 15+ Apple Silicon — drag neisora.app to Applications. This build is not notarized.
Linux x64 (glibc 2.35+) — extract and run ./neisora or make the AppImage executable.
Audio requires ALSA and libpulse. Sign-in uses WebKitGTK 4.1 or a bundled fallback
that requires user namespaces and OverlayFS.

Windows 10/11 x64 — setup.exe или neisora.exe. Для входа нужен Microsoft Edge WebView2.
macOS 15+ Apple Silicon — скопируйте neisora.app из DMG в Applications. Сборка без нотариального заверения.
Linux x64 (glibc 2.35+) — ./neisora
Для AppImage дайте файлу право на запуск. Нужны ALSA и libpulse.
Для входа используется системный WebKitGTK 4.1, если он установлен.
Встроенному варианту нужны пользовательские пространства имён и OverlayFS.

Source and licensing
neisora GPL-3.0-only — see BUILD.txt and licenses/
Qt 6.10.3 — https://download.qt.io/archive/qt/6.10/6.10.3/
mpv — https://github.com/mpv-player/mpv
Windows libmpv — https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210
Vulkan Loader — https://github.com/KhronosGroup/Vulkan-Loader
macOS dependencies — https://formulae.brew.sh/formula/mpv


Updates / Обновления
Checks can run automatically. Download and installation require clicking Update.
You can postpone, skip a release or disable notifications in Settings.
Проверки могут выполняться автоматически. Скачивание и установка — по кнопке.
В настройках можно отложить обновление, пропустить версию и отключить уведомления.
