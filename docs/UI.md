# UI and album art rules

The library is a visual product, not a spreadsheet with a decorative square.
Rhythmbox's tiny fixed thumbnail is the reference failure: art must be large
enough to identify an album at a glance without dominating the window.

## Principles

- Art is a layout element with **minimum and maximum bounds**, not an icon.
- Big enough to recognize; never so big that transport controls or the library
  table lose their place.
- Square, cover-cropped, never stretched.
- Same-size placeholder/fallback, so loading or missing art never reflows the
  page.
- Title and artist live outside the art; do not bake text onto busy covers.

## Size contract

Logical pixels at scale factor 1. Multiply by `scale_factor` for the actual
texture.

| Surface | Min | Target | Max |
| --- | ---: | ---: | ---: |
| Rigel now playing | 280 | 280 | 280 |
| Rigel queue row thumbnail | 40 | 44 | 48 |
| Bellatrix compact player-bar cover | 64 | 80 | 80 |
| Bellatrix table/queue/playlist thumbnail | 40 | 40 | 48 |
| Bellatrix visualizer panel | 56 | 64 | 80 |

Rules:

- Rigel’s now-playing art is fixed at **280×280 logical pixels** and does not
  change with the window size. Center-crop the source cover to a square and
  scale it to fill that slot.
- Source resolution must not affect layout. Keep the original cached cover and
  normalize the display copy only.
- The now-playing block stays constrained to the cover width. Long titles
  ellipsize instead of widening the left column.
- Table and queue rows use small thumbnails **only** in rows. Never use a row
  thumbnail as the main now-playing image.

## Track table

- Rigel’s track list uses **Title, Genre, Artist, Album, Time** columns plus a
  Like column.
- Bellatrix uses the same table in Library, Playlist and Queue, with
  **Title, Genre, Artist, Album, Year, Time**, the 40px artwork thumbnail and a
  Like star.
- Every metadata header sorts when clicked; clicking again reverses the order.
  Album sorting groups by album, then disc and track number.
- Sorting Rigel’s **Up next** reorders the actual queue so playback follows the
  visible rows. The library keeps its own sort state and does not reorder the
  queue when you switch between the two views. Sorting Bellatrix’s Playlist or
  Queue table reorders that stored order; Library sorting only affects the
  view.
- Bellatrix’s pinned **Liked Songs** smart view and Rigel’s Liked Songs smart
  playlist use the same table/filter and show only persistently liked tracks.
- Track cells use the GNOME system font at 11pt with normal weight, matching
  Rhythmbox’s readable list typography. Do not apply the larger now-playing
  title sizes or bold weights to table rows.
- Rigel’s Title and Album expand to use the available full-screen width; Genre,
  Artist and Time stay compact. All of Rigel’s columns are resizable.
- Bellatrix’s Title expands to fill the available width. The compact metadata
  columns use shared fixed widths so headers and rows stay aligned with the
  artwork and optional checkbox columns.

## Responsive layout

Breakpoints are guidance, not a framework requirement:

- **≥ 1200 px**: Bellatrix uses a 250px sidebar plus the library/playlist
  content and a compact bottom player bar; there is no now-playing side panel.
- **900–1199 px**: Bellatrix keeps the sidebar and content; table columns
  compress and the library title column ellipsizes.
- **< 840 px**: Rigel hides the queue and centers the now-playing block. The
  volume row hides below 700 px.
- Rigel’s transport dock stays compact (about 60 px) instead of scaling with
  the cover.
- Minimum window: 520×520 for Rigel; 1060×680 for Bellatrix.

Do not full-bleed album art as a background. Do not animate it. A blurred
backdrop is allowed only at low opacity and must not reduce text contrast.

## Source and caching

Priority:

1. Embedded front cover (`lofty` picture type 3).
2. `cover.*`, `folder.*`, `front.*`, `album.*` in the track folder,
   case-insensitive, common image extensions.
3. Generated fallback.

Cache:

- Hash the source bytes; store decoded art under
  `~/.local/share/sirius-os-audio/art/<hash>.<ext>`.
