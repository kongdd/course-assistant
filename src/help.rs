use crate::enrollment::Error;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use uuid::Uuid;

pub fn init(db: &Connection) -> Result<(), Error> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS hands (
        ticket TEXT PRIMARY KEY NOT NULL, student INTEGER UNIQUE NOT NULL REFERENCES enrollments(id),
        desk TEXT NOT NULL, raised_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));")?;
    Ok(())
}

// Accept only a student address from the managed pool, or a legacy numeric ID.
// Never interpret a submitted URL, port, password or connection options.
fn connect_uri(target: &str) -> Option<String> {
    let course_ip = target
        .parse::<std::net::Ipv4Addr>()
        .is_ok_and(|ip| matches!(ip.octets(), [10, 144, 77, 3..=254]));
    let desk_id = (6..=16).contains(&target.len()) && target.bytes().all(|b| b.is_ascii_digit());
    (course_ip || desk_id).then(|| format!("rustdesk://connect/{target}?request-approval=true"))
}

pub fn raise(db: &Connection, receipt: &str, desk: &str) -> Result<(), Error> {
    if connect_uri(desk).is_none() {
        return Err(Error::Invalid);
    }
    let updated = db.execute(
        "INSERT INTO hands(ticket,student,desk) SELECT ?1,id,?2 FROM enrollments
        WHERE receipt=?3 AND status='approved' AND NOT EXISTS(SELECT 1 FROM grants WHERE student=enrollments.id AND phase!='active') ON CONFLICT(student) DO NOTHING",
        params![Uuid::new_v4().to_string(), desk, receipt],
    )?;
    if updated != 1 {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub fn leased_ip(db: &Connection, receipt: &str) -> Result<String, Error> {
    db.query_row("SELECT '10.144.77.'||octet FROM enrollments JOIN bindings ON student=id JOIN grants USING(student) JOIN leases USING(device) WHERE receipt=?1 AND phase='active' AND status='approved'",[receipt],|r|r.get(0)).optional()?.ok_or(Error::Conflict)
}

pub fn mine(db: &Connection, receipt: &str) -> Result<Option<String>, Error> {
    db.query_row("SELECT hands.ticket FROM enrollments LEFT JOIN hands ON hands.student=enrollments.id WHERE receipt=?1",[receipt],|r|r.get(0)).optional()?.ok_or(Error::Missing)
}

pub fn close(db: &Connection, ticket: &str, owner: Option<&str>) -> Result<(), Error> {
    // Include the unique ticket in the condition: a stale click must not close a later request.
    let count = db.execute("DELETE FROM hands WHERE ticket=?1 AND (?2 IS NULL OR student=(SELECT id FROM enrollments WHERE receipt=?2))",params![ticket,owner])?;
    if count != 1 {
        return Err(Error::Missing);
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Hand {
    student: i64,
    ticket: String,
    name: String,
    class_name: String,
    student_no: String,
    desk: String,
    connect_uri: Option<String>,
    raised_at: String,
}

pub fn queue(
    db: &Connection,
    presence: Option<&std::collections::BTreeMap<i64, &str>>,
) -> Result<Vec<Hand>, Error> {
    let mut stmt=db.prepare("SELECT ticket,name,class_name,student_no,desk,raised_at,hands.student FROM hands JOIN enrollments ON student=enrollments.id WHERE NOT ?1 OR EXISTS (SELECT 1 FROM bindings JOIN leases USING(device) JOIN grants USING(student) WHERE bindings.student=hands.student AND phase='active' AND hands.desk='10.144.77.'||octet) ORDER BY raised_at,hands.rowid")?;
    let rows = stmt.query_map([presence.is_some()], |r| {
        let desk: String = r.get(4)?;
        let student = r.get(6)?;
        let verified = presence.is_none_or(|states| states.get(&student) == Some(&"verified"));
        Ok(Hand {
            student,
            connect_uri: if verified { connect_uri(&desk) } else { None },
            ticket: r.get(0)?,
            name: r.get(1)?,
            class_name: r.get(2)?,
            student_no: r.get(3)?,
            desk,
            raised_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
