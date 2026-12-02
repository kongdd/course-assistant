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
    issuer_id: String,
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
        let issuer_id = Uuid::parse_str(&required("COURSE_ISSUER_INSTANCE_ID", 36)?)
            .ok()
            .filter(|id| id.get_version_num() == 4)
            .ok_or("COURSE_ISSUER_INSTANCE_ID must be the configured issuer UUIDv4")?
            .to_string();
        Ok(Some(Self {
            rpc,
            cli,
            api,
            network_name,
            issuer_id,
            peer,
        }))
    }

    /// Keep an operator configuration change from silently reassigning this course DB.
    pub fn bind_database(
        &self,
        db: &mut rusqlite::Connection,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO course_authority VALUES (1,?1) ON CONFLICT(id) DO NOTHING",
            [&self.network_name],
        )?;
        let matches: bool = tx.query_row(
            "SELECT network=?1 FROM course_authority WHERE id=1",
            [&self.network_name],
            |r| r.get(0),
        )?;
        if !matches {
            return Err("database belongs to a different course issuer network".into());
        }
        let first = tx.execute(
            "INSERT INTO course_issuer_pin VALUES (1,?1) ON CONFLICT(id) DO NOTHING",
            [&self.issuer_id],
        )? == 1;
        if !tx.query_row(
            "SELECT instance_id=?1 FROM course_issuer_pin WHERE id=1",
            [&self.issuer_id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err("database belongs to a different course issuer instance".into());
        }
        if first {
            // The dedicated RPC hosts one issuer. Confirm both configured selectors
            // before recording the pair; subsequent calls always use the UUID.
            for selector in [
                ["-i", self.issuer_id.as_str()],
                ["-n", self.network_name.as_str()],
            ] {
                let list = self
                    .run(selector, &["credential", "list"], Duration::from_secs(5))
                    .map_err(|_| {
                        "cannot confirm configured course issuer for first database binding"
                    })?;
                if list != json!({}) && !list["credentials"].is_array() {
                    return Err("invalid issuer credential listing".into());
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn issuer_id(&self) -> &str {
        &self.issuer_id
    }

    fn invoke(&self, args: &[&str]) -> Result<Value, BrokerError> {
        self.run(["-i", &self.issuer_id], args, Duration::from_secs(5))
    }

    // Queue refresh is advisory; do not stall approvals on a slow peer snapshot.
    pub(crate) fn observe(&self, args: &[&str]) -> Option<Value> {
        self.run(["-i", &self.issuer_id], args, Duration::from_millis(3500))
            .ok()
    }

    fn run(
        &self,
        selector: [&str; 2],
        args: &[&str],
        timeout: Duration,
    ) -> Result<Value, BrokerError> {
        let mut cmd = Command::new(&self.cli);
        cmd.env_clear();
        #[cfg(windows)]
        if let Some(root) = env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
        let mut child = cmd
            .args(["-p", &self.rpc.to_string(), "-o", "json"])
            .args(selector)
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
        // Even a positive ACK must be followed by confirmed absence. An already
        // absent grant (expired or lost reply) encodes as the protobuf default {}.
        if result != json!({}) && !result.get("success").is_some_and(Value::is_boolean) {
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
