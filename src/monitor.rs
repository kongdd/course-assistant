use std::fmt;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Peer {
    pub hostname: String,
    pub ip: String,
    pub cost: String,
    pub protocol: String,
    pub latency: String,
    pub upload: String,
    pub download: String,
    pub loss: String,
    pub nat: String,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub peers: Vec<Peer>,
}

impl Snapshot {
    pub fn has_route_to(&self, ip: Ipv4Addr) -> bool {
        let mut routes = self.peers.iter().filter(|p| p.ipv4() == Some(ip));
        routes.next().is_some_and(|p| usable_cost(&p.cost)) && routes.next().is_none()
    }

    fn lease_conflict(&self) -> bool {
        self.peers
            .iter()
            .find(|p| p.is_local())
            .and_then(Peer::ipv4)
            .is_some_and(|ip| {
                self.peers
                    .iter()
                    .any(|p| !p.is_local() && p.ipv4() == Some(ip))
            })
    }

    pub fn joined(&self) -> bool {
        self.peers
            .iter()
            .any(|peer| !peer.is_local() && usable_cost(&peer.cost))
    }
}

/// Delay troubleshooting hints, never the loss of a previously verified connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    NoSnapshot,
    AddressConflict,
    Alone,
    NoTeacher,
    NoReply,
    Connected,
}

impl Link {
    pub fn observe(
        view: Option<&Snapshot>,
        teacher: Ipv4Addr,
        probe: impl FnOnce() -> bool,
    ) -> Self {
        match view {
            None => Self::NoSnapshot,
            Some(s) if s.lease_conflict() => Self::AddressConflict,
            Some(s) if !s.joined() => Self::Alone,
            Some(s) if !s.has_route_to(teacher) => Self::NoTeacher,
            Some(_) if !probe() => Self::NoReply,
            Some(_) => Self::Connected,
        }
    }

    pub fn message(self, elapsed: Duration) -> &'static str {
        let overdue = elapsed >= Duration::from_secs(15);
        match self {
            Self::Connected => "已连接，课程网卡可达教师",
            Self::AddressConflict => "本机课程地址与其他节点冲突，请联系老师；不要手动更改 IP",
            Self::NoSnapshot if overdue => {
                "无法核实本机网络状态，请检查课程包内的 EasyTier 组件；仍在检测，可按 R 重试"
            }
            Self::Alone if overdue => {
                "未发现课程节点，请检查网络，并请教师确认课程入口可用；仍在检测，可按 R 重试"
            }
            Self::NoTeacher if overdue => {
                "没有唯一可用的教师路由，请教师确认已入网且课程地址无冲突；仍在检测，可按 R 重试"
            }
            Self::NoReply if overdue => {
                "教师路由可见，但课程网卡通信未验证；请教师检查路由和 ICMP 放行情况，勿关闭防火墙"
            }
            Self::NoSnapshot => "正在读取本机网络状态",
            Self::Alone => "正在连接，尚未发现其他课程节点",
            Self::NoTeacher | Self::NoReply => "已发现课程节点，尚未验证到教师的课程链路",
        }
    }
}

impl Peer {
    fn is_local(&self) -> bool {
        self.cost.trim().eq_ignore_ascii_case("local")
    }

    fn ipv4(&self) -> Option<Ipv4Addr> {
        self.ip.trim().split('/').next()?.parse().ok()
    }
}

fn usable_cost(cost: &str) -> bool {
    let cost = cost.trim();
    cost == "p2p"
        || cost
            .strip_prefix("relay(")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.parse::<u32>().ok())
            .is_some_and(|hops| hops > 1)
}

impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "HOSTNAME IP COST PROTOCOL LATENCY UPLOAD DOWNLOAD LOSS NAT"
        )?;
        for peer in &self.peers {
            writeln!(
                f,
                "{} {} {} {} {} {} {} {} {}",
                peer.hostname,
                peer.ip,
                peer.cost,
                peer.protocol,
                peer.latency,
                peer.upload,
                peer.download,
                peer.loss,
                peer.nat
            )?;
        }
        Ok(())
    }
}

fn field(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => "-".to_owned(),
    }
}

fn parse_snapshot(bytes: &[u8], expected_ip: Ipv4Addr) -> Option<Snapshot> {
    let json: Value = serde_json::from_slice(bytes).ok()?;
    let rows = json.as_array().or_else(|| json.get("peers")?.as_array())?;
    let mut peers = Vec::with_capacity(rows.len());
    for row in rows {
        if !row.is_object() {
            return None;
        }
        let mut ip = field(row, "ipv4");
        if ip == "-" || ip.is_empty() {
            ip = field(row, "cidr");
        }
        peers.push(Peer {
            hostname: field(row, "hostname"),
            ip,
            cost: field(row, "cost"),
            protocol: field(row, "tunnel_proto"),
            latency: field(row, "lat_ms"),
            upload: field(row, "tx_bytes"),
            download: field(row, "rx_bytes"),
            loss: field(row, "loss_rate"),
            nat: field(row, "nat_type"),
        });
    }
    let mut locals = peers.iter().filter(|peer| peer.is_local());
    if locals.next()?.ipv4()? != expected_ip || locals.next().is_some() {
        return None;
    }
    Some(Snapshot { peers })
}

