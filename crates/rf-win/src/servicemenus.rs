//! KDE/Dolphin KIO Service Menu loader and executor for OrionFiles.
//!
//! Reads standard `.desktop` service menus from:
//! - `~/.local/share/kio/servicemenus`
//! - `~/.local/share/kservices5/ServiceMenus`
//! - `/usr/share/kio/servicemenus`
//! - `/usr/share/kservices5/ServiceMenus`
//!
//! This automatically surfaces Orion OS's `orion-install.desktop` ("Instalar com Orion OS
//! (orion-install)" and "Instalar com Orion OS (Terminal)") and any other installed Dolphin
//! service menus directly in the context menu.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use parking_lot::Mutex;

use crate::thumbs::Bgra;

/// One executable action from a KDE service menu `.desktop` file.
#[derive(Clone)]
pub struct ServiceAction {
    pub id: String,
    pub name: String,
    pub icon_name: String,
    pub icon: Option<Arc<Bgra>>,
    pub exec: String,
    /// Optional `X-KDE-Submenu` grouping label.
    pub submenu: Option<String>,
    /// True for Orion OS native actions (`orion-*.desktop`) so they stay at the top.
    pub priority: bool,
}

#[derive(Clone, Debug)]
struct ParsedMenu {
    filename: String,
    mime_types: Vec<String>,
    exclude_mime_types: Vec<String>,
    submenu: Option<String>,
    min_urls: Option<usize>,
    max_urls: Option<usize>,
    actions: Vec<ParsedAction>,
    priority: bool,
}

#[derive(Clone, Debug)]
struct ParsedAction {
    id: String,
    name: String,
    icon_name: String,
    exec: String,
}

struct MenuCache {
    stamp: Vec<(PathBuf, Option<SystemTime>)>,
    menus: Vec<ParsedMenu>,
}

fn menu_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    if let Some(data_local) = dirs::data_local_dir() {
        dirs_out.push(data_local.join("kio/servicemenus"));
        dirs_out.push(data_local.join("kservices5/ServiceMenus"));
    }
    dirs_out.push(PathBuf::from("/usr/share/kio/servicemenus"));
    dirs_out.push(PathBuf::from("/usr/share/kservices5/ServiceMenus"));
    dirs_out
}

fn current_locale_keys() -> Vec<String> {
    let raw = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    let base = raw.split('.').next().unwrap_or("").split('@').next().unwrap_or("");
    let mut keys = Vec::new();
    if !base.is_empty() && base != "C" && base != "POSIX" {
        keys.push(base.to_string());
        if let Some((lang, _)) = base.split_once('_') {
            keys.push(lang.to_string());
        }
    }
    keys
}

