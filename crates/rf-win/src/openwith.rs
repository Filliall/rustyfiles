//! Native Linux "Open With" backend: discovers installed `.desktop` applications,
//! detects file MIME types, launches selected apps, and sets default handlers via `xdg-mime`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct DesktopApp {
    /// Desktop file id (e.g. `org.kde.kate.desktop` or `orionpad.desktop`).
    pub id: String,
    pub name: String,
    pub generic: String,
    pub exec: String,
    pub mimes: Vec<String>,
    pub recommended: bool,
    pub is_default: bool,
}

fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data) = dirs::data_dir() {
        dirs.push(data.join("applications"));
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_DIRS") {
        for p in std::env::split_paths(&xdg) {
            let d = p.join("applications");
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    } else {
        for fallback in ["/usr/local/share/applications", "/usr/share/applications"] {
            let d = PathBuf::from(fallback);
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

/// Detects the MIME type of `path` using `xdg-mime query filetype` with a fast extension fallback.
pub fn mime_for_path(path: &Path) -> String {
    if let Ok(out) = Command::new("xdg-mime")
        .args(["query", "filetype"])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        if out.status.success() {
            let m = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !m.is_empty() && m != "application/octet-stream" {
                return m;
            }
        }
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "txt" | "log" | "nfo" | "ini" | "cfg" | "conf" | "toml" | "yaml" | "yml" | "rs" | "py" | "c" | "cpp" | "h" | "sh" => "text/plain".into(),
        "md" | "markdown" | "mdx" => "text/markdown".into(),
        "xml" | "xsl" | "xsd" | "plist" => "application/xml".into(),
        "json" => "application/json".into(),
        "html" | "htm" => "text/html".into(),
        "csv" => "text/csv".into(),
        "pdf" => "application/pdf".into(),
        "png" => "image/png".into(),
        "jpg" | "jpeg" => "image/jpeg".into(),
        "webp" => "image/webp".into(),
        "gif" => "image/gif".into(),
        "svg" => "image/svg+xml".into(),
        "mp4" | "m4v" => "video/mp4".into(),
        "mkv" => "video/x-matroska".into(),
        "webm" => "video/webm".into(),
        "mov" => "video/quicktime".into(),
        "avi" => "video/x-msvideo".into(),
        "mp3" => "audio/mpeg".into(),
        "flac" => "audio/flac".into(),
        "ogg" | "opus" => "audio/ogg".into(),
        "wav" => "audio/wav".into(),
        "zip" => "application/zip".into(),
        "tar" => "application/x-tar".into(),
        "gz" => "application/gzip".into(),
        "7z" => "application/x-7z-compressed".into(),
        "rar" => "application/vnd.rar".into(),
        _ => "application/octet-stream".into(),
    }
}

pub fn default_app_id(mime: &str) -> Option<String> {
    let out = Command::new("xdg-mime")
        .args(["query", "default", mime])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!id.is_empty()).then_some(id)
}

/// Sets `desktop_id` (e.g. `orionpad.desktop`) as the default handler for `mime` via `xdg-mime default`.
pub fn set_default(desktop_id: &str, mime: &str) -> anyhow::Result<()> {
    if desktop_id.is_empty() || mime.is_empty() {
        anyhow::bail!("missing desktop id or MIME type");
    }
    let status = Command::new("xdg-mime")
        .args(["default", desktop_id, mime])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        anyhow::bail!("xdg-mime default failed with {status}");
    }
    Ok(())
}

fn parse_desktop(path: &Path) -> Option<DesktopApp> {
    let id = path.file_name()?.to_str()?.to_string();
    let text = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut is_app = true;
    let mut name: Option<String> = None;
    let mut name_pt: Option<String> = None;
    let mut generic = String::new();
    let mut exec: Option<String> = None;
    let mut mimes = Vec::new();
    let mut hidden = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        match k {
            "Type" => is_app = v == "Application",
            "Name" if name.is_none() => name = Some(v.to_string()),
            "Name[pt_BR]" | "Name[pt]" if name_pt.is_none() => name_pt = Some(v.to_string()),
            "GenericName" if generic.is_empty() => generic = v.to_string(),
            "GenericName[pt_BR]" | "GenericName[pt]" => generic = v.to_string(),
            "Exec" => exec = Some(v.to_string()),
            "MimeType" => {
                mimes.extend(v.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from));
            }
            "NoDisplay" | "Hidden" if v.eq_ignore_ascii_case("true") => hidden = true,
            _ => {}
        }
    }

    if !is_app || hidden {
        return None;
    }
    let final_name = name_pt.or(name)?;
    let exec = exec?;
    Some(DesktopApp {
        id,
        name: final_name,
        generic,
        exec,
        mimes,
        recommended: false,
        is_default: false,
    })
}

/// Lists all installed desktop applications for `path`, returning `(mime, apps)`.
/// Order: current default first, then recommended apps for `mime`, then all other installed apps.
pub fn list_apps(path: &Path) -> (String, Vec<DesktopApp>) {
    let mime = mime_for_path(path);
    let def_id = default_app_id(&mime);
    let major = mime.split('/').next().unwrap_or("");
    let wild = format!("{major}/*");
    let is_text = mime.starts_with("text/") || matches!(mime.as_str(), "application/xml" | "application/json" | "application/x-shellscript");

    let mut apps = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();

    for dir in desktop_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(mut app) = parse_desktop(&p) else { continue };
            if !seen_ids.insert(app.id.clone()) {
                continue;
            }
            if !seen_names.insert(app.name.to_lowercase()) {
                continue;
            }
            app.is_default = def_id.as_deref() == Some(app.id.as_str());
            app.recommended = app.is_default
                || app.mimes.iter().any(|m| {
                    m.eq_ignore_ascii_case(&mime)
                        || m.eq_ignore_ascii_case(&wild)
                        || (is_text && m.eq_ignore_ascii_case("text/plain"))
                });
            apps.push(app);
        }
    }

    apps.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then(b.recommended.cmp(&a.recommended))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    (mime, apps)
}

/// Launches `app` with `paths`, expanding FreeDesktop `%f`/`%F`/`%u`/`%U` placeholders.
pub fn launch(app: &DesktopApp, paths: &[PathBuf]) -> anyhow::Result<()> {
    let mut parts = split_exec(&app.exec);
    if parts.is_empty() {
        anyhow::bail!("empty Exec line for '{}'", app.name);
    }
    let program = parts.remove(0);
    let mut args = Vec::new();
    let mut injected = false;
    for tok in parts {
        match tok.as_str() {
            "%f" | "%u" => {
                if let Some(first) = paths.first() {
                    args.push(first.to_string_lossy().into_owned());
                }
                injected = true;
            }
            "%F" | "%U" => {
                for p in paths {
                    args.push(p.to_string_lossy().into_owned());
                }
                injected = true;
            }
            s if s.starts_with('%') && s.len() == 2 => {}
            _ => args.push(tok),
        }
    }
    if !injected {
        for p in paths {
            args.push(p.to_string_lossy().into_owned());
        }
    }
    Command::new(&program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

fn split_exec(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escape = false;
    for ch in exec.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
