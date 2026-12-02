//! One classroom server owns its course DB and its dedicated EasyTier issuer.
use crate::{broker::Broker, enrollment::Error};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::Value;
use uuid::Uuid;

pub fn init(db: &Connection) -> Result<(), Error> {
    crate::leases::init(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS course_authority (id INTEGER PRIMARY KEY CHECK(id=1), network TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS course_issuer_pin (id INTEGER PRIMARY KEY CHECK(id=1), instance_id TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS grants (
        student INTEGER PRIMARY KEY REFERENCES enrollments(id), credential_id TEXT UNIQUE,
        phase TEXT NOT NULL CHECK(phase IN ('active','revoking','revoked')));
        CREATE TABLE IF NOT EXISTS bindings (
            student INTEGER PRIMARY KEY REFERENCES grants(student), token TEXT NOT NULL UNIQUE,
            device TEXT UNIQUE, proof BLOB, CHECK((device IS NULL) = (proof IS NULL)));",
    )?;
    Ok(())
}

pub fn claim(db: &mut Connection, broker: &Broker, receipt: &str) -> Result<Value, Error> {
    // Persist the issuance ID *before* the external operation. Retries must never mint
    // a second untracked credential, even if the server dies before sending the response.
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let student: i64 = tx
        .query_row(
            "SELECT id FROM enrollments WHERE receipt=?1 AND status='approved'",
            [receipt],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(Error::Forbidden)?;
    tx.execute(
        "INSERT OR IGNORE INTO grants VALUES (?1,?2,'active')",
        params![student, Uuid::new_v4().to_string()],
    )?;
    tx.execute("INSERT INTO bindings(student,token) SELECT student,?2 FROM grants WHERE student=?1 AND phase='active' ON CONFLICT(student) DO NOTHING",params![student,Uuid::new_v4().to_string()])?;
    let token:String=tx.query_row("SELECT token FROM bindings JOIN grants USING(student) WHERE student=?1 AND phase='active'",[student],|r|r.get(0)).optional()?.ok_or(Error::Forbidden)?;
    tx.commit()?;
    Ok(serde_json::json!({"api":broker.api,"activation":token}))
}

#[derive(serde::Deserialize)]
pub struct Device {
    pub device_id: Uuid,
    pub device_key: Uuid,
}

pub fn activate(
    db: &mut Connection,
    broker: &Broker,
    token: &str,
    device: Device,
) -> Result<Value, Error> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let device_id = device.device_id.to_string();
    let digest = ring::digest::digest(&ring::digest::SHA256, device.device_key.as_bytes());
    let id:String=tx.query_row("SELECT credential_id FROM bindings JOIN grants USING(student) JOIN enrollments ON id=student WHERE token=?1 AND phase='active' AND status='approved'",[token],|r|r.get(0)).optional()?.ok_or(Error::Forbidden)?;
    let changed=tx.execute("UPDATE OR IGNORE bindings SET device=?2,proof=?3 WHERE token=?1 AND (device IS NULL OR (device=?2 AND proof=?3))",params![token,device_id,digest.as_ref()])?;
    if changed != 1 {
        return Err(Error::Forbidden);
    }
    let octet = crate::leases::reserve(&tx, &device_id)?.ok_or(Error::Conflict)?;
    // Commit identity and lease before RPC. A failed send cannot release the device binding.
    tx.commit()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM grants WHERE credential_id=?1 AND phase='active')",
        [&id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::Forbidden);
    }
    let config = broker.config(&id, octet).map_err(|_| Error::Unavailable)?;
    tx.commit()?;
    Ok(config)
}

/// Returns true only when SQLite records that this student was already revoked.
pub fn revoke(db: &mut Connection, broker: &Broker, student: i64) -> Result<bool, Error> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed=tx.execute("INSERT INTO grants(student,phase) SELECT id,'revoking' FROM enrollments WHERE id=?1 AND status='approved'
        ON CONFLICT(student) DO UPDATE SET phase='revoking' WHERE phase!='revoked'",[student])?;
    if changed == 0 {
        let recorded = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollments JOIN grants ON student=id WHERE id=?1 AND status='approved' AND phase='revoked')",
            [student],
            |row| row.get(0),
        )?;
        return if recorded {
            Ok(true)
        } else {
            Err(Error::Conflict)
        };
    }
    tx.execute("DELETE FROM hands WHERE student=?1", [student])?;
    let id: Option<String> = tx.query_row(
        "SELECT credential_id FROM grants WHERE student=?1",
        [student],
        |r| r.get(0),
    )?;
    tx.commit()?; // A failed RPC leaves a visible, retryable 'revoking' state. Claims are blocked.
    if let Some(id) = id {
        broker.revoke(&id).map_err(|_| Error::Unavailable)?;
    }
    db.execute(
        "UPDATE grants SET phase='revoked' WHERE student=?1 AND phase='revoking'",
        [student],
    )?;
    Ok(false)
}
