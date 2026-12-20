//! Runtime theme selection for Rigel and Bellatrix.

use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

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
    pub fn rgb_hex(&self, value: &str) -> (u8, u8, u8) {
        self.rgb(value)
    }
    pub fn is_light(&self) -> bool {
        let (r, g, b) = self.bg_rgb();
        0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32 > 128.0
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

pub fn ant_light() -> Palette {
    palette(
        "#eeeeee", "#f8f8f8", "#e7e7ea", "#cccccc", "#31363d", "#4a505a", "#6b7280", "#8b919c",
        "#e83e59", "#ff8a9a", "#ffffff", "#f7d7dd", "#9b59b6", "#13b1d5", "#d81b46",
    )
}

pub fn sweet() -> Palette {
    palette(
        "#161925", "#1b1e2b", "#1f2333", "#2d3345", "#c3c7d1", "#aab0bd", "#8b91a1", "#70768a",
        "#00d3a7", "#7be8d0", "#06231d", "#1d3a37", "#7b7bbd", "#7cb7ff", "#ed254e",
    )
}

pub fn mocha_blue() -> Palette {
    palette(
        "#1e1e2e", "#181825", "#313244", "#45475a", "#cdd6f4", "#a6adc8", "#a6adc8", "#6c7086",
        "#89b4fa", "#b4befe", "#11111b", "#313244", "#cba6f7", "#89b4fa", "#f38ba8",
    )
}

static CURRENT: OnceLock<RwLock<&'static Palette>> = OnceLock::new();

fn cell() -> &'static RwLock<&'static Palette> {
    CURRENT.get_or_init(|| RwLock::new(Box::leak(Box::new(load()))))
}

pub fn current() -> &'static Palette {
    *cell().read().unwrap()
}

pub fn current_name() -> String {
    if let Ok(value) = std::env::var("SIRIUS_AUDIO_THEME") {
        let value = value.trim().to_lowercase();
        if value == "ant"
            || value == "dark"
            || value == "ant-light"
            || value == "ant_light"
            || value == "light"
            || value == "sweet"
            || value == "mocha-blue"
            || value == "mocha_blue"
        {
            return value.replace('_', "-");
        }
        if !value.is_empty() {
            return "custom".into();
        }
    }
    if config_path().exists() {
        "custom".into()
    } else {
        "ant".into()
    }
}

pub fn set_theme(spec: &str) -> bool {
    let Some(next) = select(spec) else {
        return false;
    };
    *cell().write().unwrap() = Box::leak(Box::new(next));
    true
}

pub fn save_builtin(spec: &str) -> bool {
    let palette = match spec {
        "ant" | "dark" => ant(),
        "ant-light" | "light" => ant_light(),
        "sweet" => sweet(),
        "mocha-blue" | "mocha_blue" | "mocha" => mocha_blue(),
        _ => return false,
    };
    let value = serde_json::json!({
        "bg": palette.bg, "base": palette.base, "panel": palette.panel, "border": palette.border,
        "text": palette.text, "text_soft": palette.text_soft, "muted": palette.muted,
        "muted_dim": palette.muted_dim, "accent": palette.accent, "accent_light": palette.accent_light,
        "accent_fg": palette.accent_fg, "accent_tint": palette.accent_tint,
        "purple": palette.purple, "blue": palette.blue, "danger": palette.danger,
    });
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(
        path,
        serde_json::to_string_pretty(&value).unwrap_or_default(),
    )
    .is_ok()
}

pub fn save_custom_file(path: &std::path::Path) -> bool {
    let Some(palette) = load_file(path) else {
        return false;
    };
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let target = config_path();
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&target, bytes).is_err() {
        return false;
    }
    *cell().write().unwrap() = Box::leak(Box::new(palette));
    true
}

fn select(spec: &str) -> Option<Palette> {
    let spec = spec.trim();
    if spec.eq_ignore_ascii_case("ant") || spec.eq_ignore_ascii_case("dark") {
        return Some(ant());
    }
    if spec.eq_ignore_ascii_case("ant-light")
        || spec.eq_ignore_ascii_case("ant_light")
        || spec.eq_ignore_ascii_case("light")
    {
        return Some(ant_light());
    }
    if spec.eq_ignore_ascii_case("sweet") {
        return Some(sweet());
    }
    if spec.eq_ignore_ascii_case("mocha-blue")
        || spec.eq_ignore_ascii_case("mocha_blue")
        || spec.eq_ignore_ascii_case("mocha")
    {
        return Some(mocha_blue());
    }
    if spec.eq_ignore_ascii_case("custom") {
        return load_file(&config_path());
    }
    if spec.is_empty() {
        return None;
    }
    load_file(&PathBuf::from(spec))
}

fn load() -> Palette {
    if let Ok(value) = std::env::var("SIRIUS_AUDIO_THEME") {
        if let Some(palette) = select(value.trim()) {
            return palette;
        }
    }
    load_file(&config_path()).unwrap_or_else(ant)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mocha_blue_is_a_builtin_theme() {
        let palette = select("mocha-blue").unwrap();
        assert_eq!(palette.bg, "#1e1e2e");
        assert_eq!(palette.panel, "#313244");
        assert_eq!(palette.accent, "#89b4fa");
    }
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
