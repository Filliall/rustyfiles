//! QuickLook keyboard hook stub for Linux (in-app Spacebar preview works directly via GPUI keybindings).

use super::keys::LookAction;
use super::target::TargetKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookEvent {
    pub action: LookAction,
    pub target: TargetKind,
    pub hwnd: isize,
}

pub fn set_own_windows(_hwnds: Vec<isize>) {}
pub fn pointer_in_preview() {}

pub struct HookHandle;

impl HookHandle {
    pub fn stop(self) {}
}

pub fn start(_on_event: impl Fn(LookEvent) + Send + 'static) -> HookHandle {
    HookHandle
}
