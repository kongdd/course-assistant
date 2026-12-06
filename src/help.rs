use crate::enrollment::Error;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use uuid::Uuid;

pub fn init(db: &Connection) -> Result<(), Error> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS hands (
        ticket TEXT PRIMARY KEY NOT NULL, student INTEGER UNIQUE NOT NULL REFERENCES enrollments(id),
        desk TEXT NOT NULL, note TEXT NOT NULL DEFAULT '',
        raised_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));")?;
    let has_note: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('hands') WHERE name='note')",
        [],
        |row| row.get(0),
    )?;
    if !has_note {
        db.execute(
            "ALTER TABLE hands ADD COLUMN note TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    Ok(())
}

pub fn raise(db: &Connection, receipt: &str, note: &str) -> Result<(), Error> {
    let note = note.trim();
    if note.chars().count() > 300 || note.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    // Classroom help does not require a running launcher or an active network grant.
    // The old desk column is retained for database compatibility, never returned as a target.
    let updated = db.execute(
        "INSERT INTO hands(ticket,student,desk,note) SELECT ?1,id,'',?2 FROM enrollments
        WHERE receipt=?3 AND status='approved' AND NOT EXISTS(SELECT 1 FROM grants WHERE student=enrollments.id AND phase!='active') ON CONFLICT(student) DO NOTHING",
        params![Uuid::new_v4().to_string(), note, receipt],
    )?;
    if updated != 1 {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub fn mine(db: &Connection, receipt: &str) -> Result<Option<String>, Error> {
    db.query_row("SELECT hands.ticket FROM enrollments LEFT JOIN hands ON hands.student=enrollments.id WHERE receipt=?1",[receipt],|r|r.get(0)).optional()?.ok_or(Error::Missing)
}

pub fn close(db: &Connection, ticket: &str, owner: Option<&str>) -> Result<(), Error> {
    // A stale click must not close a later request.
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
    note: String,
    raised_at: String,
}

pub fn queue(db: &Connection) -> Result<Vec<Hand>, Error> {
    let mut stmt = db.prepare(
        "SELECT ticket,name,class_name,student_no,note,raised_at,hands.student
        FROM hands JOIN enrollments ON student=enrollments.id WHERE enrollments.status='approved'
        AND NOT EXISTS(SELECT 1 FROM grants WHERE student=hands.student AND phase!='active')
        ORDER BY raised_at,hands.rowid",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Hand {
            ticket: r.get(0)?,
            name: r.get(1)?,
            class_name: r.get(2)?,
            student_no: r.get(3)?,
            note: r.get(4)?,
            raised_at: r.get(5)?,
            student: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_preserves_tickets_without_exposing_old_targets() {
        let db = Connection::open_in_memory().unwrap();
        crate::enrollment::init(&db).unwrap();
        db.execute_batch("INSERT INTO enrollments(id,course,name,class_name,student_no,receipt,status)
            VALUES(1,'course','Student','A','1','receipt','approved');
            CREATE TABLE hands(ticket TEXT PRIMARY KEY, student INTEGER UNIQUE, desk TEXT, raised_at TEXT, desk_seen INTEGER);
            INSERT INTO hands VALUES('old',1,'10.144.77.3','2026-01-01',unixepoch());").unwrap();
        init(&db).unwrap();
        init(&db).unwrap();
        assert_eq!(mine(&db, "receipt").unwrap().as_deref(), Some("old"));
        let rows = serde_json::to_value(queue(&db).unwrap()).unwrap();
        let row = rows[0].as_object().unwrap();
        assert!(!row.contains_key("desk") && !row.contains_key("connect_uri"));
        assert_eq!(row["note"], "");
    }
}
