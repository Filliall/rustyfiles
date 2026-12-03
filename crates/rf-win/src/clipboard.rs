//! Native Linux file clipboard (in-process + Wayland wl-copy/wl-paste & X11 xclip URI sync).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::fileops::Transfer;

static SEQ: AtomicU32 = AtomicU32::new(1);
static LOCAL_CLIP: Mutex<Option<(Vec<PathBuf>, Transfer)>> = Mutex::new(None);

pub fn clear(_owner: isize) -> anyhow::Result<()> {
    *LOCAL_CLIP.lock().unwrap() = None;
    SEQ.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

pub fn sequence() -> u32 {
    SEQ.load(Ordering::Relaxed)
}

fn to_file_uri(p: &PathBuf) -> String {
    let s = p.to_string_lossy();
    let mut out = String::from("file://");
    for b in s.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn from_file_uri(line: &str) -> Option<PathBuf> {
    let rest = line.trim().strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    bytes.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}

pub fn set_files(_owner: isize, paths: &[PathBuf], kind: Transfer) -> anyhow::Result<()> {
    *LOCAL_CLIP.lock().unwrap() = Some((paths.to_vec(), kind));
    SEQ.fetch_add(1, Ordering::Relaxed);

    let action = match kind {
        Transfer::Copy => "copy",
        Transfer::Move => "cut",
    };
    let mut payload = format!("{action}\n");
    for p in paths {
        payload.push_str(&to_file_uri(p));
        payload.push('\n');
    }

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Ok(mut child) = Command::new("wl-copy")
            .args(["--type", "x-special/gnome-copied-files"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(payload.as_bytes());
            }
        }
    } else if let Ok(mut child) = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "x-special/gnome-copied-files"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(payload.as_bytes());
        }
    }
    Ok(())
}

pub fn has_files() -> bool {
    if LOCAL_CLIP.lock().unwrap().is_some() {
        return true;
    }
    read_external_files().is_some()
}

pub fn can_paste() -> bool {
    has_files()
}

fn read_external_files() -> Option<(Vec<PathBuf>, Transfer)> {
    let out = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-paste")
            .args(["--no-newline", "--type", "x-special/gnome-copied-files"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .or_else(|| {
                Command::new("wl-paste")
                    .args(["--no-newline", "--type", "text/uri-list"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
            })
    } else {
        Command::new("xclip")
            .args(["-selection", "clipboard", "-o", "-t", "x-special/gnome-copied-files"])
            .output()
            .ok()
            .filter(|o| o.status.success())
    }?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let mut kind = Transfer::Copy;
    let mut paths = Vec::new();
    if let Some(first) = lines.next() {
        match first.trim() {
            "cut" => kind = Transfer::Move,
            "copy" => kind = Transfer::Copy,
            other => {
                if let Some(p) = from_file_uri(other) {
                    paths.push(p);
                }
            }
        }
    }
    for l in lines {
        if let Some(p) = from_file_uri(l) {
            paths.push(p);
        }
    }
    (!paths.is_empty()).then_some((paths, kind))
}

pub fn get_files(_owner: isize) -> anyhow::Result<Option<(Vec<PathBuf>, Transfer)>> {
    if let Some(local) = LOCAL_CLIP.lock().unwrap().clone() {
        return Ok(Some(local));
    }
    Ok(read_external_files())
}

pub fn set_image(_owner: isize, _w: u32, _h: u32, _rgba: &[u8], png: &[u8]) -> anyhow::Result<()> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Ok(mut child) = Command::new("wl-copy")
            .args(["--type", "image/png"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(png);
            }
        }
    } else if let Ok(mut child) = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(png);
        }
    }
    SEQ.fetch_add(1, Ordering::Relaxed);
    Ok(())
}