fn localized_value(map: &HashMap<String, String>, key: &str, locales: &[String]) -> Option<String> {
    for loc in locales {
        if let Some(v) = map.get(&format!("{key}[{loc}]")) {
            if !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    map.get(key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn program_exists(prog: &str) -> bool {
    let prog = prog.trim();
    if prog.is_empty() {
        return false;
    }
    if prog.contains('/') {
        return Path::new(prog).is_file();
    }
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join(prog).is_file())
    })
}

fn parse_desktop_content(filename: &str, content: &str, locales: &[String]) -> Option<ParsedMenu> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current_section = String::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line[1..line.len() - 1].trim().to_string();
            sections.entry(current_section.clone()).or_default();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if !current_section.is_empty() {
                sections
                    .entry(current_section.clone())
                    .or_default()
                    .entry(k.trim().to_string())
                    .or_insert_with(|| v.trim().to_string());
            }
        }
    }

    let entry = sections.get("Desktop Entry")?;
    let entry_type = entry.get("Type").map(String::as_str).unwrap_or("");
    let service_types = entry.get("X-KDE-ServiceTypes").map(String::as_str).unwrap_or("");
    let is_service = entry_type.eq_ignore_ascii_case("Service")
        || service_types.contains("KonqPopupMenu/Plugin");
    if !is_service {
        return None;
    }

    if let Some(try_exec) = entry.get("TryExec") {
        if !program_exists(try_exec) {
            return None;
        }
    }

    let split_list = |key: &str| -> Vec<String> {
        entry
            .get(key)
            .map(|v| {
                v.split(';')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };

    let mime_types = split_list("MimeType");
    if mime_types.is_empty() {
        return None;
    }
    let exclude_mime_types = split_list("ExcludeMimeTypes");

    let action_ids: Vec<String> = entry
        .get("Actions")
        .map(|v| {
            v.split(';')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "_SEPARATOR_")
                .collect()
        })
        .unwrap_or_default();
    if action_ids.is_empty() {
        return None;
    }

    let submenu = localized_value(entry, "X-KDE-Submenu", locales);
    let min_urls = entry.get("X-KDE-MinNumberOfUrls").and_then(|v| v.parse::<usize>().ok());
    let max_urls = entry.get("X-KDE-MaxNumberOfUrls").and_then(|v| v.parse::<usize>().ok());

    let mut actions = Vec::new();
    for id in action_ids {
        let Some(sec) = sections.get(&format!("Desktop Action {id}")) else {
            continue;
        };
        if let Some(try_exec) = sec.get("TryExec") {
            if !program_exists(try_exec) {
                continue;
            }
        }
        let Some(name) = localized_value(sec, "Name", locales) else {
            continue;
        };
        let Some(exec) = sec.get("Exec").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
            continue;
        };
        // Check first executable token so missing tools (e.g. k3b if uninstalled) don't clutter menus.
        if let Some(first_tok) = tokenize_exec(&exec).first() {
            if !first_tok.contains('%') && !program_exists(first_tok) {
                continue;
            }
        }
        let icon_name = sec.get("Icon").map(|s| s.trim().to_string()).unwrap_or_default();
        actions.push(ParsedAction { id, name, icon_name, exec });
    }

    if actions.is_empty() {
        return None;
    }

    let priority = filename.to_ascii_lowercase().starts_with("orion");
    Some(ParsedMenu {
        filename: filename.to_string(),
        mime_types,
        exclude_mime_types,
        submenu,
        min_urls,
        max_urls,
        actions,
        priority,
    })
}

fn load_menus() -> Vec<ParsedMenu> {
    static CACHE: OnceLock<Mutex<Option<MenuCache>>> = OnceLock::new();
    let dirs_list = menu_dirs();
    let stamp: Vec<(PathBuf, Option<SystemTime>)> = dirs_list
        .iter()
        .map(|d| (d.clone(), std::fs::metadata(d).and_then(|m| m.modified()).ok()))
        .collect();

    let lock = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock();
    if let Some(cached) = guard.as_ref() {
        if cached.stamp == stamp {
            return cached.menus.clone();
        }
    }

    let locales = current_locale_keys();
    let mut seen_names = HashSet::new();
    let mut menus = Vec::new();

    for dir in &dirs_list {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("desktop")))
            .collect();
        files.sort();
        for path in files {
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if !seen_names.insert(fname.to_string()) {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else { continue };
            if let Some(parsed) = parse_desktop_content(fname, &content, &locales) {
                menus.push(parsed);
            }
        }
    }

    // Put Orion OS native service menus first, then alphabetical by filename.
    menus.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.filename.cmp(&b.filename)));

    *guard = Some(MenuCache { stamp, menus: menus.clone() });
    menus
}

