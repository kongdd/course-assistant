use course_assistant::{endpoint::validate_url, network_auth::NetworkAuth};
use std::{env, fs::OpenOptions, io::Write, path::Path, process::ExitCode};

type Result<T> = std::result::Result<T, &'static str>;

fn make_config(
    api: &str,
    peer: &str,
    token: &str,
    name: &str,
    auth: &NetworkAuth,
) -> Result<Vec<u8>> {
    validate_url(api, false)?;
    validate_url(peer, true)?;
    if token.len() < 32 || token.trim().is_empty() {
        return Err("课程令牌至少需要 32 字节");
    }
    if name.trim().is_empty() {
        return Err("网络名称不能为空");
    }
    auth.validate()?;
    let mut config = serde_json::json!({"api":api,"token":token,"network_name":name,"peer":peer});
    if let Some(key) = &auth.credential {
        config["credential"] = key.as_str().into();
    }
    if let Some(key) = &auth.network_secret {
        config["network_secret"] = key.as_str().into();
    }
    serde_json::to_vec_pretty(&config).map_err(|_| "无法生成配置")
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // Windows 文件继承所在目录的 ACL，请确保目录仅允许教师访问。
    let mut file = options
        .open(path)
        .map_err(|_| "无法创建配置文件（文件可能已存在）")?;
    if file.write_all(data).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        return match std::fs::remove_file(path) {
            Ok(()) => Err("无法保存配置文件"),
            Err(_) => Err("无法保存或删除不完整配置文件，请手动删除"),
        };
    }
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "用法：course-config <HTTPS服务地址> <TCP或UDP节点地址> <输出文件>；从环境变量读取 COURSE_TOKEN、ET_NETWORK_NAME，以及 ET_CREDENTIAL 或 ET_NETWORK_SECRET（二选一）。Windows 输出文件继承目录 ACL。",
        );
    }
    let api = args[0].to_str().ok_or("课程服务地址无效")?;
    let peer = args[1].to_str().ok_or("节点地址无效")?;
    let token = env::var("COURSE_TOKEN").map_err(|_| "缺少环境变量 COURSE_TOKEN")?;
    let name = env::var("ET_NETWORK_NAME").map_err(|_| "缺少环境变量 ET_NETWORK_NAME")?;
    let auth = NetworkAuth {
        credential: env::var("ET_CREDENTIAL").ok(),
        network_secret: env::var("ET_NETWORK_SECRET").ok(),
    };
    save(
        Path::new(&args[2]),
        &make_config(api, peer, &token, &name, &auth)?,
    )
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        for api in [
            "https://example.com/base",
            "http://localhost:8080",
            "https://[::1]:443",
        ] {
            assert!(validate_url(api, false).is_ok());
        }
        for api in [
            "http://example.com",
            "https://u:p@example.com",
            "https://example.com/?x",
            "https://example.com/#x",
            "https://example.com:abc",
            "https://example.com:0",
        ] {
            assert!(validate_url(api, false).is_err());
        }
        for peer in ["tcp://example.com:11010", "udp://[::1]:1234"] {
            assert!(validate_url(peer, true).is_ok());
        }
        for peer in [
            "https://example.com:80",
            "tcp://example.com",
            "tcp://example.com:0",
            "udp://u@host:42",
            "tcp://host:42/path",
            "tcp://host:42?x",
        ] {
            assert!(validate_url(peer, true).is_err());
        }
    }
    #[test]
    fn config_fields_and_secrets() {
        let auth = NetworkAuth {
            credential: None,
            network_secret: Some("s".into()),
        };
        assert!(make_config("https://example.com", "tcp://host:42", "short", "n", &auth).is_err());
        let data = make_config(
            "https://example.com",
            "tcp://host:42",
            &"t".repeat(32),
            "n",
            &auth,
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 5);
        assert_eq!(json["api"], "https://example.com");
        assert_eq!(json["peer"], "tcp://host:42");
        assert_eq!(json["token"], "t".repeat(32));
        assert_eq!(json["network_name"], "n");
        assert_eq!(json["network_secret"], "s");
        let mut per_device = NetworkAuth {
            credential: Some("temporary".into()),
            network_secret: None,
        };
        let build = |auth: &NetworkAuth| {
            make_config(
                "https://example.com",
                "tcp://host:42",
                &"t".repeat(32),
                "course",
                auth,
            )
        };
        let individual: serde_json::Value =
            serde_json::from_slice(&build(&per_device).unwrap()).unwrap();
        assert_eq!(individual["credential"], "temporary");
        assert!(individual.get("network_secret").is_none());
        per_device.network_secret = Some("admin-only".into());
        assert!(build(&per_device).is_err());
    }
    #[test]
    fn exclusive_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("course.json");
        save(&path, b"first").unwrap();
        assert!(save(&path, b"second").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
    }
}
