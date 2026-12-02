//! Non-interactive classroom API client. No browser, local DB access or desktop control.
use course_assistant::{client::agent, endpoint::validate_url};
use serde_json::{json, Value};
use std::{
    env,
    io::{self, Read},
    process::ExitCode,
};

const APPLICATION: &str = r#"{"course":"pilot","name":"Demo","class_name":"A","student_no":"001"}"#;
const RECEIPT: &str = "COURSE_CLI_RECEIPT";
const TEACHER: &str = "COURSE_CLI_TEACHER_TOKEN";
// name, credential variable, JSON stdin example (None: GET except for bundle)
const COMMANDS: &[(&str, &str, Option<&str>)] = &[
    ("course", "", None),
    ("apply", "", Some(APPLICATION)),
    ("apply-once", "COURSE_CLI_APPLY_KEY", Some(APPLICATION)),
    ("status", RECEIPT, None),
    ("bundle", RECEIPT, None),
    ("raise", RECEIPT, Some("{}")),
    ("cancel", RECEIPT, Some(r#"{"ticket":"<ticket>"}"#)),
    ("requests", TEACHER, None),
    (
        "review",
        TEACHER,
        Some(r#"{"ids":[1],"class_name":"A","decision":"approved"}"#),
    ),
    ("queue", TEACHER, None),
    ("finish", TEACHER, Some(r#"{"ticket":"<ticket>"}"#)),
    ("revoke", TEACHER, Some(r#"{"id":1}"#)),
];

type Failure = (u8, Value);
fn bad(reason: &str) -> Failure {
    (2, json!({"error":reason}))
}

fn run() -> Result<Value, Failure> {
    let mut args = env::args_os().skip(1);
    let cmd = args.next().ok_or_else(|| bad("command_required"))?;
    if args.next().is_some() {
        return Err(bad("unexpected_argument"));
    }
    if cmd == "--help" || cmd == "-h" {
        let commands: Vec<_> = COMMANDS.iter().map(|(name,key,body)| json!({"command":name,
            "auth_env":if key.is_empty(){None}else{Some(key)}, "stdin_example":body.map(|s| serde_json::from_str::<Value>(s).unwrap())})).collect();
        return Ok(
            json!({"usage":"course-cli COMMAND", "url_env":"COURSE_CLI_URL", "commands":commands}),
        );
    }
    let &(name, key, body) = COMMANDS
        .iter()
        .find(|(n, _, _)| cmd.to_str() == Some(n))
        .ok_or_else(|| bad("unknown_command"))?;
    let base = env::var("COURSE_CLI_URL").map_err(|_| bad("url_required"))?;
    validate_url(&base, false).map_err(|_| bad("invalid_url"))?;
    let exe = env::current_exe().map_err(|_| bad("package_directory"))?;
    let agent = agent(exe.parent().ok_or_else(|| bad("package_directory"))?, &base)
        .map_err(|_| bad("invalid_trust_config"))?;
    let url = format!("{}/api/{name}", base.trim_end_matches('/'));
    let token = if key.is_empty() {
        None
    } else {
        Some(
            env::var(key)
                .ok()
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic()))
                .ok_or_else(|| bad("credential_required"))?,
        )
    };
    let result = if body.is_some() || name == "bundle" {
        let mut data = json!({});
        if body.is_some() {
            let mut buf = Vec::new();
            io::stdin()
                .take(8193)
                .read_to_end(&mut buf)
                .map_err(|_| bad("stdin_unreadable"))?;
            if buf.len() > 8192 {
                return Err(bad("input_too_large"));
            }
            data = serde_json::from_slice(&buf).map_err(|_| bad("invalid_json"))?;
            if !data.is_object() {
                return Err(bad("object_required"));
            }
        }
        let mut req = agent.post(url).config().http_status_as_error(false).build();
        if let Some(token) = token {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        req.send_json(data)
    } else {
        let mut req = agent.get(url).config().http_status_as_error(false).build();
        if let Some(token) = token {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        req.call()
    };
    let mut response = result.map_err(|_| (1, json!({"error":"transport_or_tls"})))?;
    let status = response.status();
    let data = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_json::<Value>();
    if !status.is_success() {
        let value = data.unwrap_or(Value::Null);
        let error = value["error"]
            .as_str()
            .filter(|s| {
                matches!(
                    *s,
                    "invalid"
                        | "duplicate"
                        | "unauthorized"
                        | "forbidden"
                        | "missing"
                        | "conflict"
                        | "unavailable"
                        | "internal"
                )
            })
            .unwrap_or("http_error");
        return Err((1, json!({"status":status.as_u16(),"error":error})));
    }
    data.ok()
        .filter(Value::is_object)
        .ok_or_else(|| (1, json!({"error":"invalid_response"})))
}

fn main() -> ExitCode {
    match run() {
        Ok(data) => {
            println!("{data}");
            ExitCode::SUCCESS
        }
        Err((code, data)) => {
            eprintln!("{data}");
            ExitCode::from(code)
        }
    }
}
