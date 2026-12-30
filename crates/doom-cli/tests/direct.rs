//! People on different computers, linked without a Git remote. They meet at a
//! relay that runs here, so nothing leaves this computer.

use iroh_relay::server::{RelayConfig, Server, ServerConfig};
use serde_json::Value;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const CODE: &str =
    "def total(items):\n    return sum(items)\n\n\n\n\ndef sign_in(user):\n    return user\n";

fn run(dir: &Path, program: &str, args: &[&str]) -> (bool, String) {
    let out = Command::new(program).args(args).current_dir(dir).output();
    let out = out.unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(text).unwrap())
}

fn doom(dir: &Path, args: &[&str]) -> String {
    let (ok, text) = run(dir, env!("CARGO_BIN_EXE_doom"), args);
    assert!(ok, "{args:?}: {text}");
    text
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (ok, text) = run(dir, env!("CARGO_BIN_EXE_doom"), args);
    assert!(!ok, "{args:?}: {text}");
    text
}

fn git(dir: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let (ok, text) = run(dir, "git", &[&who, args].concat());
    assert!(ok, "{args:?}: {text}");
    text
}

fn sync(dir: &Path) -> Value {
    serde_json::from_str(&doom(dir, &["sync", "--json"])).unwrap()
}

fn people(found: &Value) -> Vec<&str> {
    let people = found["people"].as_array().unwrap();
    people.iter().map(|p| p["who"].as_str().unwrap()).collect()
}

/// Look again, as the plugin does, until it is so.
fn until(dir: &Path, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let found = sync(dir);
        if is_so(&found) {
            return found;
        }
        let status = std::fs::read_to_string(dir.join(".git/doom/status"));
        assert!(
            started.elapsed() < Duration::from_secs(45),
            "waited for {what}: {found}\n{status:?}"
        );
        std::thread::sleep(Duration::from_millis(300));
    }
}

struct Place {
    all: TempDir,
    relay: String,
    _server: Server,
    _runtime: tokio::runtime::Runtime,
}

impl Place {
    fn new() -> Self {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut config = ServerConfig::default();
        config.relay = Some(RelayConfig::new((Ipv4Addr::LOCALHOST, 0)));
        let server = runtime.block_on(Server::spawn(config)).unwrap();
        let all = tempfile::tempdir().unwrap();
        let start = all.path().join("start");
        std::fs::create_dir(&start).unwrap();
        git(&start, &["init", "-q", "-b", "main"]);
        std::fs::write(start.join("shop.py"), CODE).unwrap();
        git(&start, &["add", "."]);
        git(&start, &["commit", "-qm", "start"]);
        Self {
            all,
            relay: format!("http://{}", server.http_addr().unwrap()),
            _server: server,
            _runtime: runtime,
        }
    }

    fn copy(&self, name: &str) -> PathBuf {
        git(self.all.path(), &["clone", "-q", "start", name]);
        self.all.path().join(name)
    }

    /// Start a team, and give the link.
    fn host(&self, name: &str) -> (PathBuf, String) {
        let dir = self.copy(name);
        let said = doom(&dir, &["invite", "--name", name, "--relay", &self.relay]);
        let link = said.split_whitespace().find(|w| w.starts_with("doom1-"));
        (dir, link.unwrap().to_owned())
    }

    fn join(&self, name: &str, host: &Path, link: &str) -> PathBuf {
        let dir = self.copy(name);
        let said = doom(&dir, &["join", link, "--name", name]);
        assert!(said.contains("doom approve"), "{said}");
        doom(host, &["approve", name]);
        dir
    }
}

fn write(dir: &Path, text: &str) {
    std::fs::write(dir.join("shop.py"), text).unwrap();
}

