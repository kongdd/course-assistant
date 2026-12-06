//! Unix-host smoke test with isolated state and fake EasyTier binaries; does not create a TUN.
#![cfg(unix)]
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn script(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn retry_list_and_clean_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let token = "local-only-test-token-never-use-for-a-class";
    let mut server = Guard(
        Command::new(env!("CARGO_BIN_EXE_allocator"))
            .env("COURSE_TOKEN", token)
            .env("COURSE_DB", dir.join("db"))
            .env("COURSE_LISTEN", "127.0.0.1:0")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line.trim().rsplit(':').next().unwrap();
    fs::copy(env!("CARGO_BIN_EXE_join"), dir.join("join")).unwrap();
    script(
        &dir.join("easytier-core"),
        r#"#!/bin/sh
set -eu
[ -z "${ET_NETWORK_SECRET+x}${ET_CONFIG_FILE+x}${COURSE_TEACHER_TOKEN+x}" ]
[ "$ET_CREDENTIAL" = device-test-only ] && [ "$ET_NETWORK_NAME" = test ] || exit 1
case " $* " in *' --secure-mode '*) ;; *) exit 1;; esac
while [ "$#" -gt 1 ]; do
    case "$1" in --state-dir) state=$2;; --machine-id) id=$2;; esac
    shift
done
[ "$state" != "$HOME/foreign" ] && [ "$(cat "$state/device-id")" = "$id" ] || exit 1
echo $$ > core.pid
exec sleep 60
"#,
    );
    let local = r#"{"cost":"Local","ipv4":"10.144.77.3","hostname":"fixture-student"}"#;
    let snapshot = dir.join("fixture.json");
    fs::write(&snapshot, format!("[{local}]")).unwrap();
    script(
        &dir.join("easytier-cli"),
        "#!/bin/sh\n[ -z \"${ET_STATE_DIR+x}${ET_CONFIG_FILE+x}${ET_NETWORK_SECRET+x}${COURSE_TEACHER_TOKEN+x}\" ] || exit 1\nexec cat \"$HOME/fixture.json\"\n",
    );
    let mut client = Guard(
        Command::new(dir.join("join"))
            .env("HOME", dir)
            .env("ET_NETWORK_SECRET", "admin-test-only")
            .env("ET_CONFIG_FILE", dir.join("foreign.toml"))
            .env("ET_STATE_DIR", dir.join("foreign"))
            .env("COURSE_TEACHER_TOKEN", "teacher-test-only")
            .env("XDG_DATA_HOME", dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let (tx, rx) = mpsc::channel();
    for reader in [
        Box::new(client.0.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(client.0.stderr.take().unwrap()),
    ] {
        let tx = tx.clone();
        thread::spawn(move || {
            for l in BufReader::new(reader).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let until = |needle: &str| loop {
        let line = rx
            .recv_timeout(Duration::from_secs(25))
            .expect("launcher output timed out");
        assert!(!line.contains(token) && !line.contains("已连接，课程网卡可达教师"));
        if line.contains(needle) {
            break;
        }
    };
    until("缺少个人激活文件");
    fs::write(dir.join("course.json"),serde_json::json!({"api":format!("http://localhost:{port}"),"token":token,"network_name":"test","credential":"device-test-only","peer":"tcp://localhost:11010"}).to_string()).unwrap();
    let mut input = client.0.stdin.take().unwrap();
    writeln!(input, "r").unwrap();
    until("尚未发现其他课程节点");
    writeln!(input, "l").unwrap();
    until("fixture-student");
    let pid = fs::read_to_string(dir.join("core.pid")).unwrap();
    // No R: wait out the real startup grace period, then change only the observed peer table.
    until("请教师确认课程入口可用");
    fs::write(&snapshot, "invalid").unwrap();
    writeln!(input, "l").unwrap();
    until("无法核实本机网络状态");
    fs::write(
        &snapshot,
        format!(r#"[{local},{{"cost":"p2p","ipv4":"10.144.77.2"}}]"#),
    )
    .unwrap();
    writeln!(input, "l").unwrap();
    until("没有唯一可用的教师路由");
    let teacher = r#"{"cost":"p2p","ipv4":"10.144.77.1"}"#;
    let duplicate = r#"{"cost":"p2p","ipv4":"10.144.77.3/24","hostname":"duplicate"}"#;
    fs::write(&snapshot, format!("[{local},{teacher},{duplicate}]")).unwrap();
    writeln!(input, "l").unwrap();
    until("本机课程地址与其他节点冲突");
    fs::write(&snapshot, format!("[{local},{teacher}]")).unwrap();
    writeln!(input, "l").unwrap();
    until("课程网卡通信未验证"); // No real TUN in this fixture; the probe is reached again.
    assert_eq!(fs::read_to_string(dir.join("core.pid")).unwrap(), pid);
    writeln!(input, "q").unwrap();
    assert!(client.0.wait().unwrap().success());
    assert!(
        !Command::new("/bin/kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}
