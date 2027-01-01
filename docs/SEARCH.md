# Catalog search and navigation

`app-core::search` sends one WEB_REMIX search request for the selected category.
The unfiltered response keeps YouTube Music's ordering; it is not supplemented
with another independently ranked songs response. Artwork matching and the
playlist track picker explicitly request Songs instead of the mixed catalog. The user's Music context,
locale and account are owned by `Api`, as for browse. Spelling correction remains
with the provider. Personal ranking can differ between clients/accounts.

Filters: All, Songs, Albums, Artists, Playlists. Reference for provider filter
parameters and ID prefixes:
[ytmusicapi search parser](https://github.com/sigma67/ytmusicapi/blob/main/ytmusicapi/parsers/search.py).
This is a protocol reference, not a runtime dependency.

Search cursors carry their query and filter and always return to `search`, never
`browse`. Navigation and pagination remain tied to the account and page request.
The parser supports grouped shelves, ranked item sections, search cards and
bare continuation rows. Album/artist types can be inferred from **browse** IDs
when pageType is missing; a video ID beginning with UC is still a song.

Visible text credits retain bounded names and provider browse IDs. Menus and
account avatars are not credit sources. These IDs survive sanitized history and
queue checkpoints; arbitrary endpoints/session context do not. Clicking a title
opens a read-only track page with available album/artist links. It never replaces
the queue or reports listening. Missing artist endpoints lead to artist search
rather than choosing an ambiguous namesake automatically.

The settings ban picker has a separate bounded catalog (40 results per query),
request generation and account owner. It does not navigate the main feed. Adding
a ban resolves an owned catalog key in Rust, without accepting UI metadata.
Native presentation rejects old picker generations. Leaving settings cancels
its query; account reset clears both catalog and presentation.

New artist bans use channel identity. Namesake artists with different known IDs
stay separate. Name matching remains available for legacy bans and tracks whose
provider credits contain no IDs. Track/version matching is preserved.

## Checks

- Unit fixtures: provider ordering, catalog-only tab, missing pageType, credit
  extraction, search continuations, ID-prefix collision, command validation,
  artist identity, persistence and adding bans without starting playback.
- `python3 tools/qt-catalog-check.py target/debug/neisora-qt`: isolated QML
  controls, stale-result rejection, narrow layout, panel exit/reversal and
  reduced motion. Requires the `neisora-qt/ui-fixtures` development feature.
- Optional live **metadata-only** check, anonymous disposable profile:
  `cargo test --manifest-path src-tauri/Cargo.toml -p neisora-core public_catalog_filters_and_browse_targets -- --ignored --nocapture`.
  It requests search/browse metadata only and never downloads audio.

Public metadata checks do not prove parity for a signed-in user's personalized
search. Verify that interactively with the user's own normal application session.
