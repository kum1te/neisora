# Bundled EJS prototype assets

These minified solver bundles come from the `yt-dlp/ejs` 0.8.0 release, tag
commit `4fb477f4af56880cfd324c48bd4294a2d2294e50`. They are generated with the
release's frozen `pnpm-lock.yaml`; rebuild instructions are in the upstream
`hatch_build.py` and `build.mjs` files.

| File | SHA3-512 | Size |
| --- | --- | ---: |
| `yt.solver.core.min.js` | `ee5b307d07f55e91e4723edf5ac205cc877a474187849d757dc1322e38427b157a9d706d510c1723d3670f98e5a3f8cbcde77874a80406bd7204bc9fea30f283` | 6,945 bytes |
| `yt.solver.lib.min.js` | `8420c259ad16e99ce004e4651ac1bcabb53b4457bf5668a97a9359be9a998a789fee8ab124ee17f91a2ea8fd84e0f2b2fc8eabcaf0b16a186ba734cf422ad053` | 151,561 bytes |

The core bundle identifies itself as Unlicense. The parser/generator bundle
embeds `meriyah` 6.1.4 (ISC) and `astring` 1.9.0 (MIT); their notices are retained
inside `yt.solver.lib.min.js`. The upstream project license is copied beside its
source assets in the `yt-dlp/ejs` distribution, not reproduced by this prototype.

This pinned bundle is for a compatibility experiment. Refresh it with the version
pinned by the target yt-dlp release, verify upstream hashes, and review all new
third-party notices before using it in the application.
