//! Linux mounted volumes, filesystems, and block device properties (/proc/mounts + statvfs + /sys/block).

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Drive {
    pub root: PathBuf,
    pub letter: char,
    pub label: String,
    pub kind: DriveKind,
    pub total: u64,
    pub free: u64,
    pub fs: String,
    pub external: bool,
    pub device: String,
    pub mounted: bool,
}

impl Drive {
    pub fn display_name(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        if self.root == Path::new("/") {
            return "File System (/)".to_string();
        }
        if let Some(name) = self.root.file_name().and_then(|n| n.to_str()) {
            return name.to_string();
        }
        match self.kind {
            DriveKind::Removable => "Removable Drive".to_string(),
            DriveKind::Network => "Network Mount".to_string(),
            DriveKind::Optical => "Optical Drive".to_string(),
            _ => self.root.display().to_string(),
        }
    }

    pub fn used_fraction(&self) -> f32 {
        if self.total == 0 { 0.0 } else { 1.0 - self.free as f32 / self.total as f32 }
    }
}

pub fn letter_bit(letter: char) -> Option<u32> {
    let l = letter.to_ascii_uppercase();
    l.is_ascii_uppercase().then(|| 1u32 << (l as u8 - b'A'))
}

pub fn mask_of_letters<S: AsRef<str>>(letters: &[S]) -> u32 {
    letters
        .iter()
        .filter_map(|s| s.as_ref().trim().chars().next().and_then(letter_bit))
        .fold(0, |m, b| m | b)
}

pub fn letters_of_mask(mask: u32) -> Vec<char> {
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i) as char).collect()
}

static HIDDEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_hidden(mask: u32) {
    HIDDEN.store(mask, std::sync::atomic::Ordering::Relaxed);
}

