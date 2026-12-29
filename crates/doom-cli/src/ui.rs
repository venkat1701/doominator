//! The page that shows and directs all of one person's agents.
//!
//! Two doors, one shared state. The page comes in over TCP on this computer
//! and must carry a secret; Claude Code sessions come in over a socket file
//! only this person can open. Both wait on the same condition variable, so
//! news arrives at once and nothing polls quickly.

use crate::git::Error;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server};

const PAGE: &str = include_str!("ui.html");
const PORT: u16 = 4666;
/// Under the 30 seconds after which browsers and proxies lose patience.
const WAIT: Duration = Duration::from_secs(20);
/// A session asks for news at least every `WAIT`, so silence means it is gone.
const GONE: Duration = Duration::from_secs(50);
const MAX_BODY: u64 = 4 * 1024 * 1024;

#[derive(Default)]
struct Agent {
    report: Value,
    /// What the page asked this session to do, not yet collected.
    orders: Vec<Value>,
    ask: Option<Ask>,
    heard: Option<Instant>,
}

struct Ask {
    ask: Value,
    answer: Option<bool>,
    /// The session has said it is waiting, so "not waiting" means answered.
    is_shown: bool,
}

#[derive(Default)]
struct State {
    version: u64,
    agents: BTreeMap<String, Agent>,
}

#[derive(Default)]
struct Hub {
    state: Mutex<State>,
    changed: Condvar,
}

pub fn serve(no_open: bool) -> Result<ExitCode, Error> {
    let dir = home()?.join(".doominator");
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, PermissionsExt::from_mode(0o700))?;
    let (socket, saved) = (dir.join("ui.sock"), dir.join("ui.url"));
    if UnixStream::connect(&socket).is_ok() {
        let url = std::fs::read_to_string(&saved)?;
        println!("Already running: {url}");
        if !no_open {
            open(&url);
        }
        return Ok(ExitCode::SUCCESS);
    }
    // Left behind by a run that was killed.
    let _ = std::fs::remove_file(&socket);
    let sessions = Server::http_unix(&socket).map_err(refused)?;
    std::fs::set_permissions(&socket, PermissionsExt::from_mode(0o600))?;
    let page = Server::http(("127.0.0.1", PORT))
        .or_else(|_| Server::http(("127.0.0.1", 0)))
        .map_err(refused)?;
    let port = page.server_addr().to_ip().map_or(PORT, |a| a.port());
    let mut secret = [0; 24];
    getrandom::fill(&mut secret).map_err(|e| Error::Refused(e.to_string()))?;
    let secret = secret.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    });
    // After `#`, so the secret never travels in a request line or a log.
    let url = format!("http://127.0.0.1:{port}/#{secret}");
    std::fs::write(&saved, &url)?;
    std::fs::set_permissions(&saved, PermissionsExt::from_mode(0o600))?;
    println!("{url}\nOnly this computer can open it. Ctrl+C closes it; your agents carry on.");
    if !no_open {
        open(&url);
    }
    let hub = Arc::new(Hub::default());
    let other = Arc::clone(&hub);
    std::thread::spawn(move || {
        for request in sessions.incoming_requests() {
            let hub = Arc::clone(&other);
            std::thread::spawn(move || answer(request, |r| hub.session(r)));
        }
    });
    let guard = Arc::new(Guard { port, secret });
    for request in page.incoming_requests() {
        let (hub, guard) = (Arc::clone(&hub), Arc::clone(&guard));
        std::thread::spawn(move || {
            if request.url() == "/" && *request.method() == Method::Get && guard.is_local(&request)
            {
                let _ = request.respond(page_response());
            } else {
                answer(request, |r| {
                    if guard.is_local(r) && guard.knows(r) {
                        hub.page(r)
                    } else {
                        (
                            403,
                            json!({ "error": "open the address that `doom ui` printed" }),
                        )
                    }
                });
            }
        });
    }
    Ok(ExitCode::SUCCESS)
}

struct Guard {
    port: u16,
    secret: String,
}

impl Guard {
    /// Another site could point its own name at this computer; it would show
    /// here as a different host.
    fn is_local(&self, request: &Request) -> bool {
        let host = header(request, "Host");
        ["127.0.0.1", "localhost"]
            .iter()
            .any(|name| host == format!("{name}:{}", self.port))
    }

