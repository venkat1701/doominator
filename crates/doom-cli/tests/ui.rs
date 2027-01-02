//! Runs `doom ui` and talks to both of its doors.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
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

/// Socket paths have a short limit, and macOS's own temp paths are long.
fn short() -> std::path::PathBuf {
    if cfg!(unix) {
        "/tmp".into()
    } else {
        std::env::temp_dir()
    }
}

fn ui() -> Ui {
    ui_in(None)
}

fn ui_in(home: Option<TempDir>) -> Ui {
    let home = home.unwrap_or_else(|| {
        tempfile::Builder::new()
            .prefix("d")
            .tempdir_in(short())
            .unwrap()
    });
    let old = std::env::var_os("PATH").unwrap();
    let path = [home.path().join("bin")]
        .into_iter()
        .chain(std::env::split_paths(&old));
    let mut run = Command::new(env!("CARGO_BIN_EXE_doom"))
        .args(["ui", "--no-open"])
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("PATH", std::env::join_paths(path).unwrap())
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

    /// The way in for a session where there are no socket files.
    fn session(&self, path: &str, body: &Value) -> Value {
        let (code, answer) = self.page("POST", path, body);
        assert_eq!(code, 200, "{path}");
        answer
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
fn a_session_that_leaves_is_not_kept_waiting() {
    let ui = ui();
    ui.session("/report", &json!({ "id": "a", "status": "idle" }));
    let began = std::time::Instant::now();
    std::thread::scope(|all| {
        let orders = all.spawn(|| ui.session("/orders", &json!({ "id": "a" })));
        std::thread::sleep(std::time::Duration::from_millis(300));
        ui.session("/bye", &json!({ "id": "a" }));
        assert_eq!(orders.join().unwrap()["orders"], json!([]));
    });
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
}

#[test]
fn the_day_is_still_there_when_the_page_opens_again() {
    let mut first = ui();
    first.session(
        "/report",
        &json!({ "id": "a", "project": "shop", "status": "busy" }),
    );
    let home = std::mem::replace(&mut first.home, tempfile::tempdir().unwrap());
    drop(first);
    let again = ui_in(Some(home));
    let day = again.page("GET", "/api/state?since=0", &json!({})).1["day"].clone();
    let steps: Vec<_> = day.as_object().unwrap().values().collect();
    assert_eq!(steps, [&json!({ "a": 1 })]);
}

/// The page works offline, and tells nobody else that it was opened.
#[test]
fn the_fonts_come_from_this_computer() {
    let ui = ui();
    let get = |path: &str, host: &str| {
        let mut to = TcpStream::connect(&ui.host).unwrap();
        write!(
            to,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut all = Vec::new();
        to.read_to_end(&mut all).unwrap();
        all
    };
    let page = String::from_utf8(get("/", &ui.host)).unwrap();
    assert!(page.contains("font-src 'self'"));
    assert!(!page.contains("fonts.g"));
    for font in ["/doto.woff2", "/onest.woff2"] {
        assert!(page.contains(&format!("url({font})")), "{font}");
        let file = get(font, &ui.host);
        assert!(file.starts_with(b"HTTP/1.1 200"), "{font}");
        assert!(file.windows(4).any(|w| w == b"wOF2"), "{font}");
        assert!(!get(font, "elsewhere.example").starts_with(b"HTTP/1.1 200"));
    }
}

/// Its old address may belong to another program by now.
#[test]
fn another_program_at_its_old_address_does_not_stop_it() {
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let host = other.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for to in other.incoming() {
            let mut to = to.unwrap();
            let _ = to.read(&mut [0; 1024]);
            let _ = to.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let home = tempfile::Builder::new().prefix("d").tempdir_in(short());
    let home = home.unwrap();
    std::fs::create_dir(home.path().join(".doominator")).unwrap();
    let left = format!("http://{host}/#old");
    std::fs::write(home.path().join(".doominator/ui.url"), left).unwrap();
    // A socket file with nobody we know behind it, where there are such files.
    #[cfg(unix)]
    let _other = std::os::unix::net::UnixListener::bind(home.path().join(".doominator/ui.sock"));
    let ui = ui_in(Some(home));
    assert_ne!(ui.host, host);
    assert_eq!(ui.agents(), json!([]));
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
    // A session may not come in this way without the secret either.
    let head = format!("POST /report HTTP/1.1\r\nHost: {}", ui.host);
    let to = TcpStream::connect(&ui.host).unwrap();
    assert_eq!(talk(to, &head, r#"{"id":"b"}"#).0, 403);
}

#[cfg(unix)]
#[test]
fn where_there_are_socket_files_only_this_person_can_open_it() {
    use std::os::unix::{fs::PermissionsExt, net::UnixStream};
    let ui = ui();
    let at = |name: &str| ui.home.path().join(".doominator").join(name);
    let mode = |name: &str| at(name).metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (mode("ui.sock"), mode(""), mode("ui.url")),
        (0o600, 0o700, 0o600)
    );
    let to = UnixStream::connect(at("ui.sock")).unwrap();
    let head = "POST /report HTTP/1.1\r\nHost: doom";
    assert_eq!(talk(to, head, r#"{"id":"a","project":"shop"}"#).0, 200);
    assert_eq!(ui.agents()[0]["project"], "shop");
}

/// Stands in for Claude Code: notes where it was run and what it was asked.
fn fake_claude(home: &Path) {
    std::fs::create_dir_all(home.join("bin")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = "#!/bin/sh\nprintf '%s|' \"$PWD\" \"$@\" >> \"$HOME/asked\"\necho 'backgrounded · 5eb7ccb1'\n";
        std::fs::write(home.join("bin/claude"), fake).unwrap();
        std::fs::set_permissions(home.join("bin/claude"), PermissionsExt::from_mode(0o700))
            .unwrap();
    }
    #[cfg(windows)]
    {
        let fake = "@echo off\r\n<nul set /p=%CD%^|>> \"%USERPROFILE%\\asked\"\r\n:next\r\nif \"%~1\"==\"\" goto done\r\n<nul set /p=\"%~1|\">> \"%USERPROFILE%\\asked\"\r\nshift\r\ngoto next\r\n:done\r\necho backgrounded 5eb7ccb1\r\n";
        std::fs::write(home.join("bin/claude.cmd"), fake).unwrap();
    }
}

#[test]
fn an_agent_starts_from_the_page_only_in_a_trusted_folder() {
    let ui = ui();
    let at = |name: &str| ui.home.path().join(name);
    let (trusted, other) = (at("shop"), at("other"));
    for dir in [&trusted, &other] {
        std::fs::create_dir(dir).unwrap();
    }
    fake_claude(ui.home.path());
    let known = json!({ "projects": {
        trusted.to_str().unwrap(): { "hasTrustDialogAccepted": true },
        other.to_str().unwrap(): { "hasTrustDialogAccepted": false },
    } });
    std::fs::write(at(".claude.json"), known.to_string()).unwrap();
    let (_, listed) = ui.page("POST", "/api/projects", &json!({}));
    assert!(
        listed.to_string().contains("shop") && !listed.to_string().contains("other"),
        "{listed}"
    );

    let start = |path: &std::path::Path, task: &str| {
        ui.page("POST", "/api/start", &json!({ "path": path, "task": task }))
    };
    assert_eq!(start(&other, "add a test").0, 400);
    assert_eq!(start(&trusted, "  ").0, 400);
    assert!(!at("asked").exists());
    let (code, said) = start(&trusted, "--model x; add a test");
    assert_eq!(
        (code, said.to_string().contains("5eb7ccb1")),
        (200, true),
        "{said}"
    );
    let asked = std::fs::read_to_string(at("asked")).unwrap();
    assert!(
        asked.ends_with("shop|--bg|--|--model x; add a test|"),
        "{asked}"
    );

    // Only what was started here can be ended here.
    for id in ["5eb7ccb1-a15b", "a"] {
        ui.session("/report", &json!({ "id": id, "status": "idle" }));
    }
    assert_eq!(ui.page("POST", "/api/close", &json!({ "id": "a" })).0, 400);
    assert_eq!(
        ui.page("POST", "/api/close", &json!({ "id": "5eb7ccb1-a15b" }))
            .0,
        200
    );
    assert_eq!(ui.agents().as_array().unwrap().len(), 1);
    assert!(
        std::fs::read_to_string(at("asked"))
            .unwrap()
            .ends_with("stop|5eb7ccb1|")
    );
}

#[test]
fn private_notes_are_kept_from_the_page() {
    let ui = ui();
    ui.session("/report", &json!({ "id": "a", "status": "idle" }));
    let own =
        |act: &str, what: &str| ui.page("POST", "/api/own", &json!({ "act": act, "what": what }));
    assert_eq!(own("note", "Explain things simply").0, 200);
    let (_, state) = ui.page("GET", "/api/state?since=0", &json!({}));
    assert!(
        state.to_string().contains("Explain things simply"),
        "{state}"
    );
    // Open sessions are told to look again.
    let got = ui.session("/orders", &json!({ "id": "a" }));
    assert_eq!(got["orders"][0]["kind"], "refresh");
    let (code, said) = own("remember", "Dates are in UTC");
    assert_eq!(
        (code, said.to_string().contains("connect first")),
        (400, true),
        "{said}"
    );
}

#[test]
fn setup_adds_the_plugin_to_claude_code_and_takes_it_out() {
    let home = tempfile::tempdir().unwrap();
    let app = home.path().join("app");
    let bin = app.join("plugin/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let doom = bin.join(if cfg!(windows) { "doom.exe" } else { "doom" });
    std::fs::copy(env!("CARGO_BIN_EXE_doom"), &doom).unwrap();
    let run = |args: &[&str]| {
        let old = std::env::var_os("PATH").unwrap();
        let path = [home.path().join("bin")]
            .into_iter()
            .chain(std::env::split_paths(&old));
        let out = Command::new(&doom)
            .args(args)
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("PATH", std::env::join_paths(path).unwrap())
            .output()
            .unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        (out.status.success(), text)
    };
    fake_claude(home.path());
    let (ok, said) = run(&["setup"]);
    assert!(!ok && said.contains("installer"), "{said}");
    for dir in ["plugin/.claude-plugin", ".claude-plugin"] {
        std::fs::create_dir(app.join(dir)).unwrap();
    }
    std::fs::write(app.join(".claude-plugin/marketplace.json"), "{}").unwrap();
    let (ok, said) = run(&["setup"]);
    assert!(ok, "{said}");
    let asked = || std::fs::read_to_string(home.path().join("asked")).unwrap();
    assert!(asked().contains("plugin|marketplace|add|"), "{}", asked());
    assert!(
        asked().contains("plugin|install|doom@doominator|"),
        "{}",
        asked()
    );
    assert!(run(&["setup", "--remove"]).0);
    assert!(
        asked().contains("plugin|marketplace|remove|doominator|"),
        "{}",
        asked()
    );
}

#[test]
fn the_day_keeps_when_an_agent_worked_and_when_it_waited() {
    let ui = ui();
    let report = |id: &str, status| ui.session("/report", &json!({ "id": id, "status": status }));
    // The strongest thing seen in each ten minutes, for one agent.
    let seen = |id: &str| {
        let (_, state) = ui.page("GET", "/api/state?since=0", &Value::Null);
        let day = state["day"].as_object().expect("a day").clone();
        day.values().filter_map(|step| step[id].as_u64()).max()
    };
    report("a", "idle");
    assert_eq!(seen("a"), None);
    report("a", "busy");
    report("b", "busy");
    assert_eq!(seen("a"), Some(1));
    report("a", "waiting");
    report("a", "idle");
    assert_eq!((seen("a"), seen("b")), (Some(2), Some(1)));
}

/// A project whose main moved on in the same line as the work in it.
fn behind_main(home: &Path) -> std::path::PathBuf {
    let dir = home.join("shop");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |text: &str| std::fs::write(dir.join("cart.py"), text).unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&dir)
            .status();
        assert!(done.unwrap().success());
    };
    git(&["init", "-q", "-b", "main"]);
    write("def total(items):\n    return sum(items)\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "start"]);
    git(&["switch", "-qc", "tax"]);
    write("def total(items, tax=0):\n    return sum(items) + tax\n");
    git(&["commit", "-qam", "tax"]);
    git(&["update-ref", "refs/remotes/origin/main", "tax"]);
    git(&["switch", "-q", "main"]);
    write("def total(items, off=0):\n    return sum(items) - off\n");
    // Windows writes the whole path in a way that few programs take.
    let whole = dir.canonicalize().unwrap();
    let plain = whole.to_str().unwrap().trim_start_matches(r"\\?\");
    plain.into()
}

#[test]
fn work_is_fitted_and_used_from_the_page() {
    let ui = ui();
    let dir = behind_main(ui.home.path());
    let bin = ui.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let both = "def total(items, tax=0, off=0):\n    return sum(items) + tax - off\n";
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\nprintf '{}' > cart.py\nprintf '{{\"type\":\"result\",\"result\":\"Both work.\"}}\\n'\n",
        both.replace('\n', "\\n")
    );
    std::fs::write(bin.join("claude"), script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let all = PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(bin.join("claude"), all).unwrap();
    }
    #[cfg(windows)]
    std::fs::write(bin.join("claude.cmd"), "@sh \"%~dp0claude\" %*\r\n").unwrap();

    let ask = |body: Value| ui.page("POST", "/api/fit", &body);
    let fits = || ui.page("GET", "/api/state?since=0", &json!({})).1["fits"].clone();
    // Only in a project that is open.
    assert_eq!(ask(json!({ "act": "start", "path": dir })).0, 400);
    ui.session(
        "/report",
        &json!({ "id": "a", "status": "idle", "path": dir }),
    );
    assert_eq!(ask(json!({ "act": "tests", "id": "x" })).0, 400);
    assert_eq!(
        ask(json!({ "act": "start", "path": dir })),
        (200, json!({}))
    );
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while fits()[0]["stage"] != "ready" {
        assert!(std::time::Instant::now() < until, "{}", fits());
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let one = fits()[0].clone();
    assert_eq!(
        (&one["said"], &one["tests"]),
        (&json!("Both work."), &Value::Null)
    );
    assert_eq!(one["session"], Value::Null);
    // Git for Windows may write files with its own line endings.
    let cart = || {
        let text = std::fs::read_to_string(dir.join("cart.py")).unwrap();
        text.replace("\r\n", "\n")
    };
    assert_ne!(cart(), both);
    assert_eq!(ask(json!({ "act": "use", "id": one["id"] })).0, 200);
    assert_eq!(cart(), both);
    assert_eq!(fits()[0]["stage"], "used");
    assert_eq!(ask(json!({ "act": "undo", "id": one["id"] })).0, 200);
    assert_ne!(cart(), both);
}
