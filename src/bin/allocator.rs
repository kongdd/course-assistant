use course_assistant::leases;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{env, io::Read, net::SocketAddr, path::Path};
use tiny_http::{Header, Method, Request, Response, Server};
use uuid::Uuid;

#[derive(Deserialize)]
struct LeaseRequest {
    device_id: Uuid,
}

fn handle(req: &mut Request, db: &mut Connection, auth: &str) -> (u16, Value) {
    // Loopback-only operator snapshot; not forwarded by the course HTTPS proxy.
    // Only octets leave the service, never device IDs or credentials.
    if req.method() == &Method::Get && req.url() == "/internal/leased-octets" {
        return match leases::snapshot(db) {
            Ok(octets) => (200, json!(octets)),
            Err(_) => (503, json!({"error":"database_unavailable"})),
        };
    }
    if req.url() != "/v1/lease" {
        return (404, json!({"error":"not_found"}));
    }
    if req.method() != &Method::Post {
        return (405, json!({"error":"method_not_allowed"}));
    }
    if !req
        .headers()
        .iter()
        .any(|h| h.field.equiv("Authorization") && h.value.as_str() == auth)
    {
        return (401, json!({"error":"unauthorized"}));
    }
    let mut body = Vec::new();
    if req.as_reader().take(1025).read_to_end(&mut body).is_err() || body.len() > 1024 {
        return (400, json!({"error":"invalid_body"}));
    }
    let Ok(input) = serde_json::from_slice::<LeaseRequest>(&body) else {
        return (400, json!({"error":"invalid_device_id"}));
    };
    match leases::allocate(db, &input.device_id.to_string()) {
        Ok(Some(last)) => (200, json!({"ip":format!("10.144.77.{last}")})),
        Ok(None) => (409, json!({"error":"pool_exhausted"})),
        Err(e) => {
            eprintln!("lease database: {e}");
            (503, json!({"error":"database_unavailable"}))
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let token = env::var("COURSE_TOKEN")?;
    if token.trim().len() < 32 {
        return Err("COURSE_TOKEN must contain at least 32 characters".into());
    }
    let auth = format!("Bearer {token}");
    let addr: SocketAddr = env::var("COURSE_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:18119".into())
        .parse()?;
    if !addr.ip().is_loopback() {
        return Err("bind to loopback; use an HTTPS reverse proxy for remote clients".into());
    }
    let path = env::var("COURSE_DB").unwrap_or_else(|_| "leases.sqlite3".into());
    let mut db = leases::open(Path::new(&path))?;
    let server = Server::http(addr)?;
    eprintln!("listening on {}", server.server_addr());
    for mut req in server.incoming_requests() {
        let (status, value) = handle(&mut req, &mut db, &auth);
        let response = Response::from_string(value.to_string())
            .with_status_code(status)
            .with_header(Header::from_bytes("Content-Type", "application/json").unwrap());
        let _ = req.respond(response);
    }
    Ok(())
}
