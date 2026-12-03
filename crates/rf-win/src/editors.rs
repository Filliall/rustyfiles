//! Detects installed code editors on Linux PATH.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    pub name: &'static str,
    pub exe: PathBuf,
}

const KNOWN: &[(&str, &str)] = &[
    ("VS Code", "code"),
    ("VS Code Insiders", "code-insiders"),
    ("Antigravity", "antigravity"),
    ("Cursor", "cursor"),
    ("Windsurf", "windsurf"),
    ("VSCodium", "codium"),
    ("Zed", "zed"),
    ("Kate", "kate"),
    ("Sublime Text", "subl"),
    ("Neovim", "nvim"),
];

static CACHE: Mutex<Option<Vec<Editor>>> = Mutex::new(None);

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let p = dir.join(bin);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn scan() -> Vec<Editor> {
    KNOWN
        .iter()
        .filter_map(|&(name, bin)| find_on_path(bin).map(|exe| Editor { name, exe }))
        .collect()
}

pub fn peek() -> (Vec<Editor>, bool) {
    let g = CACHE.lock().unwrap();
    match &*g {
        Some(v) => (v.clone(), true),
        None => (Vec::new(), false),
    }
}

pub fn refresh() -> bool {
    let found = scan();
    let mut g = CACHE.lock().unwrap();
    let changed = g.as_ref() != Some(&found);
    *g = Some(found);
    changed
}

pub fn installed() -> Vec<Editor> {
    let mut g = CACHE.lock().unwrap();
    if let Some(v) = &*g {
        return v.clone();
    }
    let found = scan();
    *g = Some(found.clone());
    found
}

pub fn name_of(list: &[Editor], exe: &Path) -> Option<&'static str> {
    list.iter().find(|e| e.exe == exe).map(|e| e.name)
}
