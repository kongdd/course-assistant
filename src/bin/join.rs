#[path = "../activation_file.rs"]
mod activation_file;
#[cfg(windows)]
#[path = "../elevation.rs"]
mod elevation;
#[path = "../probe.rs"]
mod probe;
#[cfg(windows)]
#[path = "../winjob.rs"]
mod winjob;

use course_assistant::client::agent;
use course_assistant::network_auth::{NetworkAuth, course_tool};
use easytier_ui as monitor;
use fs2::FileExt;
use serde::Deserialize;
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    net::{Ipv4Addr, TcpListener},
    path::Path,
    process::{Child, ExitCode, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
struct Legacy {
    api: String,
    token: String,
    #[serde(flatten)]
    network: Network,
}
#[derive(Deserialize)]
struct Network {
    network_name: String,
    #[serde(skip)]
    managed: bool,
    #[serde(flatten)]
    auth: NetworkAuth,
    peer: String,
}
#[derive(Deserialize)]
struct Lease {
    ip: Ipv4Addr,
}

use activation_file::Activation;

const ACTIVATION_FILE: &str = "activation.course";

enum Config {
    Personal(Activation),
    Legacy(Legacy),
}

#[derive(Default)]
struct ConfigSource {
    #[cfg(windows)]
    picked: Option<Activation>,
}

fn digest(value: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, value)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl ConfigSource {
    #[cfg(windows)]
    fn pick(&mut self) -> Result<Activation> {
        let activation = activation_file::choose()?;
        self.picked = Some(activation.clone());
        Ok(activation)
    }

    fn load(&mut self, dir: &Path, _data: &Path) -> Result<Config> {
        #[cfg(windows)]
        {
            if let Some(activation) = &self.picked {
                return Ok(Config::Personal(activation.clone()));
            }
            if let Some(activation) = Activation::read(&Self::cache(dir, _data))? {
                return Ok(Config::Personal(activation));
            }
        }
        if let Some(activation) = Activation::read(&dir.join(ACTIVATION_FILE))? {
            return Ok(Config::Personal(activation));
        }
        if env::var_os("COURSE_MANAGED_ONLY").is_some() {
            return Err("教师预装模式只接受个人激活文件");
        }
        const INVALID: &str = "课程配置无效，请联系老师";
        match fs::read(dir.join("course.json")) {
            Ok(raw) => {
                let json: serde_json::Value = serde_json::from_slice(&raw).map_err(|_| INVALID)?;
                if json.get("activation").is_some() {
                    serde_json::from_value(json)
                        .map(Config::Personal)
                        .map_err(|_| INVALID)
                } else {
                    serde_json::from_value(json)
                        .map(Config::Legacy)
                        .map_err(|_| INVALID)
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                #[cfg(windows)]
                return self.pick().map(Config::Personal);
                #[cfg(not(windows))]
                return Err("缺少个人激活文件，请从课堂页面下载或联系老师");
            }
            Err(_) => Err("无法读取课程配置，请联系老师"),
        }
    }

    #[cfg(windows)]
    fn cache(dir: &Path, data: &Path) -> std::path::PathBuf {
        data.join(format!(
            "{}.course",
            digest(dir.as_os_str().as_encoded_bytes())
        ))
    }

    #[cfg(windows)]
    fn remember(&mut self, dir: &Path, data: &Path) {
        if let Some(activation) = self.picked.take() {
            if activation.save(&Self::cache(dir, data)).is_err() {
                self.picked = Some(activation);
                eprintln!("已激活，但未能记住激活文件；下次可能需要重新选择。");
            }
        }
    }
}

fn lease_url(base: &str) -> Result<String> {
    course_assistant::endpoint::validate_url(base, false)?;
    Ok(format!("{}/v1/lease", base.trim_end_matches('/')))
}

fn local_id(path: &Path) -> Result<Uuid> {
    match fs::read_to_string(path) {
        Ok(id) => Uuid::parse_str(id.trim()).map_err(|_| "设备记录损坏，请联系老师"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let id = Uuid::new_v4();
            let mut options = fs::OpenOptions::new();
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|_| "无法创建设备记录")?;
            writeln!(file, "{id}")
                .and_then(|_| file.sync_all())
                .map_err(|_| "无法保存设备记录")?;
            Ok(id)
        }
        Err(_) => Err("无法读取设备记录"),
    }
}

fn request<T: serde::de::DeserializeOwned>(
    dir: &Path,
    url: String,
    token: &str,
    body: serde_json::Value,
) -> Result<T> {
    const TLS_ERROR: &str = "课程服务器 TLS 验证失败，请老师核对证书和域名";
    let mut resp = agent(dir, &url)?
        .post(url)
        .header("Authorization", format!("Bearer {token}"))
        .send_json(body)
        .map_err(|e| match e {
            ureq::Error::Rustls(_) | ureq::Error::Tls(_) => TLS_ERROR,
            ureq::Error::Io(ref e)
                if e.get_ref().is_some_and(|cause| cause.is::<rustls::Error>()) =>
            {
                TLS_ERROR
            }
            ureq::Error::StatusCode(409) => "课程地址已用完，请联系老师",
            ureq::Error::StatusCode(403) => "授权未通过，请老师核对激活文件、撤权状态和设备绑定",
            ureq::Error::StatusCode(401) => "入网授权无效，请联系老师",
            ureq::Error::StatusCode(502 | 504) => "课程网关未能连接后台，请老师检查课堂服务",
            ureq::Error::StatusCode(503) => {
                "课程服务暂不能发放地址或凭证，请老师检查数据库和签发器"
            }
            _ => "地址服务不可用，请检查网络或联系老师",
        })?;
    if !resp.status().is_success() {
        return Err("地址申请未成功");
    }
    resp.body_mut().read_json().map_err(|_| "地址服务响应无效")
}

fn provision(config: Config, dir: &Path, data: &Path, device: Uuid) -> Result<(Network, Ipv4Addr)> {
    let (network, ip) = match config {
        Config::Personal(cfg) => {
            // Only the policy shipped with this launcher may be loaded as a core config.
            const POLICY: &[u8] = include_bytes!("../../deploy/student-ingress.toml");
            let mut actual = Vec::new();
            fs::File::open(dir.join("student-ingress.toml"))
                .and_then(|f| f.take(POLICY.len() as u64 + 1).read_to_end(&mut actual))
                .map_err(|_| "无法读取学生访问规则，请重新解压完整课程包")?;
            if actual != POLICY {
                return Err("学生访问规则与启动器不匹配，请重新解压完整课程包");
            }
            course_assistant::endpoint::validate_url(&cfg.api, false)?;
            if env::var_os("COURSE_MANAGED_ONLY").is_some() && !cfg.api.starts_with("https://") {
                return Err("教师预装模式只接受 HTTPS 课堂");
            }
            let token = cfg.activation.to_string();
            let file = digest(format!("{}|{token}", cfg.api).as_bytes());
            let key = local_id(&data.join(file))?;
            #[derive(Deserialize)]
            struct Activated {
                ip: Ipv4Addr,
                network_name: String,
                peer: String,
                credential: String,
            }
            let api = cfg.api.trim_end_matches('/');
            let grant: Activated = request(
                dir,
                format!("{api}/api/activate"),
                &token,
                serde_json::json!({"device_id":device,"device_key":key}),
            )?;
            (
                Network {
                    network_name: grant.network_name,
                    managed: true,
                    peer: grant.peer,
                    auth: NetworkAuth {
                        credential: Some(grant.credential),
                        network_secret: None,
                    },
                },
                grant.ip,
            )
        }
        Config::Legacy(cfg) => {
            cfg.network.auth.validate()?;
            if cfg.token.trim().is_empty() {
                return Err("课程配置不完整，请联系老师");
            }
            let lease: Lease = request(
                dir,
                lease_url(&cfg.api)?,
                &cfg.token,
                serde_json::json!({"device_id":device}),
            )?;
            (cfg.network, lease.ip)
        }
    };
    if !matches!(ip.octets(), [10, 144, 77, 3..=254]) {
        return Err("服务器返回了不属于课程地址池的 IP");
    }
    if network.network_name.trim().is_empty() {
        return Err("缺少课程网名");
    }
    course_assistant::endpoint::validate_url(&network.peer, true)?;
    network.auth.validate()?;
    Ok((network, ip))
}

struct Core(Child);
impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

enum Action {
    Quit,
    Retry,
    List,
    #[cfg(windows)]
    Import,
}

fn input() -> mpsc::Receiver<Action> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            let action = match line.trim().to_ascii_lowercase().as_str() {
                "q" => Action::Quit,
                "r" => Action::Retry,
                #[cfg(windows)]
                "i" => Action::Import,
                "l" | "" => Action::List,
                _ => {
                    println!("L 列出设备，R 重新连接，Q 退出；输入后回车。");
                    continue;
                }
            };
            if tx.send(action).is_err() {
                break;
            }
        }
    });
    rx
}

