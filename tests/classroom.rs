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
fn database_course_binding_preserves_legacy_records_and_refuses_renaming() {
    use course_assistant::enrollment::{self, Application};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("class.db");
    let add = |name: &str, student: &str| {
        let db = rusqlite::Connection::open(&path).unwrap();
        enrollment::init(&db).unwrap();
        enrollment::apply(
            &db,
            name,
            Application {
                course: name.into(),
                name: "Demo".into(),
                class_name: "A".into(),
                student_no: student.into(),
            },
        )
        .unwrap()
    };
    let receipt = add("original", "1");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("DROP TABLE enrollment_course", [])
        .unwrap();
    let start = |name: &str| {
        let mut child = Pilot(
            Command::new(env!("CARGO_BIN_EXE_classroom"))
                .env_remove("COURSE_ADMIN_RPC")
                .env("COURSE_TEACHER_TOKEN", uuid::Uuid::new_v4().to_string())
                .env("COURSE_WEB_LISTEN", "127.0.0.1:0")
                .env("COURSE_NAME", name)
                .env("COURSE_WEB_DB", &path)
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut line = String::new();
        BufReader::new(child.0.stderr.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        (child, line)
    };
    let refuses = |name: &str, reason: &str| {
        let (mut p, line) = start(name);
        assert!(line.contains(reason), "{line}");
        assert!(!p.0.wait().unwrap().success());
    };
    let wrong_course = "database belongs to another course or contains mixed courses";
    refuses("renamed", wrong_course);
    refuses("   ", "invalid COURSE_NAME");
    {
        let (_child, line) = start(" original ");
        let host = line.trim().strip_prefix("listening on ").unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();
        let mut response = agent
            .get(format!("http://{host}/api/status"))
            .header("Authorization", format!("Bearer {receipt}"))
            .call()
            .unwrap();
        assert_eq!(
            response.body_mut().read_json::<Value>().unwrap(),
            json!({"status":"pending","ticket":null})
        );
    }
    add("foreign", "2"); // Models an already mixed database, not a supported HTTP operation.
    refuses("original", wrong_course);
    let db = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(enrollment::list(&db).unwrap().len(), 2);
    assert_eq!(
        db.query_row("SELECT name FROM enrollment_course", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "original"
    );
    db.execute("DELETE FROM enrollments", []).unwrap(); // Synthetic empty DB still has a course pin.
    refuses("renamed", wrong_course);
}

#[test]
fn browser_api_workflow() {
    let tmp = tempfile::tempdir().unwrap();
    let token = uuid::Uuid::new_v4().to_string();
    let mut child = Pilot(
        Command::new(env!("CARGO_BIN_EXE_classroom"))
            .env_remove("COURSE_ADMIN_RPC") // This fixture must never connect to a configured issuer.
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
    let direct: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();
    for path in ["/", "/teacher", "/app.js", "/style.css"] {
        assert!(direct
            .get(format!("{url}{path}"))
            .call()
            .unwrap()
            .status()
            .is_success());
    }
    let get = |path: &str, k: &str| {
        direct
            .get(format!("{url}/api/{path}"))
            .header("Authorization", format!("Bearer {k}"))
            .call()
    };
    let post = |path: &str, k: &str, v: Value| {
        direct
            .post(format!("{url}/api/{path}"))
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
    const TEACHER: &str = "COURSE_CLI_TEACHER_TOKEN";
    const RECEIPT: &str = "COURSE_CLI_RECEIPT";
    const RETRY: &str = "COURSE_CLI_APPLY_KEY";
    let cli = |command: &str, secret: Option<(&str, &str)>, input: &str, code: i32| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_course-cli"));
        cmd.arg(command)
            .env("COURSE_CLI_URL", url.replace("127.0.0.1", "localhost"))
            .env_remove(RECEIPT)
            .env_remove(TEACHER)
            .env_remove(RETRY);
        if let Some((name, value)) = secret {
            cmd.env(name, value);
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
        let line = std::str::from_utf8(&data).unwrap();
        assert!(line.ends_with('\n') && line.lines().count() == 1);
        serde_json::from_str::<Value>(line).unwrap()
    };
    let admin = Some((TEACHER, token.as_str()));
    let help = cli("--help", None, "", 0);
    let commands: Vec<_> = help["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["command"].as_str().unwrap(), v["auth_env"].clone()))
        .collect();
    assert_eq!(
        commands,
        [
            ("course", Value::Null),
            ("apply", Value::Null),
            ("apply-once", json!(RETRY)),
            ("status", json!(RECEIPT)),
            ("bundle", json!(RECEIPT)),
            ("raise", json!(RECEIPT)),
            ("cancel", json!(RECEIPT)),
            ("requests", json!(TEACHER)),
            ("review", json!(TEACHER)),
            ("queue", json!(TEACHER)),
            ("finish", json!(TEACHER)),
            ("revoke", json!(TEACHER))
        ]
    );
    assert_eq!(cli("course", None, "", 0)["course"], "demo");
    assert_eq!(
        cli("requests", None, "", 2),
        json!({"error":"credential_required"})
    );
    assert_eq!(
        cli("requests", Some((TEACHER, &receipts[0])), "", 1),
        json!({"error":"unauthorized","status":401})
    );
    assert_eq!(cli("review", admin, "not-json", 2)["error"], "invalid_json");
    assert_eq!(
        cli(
            "review",
            admin,
            r#"{"ids":[3],"decision":"rejected","class_name":"B"}"#,
            0
        ),
        json!({"updated":1})
    );
    assert_eq!(
        cli("requests", admin, "", 0)["rows"][2]["status"],
        "rejected"
    );
    let student = Some((RECEIPT, receipts[0].as_str()));
    assert_eq!(
        cli("status", student, "", 0),
        json!({"status":"approved","ticket":null})
    );
    assert_eq!(
        cli("bundle", student, "", 1),
        json!({"error":"unavailable","status":503})
    );
    assert_eq!(
        cli("revoke", admin, r#"{"id":1}"#, 1),
        json!({"error":"unavailable","status":503})
    );
    let hand = r#"{"desk":"10.144.77.3"}"#;
    let ticket = cli("raise", student, hand, 0);
    assert_eq!(
        cli("queue", admin, "", 0)["rows"][0]["ticket"],
        ticket["ticket"]
    );
    assert_eq!(
        cli("cancel", student, &ticket.to_string(), 0),
        json!({"ticket":null})
    );
    let newer = cli("raise", student, hand, 0);
    assert_ne!(newer["ticket"], ticket["ticket"]);
    assert_eq!(
        cli("finish", admin, &newer.to_string(), 0),
        json!({"ok":true})
    );
    let form = r#"{"course":"demo","class_name":"B","name":"test","student_no":"4"}"#;
    assert_eq!(cli("apply", None, form, 0)["status"], "pending");
    let form = form.replace("\"4\"", "\"5\"");
    let key = uuid::Uuid::new_v4().to_string();
    let retry = Some((RETRY, key.as_str()));
    assert_eq!(
        cli("apply-once", None, &form, 2)["error"],
        "credential_required"
    );
    let initial = cli("apply-once", retry, &form, 0);
    assert_eq!(cli("apply-once", retry, &form, 0), initial);
    assert_eq!(cli("status", Some((RECEIPT, &key)), "", 1)["status"], 404);
    assert_eq!(
        cli("apply", None, &" ".repeat(8193), 2)["error"],
        "input_too_large"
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
