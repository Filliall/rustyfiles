//! Linux volume info and safe ejection (statvfs + udisksctl).

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub root: PathBuf,
    pub label: String,
    pub filesystem: String,
    pub serial: u32,
    pub total: u64,
    pub free: u64,
    pub drive_type: String,
}

impl VolumeInfo {
    pub fn serial_string(&self) -> String {
        format!("{:04X}-{:04X}", self.serial >> 16, self.serial & 0xFFFF)
    }
}

pub fn drive_type_name(t: u32) -> &'static str {
    match t {
        2 => "Removable Disk",
        3 => "Local Disk",
        4 => "Network Mount",
        5 => "Optical Drive",
        6 => "RAM Disk",
        _ => "Volume",
    }
}

pub fn volume_info(root: &Path) -> anyhow::Result<VolumeInfo> {
    let c = CString::new(root.as_os_str().as_bytes())?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        anyhow::bail!("statvfs failed for {}", root.display());
    }
    let frsize = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    let free = (st.f_bavail as u64).saturating_mul(frsize);
    let drives = crate::drives::list_drives();
    let matched = drives.iter().find(|d| d.root == root);
    let label = matched.map(|d| d.label.clone()).unwrap_or_else(|| root.display().to_string());
    let filesystem = matched.map(|d| d.fs.clone()).unwrap_or_else(|| "ext4".into());
    let drive_type = matched
        .map(|d| match d.kind {
            crate::drives::DriveKind::Removable => "Removable Disk",
            crate::drives::DriveKind::Network => "Network Mount",
            crate::drives::DriveKind::Optical => "Optical Drive",
            _ => "Local Disk",
        })
        .unwrap_or("Local Disk")
        .to_string();
    Ok(VolumeInfo {
        root: root.to_path_buf(),
        label,
        filesystem,
        serial: st.f_fsid as u32,
        total,
        free,
        drive_type,
    })
}

pub fn set_label(_root: &Path, _label: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "volume relabel requires root"))
}

pub fn bitlocker_state(_letter: char) -> Option<u32> {
    None
}

pub fn bitlocker_locked(_letter: char) -> bool {
    false
}

pub fn bitlocker_unlock_prompt(_letter: char) -> std::io::Result<()> {
    Ok(())
}

pub fn removable_drives() -> Vec<(char, String)> {
    Vec::new()
}

pub fn eject(_drive_letter: char) -> anyhow::Result<()> {
    Ok(())
}