/// Query the CLI, accepting only a snapshot belonging to the expected local node.
pub fn snapshot(cli: &Path, rpc: SocketAddr, expected_ip: Ipv4Addr) -> Option<Snapshot> {
    let deadline = Instant::now() + TIMEOUT;
    let mut child = course_assistant::network_auth::course_tool(cli)
        .arg("-p")
        .arg(rpc.to_string())
        .args(["-o", "json", "peer"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout.take(MAX_OUTPUT + 1).read_to_end(&mut output);
        let _ = tx.send(result.map(|_| output));
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(
                    Duration::from_millis(10)
                        .min(deadline.saturating_duration_since(Instant::now())),
                );
            }
            _ => break None,
        }
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !status?.success() {
        return None;
    }
    let output = rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()?
        .ok()?;
    if output.len() as u64 > MAX_OUTPUT {
        return None;
    }
    parse_snapshot(&output, expected_ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Option<Snapshot> {
        parse_snapshot(json.as_bytes(), Ipv4Addr::new(10, 0, 0, 1))
    }

    #[test]
    fn local_only_is_valid_but_not_joined() {
        let snapshot = parse(r#"[{"ipv4":"10.0.0.1/24","cost":"Local"}]"#).unwrap();
        assert!(!snapshot.joined());
        assert_eq!(snapshot.peers.len(), 1);
    }

    #[test]
    fn checks_local_identity_and_shape() {
        assert!(parse(r#"[{"ipv4":"10.0.0.2","cost":"Local"}]"#).is_none());
        assert!(parse(r#"[{"ipv4":"10.0.0.1","cost":"1"}]"#).is_none());
        assert!(parse("not json").is_none());
        assert!(parse(r#"[null]"#).is_none());
        assert!(parse(
            r#"[{"ipv4":"10.0.0.1","cost":"Local"},{"ipv4":"10.0.0.1","cost":"Local"}]"#
        )
        .is_none());
    }

    #[test]
    fn routes_and_display() {
        let snapshot = parse(r#"{"peers":[
            {"cidr":"10.0.0.1/24","cost":"Local"},
            {"ipv4":"10.0.0.2","hostname":"node","cost":"p2p","tunnel_proto":"udp","lat_ms":"5","tx_bytes":"10","rx_bytes":"20","loss_rate":"0%","nat_type":"Open"}
        ]}"#).unwrap();
        assert!(snapshot.joined());
        assert!(snapshot
            .to_string()
            .contains("node 10.0.0.2 p2p udp 5 10 20 0% Open"));
    }

    #[test]
    fn relay_server_alone_is_not_a_teacher_route() {
        let teacher = Ipv4Addr::new(10, 144, 77, 1);
        for (remote, expected) in [
            ("", false),
            ("10.144.77.2", false),
            ("10.144.77.1/24", true),
        ] {
            let table = format!(
                r#"[{{"ipv4":"10.0.0.1","cost":"Local"}},{{"ipv4":"{remote}","cost":"relay(2)"}}]"#
            );
            assert_eq!(parse(&table).unwrap().has_route_to(teacher), expected);
        }
    }

    #[test]
    fn duplicate_lease_suppresses_teacher_probe_until_conflict_clears() {
        let teacher = Ipv4Addr::new(10, 144, 77, 1);
        let local = r#"{"ipv4":"10.0.0.1/24","cost":"Local"}"#;
        let route = r#"{"ipv4":"10.144.77.1","cost":"p2p"}"#;
        let duplicate = r#"{"ipv4":"10.0.0.1","cost":"relay(2)"}"#;
        let view = parse(&format!("[{local},{route},{duplicate}]"));
        assert_eq!(
            Link::observe(view.as_ref(), teacher, || panic!("probe during conflict")),
            Link::AddressConflict
        );
        let clean = parse(&format!("[{local},{route}]"));
        assert_eq!(
            Link::observe(clean.as_ref(), teacher, || true),
            Link::Connected
        );
    }

    #[test]
    fn teacher_probe_needs_one_route_and_recovers_on_a_later_sample() {
        let teacher = Ipv4Addr::new(10, 144, 77, 1);
        let local = r#"{"ipv4":"10.0.0.1","cost":"Local"}"#;
        let peer = r#"{"ipv4":"10.144.77.1","cost":"relay(2)"}"#;
        let rows = parse(&format!("[{local},{peer},{peer}]"));
        assert_eq!(
            Link::observe(rows.as_ref(), teacher, || panic!("ambiguous route")),
            Link::NoTeacher
        );
        let rows = parse(&format!("[{local},{peer}]"));
        for (reply, expected) in [
            (false, Link::NoReply),
            (true, Link::Connected),
            (false, Link::NoReply),
        ] {
            assert_eq!(Link::observe(rows.as_ref(), teacher, || reply), expected);
        }
        for fault in [
            Link::NoSnapshot,
            Link::Alone,
            Link::NoTeacher,
            Link::NoReply,
        ] {
            assert_ne!(
                fault.message(Duration::from_secs(14)),
                fault.message(Duration::from_secs(15))
            );
            assert_ne!(
                fault.message(Duration::ZERO),
                Link::Connected.message(Duration::ZERO)
            );
        }
    }

    #[test]
    fn unreachable_peer_does_not_join() {
        for cost in ["-", "", "255", "inf", "unreachable"] {
            let json = format!(
                r#"[{{"ipv4":"10.0.0.1","cost":"Local"}},{{"ipv4":"10.0.0.2","cost":"{}"}}]"#,
                cost
            );
            assert!(!parse(&json).unwrap().joined(), "cost {cost}");
        }
    }
}
