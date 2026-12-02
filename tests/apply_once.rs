use course_assistant::enrollment::{self, Application, Error};
use rusqlite::Connection;
use std::{sync::Barrier, thread};
use uuid::Uuid;

fn form(no: &str) -> Application {
    Application {
        course: "pilot".into(),
        name: "Test".into(),
        class_name: "A".into(),
        student_no: no.into(),
    }
}

#[test]
fn simultaneous_retries_commit_one_application_and_never_claim_an_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    enrollment::init(&db).unwrap();
    let key = Uuid::new_v4().to_string();
    let start = Barrier::new(2);
    let submit = || {
        let mut db = Connection::open(&path).unwrap();
        start.wait();
        enrollment::apply_once(&mut db, "pilot", form("1"), &key).unwrap()
    };
    let [a, b] = thread::scope(|s| {
        let first = s.spawn(submit);
        [submit(), first.join().unwrap()]
    });
    assert_eq!(a.0 + b.0, 401); // One creation (201), one replay (200).
    assert_ne!(a.0, b.0);
    assert_eq!(a.1, b.1);
    assert_eq!(enrollment::list(&db).unwrap().len(), 1);
    assert_eq!(
        enrollment::apply_once(&mut db, "pilot", form("2"), &key),
        Err(Error::Conflict)
    );
    let other = Uuid::new_v4().to_string();
    assert_eq!(
        enrollment::apply_once(&mut db, "pilot", form("1"), &other),
        Err(Error::Duplicate)
    );
    assert_eq!(
        enrollment::apply_once(&mut db, "pilot", form("2"), &other)
            .unwrap()
            .0,
        201
    );
}
