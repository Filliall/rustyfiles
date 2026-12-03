//! Installed Linux desktop applications scanned from XDG .desktop files.

use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub id: String,
}

impl App {
    pub fn parsing(&self) -> String {
        self.id.clone()
    }
}

pub enum Direct {
    Program { exe: PathBuf, args: String },
    Shell,
}

pub fn direct_way(_id: &str, target: Option<PathBuf>, args: Option<String>, _shortcut: Option<PathBuf>) -> Direct {
    match target {
        Some(exe) => Direct::Program { exe, args: args.unwrap_or_default() },
        None => Direct::Shell,
    }
}

pub fn direct_way_of(_app: &App) -> Direct {
    Direct::Shell
}

pub fn launch_directly_for_probe(app: &App) -> anyhow::Result<()> {
    launch(app)
}

pub fn list() -> anyhow::Result<Vec<App>> {
    let mut dirs_to_scan = vec![PathBuf::from("/usr/share/applications"), PathBuf::from("/usr/local/share/applications")];
    if let Some(d) = dirs::data_local_dir() {
        dirs_to_scan.push(d.join("applications"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs_to_scan {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let id = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(txt) = std::fs::read_to_string(&p) else { continue };
            let mut in_entry = false;
            let mut name = None;
            let mut hidden = false;
            for line in txt.lines() {
                let l = line.trim();
                if l.starts_with('[') {
                    in_entry = l == "[Desktop Entry]";
                    continue;
                }
                if !in_entry {
                    continue;
                }
                if l == "NoDisplay=true" || l == "Hidden=true" {
                    hidden = true;
                    break;
                }
                if name.is_none() {
                    if let Some(n) = l.strip_prefix("Name=") {
                        name = Some(n.trim().to_string());
                    }
                }
            }
            if !hidden {
                if let Some(name) = name {
                    apps.push(App { name, id });
                }
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(apps)
}

pub fn launch(app: &App) -> anyhow::Result<()> {
    if Command::new("gtk-launch").arg(&app.id).spawn().is_ok() {
        return Ok(());
    }
    let path = PathBuf::from("/usr/share/applications").join(&app.id);
    Command::new("kioclient").args(["exec"]).arg(&path).spawn()?;
    Ok(())
}
