use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct Application {
    pub course: String,
    pub name: String,
    pub class_name: String,
    pub student_no: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Duplicate,
    Missing,
    Conflict,
    Forbidden,
    Unavailable,
    Db,
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Error::Db
    }
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub id: i64,
    pub name: String,
    pub class_name: String,
    pub student_no: String,
    pub status: String,
    pub applied_at: String,
    pub reviewed_at: Option<String>,
}

pub fn init(conn: &Connection) -> Result<(), Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS enrollments (
            id INTEGER PRIMARY KEY,
            course TEXT NOT NULL,
            name TEXT NOT NULL,
            class_name TEXT NOT NULL,
            student_no TEXT NOT NULL UNIQUE,
            receipt TEXT NOT NULL UNIQUE,
            status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','approved','rejected')),
            applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
            reviewed_at TEXT
        ); CREATE TABLE IF NOT EXISTS application_retries (
            digest BLOB PRIMARY KEY NOT NULL, student INTEGER NOT NULL UNIQUE REFERENCES enrollments(id));
        CREATE TABLE IF NOT EXISTS enrollment_course (id INTEGER PRIMARY KEY CHECK(id=1), name TEXT NOT NULL);"
    )?;
    crate::grants::init(conn)
}

fn clean(value: &str) -> Result<&str, Error> {
    if value.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 80 {
        return Err(Error::Invalid);
    }
    Ok(value)
}

/// Reject a renamed or mixed-course database before opening a listener.
pub fn bind_course<'a>(
    tx: &rusqlite::Transaction<'_>,
    expected: &'a str,
) -> Result<&'a str, Error> {
    let name = clean(expected)?;
    let conflict = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM enrollment_course WHERE name<>?1)
             OR EXISTS(SELECT 1 FROM enrollments WHERE course<>?1)",
        [name],
        |r| r.get::<_, bool>(0),
    )?;
    if conflict {
        return Err(Error::Conflict);
    }
    tx.execute(
        "INSERT INTO enrollment_course VALUES (1,?1) ON CONFLICT(id) DO NOTHING",
        [name],
    )?;
    Ok(name)
}

pub fn apply(conn: &Connection, expected_course: &str, app: Application) -> Result<String, Error> {
    let expected = clean(expected_course)?;
    let course = clean(&app.course)?;
    let name = clean(&app.name)?;
    let class_name = clean(&app.class_name)?;
    let student_no = clean(&app.student_no)?;
    if course != expected {
        return Err(Error::Invalid);
    }
    let receipt = Uuid::new_v4().to_string();
    let count = conn.execute(
        "INSERT INTO enrollments (course,name,class_name,student_no,receipt)
         VALUES (?1,?2,?3,?4,?5) ON CONFLICT(student_no) DO NOTHING",
        params![course, name, class_name, student_no, receipt],
    )?;
    if count == 0 {
        return Err(Error::Duplicate);
    }
    Ok(receipt)
}

/// A separate secret allows an agent to recover a lost reply, never by student number alone.
pub fn apply_once(
    conn: &mut Connection,
    course: &str,
    app: Application,
    key: &str,
) -> Result<(u16, String), Error> {
    let key = Uuid::parse_str(key).map_err(|_| Error::Invalid)?;
    if key.get_version_num() != 4
        || key.get_variant() != uuid::Variant::RFC4122
        || clean(&app.course)? != clean(course)?
    {
        return Err(Error::Invalid);
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, key.as_bytes());
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let prior = tx
        .query_row(
            "SELECT receipt,(course=?2 AND name=?3 AND class_name=?4 AND student_no=?5)
         FROM application_retries JOIN enrollments ON id=student WHERE digest=?1",
            params![
                digest.as_ref(),
                clean(&app.course)?,
                clean(&app.name)?,
                clean(&app.class_name)?,
                clean(&app.student_no)?
            ],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
        )
        .optional()?;
    let result = match prior {
        Some((receipt, true)) => (200, receipt),
        Some(_) => return Err(Error::Conflict),
        None => {
            let receipt = apply(&tx, course, app)?;
            tx.execute("INSERT INTO application_retries(digest,student) SELECT ?1,id FROM enrollments WHERE receipt=?2", params![digest.as_ref(), receipt])?;
            (201, receipt)
        }
    };
    tx.commit()?;
    Ok(result)
}