/// Fast MIME type list for a path (compound extensions first, zero subprocesses).
pub fn mime_types_for(path: &Path) -> Vec<&'static str> {
    if path.is_dir() {
        return vec!["inode/directory", "all/all"];
    }

    let mut out: Vec<&'static str> = Vec::with_capacity(6);
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let lower = fname.to_ascii_lowercase();

    if fname == "PKGBUILD" {
        out.push("text/x-pkgbuild");
    }

    if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        out.push("application/x-zstd-compressed-tar");
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        out.push("application/x-xz-compressed-tar");
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        out.push("application/x-compressed-tar");
        out.push("application/gzip");
    } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") || lower.ends_with(".tbz") {
        out.push("application/x-bzip-compressed-tar");
        out.push("application/x-bzip2-compressed-tar");
    } else {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "deb" => {
                out.push("application/vnd.debian.binary-package");
                out.push("application/x-deb");
            }
            "rpm" => out.push("application/x-rpm"),
            "appimage" => {
                out.push("application/vnd.appimage");
                out.push("application/x-iso9660-appimage");
            }
            "tar" => out.push("application/x-tar"),
            "zip" => out.push("application/zip"),
            "7z" => out.push("application/x-7z-compressed"),
            "rar" => {
                out.push("application/vnd.rar");
                out.push("application/x-rar");
            }
            "iso" => {
                out.push("application/x-cd-image");
                out.push("application/vnd.efi.iso");
            }
            "ttf" => {
                out.push("font/ttf");
                out.push("application/x-font-ttf");
            }
            "otf" => {
                out.push("font/otf");
                out.push("application/x-font-otf");
            }
            "repo" => out.push("text/x-rpm-repo"),
            "aur" => out.push("application/x-orion-aur"),
            "sh" => out.push("application/x-shellscript"),
            "mp3" => out.push("audio/mpeg"),
            "flac" => out.push("audio/flac"),
            "wav" => out.push("audio/x-wav"),
            "ogg" => out.push("audio/ogg"),
            "mp4" => out.push("video/mp4"),
            "mkv" => out.push("video/x-matroska"),
            "png" => out.push("image/png"),
            "jpg" | "jpeg" => out.push("image/jpeg"),
            "webp" => out.push("image/webp"),
            "svg" => out.push("image/svg+xml"),
            "pdf" => out.push("application/pdf"),
            _ => {}
        }
    }

    // Mark executable binaries/scripts (excluding package/archive files that might have +x).
    if out.is_empty()
        || out.contains(&"application/x-shellscript")
        || out.contains(&"application/vnd.appimage")
    {
        if std::fs::metadata(path).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0)) {
            out.push("application/x-executable");
        }
    }

    out.push("all/allfiles");
    out.push("all/all");
    out
}