#[test]
fn two_people_settle_a_clash_with_no_remote_between_them() {
    let place = Place::new();
    let (maya, link) = place.host("Maya");
    let arjun = place.copy("Arjun");
    write(&arjun, &CODE.replace("sum(items)", "sum(items) + 1"));
    let said = doom(&arjun, &["join", &link, "--name", "Arjun"]);
    let code = said.split("Your code is ").nth(1).unwrap();
    let code = code.split(". ").next().unwrap();

    // Before Maya says yes, neither side has anything from the other.
    let asked = until(&maya, "Arjun to ask", |found| {
        found["direct"]["asking"][0]["who"] == "Arjun"
    });
    assert_eq!(asked["direct"]["asking"][0]["code"], code);
    assert!(people(&asked).is_empty() && people(&sync(&arjun)).is_empty());
    let kept = git(&maya, &["for-each-ref", "refs/doom-team/work"]);
    assert_eq!(kept, "");
    refused(&maya, &["approve", "Someone"]);
    doom(&maya, &["approve", code]);

    write(&maya, &CODE.replace("sum(items)", "sum(items) * 2"));
    let is_clash = |found: &Value| found["people"][0]["state"] == "clash";
    let first = until(&maya, "Arjun's change", is_clash);
    until(&arjun, "Maya's change", is_clash);
    assert_eq!(first["direct"]["asking"], serde_json::json!([]));
    assert_eq!(first["fresh"], true);

    // One of them leads, and the plan and the yes arrive by themselves.
    let leads = |dir: &Path| sync(dir)["todo"][0]["kind"] == "propose";
    let (one, other, to) = if leads(&maya) {
        (&maya, &arjun, ["Arjun", "Maya"])
    } else {
        (&arjun, &maya, ["Maya", "Arjun"])
    };
    let plan = ["say", "propose", "--i-write", "--text", "Both", "--to"];
    doom(one, &[&plan[..], &to[..1]].concat());
    until(other, "the plan", |found| {
        found["todo"][0]["kind"] == "answer"
    });
    doom(other, &["say", "accept", "--text", "Yes", "--to", to[1]]);
    until(one, "the yes", |found| {
        found["people"][0]["state"] == "agreed"
    });

    // Nothing went to the place the project was cloned from.
    let start = place.all.path().join("start");
    assert_eq!(git(&start, &["for-each-ref", "refs/doom"]), "");

    doom(&arjun, &["leave"]);
    until(&maya, "Arjun to be gone", |found| people(found).is_empty());
}

#[test]
fn a_teammate_passes_on_work_and_a_removed_one_gets_no_more() {
    let place = Place::new();
    let (maya, link) = place.host("Maya");
    let arjun = place.join("Arjun", &maya, &link);
    let priya = place.join("Priya", &maya, &link);
    // Arjun and Priya never met, but both know Maya.
    let all = |names: [&'static str; 2]| {
        move |found: &Value| {
            let mut now = people(found);
            now.sort_unstable();
            now == names
        }
    };
    until(&arjun, "both others", all(["Maya", "Priya"]));
    until(&priya, "both others", all(["Arjun", "Maya"]));

    doom(&priya, &["remove", "Arjun"]);
    until(&maya, "Arjun to be out", |found| people(found) == ["Priya"]);
    write(&maya, &CODE.replace("return user", "return user.name"));
    sync(&maya);
    until(&priya, "Maya's change", |found| {
        found["people"][0]["touching"][0]["names"][0] == "sign_in"
    });
    // Long enough for it to have reached Arjun, had he still been in.
    std::thread::sleep(Duration::from_secs(4));
    let known = sync(&arjun);
    let known = known["people"].as_array().unwrap();
    assert!(
        known
            .iter()
            .all(|one| one["touching"] == serde_json::json!([])),
        "{known:?}"
    );
}

#[test]
fn a_wrong_link_or_another_project_gets_nowhere() {
    let place = Place::new();
    let (maya, link) = place.host("Maya");
    let other = place.copy("Arjun");
    assert!(refused(&other, &["join", &link[..60]]).contains("whole"));
    assert!(refused(&other, &["join"]).contains("doom invite"));
    // The last characters of a link are the relay; the secret comes before.
    let host = "doom1-".len() + 64;
    let mut wrong = link.clone();
    let digit = if &link[host..=host] == "0" { "1" } else { "0" };
    wrong.replace_range(host..=host, digit);
    let said = refused(&other, &["join", &wrong, "--name", "Arjun"]);
    assert!(said.contains("ask for a new one"), "{said}");

    let stranger = place.all.path().join("stranger");
    std::fs::create_dir(&stranger).unwrap();
    git(&stranger, &["init", "-q", "-b", "main"]);
    git(&stranger, &["commit", "-qm", "else", "--allow-empty"]);
    let said = refused(&stranger, &["join", &link, "--name", "X"]);
    assert!(said.contains("different project"), "{said}");
    // A failed try leaves nothing, so the right link still works.
    assert!(!stranger.join(".git/doom").exists() && !other.join(".git/doom").exists());
    assert_eq!(sync(&maya)["direct"]["asking"], serde_json::json!([]));
    doom(&other, &["join", &link, "--name", "Arjun"]);
    // Trying again at once: the link of the try before must not answer for it.
    for _ in 0..4 {
        doom(&other, &["leave"]);
        refused(&other, &["join", &wrong, "--name", "Again"]);
        doom(&other, &["join", &link, "--name", "Again"]);
    }
    doom(&maya, &["remove", "Arjun"]);
    assert!(refused(&maya, &["approve", "Arjun"]).contains("nobody"));
}