    fn knows(&self, request: &Request) -> bool {
        // Compared as hashes, so timing says nothing about the secret.
        blake3::hash(header(request, "X-Doom").as_bytes()) == blake3::hash(self.secret.as_bytes())
    }
}

type Reply = (u16, Value);

impl Hub {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn touch(&self, state: &mut State) {
        state.version += 1;
        self.changed.notify_all();
    }

    /// Wait until `ready` has something, or give up after `WAIT`.
    fn wait<T>(&self, mut ready: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        let until = Instant::now() + WAIT;
        let mut state = self.lock();
        loop {
            if let Some(found) = ready(&mut state) {
                return Some(found);
            }
            let left = until.checked_duration_since(Instant::now())?;
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// What a Claude Code session may ask.
    fn session(&self, request: &mut Request) -> Reply {
        let path = request.url().to_owned();
        let Some(body) = body(request) else {
            return (400, Value::Null);
        };
        let Some(id) = body["id"].as_str().map(str::to_owned) else {
            return (400, Value::Null);
        };
        match path.as_str() {
            "/report" => {
                let mut state = self.lock();
                let agent = state.agents.entry(id).or_default();
                let is_waiting = body["status"] == "waiting";
                if let Some(ask) = &mut agent.ask {
                    ask.is_shown |= is_waiting;
                    // Answered in the terminal instead.
                    if ask.is_shown && !is_waiting {
                        agent.ask = None;
                    }
                }
                agent.heard = Some(Instant::now());
                agent.report = body;
                self.touch(&mut state);
                (200, Value::Null)
            }
            "/orders" => {
                self.lock().agents.entry(id.clone()).or_default().heard = Some(Instant::now());
                let orders = self.wait(|state| {
                    let agent = state.agents.get_mut(&id)?;
                    (!agent.orders.is_empty()).then(|| std::mem::take(&mut agent.orders))
                });
                (200, json!({ "orders": orders.unwrap_or_default() }))
            }
            "/ask" => {
                let name = body["ask"]["id"].clone();
                {
                    let mut state = self.lock();
                    let agent = state.agents.entry(id.clone()).or_default();
                    // The session asks again while it waits for one answer.
                    let is_new = agent.ask.as_ref().is_none_or(|a| a.ask["id"] != name);
                    if is_new && body["again"] == true {
                        return (200, json!({ "over": true }));
                    }
                    if is_new {
                        agent.ask = Some(Ask {
                            ask: body["ask"].clone(),
                            answer: None,
                            is_shown: false,
                        });
                        self.touch(&mut state);
                    }
                }
                let found = self.wait(|state| {
                    let agent = state.agents.get_mut(&id)?;
                    match &agent.ask {
                        Some(ask) if ask.ask["id"] == name => {
                            let allow = ask.answer?;
                            agent.ask = None;
                            Some(json!({ "allow": allow }))
                        }
                        _ => Some(json!({ "over": true })),
                    }
                });
                (200, found.unwrap_or(json!({})))
            }
            "/bye" => {
                let mut state = self.lock();
                state.agents.remove(&id);
                self.touch(&mut state);
                (200, Value::Null)
            }
            _ => (404, Value::Null),
        }
    }

    /// What the page may ask.
    fn page(&self, request: &mut Request) -> Reply {
        let url = request.url().to_owned();
        if let Some(since) = url.strip_prefix("/api/state?since=") {
            let since: u64 = since.parse().unwrap_or(0);
            self.wait(|state| {
                let before = state.agents.len();
                state
                    .agents
                    .retain(|_, a| a.heard.is_some_and(|at| at.elapsed() < GONE));
                if state.agents.len() != before {
                    state.version += 1;
                }
                (since == 0 || state.version != since).then_some(())
            });
            let state = self.lock();
            let agents: Vec<Value> = state
                .agents
                .values()
                .filter(|agent| agent.report.is_object())
                .map(|agent| {
                    let mut shown = agent.report.clone();
                    shown["ask"] = agent
                        .ask
                        .as_ref()
                        .filter(|a| a.answer.is_none())
                        .map_or(Value::Null, |a| a.ask.clone());
                    shown
                })
                .collect();
            return (
                200,
                json!({ "version": state.version, "agents": agents, "start": start() }),
            );
        }
        let Some(body) = body(request) else {
            return (400, json!({ "error": "that request made no sense" }));
        };
        let mut state = self.lock();
        let Some(agent) = body["id"].as_str().and_then(|id| state.agents.get_mut(id)) else {
            return (404, json!({ "error": "that session has closed" }));
        };
        match url.as_str() {
            "/api/send" => {
                let text = body["text"].as_str().unwrap_or_default().trim();
                if text.is_empty() {
                    return (400, json!({ "error": "write something first" }));
                }
                agent.orders.push(json!({ "kind": "send", "text": text }));
            }
            "/api/doing" => {
                let mut order = json!({ "kind": "doing" });
                match (body["text"].as_str().map(str::trim), body["hide"].as_bool()) {
                    (Some(text), _) if !text.is_empty() => order["text"] = text.into(),
                    (_, Some(hide)) => order["hide"] = hide.into(),
                    _ => return (400, json!({ "error": "write something first" })),
                }
                agent.orders.push(order);
            }
            "/api/memory" => {
                let act = body["act"].as_str().unwrap_or_default();
                let what = body["what"].as_str().unwrap_or_default().trim();
                if !["remember", "agree", "decline", "forget"].contains(&act) || what.is_empty() {
                    return (400, json!({ "error": "write something first" }));
                }
                agent
                    .orders
                    .push(json!({ "kind": "memory", "act": act, "what": what }));
            }
            "/api/stop" => agent.orders.push(json!({ "kind": "stop" })),
            "/api/answer" => match (&mut agent.ask, body["allow"].as_bool()) {
                (Some(ask), Some(allow)) if ask.ask["id"] == body["ask"] => {
                    ask.answer = Some(allow);
                }
                _ => return (409, json!({ "error": "that was already answered" })),
            },
            _ => return (404, json!({ "error": "no such action" })),
        }
        self.touch(&mut state);
        (200, json!({}))
    }
}

fn answer(mut request: Request, reply: impl FnOnce(&mut Request) -> Reply) {
    let (code, value) = reply(&mut request);
    let response = Response::from_string(value.to_string())
        .with_status_code(code)
        .with_header(field("Content-Type", "application/json"))
        .with_header(field("Cache-Control", "no-store"));
    // The other side may have left while it waited.
    let _ = request.respond(response);
}

fn page_response() -> Response<std::io::Cursor<Vec<u8>>> {
    // Nothing from elsewhere can load, and nothing can be sent elsewhere.
    let policy = "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    Response::from_string(PAGE)
        .with_header(field("Content-Type", "text/html; charset=utf-8"))
        .with_header(field("Content-Security-Policy", policy))
        .with_header(field("Referrer-Policy", "no-referrer"))
        .with_header(field("Cache-Control", "no-store"))
}

fn body(request: &mut Request) -> Option<Value> {
    let mut text = String::new();
    let mut reader = request.as_reader().take(MAX_BODY);
    reader.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

fn header(request: &Request, name: &'static str) -> String {
    let found = request.headers().iter().find(|h| h.field.equiv(name));
    found.map_or(String::new(), |h| h.value.to_string())
}

fn field(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("fixed headers are valid")
}

fn refused(error: impl std::fmt::Display) -> Error {
    Error::Refused(format!("could not start the page: {error}"))
}

/// The command that opens Claude Code with this plugin.
fn start() -> String {
    let plugin = std::env::current_exe().ok().and_then(|exe| {
        let dir = exe.parent()?.parent()?;
        dir.join(".claude-plugin").is_dir().then(|| dir.to_owned())
    });
    plugin.map_or("claude".into(), |dir| {
        format!("claude --plugin-dir '{}'", dir.display())
    })
}

fn home() -> Result<PathBuf, Error> {
    let home = std::env::var_os("HOME").filter(|home| Path::new(home).is_absolute());
    home.map(PathBuf::from)
        .ok_or_else(|| Error::Refused("HOME is not set".into()))
}

fn open(url: &str) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = Command::new(program)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