fn mime_matches(pattern: &str, mimes: &[&str]) -> bool {
    if pattern == "all/all" || pattern == "*/*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix("/*") {
        return mimes.iter().any(|m| {
            m.split_once('/').is_some_and(|(kind, _)| kind.eq_ignore_ascii_case(prefix))
        });
    }
    mimes.iter().any(|m| m.eq_ignore_ascii_case(pattern))
}

fn menu_matches_paths(menu: &ParsedMenu, paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }
    if let Some(min) = menu.min_urls {
        if paths.len() < min {
            return false;
        }
    }
    if let Some(max) = menu.max_urls {
        if paths.len() > max {
            return false;
        }
    }
    for p in paths {
        let mimes = mime_types_for(p);
        if menu.exclude_mime_types.iter().any(|ex| mime_matches(ex, &mimes)) {
            return false;
        }
        if !menu.mime_types.iter().any(|pat| mime_matches(pat, &mimes)) {
            return false;
        }
    }
    true
}

fn find_icon_file(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() && p.is_file() {
        return Some(p.to_path_buf());
    }

    let mut roots = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        roots.push(local.join("icons"));
    }
    roots.push(PathBuf::from("/usr/share/icons"));

    let themes = ["hicolor", "breeze-dark", "breeze", "Papirus", "Adwaita"];
    let sizes = ["48x48", "64x64", "32x32", "128x128", "256x256", "scalable", "48", "32", "24", "22"];
    let cats = ["apps", "actions", "places", "mimetypes", "categories", "devices"];
    let exts = ["png", "svg"];

    for root in &roots {
        for theme in &themes {
            let tdir = root.join(theme);
            if !tdir.is_dir() {
                continue;
            }
            for size in &sizes {
                for cat in &cats {
                    for ext in &exts {
                        let cand = tdir.join(size).join(cat).join(format!("{name}.{ext}"));
                        if cand.is_file() {
                            return Some(cand);
                        }
                        // Breeze uses `<cat>/<size>/<name>.svg` layout as well.
                        let cand2 = tdir.join(cat).join(size).join(format!("{name}.{ext}"));
                        if cand2.is_file() {
                            return Some(cand2);
                        }
                    }
                }
            }
        }
    }

    for ext in &exts {
        let cand = PathBuf::from("/usr/share/pixmaps").join(format!("{name}.{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn load_icon_bgra(icon_name: &str, size: u32) -> Option<Arc<Bgra>> {
    if icon_name.is_empty() {
        return None;
    }
    static ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<Bgra>>>>> = OnceLock::new();
    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{icon_name}@{size}");
    if let Some(hit) = cache.lock().get(&key) {
        return hit.clone();
    }

    let loaded = find_icon_file(icon_name).and_then(|path| {
        crate::look::decode::decode_full(&path, size)
            .ok()
            .and_then(|dec| dec.frames.into_iter().next().map(|(bgra, _)| Arc::new(bgra)))
    });
    cache.lock().insert(key, loaded.clone());
    loaded
}

/// Returns matching KDE/Dolphin service menu actions for the selected `paths`.
pub fn for_paths(paths: &[PathBuf]) -> Vec<ServiceAction> {
    if paths.is_empty() {
        return Vec::new();
    }
    let menus = load_menus();
    let mut out = Vec::new();
    for menu in menus {
        if !menu_matches_paths(&menu, paths) {
            continue;
        }
        for act in menu.actions {
            let icon = load_icon_bgra(&act.icon_name, 32);
            out.push(ServiceAction {
                id: format!("{}:{}", menu.filename, act.id),
                name: act.name,
                icon_name: act.icon_name,
                icon,
                exec: act.exec,
                submenu: menu.submenu.clone(),
                priority: menu.priority,
            });
        }
    }
    out
}

/// Tokenizes a Desktop Entry `Exec` string respecting single/double quotes and backslash escapes.
pub fn tokenize_exec(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escape = false;

    for ch in exec.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        match quote {
            Some('"') => {
                if ch == '\\' {
                    escape = true;
                } else if ch == '"' {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch == '\\' {
                    escape = true;
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch.is_whitespace() {
                    if !cur.is_empty() {
                        tokens.push(std::mem::take(&mut cur));
                    }
                } else {
                    cur.push(ch);
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut encoded = String::with_capacity(raw.len() + 8);
    encoded.push_str("file://");
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                encoded.push(b as char);
            }
            _ => encoded.push_str(&format!("%{b:02X}")),
        }
    }
    encoded
}

/// Expands freedesktop `Exec` placeholders (`%f`, `%F`, `%u`, `%U`, `%d`, `%D`, `%n`) into `(program, args)`.
pub fn build_command(exec: &str, paths: &[PathBuf]) -> Option<(String, Vec<String>)> {
    let tokens = tokenize_exec(exec);
    let (program, rest) = tokens.split_first()?;
    let mut args = Vec::new();
    let mut used_path = false;
    let first = paths.first();

    for tok in rest {
        match tok.as_str() {
            "%f" => {
                if let Some(p) = first {
                    args.push(p.to_string_lossy().into_owned());
                    used_path = true;
                }
            }
            "%F" => {
                for p in paths {
                    args.push(p.to_string_lossy().into_owned());
                }
                used_path = true;
            }
            "%u" => {
                if let Some(p) = first {
                    args.push(to_file_uri(p));
                    used_path = true;
                }
            }
            "%U" => {
                for p in paths {
                    args.push(to_file_uri(p));
                }
                used_path = true;
            }
            "%d" => {
                if let Some(dir) = first.and_then(|p| p.parent()) {
                    args.push(dir.to_string_lossy().into_owned());
                    used_path = true;
                }
            }
            "%D" => {
                for p in paths {
                    if let Some(dir) = p.parent() {
                        args.push(dir.to_string_lossy().into_owned());
                    }
                }
                used_path = true;
            }
            "%n" => {
                if let Some(name) = first.and_then(|p| p.file_name()) {
                    args.push(name.to_string_lossy().into_owned());
                    used_path = true;
                }
            }
            "%i" | "%c" | "%k" => {}
            other => {
                let mut expanded = other.replace("%%", "%");
                if expanded.contains("%f") {
                    if let Some(p) = first {
                        expanded = expanded.replace("%f", &p.to_string_lossy());
                        used_path = true;
                    }
                }
                if expanded.contains("%u") {
                    if let Some(p) = first {
                        expanded = expanded.replace("%u", &to_file_uri(p));
                        used_path = true;
                    }
                }
                args.push(expanded);
            }
        }
    }

    if !used_path {
        if let Some(p) = first {
            args.push(p.to_string_lossy().into_owned());
        }
    }

    Some((program.clone(), args))
}

/// Launches a service menu action detached from OrionFiles.
pub fn run_action(exec: &str, paths: &[PathBuf]) -> anyhow::Result<()> {
    let (program, args) = build_command(exec, paths)
        .ok_or_else(|| anyhow::anyhow!("empty service menu Exec command"))?;
    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = paths.first().and_then(|p| if p.is_dir() { Some(p.as_path()) } else { p.parent() }) {
        cmd.current_dir(dir);
    }
    cmd.spawn()
        .map_err(|e| anyhow::anyhow!("failed to run `{program}`: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ORION_INSTALL: &str = r#"[Desktop Entry]
Type=Service
X-KDE-ServiceTypes=KonqPopupMenu/Plugin
MimeType=application/vnd.debian.binary-package;application/x-deb;application/x-rpm;application/x-compressed-tar;application/x-xz-compressed-tar;application/x-bzip-compressed-tar;application/x-bzip2-compressed-tar;application/x-zstd-compressed-tar;application/x-tar;application/zip;application/x-7z-compressed;application/vnd.appimage;application/x-iso9660-appimage;
Actions=orionInstallGui;orionInstallTerm;

[Desktop Action orionInstallGui]
Name=Install with Orion OS (orion-install)
Name[pt_BR]=Instalar com Orion OS (orion-install)
Icon=orion-logo
Exec=/bin/sh -c 'echo gui %f'

[Desktop Action orionInstallTerm]
Name=Install with Orion OS (Terminal)
Name[pt_BR]=Instalar com Orion OS (Terminal)
Icon=utilities-terminal
Exec=/bin/sh -c 'echo term %f'
"#;

    #[test]
    fn parses_orion_install_and_matches_packages() {
        let locales = vec!["pt_BR".to_string(), "pt".to_string()];
        let menu = parse_desktop_content("orion-install.desktop", SAMPLE_ORION_INSTALL, &locales)
            .expect("should parse orion-install.desktop");
        assert!(menu.priority);
        assert_eq!(menu.actions.len(), 2);
        assert_eq!(menu.actions[0].name, "Instalar com Orion OS (orion-install)");
        assert_eq!(menu.actions[0].icon_name, "orion-logo");
        assert_eq!(menu.actions[1].name, "Instalar com Orion OS (Terminal)");

        for ok_file in [
            "app.deb",
            "pkg.rpm",
            "tool.AppImage",
            "pkg-1.0-x86_64.pkg.tar.zst",
            "archive.tar.gz",
            "archive.tar.xz",
            "bundle.zip",
            "bundle.7z",
        ] {
            assert!(
                menu_matches_paths(&menu, &[PathBuf::from(ok_file)]),
                "expected {ok_file} to match orion-install.desktop"
            );
        }
        assert!(!menu_matches_paths(&menu, &[PathBuf::from("notes.txt")]));
        assert!(!menu_matches_paths(&menu, &[PathBuf::from("photo.png")]));
    }

    #[test]
    fn expands_exec_with_spaces_in_path() {
        let path = PathBuf::from("/home/orion/Downloads/My App 1.0.AppImage");
        let (prog, args) = build_command("/usr/bin/orion-apps-manager --install %f", &[path.clone()]).unwrap();
        assert_eq!(prog, "/usr/bin/orion-apps-manager");
        assert_eq!(args, vec!["--install", "/home/orion/Downloads/My App 1.0.AppImage"]);

        let (prog2, args2) = build_command("konsole --hold -e sudo /usr/bin/orion-install %f", &[path]).unwrap();
        assert_eq!(prog2, "konsole");
        assert_eq!(
            args2,
            vec!["--hold", "-e", "sudo", "/usr/bin/orion-install", "/home/orion/Downloads/My App 1.0.AppImage"]
        );
    }
}
