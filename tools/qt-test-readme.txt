neisora 2.0 · test build / тестовая сборка
Extract the entire archive first. Распакуйте архив целиком.

Windows 10/11 x64 — setup.exe или neisora-qt.exe. Для входа нужен Microsoft Edge WebView2.
macOS 15+ Apple Silicon — скопируйте neisora.app из DMG в Applications. Тестовая сборка без нотариального заверения.
Linux x64 (glibc 2.35+, тестовая сборка) — ./neisora
Для AppImage дайте файлу право на запуск. Нужны ALSA и libpulse.
Для входа используется системный WebKitGTK 4.1, если он установлен.
Встроенному варианту нужны пользовательские пространства имён и OverlayFS.
Профиль neisora-qt-preview сохраняется в каталоге настроек пользователя.
Номер RC11 внутри программы пока сохранён. Код сборки смотрите в BUILD.txt.

Проверьте поиск, воспроизведение, перемотку, смену трека, тексты, очередь,
громкость, сворачивание, закрытие и повторный запуск. В отчёте укажите
ОС, код сборки, шаги, ожидаемый и фактический результат. Не отправляйте
данные профиля, cookies, ссылки на поток или необработанные логи.

Test on a separate OS account for a clean profile. Report OS, build ID,
steps and observed behavior. Keep credentials, stream URLs and logs private.

Source and licensing
neisora GPL-3.0-only — see BUILD.txt and licenses/
Qt 6.10.3 — https://download.qt.io/archive/qt/6.10/6.10.3/
mpv — https://github.com/mpv-player/mpv
Windows libmpv — https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210
Vulkan Loader — https://github.com/KhronosGroup/Vulkan-Loader
macOS dependencies — https://formulae.brew.sh/formula/mpv
