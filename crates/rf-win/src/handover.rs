//! Launch hand-over over Unix domain sockets on Linux.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::single_instance::{Role, instance_name, socket_path};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub connect: Duration,
    pub stall: Duration,
    pub exit_wait: Duration,
}

pub const LIMITS: Limits = Limits {
    connect: Duration::from_millis(2_000),
    stall: Duration::from_millis(10_000),
    exit_wait: Duration::from_millis(4_000),
};

#[derive(Default)]
struct GateState {
    in_flight: usize,
    leaving: bool,
    quit_held_back: bool,
}

pub struct Gate(Mutex<GateState>);

impl Gate {
    pub const fn new() -> Gate {
        Gate(Mutex::new(GateState {
            in_flight: 0,
            leaving: false,
            quit_held_back: false,
        }))
    }

    pub fn admit(&self) -> bool {
        let mut g = self.0.lock().unwrap();
        if g.leaving {
            return false;
        }
        g.in_flight += 1;
        true
    }

    pub fn finished(&self) -> bool {
        let mut g = self.0.lock().unwrap();
        g.in_flight = g.in_flight.saturating_sub(1);
        g.in_flight == 0 && std::mem::take(&mut g.quit_held_back)
    }

    pub fn try_leave(&self) -> bool {
        let mut g = self.0.lock().unwrap();
        if g.in_flight > 0 {
            g.quit_held_back = true;
            return false;
        }
        g.leaving = true;
        true
    }

    pub fn leave_now(&self) {
        self.0.lock().unwrap().leaving = true;
    }

    pub fn is_leaving(&self) -> bool {
        self.0.lock().unwrap().leaving
    }

    pub fn stay(&self) {
        let mut g = self.0.lock().unwrap();
        g.leaving = false;
        g.quit_held_back = false;
    }
}

pub static GATE: Gate = Gate::new();

pub fn tracing() -> bool {
    std::env::var_os("RUSTYFILES_TRACE_HANDOVER").is_some()
}

pub fn trace(step: &str) {
    if tracing() {
        log::info!("handover: {step}");
    }
}

pub struct Ack {
    gate: &'static Gate,
    stream: Option<UnixStream>,
    finished: bool,
}

impl Ack {
    pub fn done(mut self) -> bool {
        if let Some(mut s) = self.stream.take() {
            let _ = s.write_all(b"ok\n");
        }
        self.finished = true;
        self.gate.finished()
    }

    pub fn refuse(mut self) -> bool {
        if let Some(mut s) = self.stream.take() {
            let _ = s.write_all(b"failed\n");
        }
        self.finished = true;
        self.gate.finished()
    }
}

impl Drop for Ack {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.gate.finished();
        }
    }
}

pub fn serve(on_message: impl Fn(String, Ack) + Send + Sync + 'static) {
    serve_with(&instance_name(), &GATE, on_message);
}

pub fn serve_with(app: &str, gate: &'static Gate, on_message: impl Fn(String, Ack) + Send + Sync + 'static) {
    let path = socket_path(app);
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        log::warn!("handover: failed to bind {}", path.display());
        return;
    };
    let on_message = Arc::new(on_message);
    let _ = std::thread::Builder::new().name(format!("rf-handover-{app}")).spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut stream = conn;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let msg = String::from_utf8_lossy(&buf[..n]).into_owned();
            if !gate.admit() {
                let _ = stream.write_all(b"leaving\n");
                continue;
            }
            let _ = stream.write_all(b"q\n");
            let ack = Ack {
                gate,
                stream: Some(stream),
                finished: false,
            };
            on_message(msg, ack);
        }
    });
}

pub fn acquire(message: &str) -> Role {
    acquire_in(&instance_name(), message, &LIMITS)
}

pub fn send_followup(message: &str) -> bool {
    crate::single_instance::send_to(&instance_name(), message)
}

pub fn acquire_in(app: &str, message: &str, _lim: &Limits) -> Role {
    let path = socket_path(app);
    if path.exists() {
        if let Ok(mut stream) = UnixStream::connect(&path) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            if stream.write_all(message.as_bytes()).is_ok() {
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let mut reply = String::new();
                let _ = stream.read_to_string(&mut reply);
                if reply.contains("ok") || reply.contains("q") {
                    return Role::Forwarded;
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    Role::Primary(crate::single_instance::InstanceGuard(path))
}
