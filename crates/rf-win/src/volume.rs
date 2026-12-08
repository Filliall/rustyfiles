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
    let drives = crate::drives::list_drives();
    let matched = drives.iter().find(|d| d.root == root);
    if let Some(d) = matched.filter(|d| !d.mounted) {
        let drive_type = match d.kind {
            crate::drives::DriveKind::Removable => "Removable Disk",
            crate::drives::DriveKind::Network => "Network Mount",
            crate::drives::DriveKind::Optical => "Optical Drive",
            _ => "Local Disk",
        }
        .to_string();
        return Ok(VolumeInfo {
            root: root.to_path_buf(),
            label: d.label.clone(),
            filesystem: d.fs.clone(),
            serial: 0,
            total: d.total,
            free: 0,
            drive_type,
        });
    }
    let c = CString::new(root.as_os_str().as_bytes())?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        anyhow::bail!("statvfs failed for {}", root.display());
    }
    let frsize = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    let free = (st.f_bavail as u64).saturating_mul(frsize);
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

fn unescape_mount(s: &str) -> String {
    s.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn canonical_dev(dev: &str) -> String {
    if !dev.starts_with("/dev/") {
        return dev.to_string();
    }
    std::fs::canonicalize(dev)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| dev.to_string())
}

fn read_mounts() -> Vec<(String, PathBuf, String)> {
    let Ok(content) = std::fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    content
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let dev = parts.next()?;
            let mnt = unescape_mount(parts.next()?);
            let fs = parts.next()?;
            Some((canonical_dev(dev), PathBuf::from(mnt), fs.to_string()))
        })
        .collect()
}

fn mountpoint_for_device(device: &str) -> Option<PathBuf> {
    let target = canonical_dev(device);
    read_mounts()
        .into_iter()
        .find(|(dev, _, _)| dev == &target)
        .map(|(_, mnt, _)| mnt)
}

fn format_cmd_error(out: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !stderr.is_empty() {
        stderr
    } else {
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !stdout.is_empty() { stdout } else { format!("exit status {}", out.status) }
    }
}