pub fn status(conn: &Connection, receipt: &str) -> Result<String, Error> {
    let receipt = clean(receipt)?;
    conn.query_row(
        "SELECT CASE WHEN phase IN ('revoking','revoked') THEN phase ELSE status END FROM enrollments LEFT JOIN grants ON student=id WHERE receipt=?1",
        [receipt],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(Error::Missing)
}

pub fn list(conn: &Connection) -> Result<Vec<Row>, Error> {
    let mut stmt = conn.prepare(
        "SELECT id,name,class_name,student_no,CASE WHEN phase IN ('revoking','revoked') THEN phase ELSE status END,applied_at,reviewed_at FROM enrollments LEFT JOIN grants ON student=id ORDER BY id"
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Row {
            id: r.get(0)?,
            name: r.get(1)?,
            class_name: r.get(2)?,
            student_no: r.get(3)?,
            status: r.get(4)?,
            applied_at: r.get(5)?,
            reviewed_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn review(
    conn: &mut Connection,
    ids: &[i64],
    decision: &str,
    class: Option<&str>,
) -> Result<usize, Error> {
    let class = class.map(clean).transpose()?;
    if !matches!(decision, "approved" | "rejected") || ids.is_empty() || ids.len() > 200 {
        return Err(Error::Invalid);
    }
    let mut seen = HashSet::new();
    if ids.iter().any(|&id| id <= 0 || !seen.insert(id)) {
        return Err(Error::Invalid);
    }
    let tx = conn.transaction()?;
    for id in ids {
        let changed = tx.execute(
            "UPDATE enrollments SET status = ?1, reviewed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?2 AND status = 'pending' AND (?3 IS NULL OR class_name = ?3)",
            params![decision, id, class],
        )?;
        if changed != 1 {
            return Err(Error::Conflict);
        }
    }
    tx.commit()?;
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn application(no: &str) -> Application {
        Application {
            course: " course ".into(),
            name: " Alice ".into(),
            class_name: " A ".into(),
            student_no: no.into(),
        }
    }

    #[test]
    fn privacy_and_atomic_review() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let receipt = apply(&db, "course", application("1")).unwrap();
        assert_eq!(
            apply(&db, "course", application("1")),
            Err(Error::Duplicate)
        );
        let other = apply(&db, "course", application("2")).unwrap();
        let rows = list(&db).unwrap();
        let json = serde_json::to_string(&rows).unwrap();
        assert!(!json.contains(&receipt) && !json.contains(&other) && !json.contains("receipt"));
        assert_eq!(
            review(&mut db, &[rows[0].id, 999], "approved", None),
            Err(Error::Conflict)
        );
        assert_eq!(status(&db, &receipt).unwrap(), "pending");
        assert_eq!(
            review(&mut db, &[rows[0].id, rows[1].id], "approved", Some("A")).unwrap(),
            2
        );
        assert_eq!(
            review(&mut db, &[rows[1].id], "rejected", None),
            Err(Error::Conflict)
        );
        assert_eq!(status(&db, &other).unwrap(), "approved");
        assert!(list(&db).unwrap()[0].reviewed_at.is_some());
    }

    #[test]
    fn persistence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enrollments.db");
        let db = Connection::open(&path).unwrap();
        init(&db).unwrap();
        let receipt = apply(&db, "course", application("1")).unwrap();
        drop(db);
        let db = Connection::open(&path).unwrap();
        init(&db).unwrap();
        assert_eq!(status(&db, &receipt).unwrap(), "pending");
        assert_eq!(list(&db).unwrap()[0].name, "Alice");
    }
}
