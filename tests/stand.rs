//! The scripts that decide which installation gets which release.
//!
//! Nothing here meets a real server or a real image: an upgrade is a script
//! that writes down what it was asked, and `/health` a listener that names a
//! version. What is checked is the choice, because a wrong one puts an alpha
//! under a team's hours and there is no way back from a migrated database.

// The scripts run on the stand and in the release's Linux job; a Windows
// machine need not have a shell to run them with.
#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn tools() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tools")
}

/// The moving names an image of `version` takes, with these versions released.
fn names(version: &str, released: &[&str]) -> Vec<String> {
    let mut script = Command::new("sh")
        .arg(tools().join("image-tags.sh"))
        .arg(version)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sh should run");
    let list: String = released.iter().map(|tag| format!("{tag}\n")).collect();
    script.stdin.take().unwrap().write_all(list.as_bytes()).unwrap();
    let output = script.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().lines().map(str::to_owned).collect()
}

#[test]
fn latest_is_a_finished_release_and_never_moves_back() {
    assert_eq!(names("0.39.0", &["v0.38.1", "v0.39.0"]), ["latest", "alpha"]);
    assert_eq!(names("0.10.0", &["v0.9.0", "v0.10.0"]), ["latest", "alpha"], "ten is after nine");
    // An alpha is for those who asked for one.
    assert_eq!(names("2.0.0-alpha.1", &["v1.1.0", "v2.0.0-alpha.1"]), ["alpha"]);
    assert_eq!(names("2.0.0-alpha.10", &["v2.0.0-alpha.9", "v2.0.0-alpha.10"]), ["alpha"]);
    // The stable line goes on beside it, and does not take the alpha's name.
    assert_eq!(names("1.2.0", &["v1.1.0", "v2.0.0-alpha.1", "v1.2.0"]), ["latest"]);
    assert_eq!(names("2.0.0", &["v1.2.0", "v2.0.0-alpha.3", "v2.0.0"]), ["latest", "alpha"]);
    // A release run again long after is an old release still.
    assert!(names("0.38.0", &["v0.38.0", "v0.38.1"]).is_empty());
}

/// A stand with a release staged on it, and an `upgrade.sh` that only pins.
struct Stand {
    dir: PathBuf,
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Stand {
    fn with(version: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kasl-stand-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir(&dir).unwrap();
        fs::copy(tools().join("stand/stand.sh"), dir.join("stand.sh")).unwrap();
        fs::write(dir.join("VERSION"), format!("{version}\n")).unwrap();
        fs::write(dir.join("upgrade.sh"), "printf 'KASL_VERSION=%s\\n' \"$1\" >> \"$2/.env\"\n").unwrap();
        Self { dir }
    }

    /// An installation that runs `version` on `port`.
    fn installation(&self, name: &str, version: &str, port: u16) -> String {
        let path = self.dir.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join(".env"), format!("POSTGRES_PASSWORD=x\nKASL_PORT={port}\nKASL_VERSION={version}\n")).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn pinned(&self, name: &str) -> String {
        let env = fs::read_to_string(self.dir.join(name).join(".env")).unwrap();
        env.lines()
            .filter_map(|line| line.strip_prefix("KASL_VERSION="))
            .next_back()
            .unwrap()
            .to_owned()
    }

    fn run(&self, arguments: &[&str]) -> Output {
        Command::new("sh")
            .arg(self.dir.join("stand.sh"))
            .args(arguments)
            .output()
            .expect("sh should run")
    }
}

/// Answers `/health` as `version` until the test ends.
fn answering(version: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 1024]);
            let body = format!(r#"{{"status":"ok","version":"{version}"}}"#);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    port
}

#[test]
fn each_installation_moves_by_its_channel() {
    for (version, stable, alpha) in [
        // A finished release is for both.
        ("0.39.0", "0.39.0", "0.39.0"),
        // An alpha leaves the team's own server where it was.
        ("2.0.0-alpha.1", "0.38.1", "2.0.0-alpha.1"),
    ] {
        let stand = Stand::with(version);
        let work = stand.installation("work", "0.38.1", 1);
        let demo = stand.installation("demo", "0.38.1", 2);
        let output = stand.run(&[&format!("stable:{work}"), &format!("alpha:{demo}")]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!((stand.pinned("work"), stand.pinned("demo")), (stable.to_owned(), alpha.to_owned()));
    }
}

#[test]
fn an_alpha_is_not_moved_back_to_an_older_stable() {
    let stand = Stand::with("1.2.0");
    let work = stand.installation("work", "1.1.0", 1);
    let demo = stand.installation("demo", "2.0.0-alpha.3", 2);
    let output = stand.run(&[&work, &format!("alpha:{demo}")]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(stand.pinned("work"), "1.2.0", "a path with no channel is stable");
    assert_eq!(stand.pinned("demo"), "2.0.0-alpha.3");
    assert!(String::from_utf8_lossy(&output.stdout).contains("stays on 2.0.0-alpha.3"), "{output:?}");

    // The release the alpha led to is newer than it.
    fs::write(stand.dir.join("VERSION"), "2.0.0\n").unwrap();
    assert!(stand.run(&[&format!("alpha:{demo}")]).status.success());
    assert_eq!(stand.pinned("demo"), "2.0.0");
}

#[test]
fn a_stand_is_checked_against_what_each_channel_should_run() {
    let stand = Stand::with("1.2.0");
    let work = stand.installation("work", "1.2.0", answering("1.2.0"));
    let demo = stand.installation("demo", "2.0.0-alpha.3", answering("2.0.0-alpha.3"));
    let behind = stand.installation("behind", "1.1.0", answering("1.1.0"));
    let both = [format!("stable:{work}"), format!("alpha:{demo}")];
    let output = stand.run(&["--check", &both[0], &both[1]]);
    assert!(output.status.success(), "{output:?}");

    // One that should have moved and did not.
    let output = stand.run(&["--check", &both[1], &behind]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not answer as 1.2.0"), "{output:?}");
    assert_eq!(stand.pinned("behind"), "1.1.0", "a check moves nothing");
}
