# Custom themes

Sirius Audio ships five built-in themes:

- `ant` — dark slate surfaces and sage accent
- `ant-light` — light surfaces and red accent
- `sweet` — navy surfaces and teal accent
- `mocha-blue` — Mocha Blue dark surfaces and blue accent

Both Rigel and Bellatrix read the theme when they start.

## GTK CSS is not used

Rigel and Bellatrix build their interface colors from the palette format in
this document. They do not read GTK `gtk.css` files such as
`mocha-blue/gtk-4.0/gtk.css`. Use the built-in `Mocha Blue` theme or select
`themes/mocha-blue.json` with **Choose custom theme file…**.

## Use a built-in theme

```bash
SIRIUS_AUDIO_THEME=sweet cargo run -p rigel
SIRIUS_AUDIO_THEME=sweet cargo run -p bellatrix
```

For the AppImage, set the variable in your desktop launcher or run:

```bash
SIRIUS_AUDIO_THEME=sweet ./Rigel-0.1.37.AppImage
```

## Create a custom theme

Create this file:

```text
~/.config/sirius-audio/theme.json
```

Every key is optional; omitted keys inherit the Ant defaults. Example:

```json
{
  "bg": "#1e282c",
  "base": "#222e32",
  "panel": "#273338",
  "border": "#344248",
  "text": "#c3c7d1",
  "text_soft": "#aeb5bd",
  "muted": "#8b99a0",
  "muted_dim": "#6f7d84",
  "accent": "#76a7a7",
  "accent_light": "#a7d0c9",
  "accent_fg": "#0f1e20",
  "accent_tint": "#233b3b",
  "purple": "#9b59b6",
  "blue": "#13b1d5",
  "danger": "#ff044a"
}
```

Then restart Rigel and Bellatrix. No rebuild is needed.

## Choose a custom theme file in Settings

In either app, open **Settings** and click **Choose custom theme file…**.
Select a JSON palette file. The file is validated, copied to
`~/.config/sirius-audio/theme.json`, and applied immediately; both Rigel and
Bellatrix use the same saved palette. The **Custom** entry in the theme
dropdown selects it on later launches.

You can also point to a theme file explicitly:

```bash
SIRIUS_AUDIO_THEME=~/my-theme.json ./Rigel-0.1.37.AppImage
```

`SIRIUS_AUDIO_THEME` accepts `ant`, `sweet`, or a path to a JSON file. The config
file is checked when the environment variable is not set.

## Color roles

| Key | Used for |
| --- | --- |
| `bg` | Main window surface |
| `base` | Deepest controls and inputs |
| `panel` | Secondary surfaces and sidebar |
| `border` | Dividers and outlines |
| `text` | Primary text |
| `text_soft` | Secondary text |
| `muted` | Labels and metadata |
| `muted_dim` | Disabled/faint text |
| `accent` | Selection, progress, play button |
| `accent_light` | Selected text and highlights |
| `accent_fg` | Text on the accent color |
| `accent_tint` | Subtle selected-row fill |
| `purple` | Secondary accent |
| `blue` | Links/info accent |
| `danger` | Errors and destructive actions |

Use six-digit hex colors. Run both apps after editing the file to verify contrast
and readability.
