//! The page that shows and directs all of one person's agents.
//!
//! Two doors, one shared state. The page comes in over TCP on this computer
//! and must carry a secret; Claude Code sessions come in over a socket file
//! only this person can open. Windows has no such files here, so there they
//! come in like the page, with the secret from a file. Both wait on the same condition variable, so
//! news arrives at once and nothing polls quickly.

use crate::git::Error;
use crate::{cache, fit, launch, own, system};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Request, Response, Server};

const PAGE: &str = include_str!("ui.html");
const FONTS: [(&str, &[u8]); 2] = [
    ("/doto.woff2", include_bytes!("fonts/doto.woff2")),
    ("/onest.woff2", include_bytes!("fonts/onest.woff2")),
];
const PORT: u16 = 4666;
/// Under the 30 seconds after which browsers and proxies lose patience.
const WAIT: Duration = Duration::from_secs(20);
/// A session asks for news at least every `WAIT`, so silence means it is gone.
const GONE: Duration = Duration::from_secs(50);
/// How old the page's copy of this person's own memory may get.
const OWN_EVERY: Duration = Duration::from_secs(5);
/// The page draws the last twelve hours, one column for every ten minutes.
const STEP: u64 = 600;
const STEPS: u64 = 72;
/// How soon a step of a joining shows on the page.
const LOOK_EVERY: Duration = Duration::from_millis(800);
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

type Day = BTreeMap<u64, BTreeMap<String, u8>>;

#[derive(Default)]
struct State {
    version: u64,
    /// Notes and decisions that are not about one project.
    own: Value,
    own_at: Option<Instant>,
    /// Work being joined on this computer, in every project.
    fits: Value,
    agents: BTreeMap<String, Agent>,
    /// For each ten minutes, who worked (1) and who waited for the person (2).
    day: Day,
    /// Where the day is kept, so that opening the page again still shows it.
    kept: Option<PathBuf>,
}

impl State {
    /// Add what the agents are doing now to the day. True if that is news.
    fn note(&mut self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() / STEP);
        self.day.retain(|step, _| step + STEPS > now);
        let mut is_new = false;
        for (id, agent) in &self.agents {
            let is_here = agent.heard.is_some_and(|at| at.elapsed() < GONE);
            let is_asking = agent.ask.as_ref().is_some_and(|a| a.answer.is_none());
            let level = match agent.report["status"].as_str() {
                _ if !is_here => continue,
                _ if is_asking => 2,
                Some("waiting") => 2,
                Some("busy") => 1,
                _ => continue,
            };
            let seen = self
                .day
                .entry(now)
                .or_default()
                .entry(id.clone())
                .or_default();
            if *seen < level {
                *seen = level;
                is_new = true;
            }
        }
        if is_new && let Some(path) = &self.kept {
            let day = serde_json::to_vec(&self.day).expect("plain data always encodes");
            // Losing this costs a few dots, so a full disk stops nothing.
            let _ = cache::save(path, &day);
        }
        is_new
    }
}

#[derive(Default)]
struct Hub {
    state: Mutex<State>,
    changed: Condvar,
}

