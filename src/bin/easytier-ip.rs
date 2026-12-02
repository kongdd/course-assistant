use serde::Deserialize;
use std::{collections::BTreeMap, error::Error, net::Ipv4Addr, process::Command};

const NETWORK: [u8; 3] = [10, 144, 77];
const MANAGED: [(u8, &str); 2] = [(1, "教师"), (2, "课程签发器")];

#[derive(Deserialize)]
struct Authority {
    issuer_id: uuid::Uuid,
    leases: Vec<u8>,
}

#[derive(Default, Deserialize)]
struct Peer {
    ipv4: String,
    hostname: String,
    #[serde(default)]
    cidr: String,
    #[serde(default)]
    cost: String,
    #[serde(default)]
    tunnel_proto: String,
    #[serde(default)]
    lat_ms: String,
    #[serde(default)]
    tx_bytes: String,
    #[serde(default)]
    rx_bytes: String,
    #[serde(default)]
    loss_rate: String,
    #[serde(default)]
    nat_type: String,
}

fn occupied(
    peers: &[Peer],
    leases: &[u8],
    reserved: &[(u8, &str)],
) -> Result<BTreeMap<u8, String>, Box<dyn Error>> {
    let mut used: BTreeMap<u8, String> = reserved
        .iter()
        .map(|(last, name)| (*last, format!("{name}（预留）")))
        .collect();
    for &last in leases {
        if !(3..=254).contains(&last) {
            return Err("租约快照包含无效地址".into());
        }
        used.insert(last, "已租用（当前未见在线）".into());
    }
    for peer in peers {
        if peer.ipv4.is_empty() {
            continue;
        }
        let ip: Ipv4Addr = peer.ipv4.parse()?;
        let [a, b, c, last] = ip.octets();
        if [a, b, c] == NETWORK && (1..=254).contains(&last) {
            used.insert(last, format!("{}（在线）", peer.hostname));
        }
    }
    Ok(used)
}

fn local(path: &str, args: &[&str]) -> Result<Vec<u8>, Box<dyn Error>> {
    let out = Command::new("/usr/bin/timeout")
        .env_clear()
        .args(["-k", "1", "8", path])
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err("本机查询失败，请检查课堂后台与签发器服务".into());
    }
    Ok(out.stdout)
}

fn classroom(path: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    local(
        "/usr/bin/curl",
        &[
            "-q",
            "--noproxy",
            "*",
            "-fsS",
            "--max-time",
            "5",
            &format!("http://127.0.0.1:18119/{path}"),
        ],
    )
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !matches!(args.as_slice(), [mode] if mode == "--managed-local") {
        return Err("用法：easytier-ip --managed-local".into());
    }
    let authority = classroom("internal/lease-authority").and_then(|bytes| {
        let value: Authority = serde_json::from_slice(&bytes)?;
        if value.issuer_id.get_version_num() != 4 {
            return Err("签发器 UUID 无效".into());
        }
        Ok(value)
    });
    let issuer = authority.as_ref().ok().map(|a| a.issuer_id.to_string());
    let mut args = vec!["-p", "127.0.0.1:18121", "-o", "json"];
    if let Some(id) = &issuer {
        args.extend(["-i", id]);
    } else {
        println!("未核实签发器 UUID；仅显示本地诊断，不推荐地址");
    }
    args.push("peer");
    let peers: Vec<Peer> = local("/usr/local/lib/course-assistant/easytier-cli", &args)
        .and_then(|bytes| Ok(serde_json::from_slice(&bytes)?))
        .map_err(|e| format!("签发器不可用，剩余数量未知，不推荐地址：{e}"))?;
    {
        let mut locals = peers
            .iter()
            .filter(|p| p.cost.eq_ignore_ascii_case("local"));
        if !locals
            .next()
            .is_some_and(|p| p.ipv4 == "10.144.77.2" && p.hostname == "course-issuer")
            || locals.next().is_some()
        {
            return Err("不是预期的课堂签发节点，不推荐地址".into());
        }
    }

    println!("课程网络：10.144.77.0/24");
    println!("当前可见设备（{} 台，数据为服务器视角）：", peers.len());
    println!(
        "{:<18} {:<32} {:<10} {:<10} {:<10} {:<12} {:<12} {:<8} NAT",
        "虚拟 IPv4", "主机名", "路由", "协议", "延迟(ms)", "上传", "下载", "丢包"
    );
    for peer in &peers {
        if [
            &peer.hostname,
            &peer.cidr,
            &peer.cost,
            &peer.tunnel_proto,
            &peer.lat_ms,
            &peer.tx_bytes,
            &peer.rx_bytes,
            &peer.loss_rate,
            &peer.nat_type,
        ]
        .iter()
        .any(|s| s.chars().any(char::is_control))
        {
            return Err("节点快照含控制字符，不推荐地址".into());
        }
        let cidr = if peer.cidr.is_empty() {
            "-"
        } else {
            &peer.cidr
        };
        println!(
            "{:<18} {:<32} {:<10} {:<10} {:<10} {:<12} {:<12} {:<8} {}",
            cidr,
            peer.hostname,
            peer.cost,
            peer.tunnel_proto,
            peer.lat_ms,
            peer.tx_bytes,
            peer.rx_bytes,
            peer.loss_rate,
            peer.nat_type
        );
    }
    let authority = authority.map_err(|e| format!("租约不可用，剩余数量未知，不推荐地址：{e}"))?;
    let used = occupied(&peers, &authority.leases, &MANAGED)?;
    let free: Vec<u8> = (3..=254).filter(|ip| !used.contains_key(ip)).collect();
    println!("\n预留、在线或已租用地址：");
    for (last, name) in &used {
        println!("  10.144.77.{last:<3} {name}");
    }
    println!(
        "查询时可用：{} 个；最小候选：{}",
        free.len(),
        free.first()
            .map_or_else(|| "无".into(), |ip| format!("10.144.77.{ip}"))
    );
    println!("只读快照，不预留地址；实际领取结果以分配器为准。池内不应有未登记的静态设备。");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("错误：{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserves_known_ips_and_includes_online_peers() {
        let peers: Vec<Peer> = serde_json::from_str(
            r#"[
            {"ipv4":"10.144.77.3","hostname":"student"},
            {"ipv4":"","hostname":"server"},
            {"ipv4":"10.144.78.4","hostname":"other"}
        ]"#,
        )
        .unwrap();
        let used = occupied(&peers, &[3, 4], &MANAGED).unwrap();
        assert_eq!(used.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert!(used[&4].contains("已租用"));
        assert!(occupied(&peers, &[255], &MANAGED).is_err());
    }

    #[test]
    fn rejects_invalid_address() {
        let peers = [Peer {
            ipv4: "invalid".into(),
            hostname: "bad".into(),
            ..Default::default()
        }];
        assert!(occupied(&peers, &[], &MANAGED).is_err());
    }
}
