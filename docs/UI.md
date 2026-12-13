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
| Rigel now playing, desktop ≥ 900 px wide | 240 | 280 | 320 |
| Rigel now playing, narrow < 900 px | 180 | 200 | 240 |
| Rigel queue row thumbnail | 40 | 44 | 48 |
| Bellatrix now playing side panel | 220 | 260 | 300 |
| Bellatrix album header | 220 | 260 | 300 |
| Bellatrix album grid tile | 160 | 180 | 200 |
| Bellatrix table thumbnail | 40 | 44 | 48 |
| Bellatrix visualizer side art (optional) | 160 | 200 | 240 |

Rules:

- The now-playing image may occupy at most **35% of the window width**. At
  1280 px that is 448 px, so the 320 px cap applies; at 800 px the narrow
  layout applies and the image is ≤ 240 px.
- The minimum wins over the 35% rule only if it still leaves room for the
  transport controls; if it cannot, switch to the narrow layout.
- Table and queue rows use small thumbnails **only** in rows. Never use a row
  thumbnail as the main now-playing image.
- Do not scale art up beyond its source resolution. If a 300 px cover targets a
  320 px box, render 300 px centered on the surface; do not blur or stretch it.

## Responsive layout

Breakpoints are guidance, not a framework requirement:

- **≥ 1200 px**: Bellatrix three columns (sidebar, content, now playing);
  album tiles 180 px.
- **900–1199 px**: two columns; now-playing panel may collapse to a header.
- **< 900 px**: Rigel stacks art above controls; Bellatrix moves now playing to
  the top; art 180–220 px. Do not shrink below 160 px in a primary view.
- Minimum window: 720×520 for Rigel; 900×600 for Bellatrix.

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

- Deterministic from album/artist name: two-tone color pair and initials, or a
  simple geometric mark.
- Same dimensions as real art, so the grid and now-playing layout stay stable.
- Alt/accessibility label: `Album art for <album> by <artist>`; fallback label
  says `No album art`.
- Never use a generic 48 px music-note icon in a primary art slot.

## GTK (Rigel)

- Use `GtkPicture` with `content-fit = Cover` inside a square box with
  `set_size_request`.
- Set `can_shrink = false` for the primary art; let the window's minimum size
  respect it.
- Apply CSS classes for the rounded corners and neutral surface; do not clip
  the source in a way that hides a large part of the cover.
- Use `GdkTexture` at pixel size `logical * scale_factor`; do not pre-scale to
  1×.
- The queue drawer uses a separate 40–48 px thumbnail renderer.

## egui (Bellatrix)

- Request a square texture; crop with a UV rect for non-square sources instead
  of stretching.
- Use `Image::fit_to_exact_size` only after preserving aspect ratio, or
  `max_size`; compute a centered square UV crop.
- Set `TextureOptions::LINEAR`; mipmaps are optional but preferred for grids.
- The album grid is a responsive wrap; tile art is 160–200 px, with title and
  artist below, not overlaid.
- Now-playing panel is a fixed-width side panel with a 220–300 px image.

## Acceptance checks

Manual, outside the agent sandbox:

1. At 1280×800 and 1920×1080, measure Rigel and Bellatrix now-playing art:
   at least 240 px (Rigel desktop) / 220 px (Bellatrix).
2. Album grid tiles are at least 160 px.
3. Load a non-square cover: it is center-cropped, not stretched.
4. Load a 300 px cover into a 320 px slot: it is not blurry or enlarged.
5. Delete the cover: the generated fallback is the same size and the layout
   does not move.
6. Switch scale factor 1× → 2×: art stays sharp, not pixelated.
7. A long album title does not overlap the art or push controls off-screen.

## Tag editing dialog

Bellatrix owns tag editing; Rigel shows tags read-only and can deep-link to
Bellatrix.

- Multi-select from the library table; the dialog header says
  `Edit N tracks`.
- Text fields: title, artist, album, album artist, track no, disc no, year,
  genre.
- Mixed values are shown as a distinct `Mixed` state, not as blank and not as
  the first track's value. Typing sets the value for all selected tracks;
  "Clear" explicitly removes it.
- The dialog sends only fields the user changed. Untouched fields are omitted.
- Front-cover preview is 160–200 px. Replace/remove actions show the new image
  before applying; invalid or >20 MB images are rejected with a reason.
- Apply runs off the UI thread with a progress indicator. Per-track failures
  are listed with the file and reason; successful tracks refresh immediately.
- No automatic file renaming or folder movement from the dialog.
- Keyboard: Escape cancels, Enter applies when the form is valid; every field
  has a visible label, not just a placeholder.

## Non-goals

No full-window art backgrounds, parallax, animated covers, video covers, or
per-track unique art for every track on a compilation. Album-level art is the
unit. Tag editing does not rename or reorganize files, fetch online metadata,
edit lyrics, apply tag presets, or undo past edits.

No full-window art backgrounds, parallax, animated covers, video covers, or
per-track unique art for every track on a compilation. Album-level art is the
unit.
