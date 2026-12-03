//! Linux single-instance IPC over Unix domain sockets in $XDG_RUNTIME_DIR.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

pub fn session_id() -> u32 {
    0
}

pub fn instance_name() -> String {
    std::env::var("ORIONFILES_INSTANCE")
        .or_else(|_| std::env::var("RUSTYFILES_INSTANCE"))
        .unwrap_or_else(|_| "orionfiles".into())
}

pub(crate) fn socket_path(app: &str) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let suffix = match std::env::var_os("ORIONFILES_CONFIG_DIR").or_else(|| std::env::var_os("RUSTYFILES_CONFIG_DIR")) {
        Some(dir) => {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            dir.to_string_lossy().hash(&mut h);
            format!("-{:08x}", h.finish() as u32)
        }
        None => String::new(),
    };
    base.join(format!("{app}{suffix}.sock"))
}

pub enum Role {
    Primary(InstanceGuard),
    Forwarded,
}

pub struct InstanceGuard(pub(crate) PathBuf);
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub struct Presence(PathBuf);
impl Drop for Presence {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn presence_path(what: &str) -> PathBuf {
    let mut p = socket_path(what);
    p.set_extension("here");
    p
}

pub fn announce(what: &str) -> Option<Presence> {
    let p = presence_path(what);
    std::fs::write(&p, std::process::id().to_string()).ok()?;
    Some(Presence(p))
}

pub fn is_announced(what: &str) -> bool {
    presence_path(what).exists()
}

pub fn wait_until_gone(what: &str) -> bool {
    let p = presence_path(what);
    for _ in 0..50 {
        if !p.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !p.exists()
}

pub fn acquire(message: &str) -> Role {
    acquire_app(&instance_name(), message)
}

pub fn acquire_app(app: &str, message: &str) -> Role {
    let path = socket_path(app);
    if path.exists() {
        if send_to(app, message) {
            return Role::Forwarded;
        }
        let _ = std::fs::remove_file(&path);
    }
    Role::Primary(InstanceGuard(path))
}

pub fn send_to(app: &str, message: &str) -> bool {
    let path = socket_path(app);
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream.write_all(message.as_bytes()).is_ok()
}

pub fn serve(on_message: impl Fn(String) + Send + Sync + 'static) {
    serve_app(&instance_name(), on_message);
}

pub fn serve_app(app: &str, on_message: impl Fn(String) + Send + Sync + 'static) {
    let path = socket_path(app);
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        log::warn!("single_instance: failed to bind {}", path.display());
        return;
    };
    let _ = std::thread::Builder::new().name(format!("rf-ipc-{app}")).spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut stream = conn;
            let mut buf = String::new();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            if stream.read_to_string(&mut buf).is_ok() {
                on_message(buf);
            }
        }
    });
}