/// The commands a new teammate runs, from a folder that has nothing to do with
/// the project, as someone who has used Claude Code in these folders.
#[test]
fn a_link_finds_the_project_it_is_for() {
    let place = Place::new();
    let (maya, link) = place.host("Maya");
    let arjun = place.copy("Arjun");
    let other = place.all.path().join("other");
    std::fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    git(&other, &["commit", "-qm", "else", "--allow-empty"]);
    let home = place.all.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let used = |folders: &[&Path]| {
        let about = |dir: &&Path| {
            let about = serde_json::json!({ "hasTrustDialogAccepted": true });
            (dir.to_str().unwrap().to_owned(), about)
        };
        let known: serde_json::Map<_, _> = folders.iter().map(about).collect();
        let known = serde_json::json!({ "projects": known }).to_string();
        std::fs::write(home.join(".claude.json"), known).unwrap();
    };
    let join = |dir: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_doom"))
            .args(["join", &link])
            .current_dir(dir)
            // Someone whose Git has no name yet, on any system.
            .env("GIT_CONFIG_GLOBAL", home.join("none"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("USER", "Arjun")
            .env("USERNAME", "Arjun")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .output()
            .unwrap();
        String::from_utf8([out.stdout, out.stderr].concat()).unwrap()
    };
    used(&[&other]);
    assert!(join(&home).contains("Clone the project"));
    assert!(join(&other).contains("different project than this folder"));
    let second = place.copy("second");
    used(&[&other, &arjun, &second]);
    let said = join(&home);
    assert!(said.contains("more than one copy"), "{said}");
    assert!(!arjun.join(".git/doom").exists() && !second.join(".git/doom").exists());
    used(&[&other, &arjun]);
    let said = join(&home);
    assert!(
        said.contains("The project is in") && said.contains("Arjun"),
        "{said}"
    );
    assert!(!other.join(".git/doom").exists());

    let said = doom(&maya, &["approve"]);
    assert!(said.contains("Arjun asks to join"), "{said}");
    doom(&maya, &["approve", "Arjun"]);
    until(&maya, "Arjun", |found| people(found) == ["Arjun"]);
    assert!(doom(&maya, &["approve"]).contains("Nobody is asking"));
    // What one person has not changed is not fetched again, and what they have is.
    write(&arjun, &CODE.replace("sum(items)", "sum(items) + 1"));
    until(&maya, "his change", |found| {
        sync(&arjun);
        found["people"][0]["touching"][0]["path"] == "shop.py"
    });
}

/// Both agents were opened in the main copy and work in worktrees beside it.
#[test]
fn java_work_in_worktrees_reaches_the_other_computer() {
    let place = Place::new();
    let start = place.all.path().join("start");
    let java = "class Pages {\n    int read(int id) { return id; }\n\n\n    void close() {}\n}\n";
    std::fs::write(start.join("Pages.java"), java).unwrap();
    git(&start, &["add", "."]);
    git(&start, &["commit", "-qm", "pages"]);
    let (maya, link) = place.host("Maya");
    let arjun = place.join("Arjun", &maya, &link);
    let work = |main: &Path, name: &str, text: &str| {
        let side = place.all.path().join(name);
        let at = side.to_str().unwrap();
        git(main, &["worktree", "add", "-q", "-b", name, at]);
        std::fs::write(side.join("Pages.java"), text).unwrap();
        git(&side, &["commit", "-qam", name]);
        doom(main, &["sync", "--json", &format!("--at={at}")]);
    };
    work(
        &maya,
        "maya-side",
        &java.replace("return id;", "return id + 1;"),
    );
    let seen = until(&arjun, "the file", |now| {
        now["people"][0]["touching"][0]["path"] == "Pages.java"
    });
    assert_eq!(seen["people"][0]["touching"][0]["names"][0], "Pages.read");
    // The plugin watches this file to know when to look again.
    let file = PathBuf::from(seen["arrived"]["file"].as_str().unwrap());
    let before = seen["arrived"]["mark"].as_str().unwrap();
    let side = place.all.path().join("maya-side");
    std::fs::write(side.join("Pages.java"), java.replace("close()", "shut()")).unwrap();
    sync(&maya);
    let started = Instant::now();
    while std::fs::read_to_string(&file).unwrap() == before {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "nothing arrived"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("arrived after {:?}", started.elapsed());
    let mine = java.replace("return id;", "return id + 1;");
    std::fs::write(side.join("Pages.java"), mine).unwrap();
    sync(&maya);
    work(
        &arjun,
        "arjun-side",
        &java.replace("return id;", "return id * 2;"),
    );
    until(&maya, "the clash", |now| {
        now["people"][0]["state"] == "clash"
    });
}
