use super::*;

fn parse(json: &str) -> Option<Snapshot> {
    parse_snapshot(json.as_bytes(), Ipv4Addr::new(10, 0, 0, 1))
}

#[test]
fn local_only_is_valid_but_not_joined() {
    let snapshot = parse(r#"[{"ipv4":"10.0.0.1/24","cost":"Local"}]"#).unwrap();
    assert!(!snapshot.joined());
    assert_eq!(snapshot.peers.len(), 1);
}

#[test]
fn checks_local_identity_and_shape() {
    assert!(parse(r#"[{"ipv4":"10.0.0.2","cost":"Local"}]"#).is_none());
    assert!(parse(r#"[{"ipv4":"10.0.0.1","cost":"1"}]"#).is_none());
    assert!(parse("not json").is_none());
    assert!(parse(r#"[null]"#).is_none());
    assert!(
        parse(r#"[{"ipv4":"10.0.0.1","cost":"Local"},{"ipv4":"10.0.0.1","cost":"Local"}]"#)
            .is_none()
    );
}

#[test]
fn routes_and_display() {
    let snapshot = parse(r#"{"peers":[
        {"cidr":"10.0.0.1/24","cost":"Local"},
        {"ipv4":"10.0.0.2","hostname":"node","cost":"p2p","tunnel_proto":"udp","lat_ms":"5","tx_bytes":"10","rx_bytes":"20","loss_rate":"0%","nat_type":"Open"}
    ]}"#).unwrap();
    assert!(snapshot.joined());
    assert!(
        snapshot
            .to_string()
            .contains("node 10.0.0.2 p2p udp 5 10 20 0% Open")
    );
}

#[test]
fn relay_server_alone_is_not_a_teacher_route() {
    let teacher = Ipv4Addr::new(10, 144, 77, 1);
    for (remote, expected) in [
        ("", false),
        ("10.144.77.2", false),
        ("10.144.77.1/24", true),
    ] {
        let table = format!(
            r#"[{{"ipv4":"10.0.0.1","cost":"Local"}},{{"ipv4":"{remote}","cost":"relay(2)"}}]"#
        );
        assert_eq!(parse(&table).unwrap().has_route_to(teacher), expected);
    }
}

#[test]
fn duplicate_lease_suppresses_teacher_probe_until_conflict_clears() {
    let teacher = Ipv4Addr::new(10, 144, 77, 1);
    let local = r#"{"ipv4":"10.0.0.1/24","cost":"Local"}"#;
    let route = r#"{"ipv4":"10.144.77.1","cost":"p2p"}"#;
    let duplicate = r#"{"ipv4":"10.0.0.1","cost":"relay(2)"}"#;
    let view = parse(&format!("[{local},{route},{duplicate}]"));
    assert_eq!(
        Link::observe(view.as_ref(), teacher, || panic!("probe during conflict")),
        Link::AddressConflict
    );
    let clean = parse(&format!("[{local},{route}]"));
    assert_eq!(
        Link::observe(clean.as_ref(), teacher, || true),
        Link::Connected
    );
}

#[test]
fn teacher_probe_needs_one_route_and_recovers_on_a_later_sample() {
    let teacher = Ipv4Addr::new(10, 144, 77, 1);
    let local = r#"{"ipv4":"10.0.0.1","cost":"Local"}"#;
    let peer = r#"{"ipv4":"10.144.77.1","cost":"relay(2)"}"#;
    let rows = parse(&format!("[{local},{peer},{peer}]"));
    assert_eq!(
        Link::observe(rows.as_ref(), teacher, || panic!("ambiguous route")),
        Link::NoTeacher
    );
    let rows = parse(&format!("[{local},{peer}]"));
    for (reply, expected) in [
        (false, Link::NoReply),
        (true, Link::Connected),
        (false, Link::NoReply),
    ] {
        assert_eq!(Link::observe(rows.as_ref(), teacher, || reply), expected);
    }
    for fault in [
        Link::NoSnapshot,
        Link::Alone,
        Link::NoTeacher,
        Link::NoReply,
    ] {
        assert_ne!(
            fault.message(Duration::from_secs(14)),
            fault.message(Duration::from_secs(15))
        );
        assert_ne!(
            fault.message(Duration::ZERO),
            Link::Connected.message(Duration::ZERO)
        );
    }
}

#[test]
fn unreachable_peer_does_not_join() {
    for cost in ["-", "", "255", "inf", "unreachable"] {
        let json = format!(
            r#"[{{"ipv4":"10.0.0.1","cost":"Local"}},{{"ipv4":"10.0.0.2","cost":"{}"}}]"#,
            cost
        );
        assert!(!parse(&json).unwrap().joined(), "cost {cost}");
    }
}
