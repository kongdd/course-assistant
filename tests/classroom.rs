use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
};

struct Pilot(Child);
impl Drop for Pilot {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn browser_api_workflow() {
    let tmp = tempfile::tempdir().unwrap();
    let token = uuid::Uuid::new_v4().to_string();
    let mut child = Pilot(
        Command::new(env!("CARGO_BIN_EXE_classroom"))
            .env("COURSE_TEACHER_TOKEN", &token)
            .env("COURSE_WEB_LISTEN", "127.0.0.1:0")
            .env("COURSE_NAME", "demo")
            .env("COURSE_WEB_DB", tmp.path().join("class.db"))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(child.0.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    for path in ["/", "/teacher", "/app.js", "/style.css"] {
        assert!(ureq::get(format!("{url}{path}"))
            .call()
            .unwrap()
            .status()
            .is_success());
    }
    let get = |path: &str, k: &str| {
        ureq::get(format!("{url}/api/{path}"))
            .header("Authorization", format!("Bearer {k}"))
            .call()
    };
    let post = |path: &str, k: &str, v: Value| {
        ureq::post(format!("{url}/api/{path}"))
            .header("Authorization", format!("Bearer {k}"))
            .send_json(v)
    };
    let mut receipts = vec![];
    for (class, no) in [("A", "1"), ("A", "2"), ("B", "3")] {
        let body = json!({"course":"demo","class_name":class,"name":"test","student_no":no});
        let response: Value = post("apply", "", body.clone())
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap();
        receipts.push(response["receipt"].as_str().unwrap().to_owned());
        assert!(matches!(
            post("apply", "", body),
            Err(ureq::Error::StatusCode(409))
        ));
    }
    // A mismatched class invalidates the entire selection, including earlier rows.
    assert!(matches!(
        post(
            "review",
            &token,
            json!({"ids":[1,3],"decision":"approved","class_name":"A"})
        ),
        Err(ureq::Error::StatusCode(409))
    ));
    for receipt in &receipts {
        let state: Value = get("status", receipt)
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap();
        assert_eq!(state["status"], "pending");
    }
    let decision = json!({"ids":[1,2],"decision":"approved","class_name":"A"});
    assert!(matches!(
        get("requests", &receipts[0]),
        Err(ureq::Error::StatusCode(401))
    ));
    assert!(matches!(
        post("review", &receipts[0], decision.clone()),
        Err(ureq::Error::StatusCode(401))
    ));
    let rows: Value = get("requests", &token)
        .unwrap()
        .body_mut()
        .read_json()
        .unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 3);
    assert_eq!(
        post("review", &token, decision)
            .unwrap()
            .body_mut()
            .read_json::<Value>()
            .unwrap()["updated"],
        2
    );
    let hand = json!({"desk":"123456789"});
    assert!(matches!(
        post("raise", &receipts[2], hand.clone()),
        Err(ureq::Error::StatusCode(409))
    ));
    let ticket = post("raise", &receipts[0], hand.clone())
        .unwrap()
        .body_mut()
        .read_json::<Value>()
        .unwrap();
    assert!(matches!(
        post("raise", &receipts[0], hand.clone()),
        Err(ureq::Error::StatusCode(409))
    ));
    assert!(matches!(
        get("queue", &receipts[1]),
        Err(ureq::Error::StatusCode(401))
    ));
    assert!(matches!(
        post("finish", &receipts[1], ticket.clone()),
        Err(ureq::Error::StatusCode(401))
    ));
    assert!(matches!(
        post("cancel", &receipts[1], ticket.clone()),
        Err(ureq::Error::StatusCode(404))
    ));
    post("cancel", &receipts[0], ticket.clone()).unwrap();
    // Accept only a student's virtual address, never an address of the teacher,
    // arbitrary LAN host, port, external link or credentials in the target.
    for bad in [
        "10.144.77.1",
        "10.144.77.2",
        "10.144.77.255",
        "192.168.1.100",
        "10.144.77.3:42",
        "123456?password=test",
        "rustdesk://connect/123456",
    ] {
        assert!(matches!(
            post("raise", &receipts[0], json!({"desk":bad})),
            Err(ureq::Error::StatusCode(400))
        ));
    }
    let newer = post("raise", &receipts[0], json!({"desk":"10.144.77.3"}))
        .unwrap()
        .body_mut()
        .read_json::<Value>()
        .unwrap();
    assert!(matches!(
        post("finish", &token, ticket),
        Err(ureq::Error::StatusCode(404))
    ));
    let queue = get("queue", &token)
        .unwrap()
        .body_mut()
        .read_json::<Value>()
        .unwrap();
    assert_eq!(queue["rows"][0]["desk"], "10.144.77.3");
    assert_eq!(
        queue["rows"][0]["connect_uri"],
        "rustdesk://connect/10.144.77.3?request-approval=true"
    );
    post("finish", &token, newer).unwrap();
    assert_eq!(
        get("hand", &receipts[0])
            .unwrap()
            .body_mut()
            .read_json::<Value>()
            .unwrap(),
        json!({"ticket":null})
    );
    // Cover the actual agent executable and its stream/exit-code contract without a browser.
    let cli = |command: &str, secret: Option<&str>, input: &str, code: i32| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_course-cli"));
        cmd.arg(command)
            .env("COURSE_CLI_URL", url.replace("127.0.0.1", "localhost"))
            .env_remove("COURSE_CLI_RECEIPT")
            .env_remove("COURSE_CLI_TEACHER_TOKEN");
        if let Some(secret) = secret {
            cmd.env("COURSE_CLI_TEACHER_TOKEN", secret);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(code));
        let (data, empty) = if code == 0 {
            (out.stdout, out.stderr)
        } else {
            (out.stderr, out.stdout)
        };
        assert!(empty.is_empty());
        serde_json::from_slice::<Value>(&data).unwrap()
    };
    assert_eq!(cli("course", None, "", 0)["course"], "demo");
    assert_eq!(
        cli("requests", None, "", 2),
        json!({"error":"credential_required"})
    );
    assert_eq!(
        cli("requests", Some("not-authorized"), "", 1),
        json!({"error":"unauthorized","status":401})
    );
    assert_eq!(
        cli("review", Some(&token), "not-json", 2)["error"],
        "invalid_json"
    );
    assert_eq!(
        cli(
            "review",
            Some(&token),
            r#"{"ids":[3],"decision":"rejected","class_name":"B"}"#,
            0
        ),
        json!({"updated":1})
    );
    assert_eq!(
        cli("requests", Some(&token), "", 0)["rows"][2]["status"],
        "rejected"
    );
    for (receipt, status) in receipts.iter().zip(["approved", "approved", "rejected"]) {
        assert_eq!(
            get("status", receipt)
                .unwrap()
                .body_mut()
                .read_json::<Value>()
                .unwrap(),
            json!({"status":status,"ticket":null})
        );
    }
}
