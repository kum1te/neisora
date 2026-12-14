# Windows installer artwork

Inno Setup uses the committed 24-bit `sidebar.bmp` (328 × 628) on its welcome/finish
pages and `header.bmp` (300 × 114) on the other pages. These are twice the logical
Inno Setup dimensions for sharper display scaling. The source is
`tools/prepare-installer-artwork.py`, using the existing application icon.
To regenerate on Linux, install Pillow, fontconfig and Noto Sans, then run:

```sh
python3 tools/prepare-installer-artwork.py
```

Normal builds use the committed images. The [Inno Setup script](../../tools/qt-setup.iss)
defines the welcome and finish pages in English and Russian. Windows selects the
language automatically. The Windows job tests installation, upgrade and removal.

Keep generated preview executables and screenshots in ignored `artifacts/`.
