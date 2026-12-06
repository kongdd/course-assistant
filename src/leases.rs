use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// Open (or create) a persistent lease database.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    init(&db)?;
    Ok(db)
}

pub fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS leases (
            device TEXT PRIMARY KEY NOT NULL,
            octet INTEGER NOT NULL UNIQUE CHECK (octet BETWEEN 3 AND 254)
        );",
    )
}

/// Read-only operator snapshot; does not expose identities or grant access.
pub fn snapshot(db: &Connection) -> rusqlite::Result<Vec<u8>> {
    let mut stmt = db.prepare("SELECT octet FROM leases ORDER BY octet")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Return the existing lease, or atomically allocate the smallest free octet.
pub fn allocate(db: &mut Connection, device: &str) -> rusqlite::Result<Option<u8>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let octet = reserve(&tx, device)?;
    tx.commit()?;
    Ok(octet)
}

pub fn reserve(tx: &rusqlite::Transaction<'_>, device: &str) -> rusqlite::Result<Option<u8>> {
    let existing: Option<u8> = tx
        .query_row(
            "SELECT octet FROM leases WHERE device = ?1",
            [device],
            |row| row.get(0),
        )
        .optional()?;
    let octet = match existing {
        Some(octet) => Some(octet),
        None => {
            let available: Option<u8> = tx
                .query_row(
                    "WITH RECURSIVE candidates(octet) AS (
                        VALUES(3)
                        UNION ALL SELECT octet + 1 FROM candidates WHERE octet < 254
                    )
                    SELECT octet FROM candidates
                    WHERE NOT EXISTS (SELECT 1 FROM leases WHERE leases.octet = candidates.octet)
                    ORDER BY octet LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(octet) = available {
                tx.execute(
                    "INSERT INTO leases (device, octet) VALUES (?1, ?2)",
                    params![device, octet],
                )?;
            }
            available
        }
    };
    Ok(octet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use std::thread;
    use tempfile::tempdir;

    #[test]
    fn persists_and_reuses_smallest_free_octet() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("leases.db");
        let mut db = open(&path).unwrap();
        assert_eq!(allocate(&mut db, "a").unwrap(), Some(3));
        assert_eq!(allocate(&mut db, "b").unwrap(), Some(4));
        drop(db);

        let mut db = open(&path).unwrap();
        assert_eq!(allocate(&mut db, "a").unwrap(), Some(3));
        db.execute("DELETE FROM leases WHERE device = ?1", ["a"])
            .unwrap();
        assert_eq!(allocate(&mut db, "c").unwrap(), Some(3));
    }

    #[test]
    fn exhaustion_preserves_existing_leases() {
        let dir = tempdir().unwrap();
        let mut db = open(&dir.path().join("leases.db")).unwrap();
        for octet in 3..=254u8 {
            assert_eq!(allocate(&mut db, &octet.to_string()).unwrap(), Some(octet));
        }
        assert_eq!(allocate(&mut db, "overflow").unwrap(), None);
        assert_eq!(allocate(&mut db, "3").unwrap(), Some(3));
    }

    #[test]
    fn concurrent_connections_allocate_unique_and_idempotent_leases() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("leases.db");
        drop(open(&path).unwrap());
        let barrier = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    let mut db = open(&path).unwrap();
                    barrier.wait();
                    let own = allocate(&mut db, &format!("device-{i}")).unwrap().unwrap();
                    let shared = allocate(&mut db, "shared").unwrap().unwrap();
                    (own, shared)
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let mut octets: Vec<_> = results.iter().map(|&(own, _)| own).collect();
        octets.push(results[0].1);
        assert!(results.iter().all(|&(_, shared)| shared == results[0].1));
        octets.sort_unstable();
        assert_eq!(octets, (3..=11).collect::<Vec<u8>>());
    }
}