- Cache UI textures by `(art_hash, logical_size, scale_factor)`.
- Decode/resize once, not per frame. Keep a bounded texture cache (for example
  128 entries) and evict least-recently-used.
- Album grids share one texture per album, not one per track.

## Fallback

- A neutral art-sized placeholder when no cover exists.
- Same dimensions as real art, so the row and player-bar layout stay stable.
- Never use a generic 48 px music-note icon in a primary art slot.

## GTK (Rigel)

- Use a `GtkImage` with `pixel_size = 280` displaying a center-cropped square
  source; normalize the source resolution before display.
- Keep the now-playing frame fixed at 280×280; do not make the primary cover
  responsive.
- Apply CSS classes for the rounded corners and neutral surface; do not clip
  the source in a way that hides a large part of the cover.
- Use `GdkTexture` at pixel size `logical * scale_factor`; do not pre-scale the
  cached cover to 1×.
- The queue drawer uses a separate 40–48 px thumbnail renderer.

## GTK (Bellatrix)

- Use `GtkPicture` with `content-fit = Cover` for row thumbnails and the compact
  player-bar cover.
- Row thumbnails are 40×40 and the player-bar cover is 80×80. Keep both
  shrinkable so an original 500px cover does not force row or bar growth.
- The player bar stays at its original 85px height including padding/border;
  the 80px cover fits by reducing vertical padding. Player artwork must be
  scaled before display so a large cover cannot stretch the bar.
- Center the play button so its accent background never stretches into a
  vertical bar alongside the track info.
- Use cached artwork keyed by art ID and reuse one path across tracks sharing a
  cover.
- There is no album grid and no now-playing side panel in the GTK release.
- The visualizer is a 64px-high drawing area in the sidebar; bars use the
  system accent color and redraw from `visualizer.bands` events. Bars are
  peak-normalized per frame with a square-root curve so quiet bands stay
  visible.
## Acceptance checks

Manual, outside the agent sandbox:

1. At 1280×800, 1920×1080, and the 520×520 minimum, Rigel's now-playing art is
   exactly 280 logical pixels; Bellatrix's compact player-bar cover is 80 px
   inside the original 85px bar.
2. Bellatrix row thumbnails are 40 px; there is no album grid in the GTK app.
3. Load a non-square cover: it is center-cropped, not stretched.
4. Load 150 px, 300 px, and 1000 px covers: all fill the same 280 px square
   with center-cropping and no layout shift.
5. Delete the cover: the neutral placeholder stays the same size and the
   layout does not move.
6. Switch scale factor 1× → 2×: art stays sharp, not pixelated.
7. A long album title ellipsizes and does not widen the now-playing column or
   push controls off-screen.

## Tag editing dialog

Bellatrix owns tag editing; Rigel shows tags read-only and can deep-link to
Bellatrix.

- Multi-select from the library table; the dialog header says
  `Edit N tracks`.
- Text fields: title, artist, album, album artist, track no, disc no, year,
  genre.
- Mixed values are shown as a distinct `Mixed — unchanged` state, not as the
  first track's value. Typing sets that field for every selected track;
  clearing a non-mixed field removes its value. Mixed fields stay unchanged
  until edited.
- The dialog sends only fields the user changed. Untouched fields are omitted.
- Front-cover controls are Choose / Remove / Keep with a short current-state
  label.
- Apply sends only edited fields. Per-track failures are reported in the
  dialog; successful edits refresh the library immediately.
- No automatic file renaming or folder movement from the dialog.
- Every field has a visible label, not just a placeholder.

## Non-goals

No full-window art backgrounds, parallax, animated covers, video covers, or
per-track unique art for every track on a compilation. Album-level art is the
unit. Tag editing does not rename or reorganize files, fetch online metadata,
edit lyrics, apply tag presets, or undo past edits.

No full-window art backgrounds, parallax, animated covers, video covers, or
per-track unique art for every track on a compilation. Album-level art is the
unit.
