//! Running commands typed in the address bar on Linux.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rf_core::addrcmd::{self, CommandLine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub exe: PathBuf,
    pub args: String,
}

pub fn is_program_file(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
}

pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            if !d.as_os_str().is_empty() && !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

pub fn find(readings: &[CommandLine], work_dir: &Path) -> Option<Found> {
    find_with(readings, work_dir, &search_dirs(), &|_| None, &is_program_file)
}

pub fn find_with(
    readings: &[CommandLine],
    work_dir: &Path,
    dirs: &[PathBuf],
    app_paths: &dyn Fn(&str) -> Option<PathBuf>,
    is_file: &dyn Fn(&Path) -> bool,
) -> Option<Found> {
    for r in readings {
        let program = addrcmd::expand_vars(r.program.trim(), &|n| std::env::var(n).ok());
        if program.is_empty() {
            continue;
        }
        let hit = if program.contains('/') {
            let p = PathBuf::from(&program);
            let full = if p.is_absolute() { p } else { work_dir.join(p) };
            is_file(&full).then_some(full)
        } else {
            dirs.iter()
                .map(|d| d.join(&program))
                .find(|p| is_file(p))
                .or_else(|| app_paths(&program).filter(|p| is_file(p)))
        };
        if let Some(exe) = hit {
            return Some(Found { exe, args: r.args.clone() });
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    Yes,
    Declined,
    Pending,
    Failed(String),
}

pub fn start(found: &Found, work_dir: &Path) -> Started {
    match crate::shell::run_program(&found.exe, &found.args, Some(work_dir)) {
        Ok(()) => Started::Yes,
        Err(e) => Started::Failed(e.to_string()),
    }
}

pub fn wait_for_start(_rx: &std::sync::mpsc::Receiver<Result<(), (u32, String)>>, _limit: Duration) -> Started {
    Started::Yes
}
