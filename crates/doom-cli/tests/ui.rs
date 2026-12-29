//! Runs `doom ui` and talks to both of its doors.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use tempfile::TempDir;

struct Ui {
    run: Child,
    home: TempDir,
    host: String,
    secret: String,
}

impl Drop for Ui {
    fn drop(&mut self) {
        let _ = self.run.kill();
        let _ = self.run.wait();
    }
}

fn ui() -> Ui {
    // Socket paths have a short limit, and macOS's own temp paths are long.
    let home = tempfile::Builder::new()
        .prefix("d")
        .tempdir_in("/tmp")
        .unwrap();
    let mut run = Command::new(env!("CARGO_BIN_EXE_doom"))
        .args(["ui", "--no-open"])
        .env("HOME", home.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(run.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let (host, secret) = line
        .trim()
        .strip_prefix("http://")
        .unwrap()
        .split_once("/#")
        .unwrap();
    Ui {
        run,
        home,
        host: host.into(),
        secret: secret.into(),
    }
}

fn talk(mut to: impl Read + Write, head: &str, body: &str) -> (u16, String) {
    let size = body.len();
    write!(
        to,
        "{head}\r\nConnection: close\r\nContent-Length: {size}\r\n\r\n{body}"
    )
    .unwrap();
    let mut all = String::new();
    to.read_to_string(&mut all).unwrap();
    let (top, body) = all.split_once("\r\n\r\n").unwrap();
    let body = if top.to_lowercase().contains("transfer-encoding: chunked") {
        body.split("\r\n").skip(1).step_by(2).collect()
    } else {
        body.to_owned()
    };
    (top.split(' ').nth(1).unwrap().parse().unwrap(), body)
}

impl Ui {
    fn socket(&self) -> PathBuf {
        self.home.path().join(".doominator/ui.sock")
    }

    fn page(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nX-Doom: {}",
            self.host, self.secret
        );
        let (code, text) = talk(
            TcpStream::connect(&self.host).unwrap(),
            &head,
            &body.to_string(),
        );
        (code, serde_json::from_str(&text).unwrap())
    }

    fn session(&self, path: &str, body: &Value) -> Value {
        let head = format!("POST {path} HTTP/1.1\r\nHost: doom");
        let (code, text) = talk(
            UnixStream::connect(self.socket()).unwrap(),
            &head,
            &body.to_string(),
        );
        assert_eq!(code, 200);
        serde_json::from_str(&text).unwrap()
    }

    fn agents(&self) -> Value {
        self.page("GET", "/api/state?since=0", &json!({})).1["agents"].clone()
    }
}

#[test]
fn a_session_appears_takes_orders_and_leaves() {
    let ui = ui();
    ui.session(
        "/report",
        &json!({ "id": "a", "project": "shop", "status": "idle" }),
    );
    assert_eq!(ui.agents()[0]["project"], "shop");
    let sent = ui.page(
        "POST",
        "/api/send",
        &json!({ "id": "a", "text": " add a test " }),
    );
    assert_eq!(sent.0, 200);
    let got = ui.session("/orders", &json!({ "id": "a" }));
    assert_eq!(
        got["orders"],
        json!([{ "kind": "send", "text": "add a test" }])
    );
    ui.session("/bye", &json!({ "id": "a" }));
    assert_eq!(ui.agents(), json!([]));
    assert_eq!(ui.page("POST", "/api/stop", &json!({ "id": "a" })).0, 404);
}

#[test]
fn a_permission_is_answered_once_from_the_page() {
    let ui = ui();
    ui.session("/report", &json!({ "id": "a", "status": "busy" }));
    let ask = json!({ "id": "a", "ask": { "id": "t1", "tool": "Bash" } });
    std::thread::scope(|s| {
        let waiting = s.spawn(|| ui.session("/ask", &ask));
        while ui.agents()[0]["ask"].is_null() {}
        let yes = json!({ "id": "a", "ask": "t1", "allow": true });
        assert_eq!(ui.page("POST", "/api/answer", &yes).0, 200);
        assert_eq!(waiting.join().unwrap(), json!({ "allow": true }));
        assert_eq!(ui.page("POST", "/api/answer", &yes).0, 409);
    });
}

#[test]
fn answering_in_the_terminal_clears_it_from_the_page() {
    let ui = ui();
    let report = |status| ui.session("/report", &json!({ "id": "a", "status": status }));
    report("busy");
    std::thread::scope(|s| {
        let waiting = s.spawn(|| ui.session("/ask", &json!({ "id": "a", "ask": { "id": "t1" } })));
        while ui.agents()[0]["ask"].is_null() {}
        report("waiting");
        assert_eq!(ui.agents()[0]["ask"]["id"], "t1");
        report("busy");
        assert_eq!(waiting.join().unwrap(), json!({ "over": true }));
    });
    let again = ui.session(
        "/ask",
        &json!({ "id": "a", "again": true, "ask": { "id": "t1" } }),
    );
    assert_eq!(again, json!({ "over": true }));
}

#[test]
fn only_the_person_can_reach_it() {
    let ui = ui();
    let ask = |host: &str, secret: &str| {
        let head = format!("GET /api/state?since=0 HTTP/1.1\r\nHost: {host}\r\nX-Doom: {secret}");
        talk(TcpStream::connect(&ui.host).unwrap(), &head, "").0
    };
    ui.session("/report", &json!({ "id": "a", "status": "idle" }));
    assert_eq!(ask(&ui.host, &ui.secret), 200);
    assert_eq!(ask(&ui.host, ""), 403);
    assert_eq!(ask("evil.example", &ui.secret), 403);
    let mode = |path: PathBuf| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(ui.socket()), 0o600);
    assert_eq!(mode(ui.home.path().join(".doominator")), 0o700);
    assert_eq!(mode(ui.home.path().join(".doominator/ui.url")), 0o600);
}
