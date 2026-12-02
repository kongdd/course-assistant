use serde_json::{json, Value};
use std::{
    env,
    io::Read,
    net::SocketAddr,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
pub struct BrokerError;

pub struct Broker {
    rpc: SocketAddr,
    cli: PathBuf,
    pub api: String,
    network_name: String,
    peer: String,
}

fn required(name: &str, max: usize) -> Result<String, String> {
    let value = env::var(name).map_err(|_| format!("missing or invalid {name}"))?;
    if value.len() > max || value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(format!("invalid {name}"));
    }
    Ok(value)
}

// EasyTier 2.7.1 returns an existing grant unchanged for an idempotent generate.
// Its protobuf JSON omits default false/empty fields and encodes int64s as strings.
fn student_grant(list: &Value, id: &str, expiry: &Value, now: u64) -> bool {
    let Some(rows) = list["credentials"].as_array() else {
        return false;
    };
    let mut matches = rows
        .iter()
        .filter(|r| r["credential_id"].as_str() == Some(id));
    let Some(row) = matches.next() else {
        return false;
    };
    matches.next().is_none()
        && row["reusable"].as_bool() == Some(false)
        && row
            .get("allow_relay")
            .is_none_or(|v| v.as_bool() == Some(false))
        && ["groups", "allowed_proxy_cidrs"].iter().all(|k| {
            row.get(*k)
                .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
        })
        && &row["expiry_unix"] == expiry
        && expiry
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|end| end > now && end - now <= 7200)
}

impl Broker {
    pub fn from_env() -> Result<Option<Self>, String> {
        let rpc = match env::var("COURSE_ADMIN_RPC") {
            Err(env::VarError::NotPresent) => return Ok(None),
            Err(_) => return Err("invalid COURSE_ADMIN_RPC".into()),
            Ok(value) => value
                .parse::<SocketAddr>()
                .map_err(|_| "invalid COURSE_ADMIN_RPC")?,
        };
        if !rpc.ip().is_loopback() || rpc.port() == 0 {
            return Err("COURSE_ADMIN_RPC must be a loopback socket with a nonzero port".into());
        }
        let cli =
            PathBuf::from(env::var_os("COURSE_EASYTIER_CLI").ok_or("missing COURSE_EASYTIER_CLI")?);
        if !cli.is_absolute() || !cli.is_file() {
            return Err("COURSE_EASYTIER_CLI must be an absolute path to a file".into());
        }
        let api = required("COURSE_CLASSROOM_URL", 2048)?;
        let peer = required("COURSE_PEER", 2048)?;
        if crate::endpoint::validate_url(&api, false).is_err() {
            return Err("invalid COURSE_CLASSROOM_URL".into());
        }
        if crate::endpoint::validate_url(&peer, true).is_err() {
            return Err("invalid COURSE_PEER".into());
        }
        let network_name = required("ET_NETWORK_NAME", 256)?;
        Ok(Some(Self {
            rpc,
            cli,
            api,
            network_name,
            peer,
        }))
    }

    fn invoke(&self, args: &[&str]) -> Result<Value, BrokerError> {
        self.run(args, Duration::from_secs(5))
    }

    // Queue refresh is advisory; do not stall approvals on a slow peer snapshot.
    pub(crate) fn observe(&self, args: &[&str]) -> Option<Value> {
        self.run(args, Duration::from_secs(1)).ok()
    }

    fn run(&self, args: &[&str], timeout: Duration) -> Result<Value, BrokerError> {
        let mut cmd = Command::new(&self.cli);
        cmd.env_clear();
        #[cfg(windows)]
        if let Some(root) = env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
        let mut child = cmd
            .args(["-p", &self.rpc.to_string(), "-o", "json"])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| BrokerError)?;
        // A full-course peer table can exceed 64 KiB. Still bound memory and time.
        const LIMIT: usize = 512 * 1024;
        let stdout = child.stdout.take().ok_or(BrokerError)?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut data = Vec::new();
            let result = stdout
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut data)
                .map(|_| data);
            let _ = tx.send(result);
        });
        let deadline = Instant::now() + timeout;
        let mut output = None;
        let mut status = None;
        loop {
            if output.is_none() {
                match rx.try_recv() {
                    Ok(Ok(data)) if data.len() <= LIMIT => output = Some(data),
                    Ok(_) | Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if status.is_none() {
                match child.try_wait() {
                    Ok(value) => status = value,
                    Err(_) => break,
                }
            }
            if let (Some(data), Some(exit)) = (&output, status) {
                return if exit.success() {
                    serde_json::from_slice(data).map_err(|_| BrokerError)
                } else {
                    Err(BrokerError)
                };
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(BrokerError)
    }

    pub fn config(&self, id: &str, octet: u8) -> Result<Value, BrokerError> {
        let id = Uuid::parse_str(id).map_err(|_| BrokerError)?.to_string();
        let result = self.invoke(&[
            "credential",
            "generate",
            "--credential-id",
            &id,
            "--ttl",
            "7200",
            "--reusable",
            "false",
        ])?;
        let returned = result
            .get("credential_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or(BrokerError)?;
        let secret = result
            .get("credential_secret")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or(BrokerError)?;
        let list = self.invoke(&["credential", "list"])?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| BrokerError)?
            .as_secs();
        if returned.to_string() != id || !student_grant(&list, &id, &result["expiry_unix"], now) {
            return Err(BrokerError);
        }
        Ok(
            json!({"ip": format!("10.144.77.{octet}"), "network_name": self.network_name,
            "peer": self.peer, "credential": secret}),
        )
    }

    pub fn revoke(&self, id: &str) -> Result<(), BrokerError> {
        let id = Uuid::parse_str(id).map_err(|_| BrokerError)?.to_string();
        let result = self.invoke(&["credential", "revoke", &id])?;
        if result.get("success").and_then(Value::as_bool) == Some(true) {
            return Ok(());
        }
        // The CLI encodes protobuf defaults as {}. A lost success reply (or TTL
        // expiry) is retryable; confirm absence on the same dedicated issuer.
        if result != json!({}) && result != json!({"success":false}) {
            return Err(BrokerError);
        }
        let list = self.invoke(&["credential", "list"])?;
        if list == json!({}) {
            return Ok(());
        }
        let rows = list
            .get("credentials")
            .and_then(Value::as_array)
            .ok_or(BrokerError)?;
        if rows.iter().all(|row| {
            row.get("credential_id")
                .and_then(Value::as_str)
                .is_some_and(|key| key != id)
        }) {
            Ok(())
        } else {
            Err(BrokerError)
        }
    }
}
