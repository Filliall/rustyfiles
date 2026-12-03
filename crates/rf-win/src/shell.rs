//! Native Linux shell actions: xdg-open, terminal launchers, and running programs.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

static TERMINAL_PREF: Mutex<String> = Mutex::new(String::new());

pub fn ensure_com() {}
pub fn mark_ui_thread() {}
pub fn suppress_critical_error_dialogs() {}
pub fn notify_updated(_dir: &Path) {}
pub fn note_recent(_path: &Path) {}

pub fn records_recent(path: &Path) -> bool {
    !path.to_string_lossy().contains("://")
}

pub fn set_terminal(program: &str) {
    if let Ok(mut g) = TERMINAL_PREF.lock() {
        *g = program.trim().to_string();
    }
}

pub fn open(path: &Path) -> anyhow::Result<()> {
    Command::new("xdg-open").arg(path).spawn()?;
    Ok(())
}

pub fn open_with(path: &Path) -> anyhow::Result<()> {
    // Try KDE's native open-with dialog if available, else fall back to xdg-open
    if Command::new("kioclient").args(["exec"]).arg(path).spawn().is_ok() {
        return Ok(());
    }
    open(path)
}

pub fn open_with_dialog(_owner: isize, path: &Path) -> anyhow::Result<()> {
    open_with(path)
}

pub fn properties(_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

pub fn run_program(program: &Path, args: &str, dir: Option<&Path>) -> anyhow::Result<()> {
    let mut cmd = Command::new(program);
    if !args.trim().is_empty() {
        for part in split_args(args) {
            cmd.arg(part);
        }
    }
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    cmd.spawn()?;
    Ok(())
}

fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in s.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn find_bin(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn open_terminal(dir: &Path) -> anyhow::Result<()> {
    let pref = TERMINAL_PREF.lock().ok().map(|g| g.clone()).unwrap_or_default();
    if !pref.is_empty() {
        if Command::new(&pref).current_dir(dir).spawn().is_ok() {
            return Ok(());
        }
    }
    let candidates: &[(&str, &[&str])] = &[
        ("konsole", &["--workdir"]),
        ("gnome-terminal", &["--working-directory"]),
        ("xfce4-terminal", &["--working-directory"]),
        ("kitty", &["--directory"]),
        ("alacritty", &["--working-directory"]),
        ("foot", &["--working-directory"]),
        ("xterm", &[]),
    ];
    for (bin, flag) in candidates {
        if find_bin(bin).is_some() {
            let mut cmd = Command::new(bin);
            if let Some(f) = flag.first() {
                cmd.arg(f).arg(dir);
            } else {
                cmd.current_dir(dir);
            }
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }
    }
    anyhow::bail!("No terminal emulator found on PATH")
}

pub fn open_terminal_admin(dir: &Path) -> anyhow::Result<()> {
    open_terminal(dir)
}

pub fn resolve_shell_path(s: &str) -> Option<PathBuf> {
    let t = s.trim();
    if t == "~" {
        return dirs::home_dir();
    }
    if let Some(rest) = t.strip_prefix("~/") {
        return dirs::home_dir().map(|h| h.join(rest));
    }
    let lower = t.to_ascii_lowercase();
    match lower.as_str() {
        "shell:desktop" => dirs::desktop_dir(),
        "shell:downloads" => dirs::download_dir(),
        "shell:documents" | "shell:personal" => dirs::document_dir(),
        "shell:pictures" | "shell:my pictures" => dirs::picture_dir(),
        "shell:music" | "shell:my music" => dirs::audio_dir(),
        "shell:videos" | "shell:my video" => dirs::video_dir(),
        "shell:profile" | "shell:home" => dirs::home_dir(),
        _ => None,
    }
}
