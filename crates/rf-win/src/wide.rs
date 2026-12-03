//! UTF-16 string helpers kept for cross-module API compatibility.

use std::ffi::OsStr;
use std::path::Path;

pub fn wide<S: AsRef<OsStr>>(s: S) -> Vec<u16> {
    s.as_ref().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn long_path(p: &Path) -> Vec<u16> {
    wide(p)
}

pub fn shell_name(p: &Path) -> Vec<u16> {
    wide(p)
}
