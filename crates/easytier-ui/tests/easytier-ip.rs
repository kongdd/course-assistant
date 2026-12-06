use super::*;

#[test]
fn reserves_known_ips_and_includes_online_peers() {
    let peers: Vec<Peer> = serde_json::from_str(
        r#"[
        {"ipv4":"10.144.77.3","hostname":"student"},
        {"ipv4":"","hostname":"server"},
        {"ipv4":"10.144.78.4","hostname":"other"}
    ]"#,
    )
    .unwrap();
    let used = occupied(&peers, &[3, 4], &MANAGED).unwrap();
    assert_eq!(used.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4]);
    assert!(used[&4].contains("已租用"));
    assert!(occupied(&peers, &[255], &MANAGED).is_err());
}

#[test]
fn rejects_invalid_address() {
    let peers = [Peer {
        ipv4: "invalid".into(),
        hostname: "bad".into(),
        ..Default::default()
    }];
    assert!(occupied(&peers, &[], &MANAGED).is_err());
}
