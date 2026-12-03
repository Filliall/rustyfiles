//! Native Linux desktop notifications via notify-send.

use std::process::Command;

#[derive(Clone, Debug)]
pub struct Button {
    pub label: String,
    pub argument: String,
}

#[derive(Clone, Debug)]
pub struct Toast<'a> {
    pub tag: &'a str,
    pub title: &'a str,
    pub lines: &'a [&'a str],
    pub launch: &'a str,
    pub buttons: &'a [Button],
    pub stays: bool,
}

pub fn show(_app_id: &str, toast: &Toast<'_>, _on_activate: impl Fn(String) + Send + Sync + 'static) -> anyhow::Result<()> {
    let body = toast.lines.join("\n");
    let _ = Command::new("notify-send")
        .args(["--app-name=OrionFiles", "--icon=orionfiles", toast.title, &body])
        .spawn();
    Ok(())
}

pub fn remove(_app_id: &str, _tag: &str) {}
