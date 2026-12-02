use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};
use tempfile::tempdir;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn lease_endpoint() {
    let dir = tempdir().unwrap();
    let token = "local-test-token-not-for-production";
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_allocator"))
            .env("COURSE_TOKEN", token)
            .env("COURSE_DB", dir.path().join("db"))
            .env("COURSE_LISTEN", "127.0.0.1:0")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let addr = line.trim().strip_prefix("listening on ").unwrap();
    let leases = || {
        ureq::get(format!("http://{addr}/internal/leased-octets"))
            .call()
            .unwrap()
            .body_mut()
            .read_json::<Vec<u8>>()
            .unwrap()
    };
    assert!(leases().is_empty());
    let post = |token: &str, device: &str| {
        ureq::post(format!("http://{addr}/v1/lease"))
            .header("Authorization", format!("Bearer {token}"))
            .send_json(serde_json::json!({"device_id": device}))
    };
    let first = uuid::Uuid::new_v4().to_string();
    assert!(matches!(
        post("bad", &first),
        Err(ureq::Error::StatusCode(401))
    ));
    assert!(matches!(
        post(token, "bad"),
        Err(ureq::Error::StatusCode(400))
    ));
    for (id, ip) in [
        (&first, "10.144.77.3"),
        (&first, "10.144.77.3"),
        (&uuid::Uuid::new_v4().to_string(), "10.144.77.4"),
    ] {
        let body: serde_json::Value = post(token, id).unwrap().body_mut().read_json().unwrap();
        assert_eq!(body["ip"], ip);
    }
    assert_eq!(leases(), [3, 4]);
}
