//! EasyTier configuration and foreground core lifecycle, independent of the UI.
use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Serialize)]
struct Config<'a> {
    dhcp: bool,
    network_identity: Identity<'a>,
    peer: [Peer<'a>; 1],
}

#[derive(Serialize)]
struct Identity<'a> {
    network_name: &'a str,
    network_secret: &'a str,
}

#[derive(Serialize)]
struct Peer<'a> {
    uri: &'a str,
}

/// Create a new DHCP profile without replacing an existing file.
pub fn create_profile(path: &Path, name: &str, password: &str, peer: &str) -> io::Result<()> {
    let (name, peer) = (name.trim(), peer.trim());
    if name.is_empty() || password.is_empty() || peer.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "必填项不能为空",
        ));
    }
    let config = toml::to_string(&Config {
        dhcp: true,
        network_identity: Identity {
            network_name: name,
            network_secret: password,
        },
        peer: [Peer { uri: peer }],
    })
    .map_err(|_| io::Error::other("无法生成 TOML"))?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(config.as_bytes())?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Checking,
    Running,
}

pub struct Connection {
    core: PathBuf,
    active: Option<Active>,
}

struct Active {
    child: Child,
    profile: PathBuf,
    check_deadline: Option<Instant>,
}

impl Drop for Active {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Connection {
    pub fn new(core: PathBuf) -> Self {
        Self { core, active: None }
    }

    pub fn status(&self) -> Status {
        match &self.active {
            None => Status::Stopped,
            Some(active) if active.check_deadline.is_some() => Status::Checking,
            Some(_) => Status::Running,
        }
    }

    pub fn connect(&mut self, profile: &Path) -> io::Result<()> {
        if self.active.is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "已有连接任务"));
        }
        let profile = fs::canonicalize(profile)?;
        if !profile.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择 TOML 文件",
            ));
        }
        let child = self.command(&profile)?.arg("--check-config").spawn()?;
        self.active = Some(Active {
            child,
            profile,
            check_deadline: Some(Instant::now() + Duration::from_secs(10)),
        });
        Ok(())
    }

    /// Advance validation and observe exit without waiting on a running process.
    pub fn poll(&mut self) -> io::Result<()> {
        let Some(mut active) = self.active.take() else {
            return Ok(());
        };
        let exit = active.child.try_wait()?;
        match (active.check_deadline, exit) {
            (Some(_), Some(status)) if status.success() => {
                active.child = self.command(&active.profile)?.spawn()?;
                active.check_deadline = None;
            }
            (Some(_), Some(_)) => return Err(io::Error::other("EasyTier 未通过 TOML 检查")),
            (Some(deadline), None) if Instant::now() >= deadline => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "检查 TOML 超时"));
            }
            (None, Some(status)) => {
                return Err(io::Error::other(format!("EasyTier 已退出（{status}）")));
            }
            _ => {}
        }
        self.active = Some(active);
        Ok(())
    }

    pub fn disconnect(&mut self) {
        self.active = None;
    }

    fn command(&self, profile: &Path) -> io::Result<Command> {
        let mut cmd = Command::new(fs::canonicalize(&self.core)?);
        cmd.arg("--config-file")
            .arg(profile)
            .args(["--rpc-portal", "127.0.0.1:0", "--disable-env-parsing"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (key, _) in env::vars_os() {
            if key
                .to_string_lossy()
                .get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case("ET_"))
            {
                cmd.env_remove(key);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        Ok(cmd)
    }
}
