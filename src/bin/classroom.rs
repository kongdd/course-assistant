//! Local classroom service. Credential management is opt-in for a dedicated course network.
use course_assistant::enrollment::{self, Error};
use course_assistant::{broker::Broker, grants, help};
use rusqlite::Connection;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{env, error::Error as StdError, io::Read, net::SocketAddr};
use tiny_http::{Header, Method, Request, Response, Server};

#[derive(Deserialize)]
struct Review {
    ids: Vec<i64>,
    decision: String,
    class_name: Option<String>,
}

#[derive(Deserialize)]
struct Raise {
    #[serde(default)]
    desk: String,
}
#[derive(Deserialize)]
struct Ticket {
    ticket: String,
}
#[derive(Deserialize)]
struct Student {
    id: i64,
}

fn header<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

fn body<T: DeserializeOwned>(req: &mut Request) -> Result<T, Error> {
    if header(req, "Content-Type").unwrap_or("").split(';').next() != Some("application/json") {
        return Err(Error::Invalid);
    }
    let mut buf = Vec::new();
    req.as_reader()
        .take(8193)
        .read_to_end(&mut buf)
        .map_err(|_| Error::Invalid)?;
    if buf.len() > 8192 {
        return Err(Error::Invalid);
    }
    serde_json::from_slice(&buf).map_err(|_| Error::Invalid)
}

fn api(
    req: &mut Request,
    db: &mut Connection,
    course: &str,
    teacher: &str,
    broker: Option<&Broker>,
) -> Result<(u16, Value), Error> {
    let bearer = header(req, "Authorization").and_then(|s| s.strip_prefix("Bearer "));
    if matches!(
        req.url(),
        "/api/requests" | "/api/review" | "/api/queue" | "/api/finish" | "/api/revoke"
    ) && bearer != Some(teacher)
    {
        return Ok((401, json!({"error":"unauthorized"})));
    }
    let out = match (req.method(), req.url()) {
        (&Method::Get, "/api/course") => json!({"course":course,"managed":broker.is_some()}),
        (&Method::Post, "/api/bundle") => grants::claim(
            db,
            broker.ok_or(Error::Unavailable)?,
            bearer.ok_or(Error::Forbidden)?,
        )?,
        (&Method::Post, "/api/activate") => {
            let token = bearer.ok_or(Error::Forbidden)?.to_owned();
            grants::activate(db, broker.ok_or(Error::Unavailable)?, &token, body(req)?)?
        }
        (&Method::Post, "/api/revoke") => {
            let student: Student = body(req)?;
            let already = grants::revoke(db, broker.ok_or(Error::Unavailable)?, student.id)?;
            // A replay reports the recorded state, not a fresh issuer or session check.
            let mut result = json!({"ok":true,"resource_disconnect_verified":false});
            if already {
                result["already_revoked"] = json!(true);
            }
            result
        }
        (&Method::Post, "/api/apply-once") => {
            let key = bearer.ok_or(Error::Forbidden)?.to_owned();
            let (code, receipt) = enrollment::apply_once(db, course, body(req)?, &key)?;
            let status = enrollment::status(db, &receipt)?;
            return Ok((code, json!({"receipt":receipt,"status":status})));
        }
        (&Method::Post, "/api/apply") => {
            let receipt = enrollment::apply(db, course, body(req)?)?;
            return Ok((201, json!({"receipt":receipt,"status":"pending"})));
        }
        (&Method::Get, "/api/status") => {
            let Some(receipt) = bearer else {
                return Ok((401, json!({"error":"unauthorized"})));
            };
            let status = enrollment::status(db, receipt)?;
            let ticket = if status == "approved" {
                help::mine(db, receipt)?
            } else {
                None
            };
            json!({"status":status,"ticket":ticket})
        }
        (&Method::Get, "/api/queue") => {
            let states = broker
                .map(|b| course_assistant::presence::roster(db, b))
                .transpose()?;
            json!({"rows":help::queue(db,states.as_ref())?,"presence":states})
        }
        (&Method::Post, "/api/finish") => {
            help::close(db, &body::<Ticket>(req)?.ticket, None)?;
            json!({"ok":true})
        }
        (&Method::Get, "/api/hand") => {
            json!({"ticket":help::mine(db,bearer.ok_or(Error::Missing)?)?})
        }
        (&Method::Post, "/api/raise" | "/api/cancel") => {
            let Some(receipt) = bearer.map(str::to_owned) else {
                return Ok((401, json!({"error":"unauthorized"})));
            };
            if req.url() == "/api/raise" {
                let desk = body::<Raise>(req)?.desk;
                if broker.is_some() {
                    if !desk.is_empty() {
                        return Err(Error::Invalid);
                    }
                    help::raise(db, &receipt, &help::leased_ip(db, &receipt)?)?;
                } else {
                    help::raise(db, &receipt, &desk)?;
                }
            } else {
                help::close(db, &body::<Ticket>(req)?.ticket, Some(&receipt))?;
            }
            json!({"ticket":help::mine(db,&receipt)?})
        }
        (&Method::Get, "/api/requests") => {
            json!({"rows":enrollment::list(db)?,"managed":broker.is_some()})
        }
        (&Method::Post, "/api/review") => {
            let review: Review = body(req)?;
            json!({"updated":enrollment::review(db,&review.ids,&review.decision,review.class_name.as_deref())?})
        }
        _ => return Ok((404, json!({"error":"missing"}))),
    };
    Ok((200, out))
}

