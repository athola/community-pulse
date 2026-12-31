//! Starts the real program.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const SETTINGS: [&str; 7] = [
    "PORT",
    "WEB_DIR",
    "BASELINE_PATH",
    "TOPICS_PATH",
    "RATE_LIMIT",
    "CLIENT_IP_HEADER",
    "RUST_LOG",
];
const PATIENCE: Duration = Duration::from_secs(20);

/// Kills the program when a test fails.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

impl Program {
    /// Fails if the program does not end by itself.
    fn exit_code(&mut self) -> Option<i32> {
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("still running");
    }

    /// Reads the log until the port is in it.
    fn address(&mut self) -> (SocketAddr, String) {
        let mut log = String::new();
        let mut lines = BufReader::new(self.0.stdout.take().unwrap()).lines();
        let port = loop {
            let line = lines.next().expect("ended before listening").unwrap();
            log += &line;
            log.push('\n');
            if let Some((_, port)) = line.split_once("listening on http://0.0.0.0:") {
                break port.trim().parse().unwrap();
            }
        };
        // A closed pipe would be an error for the program.
        std::thread::spawn(move || lines.for_each(drop));
        (([127, 0, 0, 1], port).into(), log)
    }

    fn signal(&self, name: &str) {
        let pid = self.0.id().to_string();
        let kill = Command::new("kill").args(["-s", name, &pid]).status();
        assert!(kill.unwrap().success());
    }
}

/// Prepares the program with no settings but `PORT`. It cannot reach Hacker News.
fn server(directory: &Path) -> Command {
    let mut server = Command::new(env!("CARGO_BIN_EXE_community-pulse-server"));
    configure(&mut server, directory);
    server
}

fn configure(command: &mut Command, directory: &Path) {
    for name in SETTINGS {
        command.env_remove(name);
    }
    command
        .current_dir(directory)
        .env("PORT", "0")
        .env("HTTPS_PROXY", broken_proxy())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
}

/// The address of a proxy that hangs up at once. A closed port would do too, but
/// some systems take seconds to refuse a connection.
fn broken_proxy() -> &'static str {
    static URL: LazyLock<String> = LazyLock::new(|| {
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = proxy.local_addr().unwrap();
        std::thread::spawn(move || proxy.incoming().for_each(drop));
        format!("http://{address}")
    });
    &URL
}

/// Returns the status and body of a reply, or nothing if there is none.
fn get(address: SocketAddr, path: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect_timeout(&address, PATIENCE).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n"
    )
    .ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    let (head, body) = reply.split_once("\r\n\r\n")?;
    Some((head.split(' ').nth(1)?.parse().ok()?, body.into()))
}

/// The program must stop before it listens, not run with a default that the
/// operator did not choose.
#[test]
fn a_bad_setting_stops_the_start_and_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let taken = TcpListener::bind("0.0.0.0:0").unwrap();
    let taken = taken.local_addr().unwrap().port().to_string();
    for (name, value) in [
        ("PORT", "80000"),
        ("PORT", &taken),
        ("RATE_LIMIT", "0"),
        ("CLIENT_IP_HEADER", "not a header"),
        ("TOPICS_PATH", "/no/such/topics.json"),
        ("RUST_LOG", "info,hyper=loud"),
    ] {
        let mut program = Program(server(dir.path()).env(name, value).spawn().unwrap());
        let code = program.exit_code();
        let mut error = String::new();
        let mut stderr = program.0.stderr.take().unwrap();
        stderr.read_to_string(&mut error).unwrap();
        assert_eq!(code, Some(1), "{name}={value}: {error}");
        assert!(error.contains(name), "{name}={value}: {error}");
        assert!(error.contains(value), "{name}={value}: {error}");
    }
}

#[test]
fn a_setting_that_is_not_text_stops_the_start() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let value = std::ffi::OsStr::from_bytes(b"80\xff");
    for name in SETTINGS {
        let mut program = Program(server(dir.path()).env(name, value).spawn().unwrap());
        assert_eq!(program.exit_code(), Some(1), "{name}");
        let mut error = String::new();
        let mut stderr = program.0.stderr.take().unwrap();
        stderr.read_to_string(&mut error).unwrap();
        assert!(error.contains(name), "{name}: {error}");
    }
}

#[test]
fn serves_until_told_to_stop() {
    for signal in ["TERM", "INT"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "demo").unwrap();
        let mut command = server(dir.path());
        command.env("WEB_DIR", dir.path());
        command.env("BASELINE_PATH", dir.path().join("history/baseline.json"));
        let mut program = Program(command.spawn().unwrap());
        let (address, log) = program.address();
        assert!(log.contains("rate_limit=120"), "{log}");
        assert!(!log.contains("no index.html"), "{log}");
        assert!(!log.contains('\x1b'), "colour codes in {log}");
        assert_eq!(get(address, "/health").unwrap().0, 200);
        assert_eq!(get(address, "/").unwrap(), (200, "demo".into()));
        assert_eq!(get(address, "/pulse/current").unwrap().0, 503);
        // Shows that the path was tried.
        assert!(dir.path().join("history").exists());
        program.signal(signal);
        assert_eq!(program.exit_code(), Some(0), "{signal}");
    }
}

/// Docker Compose passes a blank value for a variable that has none.
#[test]
fn a_blank_setting_counts_as_unset() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secret.txt"), "secret").unwrap();
    let mut command = server(dir.path());
    for name in SETTINGS.iter().filter(|name| **name != "PORT") {
        command.env(name, " ");
    }
    let mut program = Program(command.spawn().unwrap());
    let (address, log) = program.address();
    assert!(log.contains("rate_limit=120"), "{log}");
    assert!(log.contains("no index.html"), "{log}");
    assert_eq!(get(address, "/secret.txt").unwrap().0, 404);
}

/// With a full disk, for example.
#[test]
fn keeps_running_if_the_log_cannot_be_written() {
    let full = || std::fs::File::options().write(true).open("/dev/full");
    let (Ok(stdout), Ok(stderr)) = (full(), full()) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = port.local_addr().unwrap();
    drop(port);
    let mut command = server(dir.path());
    command.env("PORT", address.port().to_string());
    let _program = Program(command.stdout(stdout).stderr(stderr).spawn().unwrap());
    let start = Instant::now();
    while get(address, "/health").is_none() {
        assert!(start.elapsed() < PATIENCE, "did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Answered once the first fetch has failed and could not be logged.
    let (status, body) = get(address, "/pulse/current").unwrap();
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("Hacker News could not be reached"), "{body}");
    assert_eq!(get(address, "/health").unwrap().0, 200);
}

#[test]
fn recovers_after_running_out_of_connections() {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new("sh");
    command.args(["-c", "ulimit -n 40 && exec \"$0\""]);
    command.arg(env!("CARGO_BIN_EXE_community-pulse-server"));
    configure(&mut command, dir.path());
    let mut program = Program(command.spawn().unwrap());
    let (address, _) = program.address();
    let open: Vec<_> = (0..60).map(|_| TcpStream::connect(address)).collect();
    // Time for the server to run out.
    std::thread::sleep(Duration::from_millis(500));
    drop(open);
    assert_eq!(get(address, "/health").unwrap().0, 200);
    assert!(program.0.try_wait().unwrap().is_none());
}
