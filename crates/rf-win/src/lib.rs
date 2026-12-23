//! Native Linux platform layer for RustyFiles (replaces rf-win Win32 backend).

pub mod accent;
pub mod apppkg;
pub mod apps;
pub mod clipboard;
pub mod complete;
pub mod datefmt;
pub mod design;
pub mod dialogs;
pub mod diskusage;
pub mod docs;
pub mod drives;
pub mod editors;
pub mod elf;
pub mod encoding;
pub mod fastcopy;
pub mod fastdelete;
pub mod fastrecycle;
pub mod fileactions;
pub mod fileinfo;
pub mod fileops;
pub mod foldersize;
pub mod git;
pub mod git_program;
pub mod handover;
pub mod hash;
pub mod known;
pub mod listing;
pub mod look;
pub mod memory;
pub mod openrules;
pub mod openwith;
pub mod organize;
pub mod osver;
pub mod ownfolder;
pub mod pane_picture;
pub mod pe;
pub mod portable;
pub mod psd_thumb;
pub mod recycle;
pub mod rotate;
pub mod runcmd;
pub mod runfind;
pub mod search;
pub mod servicemenus;
pub mod shell;
pub mod single_instance;
pub mod sta;
pub mod thumbs;
pub mod toast_post;
pub mod tree_watch;
pub mod volume;
pub mod watch;
pub mod wide;
pub mod window;

mod win_stubs;
pub use win_stubs::*;

pub use drives::{Drive, DriveKind, list_drives};
pub use known::{KnownFolder, known_folders};
pub use listing::{ListError, list_dir, stat_entry};

/// Milliseconds since process start.
pub fn process_age_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