fn serve(
    mut req: Request,
    db: &mut Connection,
    course: &str,
    teacher: &str,
    hosts: &[String],
    broker: Option<&Broker>,
) {
    let (code, mime, data) = if !header(&req, "Host")
        .is_some_and(|h| hosts.iter().any(|s| s.eq_ignore_ascii_case(h)))
    {
        (403, "text/plain", "Host not allowed".to_owned())
    } else if let (Some(broker), true) = (
        broker,
        req.method() == &Method::Get
            && matches!(
                req.url(),
                "/internal/leased-octets" | "/internal/lease-authority"
            )
            && header(&req, "Host") == Some(hosts[0].as_str()),
    ) {
        match course_assistant::leases::snapshot(db) {
            Ok(rows) => {
                let snapshot = if req.url() == "/internal/lease-authority" {
                    json!({"issuer_id":broker.issuer_id(),"leases":rows})
                } else {
                    json!(rows)
                };
                (200, "application/json", snapshot.to_string())
            }
            Err(_) => (503, "text/plain", "unavailable".into()),
        }
    } else if req.url().starts_with("/api/") {
        let (code, value) = api(&mut req, db, course, teacher, broker).unwrap_or_else(|e| {
            let (code, msg) = match e {
                Error::Invalid => (400, "invalid"),
                Error::Duplicate => (409, "duplicate"),
                Error::Missing => (404, "missing"),
                Error::Conflict => (409, "conflict"),
                Error::Forbidden => (403, "forbidden"),
                Error::Unavailable => (503, "unavailable"),
                Error::Db => (500, "internal"),
            };
            (code, json!({"error":msg}))
        });
        (code, "application/json", value.to_string())
    } else {
        let (code, mime, text) = match (req.method(), req.url()) {
            (&Method::Get, "/" | "/teacher") => {
                (200, "text/html", include_str!("../../web/index.html"))
            }
            (&Method::Get, "/app.js") => (200, "text/javascript", include_str!("../../web/app.js")),
            (&Method::Get, "/style.css") => (200, "text/css", include_str!("../../web/style.css")),
            _ => (404, "text/plain", "Not found"),
        };
        (code, mime, text.to_owned())
    };
    let mut resp = Response::from_string(data).with_status_code(code);
    for (k,v) in [("Content-Type",format!("{mime}; charset=utf-8")), ("Cache-Control","no-store".into()), ("Referrer-Policy","no-referrer".into()), ("X-Content-Type-Options","nosniff".into()), ("Content-Security-Policy","default-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'".into())] {
        resp.add_header(Header::from_bytes(k,v).unwrap());
    }
    let _ = req.respond(resp);
}

fn main() -> Result<(), Box<dyn StdError + Send + Sync>> {
    let broker = Broker::from_env()?;
    let teacher = env::var("COURSE_TEACHER_TOKEN")?;
    if teacher.len() < 32 || teacher.chars().any(char::is_whitespace) {
        return Err("use a separate random COURSE_TEACHER_TOKEN of 32+ characters".into());
    }
    let configured_course = match env::var("COURSE_NAME") {
        Ok(name) => name,
        Err(env::VarError::NotPresent) => "课程助手试用课".into(),
        Err(err) => return Err(err.into()),
    };
    let addr: SocketAddr = env::var("COURSE_WEB_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:18120".into())
        .parse()?;
    if !addr.ip().is_loopback() {
        return Err("bind classroom to loopback only".into());
    }
    let mut db =
        Connection::open(env::var("COURSE_WEB_DB").unwrap_or_else(|_| "classroom.sqlite3".into()))?;
    enrollment::init(&db).map_err(|_| "cannot initialize enrollment database")?;
    help::init(&db).map_err(|_| "cannot initialize help queue")?;
    let bound_records: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM bindings) OR EXISTS(SELECT 1 FROM course_authority)",
        [],
        |r| r.get(0),
    )?;
    if bound_records && broker.is_none() {
        return Err("managed database requires COURSE_ADMIN_RPC".into());
    }
    let legacy:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM grants LEFT JOIN bindings USING(student) WHERE credential_id IS NOT NULL AND phase!='revoked' AND token IS NULL)",[],|r|r.get(0))?;
    if legacy && broker.is_some() {
        return Err("revoke legacy grants with the previous version before migration".into());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let course = enrollment::bind_course(&tx, &configured_course).map_err(|err| match err {
        enrollment::Error::Conflict => {
            "database belongs to another course or contains mixed courses"
        }
        enrollment::Error::Invalid => "invalid COURSE_NAME",
        _ => "cannot bind database to configured course",
    })?;
    if let Some(b) = &broker {
        b.bind_database(&tx)?;
    }
    tx.commit()?;
    let server = Server::http(addr)?;
    let bound = server.server_addr().to_ip().ok_or("not a TCP server")?;
    let mut hosts = vec![bound.to_string(), format!("localhost:{}", bound.port())];
    if let Ok(h) = env::var("COURSE_WEB_HOST") {
        hosts.push(h);
    }
    eprintln!("listening on {bound}");
    for req in server.incoming_requests() {
        serve(req, &mut db, course, &teacher, &hosts, broker.as_ref());
    }
    Ok(())
}