fn session(
    dir: &Path,
    data: &Path,
    device: Uuid,
    stop: &AtomicBool,
    rx: &mpsc::Receiver<Action>,
    source: &mut ConfigSource,
) -> Result<Action> {
    let core = dir.join(format!("easytier-core{}", env::consts::EXE_SUFFIX));
    let cli = dir.join(format!("easytier-cli{}", env::consts::EXE_SUFFIX));
    if !core.is_file() || !cli.is_file() {
        return Err("缺少 EasyTier 组件，请重新解压完整课程包");
    }
    let config = source.load(dir, data)?;
    println!("正在申请地址……");
    let (course, ip) = provision(config, dir, data, device)?;
    #[cfg(windows)]
    source.remember(dir, data);
    if stop.load(Ordering::Relaxed) {
        return Ok(Action::Quit);
    }
    let rpc = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map_err(|_| "无法选择本机管理端口")?;
    let mut command = course_tool(&core);
    course.auth.configure(&mut command)?;
    if course.managed {
        command
            .arg("--config-file")
            .arg(dir.join("student-ingress.toml"));
    }
    command
        .arg("--state-dir")
        .arg(data)
        .args(["--machine-id", &device.to_string()]);
    #[cfg(windows)]
    command.args(["--dev-name", probe::ADAPTER]);
    let mut core = Core(
        command
            .current_dir(dir)
            .args([
                "--ipv4",
                &format!("{ip}/24"),
                "--peers",
                &course.peer,
                "--disable-upnp",
                "--rpc-portal",
                &rpc.to_string(),
            ])
            .env("ET_NETWORK_NAME", &course.network_name)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动 EasyTier，请检查组件、DLL 和系统权限")?,
    );
    println!("已分配 {ip}，正在连接。L 设备列表，R 重试，Q 退出（回车确认）。");
    #[cfg(windows)]
    println!("I 选择其他个人激活文件（回车确认）。");
    let mut unverified_since = Instant::now();
    let mut next = unverified_since;
    let mut previous = None;
    let mut state = "";
    let mut list = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(Action::Quit);
        }
        if core
            .0
            .try_wait()
            .map_err(|_| "无法读取 EasyTier 状态")?
            .is_some()
        {
            return Err("EasyTier 已退出，请检查管理员权限、驱动及课程配置");
        }
        match rx.try_recv() {
            Ok(Action::Quit) | Err(mpsc::TryRecvError::Disconnected) => return Ok(Action::Quit),
            Ok(Action::Retry) => return Ok(Action::Retry),
            #[cfg(windows)]
            Ok(Action::Import) => return Ok(Action::Import),
            Ok(Action::List) => list = true,
            _ => (),
        }
        if list || Instant::now() >= next {
            let view = monitor::snapshot(course_tool(&cli), rpc, ip);
            let link =
                monitor::Link::observe(view.as_ref(), probe::TEACHER, || probe::reachable(ip));
            if previous == Some(monitor::Link::Connected) {
                unverified_since = Instant::now();
            }
            previous = Some(link);
            let current = link.message(unverified_since.elapsed());
            if list || current != state {
                println!("{ip}：{current}");
                state = current;
            }
            if list {
                if let Some(s) = view {
                    println!("{s}");
                } else {
                    println!("设备列表暂不可用");
                }
            }
            list = false;
            next = Instant::now() + Duration::from_secs(5);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn run() -> Result<()> {
    let exe = env::current_exe().map_err(|_| "无法定位启动器")?;
    #[cfg(windows)]
    if !elevation::ready(&exe)? {
        return Ok(());
    }
    let dir = exe.parent().ok_or("无法定位课程目录")?;
    let data = dirs::data_local_dir()
        .ok_or("无法定位用户目录")?
        .join("course-assistant");
    fs::create_dir_all(&data).map_err(|_| "无法创建用户目录")?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data.join("join.lock"))
        .map_err(|_| "无法打开设备锁")?;
    lock.try_lock_exclusive()
        .map_err(|_| "课程助手已在运行，或无法锁定设备记录")?;
    let id = local_id(&data.join("device-id"))?;
    #[cfg(windows)]
    winjob::supervise().map_err(|_| "无法启用进程退出保护，未启动网络")?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))
        .map_err(|_| "无法注册退出处理")?;
    let rx = input();
    let mut source = ConfigSource::default();
    while !stop.load(Ordering::Relaxed) {
        let action = match session(dir, &data, id, &stop, &rx, &mut source) {
            Ok(action) => action,
            Err(e) => {
                eprintln!("{e}。R 重试，Q 退出（回车确认）。");
                #[cfg(windows)]
                eprintln!("I 选择其他个人激活文件（回车确认）。");
                loop {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    match rx.recv_timeout(Duration::from_millis(200)) {
                        Ok(Action::Retry) => break Action::Retry,
                        #[cfg(windows)]
                        Ok(Action::Import) => break Action::Import,
                        Ok(Action::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return Err(e);
                        }
                        _ => (),
                    }
                }
            }
        };
        match action {
            Action::Quit => break,
            #[cfg(windows)]
            Action::Import => {
                if let Err(e) = source.pick() {
                    eprintln!("{e}");
                }
            }
            _ => (),
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(e) = run() {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
