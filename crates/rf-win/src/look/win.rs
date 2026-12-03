//! QuickLook window helpers for Linux.

pub fn work_area_at_cursor() -> [f32; 4] {
    [0.0, 0.0, 1920.0, 1080.0]
}

pub fn work_area_of(_hwnd: isize) -> [f32; 4] {
    [0.0, 0.0, 1920.0, 1080.0]
}

pub fn allow_any_foreground() {}
pub fn set_topmost(_hwnd: isize, _on: bool) {}
pub fn set_rect(_hwnd: isize, _rect: [f32; 4], _scale: f32) {}
pub fn set_show_in_taskbar(_hwnd: isize, _show: bool) {}
pub fn process_running(_exe: &str) -> bool {
    false
}

pub fn in_top_strip(p: (i32, i32), width: i32, strip: i32) -> bool {
    p.0 >= 0 && p.0 < width && p.1 >= 0 && p.1 < strip
}

pub fn pointer_in_top_strip(_hwnd: isize, _strip: i32) -> bool {
    false
}
