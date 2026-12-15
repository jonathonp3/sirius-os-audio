//! Runtime theme selection for Rigel and Bellatrix.

use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone)]
pub struct Palette {
    pub bg: String,
    pub base: String,
    pub panel: String,
    pub border: String,
    pub text: String,
    pub text_soft: String,
    pub muted: String,
    pub muted_dim: String,
    pub accent: String,
    pub accent_light: String,
    pub accent_fg: String,
    pub accent_tint: String,
    pub purple: String,
    pub blue: String,
    pub danger: String,
}

impl Palette {
    fn rgb(&self, value: &str) -> (u8, u8, u8) {
        let value = value.trim_start_matches('#');
        if value.len() != 6 {
            return (128, 128, 128);
        }
        let channel =
            |start: usize| u8::from_str_radix(&value[start..start + 2], 16).unwrap_or(128);
        (channel(0), channel(2), channel(4))
    }

    pub fn bg_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.bg)
    }
    pub fn base_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.base)
    }
    pub fn panel_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.panel)
    }
    pub fn text_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.text)
    }
    pub fn muted_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.muted)
    }
    pub fn muted_dim_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.muted_dim)
    }
    pub fn accent_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.accent)
    }
    pub fn accent_light_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.accent_light)
    }
    pub fn accent_fg_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.accent_fg)
    }
    pub fn accent_tint_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.accent_tint)
    }
    pub fn danger_rgb(&self) -> (u8, u8, u8) {
        self.rgb(&self.danger)
    }
}

#[allow(clippy::too_many_arguments)]
fn palette(
    bg: &str,
    base: &str,
    panel: &str,
    border: &str,
    text: &str,
    text_soft: &str,
    muted: &str,
    muted_dim: &str,
    accent: &str,
    accent_light: &str,
    accent_fg: &str,
    accent_tint: &str,
    purple: &str,
    blue: &str,
    danger: &str,
) -> Palette {
    Palette {
        bg: bg.into(),
        base: base.into(),
        panel: panel.into(),
        border: border.into(),
        text: text.into(),
        text_soft: text_soft.into(),
        muted: muted.into(),
        muted_dim: muted_dim.into(),
        accent: accent.into(),
        accent_light: accent_light.into(),
        accent_fg: accent_fg.into(),
        accent_tint: accent_tint.into(),
        purple: purple.into(),
        blue: blue.into(),
        danger: danger.into(),
    }
}

pub fn ant() -> Palette {
    palette(
        "#1e282c", "#222e32", "#273338", "#344248", "#c3c7d1", "#aeb5bd", "#8b99a0", "#6f7d84",
        "#76a7a7", "#a7d0c9", "#0f1e20", "#233b3b", "#9b59b6", "#13b1d5", "#ff044a",
    )
}

pub fn sweet() -> Palette {
    palette(
        "#161925", "#1b1e2b", "#1f2333", "#2d3345", "#c3c7d1", "#aab0bd", "#8b91a1", "#70768a",
        "#00d3a7", "#7be8d0", "#06231d", "#1d3a37", "#7b7bbd", "#7cb7ff", "#ed254e",
    )
}

pub fn current() -> &'static Palette {
    static CURRENT: OnceLock<Palette> = OnceLock::new();
    CURRENT.get_or_init(load)
}

fn load() -> Palette {
    if let Ok(value) = std::env::var("SIRIUS_AUDIO_THEME") {
        let value = value.trim();
        if value.eq_ignore_ascii_case("ant") {
            return ant();
        }
        if value.eq_ignore_ascii_case("sweet") {
            return sweet();
        }
        if let Some(palette) = load_file(&PathBuf::from(value)) {
            return palette;
        }
    }
    if let Some(palette) = load_file(&config_path()) {
        return palette;
    }
    ant()
}

fn config_path() -> PathBuf {
    if let Ok(config) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(config).join("sirius-audio/theme.json");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config/sirius-audio/theme.json");
    }
    PathBuf::from("theme.json")
}

fn load_file(path: &std::path::Path) -> Option<Palette> {
    let bytes = std::fs::read(path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let base = ant();
    let get = |key: &str, fallback: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or(fallback)
            .to_string()
    };
    Some(Palette {
        bg: get("bg", &base.bg),
        base: get("base", &base.base),
        panel: get("panel", &base.panel),
        border: get("border", &base.border),
        text: get("text", &base.text),
        text_soft: get("text_soft", &base.text_soft),
        muted: get("muted", &base.muted),
        muted_dim: get("muted_dim", &base.muted_dim),
        accent: get("accent", &base.accent),
        accent_light: get("accent_light", &base.accent_light),
        accent_fg: get("accent_fg", &base.accent_fg),
        accent_tint: get("accent_tint", &base.accent_tint),
        purple: get("purple", &base.purple),
        blue: get("blue", &base.blue),
        danger: get("danger", &base.danger),
    })
}
