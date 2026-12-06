#![cfg(windows)]

#[path = "../src/winjob.rs"]
mod winjob;

use std::{
    env, fs,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    },
};

const ROLE: &str = "COURSE_QA_WINJOB_ROLE";
const PID_FILE: &str = "COURSE_QA_WINJOB_PID_FILE";
const TEST: &str = "forced_termination_reaps_child";

struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn(role: &str) -> Command {
    let mut cmd = Command::new(env::current_exe().unwrap());
    cmd.args(["--exact", TEST, "--nocapture"]).env(ROLE, role);
    cmd
}

#[test]
fn forced_termination_reaps_child() {
    const FALLBACK: Duration = Duration::from_secs(30);
    match env::var(ROLE).as_deref() {
        Ok("child") => return thread::sleep(FALLBACK),
        Ok(role @ ("owner" | "control")) => {
            if role == "owner" {
                winjob::supervise().expect("assign launcher to its job");
            }
            let fixture = Fixture(spawn("child").env_remove(PID_FILE).spawn().unwrap());
            let ready = PathBuf::from(env::var_os(PID_FILE).unwrap());
            let pending = ready.with_extension("tmp");
            fs::write(&pending, fixture.0.id().to_string()).unwrap();
            fs::rename(pending, ready).unwrap();
            thread::sleep(FALLBACK);
            return;
        }
        _ => (),
    }
    assert_eq!(force_and_observe("control", 250), WAIT_TIMEOUT);
    assert_eq!(force_and_observe("owner", 5_000), WAIT_OBJECT_0);
}

fn force_and_observe(role: &str, timeout_ms: u32) -> u32 {
    let tmp = tempfile::tempdir().unwrap();
    let ready = tmp.path().join("child.pid");
    let mut owner = Fixture(spawn(role).env(PID_FILE, &ready).spawn().unwrap());
    let start = Instant::now();
    let pid: u32 = loop {
        if let Ok(value) = fs::read_to_string(&ready) {
            break value.parse().unwrap();
        }
        assert!(
            owner.0.try_wait().unwrap().is_none(),
            "owner failed before spawning child"
        );
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "owner did not report the child"
        );
        thread::sleep(Duration::from_millis(20));
    };
    // Keep a handle to this exact fixture, rather than looking up the PID again after it dies.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
    assert!(!raw.is_null(), "could not open child process");
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let h = handle.as_raw_handle();
    assert_eq!(unsafe { WaitForSingleObject(h, 0) }, WAIT_TIMEOUT);
    owner.0.kill().unwrap(); // TerminateProcess: no Rust Drop in the owner can clean up its child.
    owner.0.wait().unwrap();
    let exited = unsafe { WaitForSingleObject(h, timeout_ms) };
    if exited != WAIT_OBJECT_0 {
        // Clean up the unsupervised control or a failed job test.
        unsafe { TerminateProcess(h, 1) };
        assert_eq!(unsafe { WaitForSingleObject(h, 5_000) }, WAIT_OBJECT_0);
    }
    exited
}
