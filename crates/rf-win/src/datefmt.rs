//! Short local date and time formatting on Linux.

use chrono::{DateTime, Local};

pub fn short_date_time(dt: &DateTime<Local>) -> Option<String> {
    Some(dt.format("%d/%m/%Y %H:%M").to_string())
}

pub fn short_date(dt: &DateTime<Local>) -> Option<String> {
    Some(dt.format("%d/%m/%Y").to_string())
}
