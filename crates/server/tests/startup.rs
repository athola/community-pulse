//! Starts the real program with bad settings. It must stop before it listens,
//! not run with a default that the operator did not choose.

use std::net::TcpListener;
use std::process::Command;

#[test]
fn a_bad_setting_stops_the_start_and_is_named() {
    // A port in use, so that a setting accepted by mistake cannot start a server.
    let taken = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let cases = [
        ("PORT", "80000"),
        ("RATE_LIMIT", "0"),
        ("CLIENT_IP_HEADER", "not a header"),
        ("TOPICS_PATH", "/no/such/topics.json"),
    ];
    for (name, value) in cases {
        let mut server = Command::new(env!("CARGO_BIN_EXE_community-pulse-server"));
        for (other, _) in cases {
            server.env_remove(other);
        }
        let output = server.env("PORT", &port).env(name, value).output().unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{name}: {error}");
        assert!(error.contains(name), "{name}: {error}");
        assert!(error.contains(value), "{name}: {error}");
    }
}
