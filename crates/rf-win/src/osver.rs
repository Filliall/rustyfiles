//! OS capability helpers (Linux).

pub const SYSTEM_BACKDROP_BUILD: u32 = 22621;

pub fn build() -> u32 {
    0
}

pub fn system_backdrops() -> bool {
    false
}

pub fn has_system_backdrops(_build: u32) -> bool {
    false
}