pub fn serve(no_open: bool) -> Result<ExitCode, Error> {
    let dir = own::folder()?;
    let saved = dir.join("ui.url");
    if let Some(url) = running(&dir) {
        println!("Already running: {url}");
        if !no_open {
            system::open(&url);
        }
        return Ok(ExitCode::SUCCESS);
    }
    let hub = Arc::new(Hub::default());
    {
        let path = dir.join("day.json");
        let mut state = hub.lock();
        state.day = std::fs::read(&path)
            .ok()
            .and_then(|day| serde_json::from_slice(&day).ok())
            .unwrap_or_default();
        state.kept = Some(path);
    }
    {
        // They run on their own, so what they write is all there is to see.
        let hub = Arc::clone(&hub);
        std::thread::spawn(move || {
            loop {
                let now = fit::shown();
                let mut state = hub.lock();
                if state.fits != now {
                    state.fits = now;
                    hub.touch(&mut state);
                }
                drop(state);
                std::thread::sleep(LOOK_EVERY);
            }
        });
    }
    #[cfg(unix)]
    listen(&dir.join("ui.sock"), &hub)?;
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
    system::only_mine(&saved)?;
    println!("{url}\nOnly this computer can open it. Ctrl+C closes it; your agents carry on.");
    if !no_open {
        system::open(&url);
    }
    let guard = Arc::new(Guard { port, secret });
    for request in page.incoming_requests() {
        let (hub, guard) = (Arc::clone(&hub), Arc::clone(&guard));
        std::thread::spawn(move || {
            if request.url() == "/" && *request.method() == Method::Get && guard.is_local(&request)
            {
                let _ = request.respond(page_response());
            } else if let Some((_, font)) = FONTS.iter().find(|(path, _)| request.url() == *path)
                && guard.is_local(&request)
            {
                let font = Response::from_data(*font)
                    .with_header(field("Content-Type", "font/woff2"))
                    .with_header(field("Cache-Control", "max-age=86400"));
                let _ = request.respond(font);
            } else {
                answer(request, |r| {
                    if guard.is_local(r) && guard.knows(r) {
                        if r.url().starts_with("/api/") {
                            Hub::page(&hub, r)
                        } else {
                            hub.session(r)
                        }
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

/// The address of a page that is already open.
fn running(dir: &std::path::Path) -> Option<String> {
    let url = std::fs::read_to_string(dir.join("ui.url")).ok()?;
    #[cfg(unix)]
    std::os::unix::net::UnixStream::connect(dir.join("ui.sock")).ok()?;
    // Another program may have that address by now. Only ours knows the secret.
    let (host, secret) = url.trim().strip_prefix("http://")?.split_once("/#")?;
    let mut page = std::net::TcpStream::connect(host).ok()?;
    page.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let ask = format!(
        "GET /api/state?since={} HTTP/1.1\r\nHost: {host}\r\nX-Doom: {secret}\r\nConnection: close\r\n\r\n",
        u64::MAX
    );
    page.write_all(ask.as_bytes()).ok()?;
    let mut said = [0; 12];
    page.read_exact(&mut said).ok()?;
    (&said == b"HTTP/1.1 200").then_some(url)
}

/// Let sessions in through a socket file.
#[cfg(unix)]
fn listen(socket: &std::path::Path, hub: &Arc<Hub>) -> Result<(), Error> {
    // Left behind by a run that was killed.
    let _ = std::fs::remove_file(socket);
    let sessions = Server::http_unix(socket).map_err(refused)?;
    system::only_mine(socket)?;
    let hub = Arc::clone(hub);
    std::thread::spawn(move || {
        for request in sessions.incoming_requests() {
            let hub = Arc::clone(&hub);
            std::thread::spawn(move || answer(request, |r| hub.session(r)));
        }
    });
    Ok(())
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
        state.note();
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
                {
                    let mut state = self.lock();
                    state.agents.entry(id.clone()).or_default().heard = Some(Instant::now());
                    // A long turn may report nothing for a while, but it is still work.
                    if state.note() {
                        self.touch(&mut state);
                    }
                }
                let orders = self.wait(|state| match state.agents.get_mut(&id) {
                    Some(agent) => {
                        (!agent.orders.is_empty()).then(|| std::mem::take(&mut agent.orders))
                    }
                    // It said goodbye, and cannot close while this is open.
                    None => Some(Vec::new()),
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
                    let Some(agent) = state.agents.get_mut(&id) else {
                        return Some(json!({ "over": true }));
                    };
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

    /// Read this person's own memory again, and tell the page if it changed.
    fn look(&self, is_local: bool) {
        let now = own::list(is_local).ok();
        let now = now.and_then(|text| serde_json::from_str(&text).ok());
        let mut state = self.lock();
        if let Some(now) = now
            && state.own != now
        {
            state.own = now;
            self.touch(&mut state);
        }
    }

    /// Start, use or drop a joining. In a program of its own, since it works
    /// in the project's folder.
    fn fit(&self, body: &Value) -> Result<Value, Error> {
        let word = |name: &str| body[name].as_str().unwrap_or_default().trim().to_owned();
        let act = word("act");
        let option = body["option"].as_u64().unwrap_or_default().to_string();
        let mut args = vec!["fit".to_owned(), act.clone()];
        let mut place = None;
        match act.as_str() {
            "start" | "allow" | "go" => {
                let path = word("path");
                let is_open = self.lock().agents.values().any(|agent| {
                    ["root", "path"]
                        .iter()
                        .any(|key| agent.report[key] == *path)
                });
                if !is_open {
                    return Err(Error::Refused("open Claude in that project first".into()));
                }
                for name in ["with", "at"].iter().filter(|_| act == "start") {
                    if !word(name).is_empty() {
                        args.push(format!("--{name}={}", word(name)));
                    }
                }
                if act == "start" && body["not_there"] == true {
                    args.push("--not-there".into());
                }
                if act == "go" {
                    args.extend(["--".into(), word("todo")]);
                }
                place = Some(path);
            }
            "use" | "undo" | "discard" | "stop" => args.extend(["--".into(), word("id")]),
            "choose" => args.extend(["--".into(), word("id"), option]),
            _ => return Err(Error::Refused("no such action".into())),
        }
        let mut doom = Command::new(std::env::current_exe()?);
        doom.args(args).stdin(Stdio::null());
        if let Some(place) = place {
            doom.current_dir(place);
        }
        let done = doom.output()?;
        if !done.status.success() {
            let why = String::from_utf8_lossy(&done.stderr);
            let why = why.trim().trim_start_matches("doom: ");
            return Err(Error::Refused(why.to_owned()));
        }
        let now = fit::shown();
        let mut state = self.lock();
        state.fits = now;
        // What fits and what doesn't may have changed with it.
        for agent in state.agents.values_mut() {
            agent.orders.push(json!({ "kind": "sync" }));
        }
        self.touch(&mut state);
        Ok(json!({}))
    }

    /// What the page asks of this computer, and of no one session.
    fn own(&self, url: &str, body: &Value) -> Option<Reply> {
        let word = |name: &str| body[name].as_str().unwrap_or_default().trim();
        let done = match url {
            "/api/projects" => return Some((200, json!({ "projects": launch::projects() }))),
            "/api/start" if word("task").is_empty() => {
                Err(Error::Refused("say what it should do".into()))
            }
            "/api/start" => {
                let id = launch::start(plugin().as_deref(), word("path"), word("task"));
                id.map(|id| json!({ "id": id }))
            }
            "/api/fit" => self.fit(body),
            "/api/close" => launch::stop(word("id")).map(|()| {
                let mut state = self.lock();
                state.agents.remove(word("id"));
                self.touch(&mut state);
                json!({})
            }),
            "/api/own" => {
                let what = word("what");
                let said = match word("act") {
                    "note" => own::note(what, &own::Keep::default()),
                    "remember" => own::remember(what, &[], true),
                    "agree" => own::decide(what, true),
                    "decline" => own::decide(what, false),
                    "forget" => own::forget(what),
                    "connect" => own::connect(what, None),
                    "disconnect" => own::disconnect(),
                    _ => return Some((404, json!({ "error": "no such action" }))),
                };
                self.look(true);
                let mut state = self.lock();
                for agent in state.agents.values_mut() {
                    agent.orders.push(json!({ "kind": "refresh" }));
                }
                self.touch(&mut state);
                said.map(|_| json!({}))
            }
            _ => return None,
        };
        Some(done.map_or_else(
            |error| (400, json!({ "error": error.to_string() })),
            |found| (200, found),
        ))
    }

    /// What the page may ask.
    fn page(hub: &Arc<Self>, request: &mut Request) -> Reply {
        let this = &**hub;
        let url = request.url().to_owned();
        if let Some(since) = url.strip_prefix("/api/state?since=") {
            let since: u64 = since.parse().unwrap_or(0);
            let is_old = {
                let mut state = this.lock();
                let is_old = state.own_at.is_none_or(|at| at.elapsed() > OWN_EVERY);
                if is_old {
                    state.own_at = Some(Instant::now());
                }
                is_old
            };
            if is_old {
                // It may use the network, and the page should not wait for that.
                let hub = Arc::clone(hub);
                std::thread::spawn(move || hub.look(false));
            }
            let started = launch::started();
            this.wait(|state| {
                let before = state.agents.len();
                state
                    .agents
                    .retain(|_, a| a.heard.is_some_and(|at| at.elapsed() < GONE));
                if state.agents.len() != before {
                    state.version += 1;
                }
                (since == 0 || state.version != since).then_some(())
            });
            let state = this.lock();
            let agents: Vec<Value> = state
                .agents
                .values()
                .filter(|agent| agent.report.is_object())
                .map(|agent| {
                    let mut shown = agent.report.clone();
                    let id = agent.report["id"].as_str().unwrap_or_default();
                    shown["started"] = started.iter().any(|one| id.starts_with(one)).into();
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
                json!({ "version": state.version, "agents": agents, "own": state.own, "fits": state.fits, "day": state.day, "start": start() }),
            );
        }
        let Some(body) = body(request) else {
            return (400, json!({ "error": "that request made no sense" }));
        };
        if let Some(reply) = this.own(&url, &body) {
            return reply;
        }
        let mut state = this.lock();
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
            // Something for the person at a teammate's computer to decide.
            "/api/tell" => {
                let (to, text) = (&body["to"], &body["text"]);
                if [to, text]
                    .map(|one| one.as_str().unwrap_or_default().trim())
                    .contains(&"")
                {
                    return (400, json!({ "error": "write something first" }));
                }
                agent
                    .orders
                    .push(json!({ "kind": "tell", "to": to, "text": text }));
            }
            "/api/memory" => {
                let act = body["act"].as_str().unwrap_or_default();
                let what = body["what"].as_str().unwrap_or_default().trim();
                if ![
                    "remember", "agree", "decline", "forget", "approve", "remove",
                ]
                .contains(&act)
                    || what.is_empty()
                {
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
        this.touch(&mut state);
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
    let policy = "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; font-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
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

/// The plugin this program came with, also when it was started by a link.
pub fn plugin() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let real = if cfg!(unix) {
        exe.canonicalize().ok()
    } else {
        None
    };
    let exe = real.unwrap_or(exe);
    let dir = exe.parent()?.parent()?;
    dir.join(".claude-plugin").is_dir().then(|| dir.to_owned())
}

/// The command that opens Claude Code with this plugin.
fn start() -> String {
    plugin().map_or("claude".into(), |dir| {
        format!("claude --plugin-dir '{}'", dir.display())
    })
}
