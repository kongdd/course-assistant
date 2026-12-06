use easytier_ui::connection::create_profile;
use std::{fs, io};

#[test]
fn saves_a_new_profile_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network.toml");
    let password = "quoted \"password\" # ";
    create_profile(&path, "  test  ", password, " tcp://127.0.0.1:11010 ").unwrap();
    let original = fs::read_to_string(&path).unwrap();
    let config: toml::Table = toml::from_str(&original).unwrap();
    assert_eq!(config["dhcp"].as_bool(), Some(true));
    assert_eq!(
        config["network_identity"]["network_name"].as_str(),
        Some("test")
    );
    assert_eq!(
        config["network_identity"]["network_secret"].as_str(),
        Some(password)
    );
    assert_eq!(
        config["peer"][0]["uri"].as_str(),
        Some("tcp://127.0.0.1:11010")
    );
    let error = create_profile(&path, "second", "different", "tcp://localhost:11010").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn incomplete_profile_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.toml");
    let error = create_profile(&path, "test", "", "tcp://localhost:11010").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(!path.exists());
}

#[cfg(unix)]
mod unix {
    use easytier_ui::connection::{Connection, Status};
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::Path,
        thread,
        time::{Duration, Instant},
    };

    fn fake_core(dir: &Path) -> Connection {
        let core = dir.join("fake core");
        fs::write(
            &core,
            r#"#!/bin/sh
[ "$1" = --config-file ] && [ "$3" = --rpc-portal ] && [ "$4" = 127.0.0.1:0 ] || exit 2
if [ "$6" = --check-config ]; then
    [ "$([ -f "$2" ] && head -n 1 "$2")" = '# accepted by fixture' ]
else
    printf '%s' "$$" > "$2.pid"
    exec sleep 30
fi
"#,
        )
        .unwrap();
        fs::set_permissions(&core, fs::Permissions::from_mode(0o700)).unwrap();
        Connection::new(core)
    }

    fn until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !ready() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn runs_original_profile_and_stops_only_its_child() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("existing profile.toml");
        let original = "# accepted by fixture\n[advanced]\nunknown_key = 'kept'\n";
        fs::write(&profile, original).unwrap();
        let mut connection = fake_core(dir.path());
        connection.connect(&profile).unwrap();
        assert_eq!(connection.status(), Status::Checking);
        assert!(connection.connect(&profile).is_err());
        let pid_file = profile.with_extension("toml.pid");
        until(|| {
            connection.poll().unwrap();
            connection.status() == Status::Running && pid_file.metadata().is_ok_and(|m| m.len() > 0)
        });
        let pid = fs::read_to_string(pid_file).unwrap();
        connection.disconnect();
        assert_eq!(connection.status(), Status::Stopped);
        let status = std::process::Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success());
        assert_eq!(fs::read_to_string(profile).unwrap(), original);
    }

    #[test]
    fn failed_validation_never_starts_the_network() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("invalid.toml");
        fs::write(&profile, "bad = [").unwrap();
        let mut connection = fake_core(dir.path());
        connection.connect(&profile).unwrap();
        until(|| connection.poll().is_err());
        assert_eq!(connection.status(), Status::Stopped);
        assert!(!profile.with_extension("toml.pid").exists());
    }
}