pub fn hidden() -> u32 {
    HIDDEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn policy_hidden() -> u32 {
    0
}

pub fn visible_drives() -> Vec<Drive> {
    list_drives()
}

pub fn letter_present(_letter: char) -> bool {
    false
}

fn unescape_mount(s: &str) -> String {
    s.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn statvfs_space(path: &Path) -> (u64, u64) {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else { return (0, 0) };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return (0, 0);
    }
    let frsize = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    let free = (st.f_bavail as u64).saturating_mul(frsize);
    (total, free)
}

pub(crate) fn base_block_dev(dev: &str) -> Option<String> {
    let name = dev.strip_prefix("/dev/")?;
    if name.starts_with("nvme") {
        let base = name.split('p').next()?;
        return Some(base.to_string());
    }
    if name.starts_with("mmcblk") {
        let base = name.split('p').next()?;
        return Some(base.to_string());
    }
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

pub(crate) fn is_dev_removable_or_usb(dev: &str) -> (bool, bool) {
    let Some(base) = base_block_dev(dev) else { return (false, false) };
    let rem = std::fs::read_to_string(format!("/sys/block/{base}/removable"))
        .ok()
        .is_some_and(|s| s.trim() == "1");
    let usb = std::fs::read_link(format!("/sys/block/{base}"))
        .ok()
        .is_some_and(|p| p.to_string_lossy().contains("/usb"));
    (rem, usb)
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

fn format_short_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn is_mountable_fs(fs: &str) -> bool {
    matches!(
        fs.to_ascii_lowercase().as_str(),
        "vfat"
            | "fat"
            | "fat32"
            | "fat16"
            | "exfat"
            | "ntfs"
            | "ntfs3"
            | "ext4"
            | "ext3"
            | "ext2"
            | "btrfs"
            | "xfs"
            | "f2fs"
            | "jfs"
            | "reiserfs"
            | "iso9660"
            | "udf"
            | "hfs"
            | "hfsplus"
            | "apfs"
    )
}

fn is_hidden_system_partition(label: Option<&str>, parttypename: Option<&str>) -> bool {
    if let Some(lbl) = label {
        if lbl.eq_ignore_ascii_case("VTOYEFI") {
            return true;
        }
    }
    if let Some(pt) = parttypename {
        let low = pt.to_ascii_lowercase();
        if low.contains("efi")
            || low.contains("microsoft reserved")
            || low.contains("bios boot")
            || low.contains("recovery")
        {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone)]
struct FlatBlock {
    name: String,
    path: String,
    size: u64,
    fstype: Option<String>,
    label: Option<String>,
    mountpoint: Option<String>,
    dev_type: String,
    parttypename: Option<String>,
    rm: bool,
    external: bool,
    has_children: bool,
}

fn json_u64(v: Option<&serde_json::Value>) -> u64 {
    match v {
        Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(serde_json::Value::String(s)) => s.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn json_bool(v: Option<&serde_json::Value>) -> bool {
    match v {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0) != 0,
        Some(serde_json::Value::String(s)) => matches!(s.trim(), "1" | "true" | "TRUE"),
        _ => false,
    }
}

fn json_str(v: Option<&serde_json::Value>) -> Option<String> {
    v.and_then(|x| x.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn collect_lsblk_nodes(
    arr: &[serde_json::Value],
    parent_tran: Option<&str>,
    parent_rm: bool,
    parent_hotplug: bool,
    out: &mut Vec<FlatBlock>,
) {
    for node in arr {
        let Some(obj) = node.as_object() else { continue };
        let Some(name) = json_str(obj.get("name")) else { continue };
        let path = json_str(obj.get("path")).unwrap_or_else(|| format!("/dev/{name}"));
        let size = json_u64(obj.get("size"));
        let fstype = json_str(obj.get("fstype"));
        let label = json_str(obj.get("label"));
        let mountpoint = json_str(obj.get("mountpoint"));
        let dev_type = json_str(obj.get("type")).unwrap_or_default();
        let parttypename = json_str(obj.get("parttypename"));
        let tran_own = json_str(obj.get("tran"));
        let tran = tran_own.as_deref().or(parent_tran);
        let rm = json_bool(obj.get("rm")) || parent_rm;
        let hotplug = json_bool(obj.get("hotplug")) || parent_hotplug;
        let is_usb = tran.is_some_and(|t| t.eq_ignore_ascii_case("usb"));
        let is_mmc = tran.is_some_and(|t| t.eq_ignore_ascii_case("mmc")) || name.starts_with("mmcblk");
        let external = is_usb || hotplug || is_mmc;
        let children = obj.get("children").and_then(|v| v.as_array());
        let has_children = children.is_some_and(|c| !c.is_empty());

        out.push(FlatBlock {
            name,
            path: canonical_dev(&path),
            size,
            fstype,
            label,
            mountpoint,
            dev_type,
            parttypename,
            rm,
            external,
            has_children,
        });

        if let Some(ch) = children {
            collect_lsblk_nodes(ch, tran, rm, hotplug, out);
        }
    }
}

fn read_lsblk_blocks() -> Vec<FlatBlock> {
    let Ok(output) = std::process::Command::new("lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,PATH,SIZE,FSTYPE,LABEL,MOUNTPOINT,RM,TRAN,TYPE,HOTPLUG,PARTTYPENAME",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return Vec::new();
    };
    let Some(arr) = root.get("blockdevices").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect_lsblk_nodes(arr, None, false, false, &mut out);
    out
}

fn is_ignored_fs(fs: &str, dev: &str, mount: &str) -> bool {
    if matches!(
        fs,
        "proc" | "sysfs" | "devtmpfs" | "devpts" | "tmpfs" | "cgroup" | "cgroup2"
            | "pstore" | "efivarfs" | "bpf" | "tracefs" | "debugfs" | "securityfs"
            | "hugetlbfs" | "mqueue" | "configfs" | "fusectl" | "autofs" | "nsfs"
            | "rpc_pipefs" | "overlay" | "squashfs" | "ramfs" | "binfmt_misc"
            | "fuse.portal" | "fuse.gvfsd-fuse" | "fuse.revokefs-fuse"
    ) {
        return true;
    }
    if mount.starts_with("/proc")
        || mount.starts_with("/sys")
        || mount.starts_with("/dev")
        || mount.starts_with("/run/user/")
        || mount.starts_with("/boot/efi")
        || mount.starts_with("/snap/")
    {
        return true;
    }
    if !dev.starts_with("/dev/") && !is_net_fs(fs) {
        return true;
    }
    false
}

fn is_net_fs(fs: &str) -> bool {
    matches!(fs, "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "fuse.sshfs" | "sshfs" | "davfs" | "9p")
}

pub fn list_drives() -> Vec<Drive> {
    let blocks = read_lsblk_blocks();
    let block_map: std::collections::HashMap<String, &FlatBlock> =
        blocks.iter().map(|b| (b.path.clone(), b)).collect();

    let mut seen_mounts = std::collections::HashSet::new();
    let mut seen_devs = std::collections::HashSet::new();
    let mut drives = Vec::new();

    if let Ok(content) = std::fs::read_to_string("/proc/mounts") {
        for line in content.lines() {
            let mut parts = line.split_whitespace();
            let (Some(dev), Some(raw_mount), Some(fs)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let mount = unescape_mount(raw_mount);
            let canon = canonical_dev(dev);
            if is_ignored_fs(fs, dev, &mount) {
                if dev.starts_with("/dev/") {
                    seen_devs.insert(canon);
                }
                continue;
            }
            if !seen_mounts.insert(mount.clone()) {
                continue;
            }
            if dev.starts_with("/dev/") && !seen_devs.insert(canon.clone()) && mount != "/" {
                continue;
            }
            let path = PathBuf::from(&mount);
            let (total, free) = statvfs_space(&path);
            let (rem_sys, usb_sys) = is_dev_removable_or_usb(&canon);
            let blk = block_map.get(&canon).copied();
            let rem = rem_sys || blk.is_some_and(|b| b.rm);
            let external = usb_sys || blk.is_some_and(|b| b.external);
            let kind = if is_net_fs(fs) {
                DriveKind::Network
            } else if canon.starts_with("/dev/sr")
                || blk.is_some_and(|b| b.dev_type == "rom")
                || fs == "iso9660"
                || fs == "udf"
            {
                DriveKind::Optical
            } else if rem {
                DriveKind::Removable
            } else {
                DriveKind::Fixed
            };
            let label = if mount == "/" {
                "Orion OS (/)".to_string()
            } else if let Some(lbl) = blk.and_then(|b| b.label.clone()) {
                lbl
            } else {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| mount.clone())
            };
            drives.push(Drive {
                root: path,
                letter: '/',
                label,
                kind,
                total,
                free,
                fs: fs.to_string(),
                external: external && kind != DriveKind::Network,
                device: if dev.starts_with("/dev/") { canon } else { String::new() },
                mounted: true,
            });
        }
    }

    // Discover plugged-in, unmounted external/USB/optical and local partitions via lsblk.
    for blk in &blocks {
        if blk.size == 0
            || blk.has_children
            || blk.mountpoint.is_some()
            || seen_devs.contains(&blk.path)
            || blk.dev_type == "loop"
            || blk.name.starts_with("zram")
            || blk.name.starts_with("ram")
            || blk.name.starts_with("loop")
        {
            continue;
        }
        let Some(fs) = blk.fstype.as_deref() else {
            continue;
        };
        if !is_mountable_fs(fs) {
            continue;
        }
        if is_hidden_system_partition(blk.label.as_deref(), blk.parttypename.as_deref()) {
            continue;
        }
        let (rem_sys, usb_sys) = is_dev_removable_or_usb(&blk.path);
        let rem = blk.rm || rem_sys;
        let external = blk.external || usb_sys;
        let kind = if blk.dev_type == "rom" || blk.path.starts_with("/dev/sr") || fs == "iso9660" || fs == "udf" {
            DriveKind::Optical
        } else if rem {
            DriveKind::Removable
        } else {
            DriveKind::Fixed
        };
        let label = match blk.label.as_deref() {
            Some(lbl) if !lbl.is_empty() => lbl.to_string(),
            _ => format!("{} ({})", format_short_size(blk.size), blk.name),
        };
        seen_devs.insert(blk.path.clone());
        drives.push(Drive {
            root: PathBuf::from(&blk.path),
            letter: '/',
            label,
            kind,
            total: blk.size,
            free: 0,
            fs: fs.to_string(),
            external,
            device: blk.path.clone(),
            mounted: false,
        });
    }

    drives.sort_by(|a, b| {
        let rank = |d: &Drive| {
            if d.mounted && d.root == Path::new("/") {
                0
            } else if d.mounted && d.kind == DriveKind::Fixed && !d.external {
                1
            } else if d.mounted && d.kind != DriveKind::Network {
                2
            } else if !d.mounted && (d.external || matches!(d.kind, DriveKind::Removable | DriveKind::Optical)) {
                3
            } else if !d.mounted {
                4
            } else {
                5
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.root.cmp(&b.root))
    });
    drives
}

pub fn share_label(_share: &str) -> Option<String> {
    None
}

pub fn mapped_label(_share: &str) -> Option<String> {
    None
}

pub fn set_mapped_label(_share: &str, _label: &str) -> std::io::Result<()> {
    Ok(())
}

pub fn share_of(_letter: char) -> Option<String> {
    None
}

pub fn mapped_drives() -> Vec<(char, String)> {
    Vec::new()
}

pub fn is_network_path(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.starts_with("smb://") || s.starts_with("sftp://") || s.starts_with("nfs://") || s.starts_with(r"\\")
}

pub fn external_bus(_letter: char) -> bool {
    false
}

pub fn is_removable(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.starts_with("/run/media/") || s.starts_with("/media/")
}

pub fn slow_to_read(path: &Path) -> bool {
    is_network_path(path) || is_removable(path)
}

pub fn drive_mask() -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Ok(m) = std::fs::read_to_string("/proc/mounts") {
        m.hash(&mut h);
    }
    if let Ok(p) = std::fs::read_to_string("/proc/partitions") {
        p.hash(&mut h);
    }
    h.finish() as u32
}

pub fn seek_penalty(path: &Path) -> Option<bool> {
    let info = disk_info(path);
    info.seek_penalty
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Nvme,
    Sata,
    Usb,
    Sd,
    Raid,
    Spaces,
    Scsi,
    Virtual,
    Other(u32),
}

#[derive(Debug, Clone, Default)]
pub struct DiskInfo {
    pub bus: Option<Bus>,
    pub model: Option<String>,
    pub seek_penalty: Option<bool>,
    pub removable: bool,
    pub host_memory_buffer_kib: Option<(u32, u32)>,
}

impl DiskInfo {
    pub fn dramless(&self) -> Option<bool> {
        self.host_memory_buffer_kib.map(|(preferred, min)| preferred > 0 || min > 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DiskKind {
    Hdd,
    SataSsd,
    NvmeSsd,
    DramlessSsd,
    UsbStick,
    Network,
    Unknown,
}

impl DiskKind {
    pub const CHOICES: [DiskKind; 6] = [
        DiskKind::Hdd,
        DiskKind::SataSsd,
        DiskKind::NvmeSsd,
        DiskKind::DramlessSsd,
        DiskKind::UsbStick,
        DiskKind::Network,
    ];
}

pub fn disk_info(path: &Path) -> DiskInfo {
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
        return DiskInfo::default();
    };
    let p_str = path.to_string_lossy();
    let mut best_mount = "";
    let mut best_dev = "";
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dev), Some(mnt)) = (parts.next(), parts.next()) else { continue };
        if p_str.starts_with(mnt) && mnt.len() >= best_mount.len() {
            best_mount = mnt;
            best_dev = dev;
        }
    }
    let Some(base) = base_block_dev(best_dev) else {
        return DiskInfo::default();
    };
    let rotational = std::fs::read_to_string(format!("/sys/block/{base}/queue/rotational"))
        .ok()
        .map(|s| s.trim() == "1");
    let model = std::fs::read_to_string(format!("/sys/block/{base}/device/model"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (removable, usb) = is_dev_removable_or_usb(best_dev);
    let bus = if base.starts_with("nvme") {
        Some(Bus::Nvme)
    } else if usb {
        Some(Bus::Usb)
    } else if base.starts_with("mmcblk") {
        Some(Bus::Sd)
    } else {
        Some(Bus::Sata)
    };
    DiskInfo {
        bus,
        model,
        seek_penalty: rotational,
        removable,
        host_memory_buffer_kib: None,
    }
}

pub fn disk_kind(path: &Path) -> DiskKind {
    if is_network_path(path) {
        return DiskKind::Network;
    }
    kind_from(&disk_info(path))
}

pub fn kind_from(i: &DiskInfo) -> DiskKind {
    match (i.seek_penalty, i.bus, i.removable) {
        (Some(true), _, _) => DiskKind::Hdd,
        (_, _, true) => DiskKind::UsbStick,
        (None, Some(Bus::Usb), _) => DiskKind::Hdd,
        (_, Some(Bus::Nvme), _) if i.dramless() == Some(true) => DiskKind::DramlessSsd,
        (_, Some(Bus::Nvme), _) => DiskKind::NvmeSsd,
        (Some(false), _, _) => DiskKind::SataSsd,
        _ => DiskKind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_drives_discovers_root_and_external_blocks() {
        let drives = list_drives();
        assert!(drives.iter().any(|d| d.mounted && d.root == Path::new("/")));
        for d in &drives {
            eprintln!(
                "DRIVE: mounted={} kind={:?} external={} root={} dev={} fs={} total={} label={:?}",
                d.mounted,
                d.kind,
                d.external,
                d.root.display(),
                d.device,
                d.fs,
                d.total,
                d.label
            );
        }
        assert!(
            !drives.iter().any(|d| d.label.eq_ignore_ascii_case("VTOYEFI")),
            "EFI helper partitions should stay hidden when unmounted"
        );
    }
}