/// Mount a Linux block device (e.g. `/dev/sdd1`) via UDisks2 (`udisksctl mount`).
/// Returns the resulting mountpoint directory.
pub fn mount_device(device: &str) -> anyhow::Result<PathBuf> {
    if let Some(existing) = mountpoint_for_device(device) {
        return Ok(existing);
    }
    let out = std::process::Command::new("udisksctl")
        .args(["mount", "--no-user-interaction", "-b", device])
        .output()
        .map_err(|e| anyhow::anyhow!("udisksctl indisponível: {e}"))?;
    if !out.status.success() {
        let msg = format_cmd_error(&out);
        if msg.to_ascii_lowercase().contains("dirty") || msg.to_ascii_lowercase().contains("ntfs") {
            anyhow::bail!("{msg}\n\nDica: se o volume NTFS não foi ejetado corretamente no Windows, rode: sudo ntfsfix -d {device}");
        }
        anyhow::bail!("{msg}");
    }
    if let Some(mnt) = mountpoint_for_device(device) {
        return Ok(mnt);
    }
    std::thread::sleep(std::time::Duration::from_millis(120));
    if let Some(mnt) = mountpoint_for_device(device) {
        return Ok(mnt);
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    if let Some(idx) = stdout.rfind(" /") {
        let path_str = stdout[idx + 1..].trim().trim_end_matches('.');
        if !path_str.is_empty() {
            return Ok(PathBuf::from(path_str));
        }
    }
    anyhow::bail!("Dispositivo montado, mas ponto de montagem não encontrado em /proc/mounts")
}

/// Unmount a mounted volume given either its mountpoint (e.g. `/run/media/orion/Ventoy`)
/// or its block device path (e.g. `/dev/sdd1`). Keeps USB hardware powered on.
pub fn unmount_path(target: &Path) -> anyhow::Result<()> {
    let mounts = read_mounts();
    let target_str = target.to_string_lossy();
    let canon_target = canonical_dev(&target_str);
    let matched = mounts
        .into_iter()
        .find(|(dev, mnt, _)| mnt == target || dev == &canon_target);
    let Some((dev, mnt, _fs)) = matched else {
        return Ok(());
    };
    if mnt == Path::new("/") {
        anyhow::bail!("Não é possível desmontar o sistema raiz (/)");
    }
    if dev.starts_with("/dev/") {
        if let Ok(out) = std::process::Command::new("udisksctl")
            .args(["unmount", "--no-user-interaction", "-b", &dev])
            .output()
        {
            if out.status.success() {
                return Ok(());
            }
            let udisks_err = format_cmd_error(&out);
            // Fallback to umount only if udisksctl itself couldn't find/handle it (not when busy)
            if udisks_err.to_ascii_lowercase().contains("busy") || udisks_err.to_ascii_lowercase().contains("in use") {
                anyhow::bail!("{udisks_err}");
            }
            if let Ok(uout) = std::process::Command::new("umount").arg(&mnt).output() {
                if uout.status.success() {
                    return Ok(());
                }
            }
            anyhow::bail!("{udisks_err}");
        }
    } else {
        for cmd in ["fusermount3", "fusermount"] {
            if let Ok(out) = std::process::Command::new(cmd).args(["-u", &mnt.to_string_lossy()]).output() {
                if out.status.success() {
                    return Ok(());
                }
            }
        }
    }
    let out = std::process::Command::new("umount")
        .arg(&mnt)
        .output()
        .map_err(|e| anyhow::anyhow!("Erro ao executar umount: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        anyhow::bail!("{}", format_cmd_error(&out))
    }
}

/// Safely eject a USB/removable/optical drive: unmounts all mounted partitions of its
/// parent block device, then powers off the drive via `udisksctl power-off` (or `eject` for optical).
pub fn eject_path(target: &Path) -> anyhow::Result<()> {
    let target_str = target.to_string_lossy().into_owned();
    let mounts = read_mounts();
    let dev = if target_str.starts_with("/dev/") {
        canonical_dev(&target_str)
    } else if let Some((d, _, _)) = mounts.iter().find(|(_, mnt, _)| mnt == target) {
        d.clone()
    } else {
        return unmount_path(target);
    };

    if !dev.starts_with("/dev/") {
        return unmount_path(target);
    }

    let base = crate::drives::base_block_dev(&dev);
    let sibling_parts: Vec<(String, PathBuf)> = mounts
        .into_iter()
        .filter(|(mdev, mnt, _)| {
            mnt != Path::new("/")
                && mdev.starts_with("/dev/")
                && (mdev == &dev || base.is_some() && crate::drives::base_block_dev(mdev) == base)
        })
        .map(|(mdev, mnt, _)| (mdev, mnt))
        .collect();

    for (part_dev, part_mnt) in &sibling_parts {
        let _ = part_dev;
        unmount_path(part_mnt)?;
    }

    let (rem, usb) = crate::drives::is_dev_removable_or_usb(&dev);
    if dev.starts_with("/dev/sr") {
        let _ = std::process::Command::new("eject").arg(&dev).output();
        return Ok(());
    }
    if let Some(base_name) = base {
        if rem || usb {
            let parent = format!("/dev/{base_name}");
            if let Ok(out) = std::process::Command::new("udisksctl")
                .args(["power-off", "--no-user-interaction", "-b", &parent])
                .output()
            {
                if !out.status.success() {
                    let msg = format_cmd_error(&out);
                    let low = msg.to_ascii_lowercase();
                    if low.contains("busy") || low.contains("in use") || low.contains("mounted") {
                        anyhow::bail!("{msg}");
                    }
                    log::warn!("udisksctl power-off {parent} returned non-fatal error: {msg}");
                }
            }
        }
    }
    Ok(())
}

pub fn eject(_drive_letter: char) -> anyhow::Result<()> {
    Ok(())
}
