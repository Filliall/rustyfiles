//! Linux desktop accent color and dark-mode detection (KDE kdeglobals + GNOME gsettings).

use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccentPalette {
    pub shades: [u32; 7],
}

impl AccentPalette {
    pub fn light2(&self) -> u32 {
        self.shades[1]
    }
    pub fn dark1(&self) -> u32 {
        self.shades[4]
    }
    pub fn base(&self) -> u32 {
        self.shades[3]
    }
}

pub fn parse_palette(raw: &[u8]) -> Option<AccentPalette> {
    if raw.len() < 28 {
        return None;
    }
    let mut shades = [0u32; 7];
    for (i, s) in shades.iter_mut().enumerate() {
        let c = &raw[i * 4..i * 4 + 4];
        *s = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    }
    Some(AccentPalette { shades })
}

pub fn system_palette() -> Option<AccentPalette> {
    // Try KDE Plasma ~/.config/kdeglobals AccentColor=R,G,B
    if let Some(cfg) = dirs::config_dir() {
        if let Ok(txt) = std::fs::read_to_string(cfg.join("kdeglobals")) {
            for line in txt.lines() {
                if let Some(val) = line.trim().strip_prefix("AccentColor=") {
                    let parts: Vec<u32> = val.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                    if parts.len() >= 3 {
                        let rgb = ((parts[0] & 0xFF) << 16) | ((parts[1] & 0xFF) << 8) | (parts[2] & 0xFF);
                        return Some(from_color(rgb));
                    }
                }
            }
        }
    }
    Some(from_color(DEFAULT_ACCENT))
}

static OVERRIDE: AtomicU32 = AtomicU32::new(NO_OVERRIDE);
const NO_OVERRIDE: u32 = u32::MAX;

pub fn set_override(color: Option<u32>) {
    OVERRIDE.store(color.map_or(NO_OVERRIDE, |c| c & 0xFF_FFFF), Ordering::Relaxed);
}

pub fn override_color() -> Option<u32> {
    let c = OVERRIDE.load(Ordering::Relaxed);
    (c != NO_OVERRIDE).then_some(c)
}

pub fn palette() -> Option<AccentPalette> {
    match override_color() {
        Some(c) => Some(from_color(c)),
        None => system_palette(),
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32).min(255) << shift
    };
    ch(16) | ch(8) | ch(0)
}

pub fn from_color(base: u32) -> AccentPalette {
    let base = base & 0xFF_FFFF;
    AccentPalette {
        shades: [
            mix(base, 0xFF_FFFF, 0.54),
            mix(base, 0xFF_FFFF, 0.36),
            mix(base, 0xFF_FFFF, 0.18),
            base,
            mix(base, 0, 0.15),
            mix(base, 0, 0.30),
            mix(base, 0, 0.45),
        ],
    }
}

pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        3 => {
            let d: Vec<u32> = t.chars().filter_map(|c| c.to_digit(16)).collect();
            Some((d[0] * 17) << 16 | (d[1] * 17) << 8 | d[2] * 17)
        }
        _ => None,
    }
}

pub fn to_hex(color: u32) -> String {
    format!("#{:06X}", color & 0xFF_FFFF)
}

pub const DEFAULT_ACCENT: u32 = 0x0078D4;

pub fn color() -> u32 {
    palette().map_or(DEFAULT_ACCENT, |p| p.base())
}

pub fn dark_from_value(light_theme: Option<u32>) -> bool {
    light_theme == Some(0)
}

pub fn system_is_dark() -> bool {
    if let Some(cfg) = dirs::config_dir() {
        if let Ok(txt) = std::fs::read_to_string(cfg.join("kdeglobals")) {
            for line in txt.lines() {
                let l = line.trim();
                if let Some(scheme) = l.strip_prefix("ColorScheme=") {
                    return scheme.to_ascii_lowercase().contains("dark");
                }
            }
        }
    }
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).to_ascii_lowercase().contains("dark");
        }
    }
    true
}
