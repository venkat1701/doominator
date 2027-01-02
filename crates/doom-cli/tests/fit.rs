//! Joining work in a separate copy. A script stands in for Claude Code here.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

struct Place {
    all: TempDir,
}

const CART: &str = "def total(items):\n    return sum(items)\n";
const TAX: &str = "def total(items, tax=0):\n    return sum(items) + tax\n";
const COUPON: &str = "def total(items, off=0):\n    return sum(items) - off\n";
const BOTH: &str = "def total(items, tax=0, off=0):\n    return sum(items) + tax - off\n";
const TEST: &str = "import unittest\nfrom cart import total\n\nclass T(unittest.TestCase):\n    def test_plain(self):\n        self.assertEqual(total([1, 2]), 3)\n";

impl Place {
    fn new() -> Self {
        let place = Self {
            all: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(place.at("home")).unwrap();
        std::fs::create_dir_all(place.at("bin")).unwrap();
        place.git(".", &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        place.git(".", &["clone", "-q", "remote.git", "maya"]);
        place.git("maya", &["switch", "-qc", "main"]);
        place.write("maya/cart.py", CART);
        place.write("maya/test_cart.py", TEST);
        place.git("maya", &["add", "."]);
        place.git("maya", &["commit", "-qm", "start"]);
        place.git("maya", &["push", "-q", "origin", "main"]);
        place.git(".", &["clone", "-q", "remote.git", "arjun"]);
        for (dir, who) in [("maya", "Maya"), ("arjun", "Arjun")] {
            place.doom(dir, &["join", "--through-git", "--name", who]);
        }
        place
    }

    fn at(&self, name: &str) -> PathBuf {
        self.all.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.at(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        // Git for Windows may write files with its own line endings.
        let text = std::fs::read_to_string(self.at(name)).unwrap();
        text.replace("\r\n", "\n")
    }

    /// Each line of `script` is what `claude` does; `$N` says which call it is.
    fn claude(&self, script: &str) {
        let count = self.at("count");
        let text = format!(
            "#!/bin/sh\ncat > '{0}.prompt'\necho x >> '{0}'\nN=$(wc -l < '{0}' | tr -d ' ')\nsay() {{ printf '{{\"type\":\"result\",\"session_id\":\"s\",\"total_cost_usd\":0.01,\"result\":\"%s\"}}\\n' \"$1\"; }}\n{script}\n",
            count.display()
        );
        let path = self.at("bin/claude");
        std::fs::write(&path, text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        }
        // Git for Windows brings the shell that runs the script.
        #[cfg(windows)]
        std::fs::write(self.at("bin/claude.cmd"), "@sh \"%~dp0claude\" %*\r\n").unwrap();
    }

    fn prompt(&self) -> String {
        self.read("count.prompt")
    }

    fn try_doom(&self, dir: &str, args: &[&str]) -> (bool, String) {
        let old = std::env::var_os("PATH").unwrap();
        let path = std::iter::once(self.at("bin")).chain(std::env::split_paths(&old));
        let path = std::env::join_paths(path).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_doom"))
            .args(args)
            .current_dir(self.at(dir))
            .env("HOME", self.at("home"))
            .env("USERPROFILE", self.at("home"))
            .env("PATH", path)
            .output()
            .unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        (out.status.success(), text)
    }

    fn doom(&self, dir: &str, args: &[&str]) -> String {
        let (done, text) = self.try_doom(dir, args);
        assert!(done, "{args:?}: {text}");
        text
    }

    fn git(&self, dir: &str, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(self.at(dir))
            .output()
            .unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(out.status.success(), "{args:?}: {text}");
        text
    }

    fn sync(&self, dir: &str) -> Value {
        serde_json::from_str(&self.doom(dir, &["sync", "--json"])).unwrap()
    }

    /// The latest one that belongs to the project in `dir`.
    fn fit(&self, dir: &str) -> Value {
        let all: Value = serde_json::from_str(&self.doom(dir, &["fit", "list"])).unwrap();
        let root = self.at(dir).canonicalize().unwrap();
        let mine = |one: &&Value| {
            let at = Path::new(one["root"].as_str().unwrap());
            at.canonicalize().unwrap() == root
        };
        let mut all: Vec<Value> = all
            .as_array()
            .unwrap()
            .iter()
            .filter(mine)
            .cloned()
            .collect();
        all.sort_by_key(|one| one["at"].as_i64());
        all.pop().expect("there is one")
    }

    fn id(&self, dir: &str) -> String {
        self.fit(dir)["id"].as_str().unwrap().to_owned()
    }

    /// Main gets tax while Maya, who hasn't pulled it, adds coupons.
    fn main_moves_on(&self) {
        self.write("arjun/cart.py", TAX);
        self.write("arjun/receipt.py", "from cart import total\n");
        self.git("arjun", &["add", "."]);
        self.git(
            "arjun",
            &[
                "commit",
                "-qm",
                "Merge pull request #7 from a/tax\n\nAdd tax",
            ],
        );
        self.git("arjun", &["push", "-q", "origin", "main"]);
        self.git("maya", &["switch", "-qc", "coupons"]);
        self.write("maya/cart.py", COUPON);
        self.write("maya/notes.txt", "mine\n");
        self.git("maya", &["fetch", "-q"]);
    }
}

fn join_both(place: &Place, said: &str) -> String {
    place.write("both.py", BOTH);
    format!(
        "cp '{}' cart.py; say '{said}'",
        place.at("both.py").display()
    )
}

#[test]
fn work_is_joined_with_main_in_a_copy_and_used_only_when_told() {
    let place = Place::new();
    place.main_moves_on();
    assert_eq!(place.sync("maya")["main"]["landed"][0]["title"], "Add tax");
    place.claude(&join_both(&place, "Tax and coupons work together."));
    place.doom("maya", &["fit", "start", "--wait"]);
    let fit = place.fit("maya");
    assert_eq!(fit["stage"], "ready", "{fit}");
    assert_eq!(fit["tests"]["passed"], true, "{fit}");
    assert_eq!(fit["said"], "Tax and coupons work together.");
    // Nothing has changed yet.
    assert_eq!(place.read("maya/cart.py"), COUPON);
    assert!(!place.at("maya/receipt.py").exists());

    let id = place.id("maya");
    place.doom("maya", &["fit", "use", &id]);
    assert_eq!(place.read("maya/cart.py"), BOTH);
    assert!(place.at("maya/receipt.py").exists());
    // Git knows it is joined, and doominator sees nothing left to fit.
    assert_eq!(place.sync("maya")["main"]["clashes"], serde_json::json!([]));
    assert_eq!(
        place
            .doom("maya", &["branches"])
            .matches("\"clash\"")
            .count(),
        0
    );
    let status = place.git("maya", &["status", "--porcelain"]);
    assert!(status.contains("?? notes.txt"), "{status}");
    place.git("maya", &["commit", "-qam", "Join tax"]);
    assert_eq!(
        place
            .git("maya", &["rev-list", "--count", "HEAD..origin/main"])
            .trim(),
        "0"
    );
    assert!(
        place
            .git("maya", &["ls-tree", "--name-only", "HEAD"])
            .contains("receipt.py")
    );
}

#[test]
fn using_it_can_be_undone_and_keeps_later_edits() {
    let place = Place::new();
    place.main_moves_on();
    place.claude(&join_both(&place, "Joined."));
    place.doom("maya", &["fit", "start", "--wait"]);
    // Work goes on meanwhile, in another file.
    place.write("maya/notes.txt", "more\n");
    let before = place.git("maya", &["status", "--porcelain"]);
    let id = place.id("maya");
    place.doom("maya", &["fit", "use", &id]);
    assert_eq!(place.read("maya/notes.txt"), "more\n");
    place.doom("maya", &["fit", "undo", &id]);
    assert_eq!(place.read("maya/cart.py"), COUPON);
    assert!(!place.at("maya/receipt.py").exists());
    assert_eq!(place.git("maya", &["status", "--porcelain"]), before);
    assert_eq!(place.fit("maya")["stage"], "ready");

    // An edit to the same lines is never written over.
    place.doom("maya", &["fit", "use", &id]);
    place.write("maya/cart.py", "changed since\n");
    let (done, said) = place.try_doom("maya", &["fit", "undo", &id]);
    assert!(!done && said.contains("cart.py"), "{said}");
    assert_eq!(place.read("maya/cart.py"), "changed since\n");
}

#[test]
fn it_is_not_used_over_an_edit_to_the_same_lines() {
    let place = Place::new();
    place.main_moves_on();
    place.claude(&join_both(&place, "Joined."));
    place.doom("maya", &["fit", "start", "--wait"]);
    place.write("maya/cart.py", "def total(items, off=1):\n    return 5\n");
    let id = place.id("maya");
    let (done, said) = place.try_doom("maya", &["fit", "use", &id]);
    assert!(!done && said.contains("cart.py"), "{said}");
    assert_eq!(
        place.read("maya/cart.py"),
        "def total(items, off=1):\n    return 5\n"
    );
}

#[test]
fn doominator_runs_the_tests_and_sends_failures_back() {
    let place = Place::new();
    place.main_moves_on();
    place.write("both.py", BOTH);
    place.write("bad.py", "def total(items, tax=0, off=0):\n    return 0\n");
    place.claude(&format!(
        "if [ $N = 1 ]; then cp '{}' cart.py; else cp '{}' cart.py; fi; say 'All tests pass.'",
        place.at("bad.py").display(),
        place.at("both.py").display()
    ));
    place.doom("maya", &["fit", "start", "--wait"]);
    assert_eq!(place.fit("maya")["tests"]["passed"], true);
    assert!(place.prompt().contains("test_plain"), "{}", place.prompt());
    assert_eq!(place.read("count").lines().count(), 2);
}

#[test]
fn a_claim_that_tests_pass_is_not_believed() {
    let place = Place::new();
    place.main_moves_on();
    place.write("bad.py", "def total(items, tax=0, off=0):\n    return 0\n");
    place.claude(&format!(
        "cp '{}' cart.py; say 'All tests pass.'",
        place.at("bad.py").display()
    ));
    // Notes what the person is told while the tests run.
    let steps = place.at("steps");
    let command = if cfg!(windows) {
        format!(
            "type ..\\state.json >> \"{}\" & python -m unittest -q",
            steps.display()
        )
    } else {
        format!(
            "cat ../state.json >> '{}'; python3 -m unittest -q",
            steps.display()
        )
    };
    place.doom("maya", &["fit", "tests", &command]);
    place.doom("maya", &["fit", "start", "--wait"]);
    let fit = place.fit("maya");
    assert_eq!(fit["tests"]["passed"], false, "{fit}");
    assert_eq!(fit["tests"]["before"], true, "{fit}");
    // Running them again on the older code can take long, so it is said.
    let steps = std::fs::read_to_string(steps).unwrap();
    let steps: String = steps.split_whitespace().collect();
    assert!(steps.contains(r#""step":"comparing""#), "{steps}");
}

#[test]
fn markers_left_behind_are_never_offered() {
    let place = Place::new();
    place.main_moves_on();
    place.claude("say 'A hook blocks every edit.'");
    place.doom("maya", &["fit", "start", "--wait"]);
    let fit = place.fit("maya");
    assert_eq!(fit["stage"], "failed", "{fit}");
    // The person reads why, and nothing is spent on trying the same again.
    let error = fit["error"].as_str().unwrap();
    assert!(
        error.contains("cart.py") && error.contains("A hook blocks"),
        "{error}"
    );
    assert_eq!(place.read("count").lines().count(), 2);
    let (done, _) = place.try_doom("maya", &["fit", "use", &place.id("maya")]);
    assert!(!done);
}

#[test]
fn a_real_disagreement_becomes_one_question() {
    let place = Place::new();
    place.main_moves_on();
    place.write("both.py", BOTH);
    place.claude(&format!(
        "if [ $N = 1 ]; then say 'QUESTION: What does it cost?\\nOPTION: $12. The coupon comes off last\\nOPTION: $10.50. The coupon comes off first'; else cp '{}' cart.py; say 'It costs $12.'; fi",
        place.at("both.py").display()
    ));
    place.doom("maya", &["fit", "start", "--wait"]);
    let fit = place.fit("maya");
    assert_eq!(fit["stage"], "question", "{fit}");
    assert_eq!(fit["question"]["text"], "What does it cost?");
    assert_eq!(fit["question"]["options"].as_array().unwrap().len(), 2);
    let id = place.id("maya");
    place.doom("maya", &["fit", "choose", &id, "0", "--wait"]);
    assert!(place.prompt().contains("$12. The coupon comes off last"));
    assert_eq!(place.fit("maya")["stage"], "ready");
}

/// Both change `total`, and neither has pushed.
fn two_people(place: &Place) -> (&'static str, &'static str) {
    place.write("maya/cart.py", TAX);
    place.write("arjun/cart.py", COUPON);
    place.sync("maya");
    place.sync("arjun");
    let starts = |dir: &str| {
        let todo = place.sync(dir)["todo"].clone();
        todo.as_array()
            .unwrap()
            .iter()
            .any(|one| one["kind"] == "fit")
    };
    match (starts("maya"), starts("arjun")) {
        (true, false) => ("maya", "arjun"),
        (false, true) => ("arjun", "maya"),
        both => panic!("exactly one side leads: {both:?}"),
    }
}

fn go(place: &Place, dir: &str) {
    let todo = place.sync(dir)["todo"].clone();
    let todo = todo
        .as_array()
        .unwrap()
        .iter()
        .find(|one| one["kind"] == "fit");
    let id = todo.expect("something to do")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (done, _) = place.try_doom(dir, &["fit", "go", &id, "--wait"]);
    let allowed = place.sync(dir)["may_try"] == true;
    // Nothing runs a teammate's code before the person here said it may.
    assert_eq!(done, allowed);
    if !allowed {
        place.doom(dir, &["fit", "allow"]);
        place.doom(dir, &["fit", "go", &id, "--wait"]);
    }
}

#[test]
fn two_agents_agree_on_a_version_that_runs() {
    let place = Place::new();
    let (lead, checker) = two_people(&place);
    place.claude(&join_both(&place, "I joined both."));
    go(&place, lead);
    assert_eq!(place.fit(lead)["stage"], "waiting");
    // Both people read what comes back, so nobody in it is called "you".
    let names = "say Arjun and Maya";
    assert!(place.prompt().contains(names), "{}", place.prompt());
    // The other agent only checks, and what it writes outside tests is dropped.
    place.claude("echo broken > cart.py; say 'FINE. The coupon still works.'");
    go(&place, checker);
    let fit = place.fit(checker);
    assert_eq!(fit["stage"], "ready", "{fit}");
    // This side reads what the version does, though the other one wrote it.
    assert_eq!(fit["said"], "I joined both.", "{fit}");
    place.sync(lead);
    let fit = place.fit(lead);
    assert_eq!(fit["stage"], "ready", "{fit}");
    assert_eq!(fit["turns"].as_array().unwrap().len(), 2, "{fit}");
    for dir in [lead, checker] {
        assert_ne!(place.read(&format!("{dir}/cart.py")), BOTH);
        place.doom(dir, &["fit", "use", &place.id(dir)]);
        assert_eq!(place.read(&format!("{dir}/cart.py")), BOTH);
    }
    place.sync(lead);
    place.sync(checker);
    assert_eq!(place.sync(lead)["people"][0]["state"], "clear");
    // Going on from there is not a new problem.
    place.write(
        &format!("{lead}/cart.py"),
        &BOTH.replace("+ tax", "+ 2 * tax"),
    );
    place.sync(lead);
    assert_eq!(place.sync(checker)["people"][0]["state"], "clear");
}

const AGREED: &str = "import unittest\nfrom cart import total\n\nclass A(unittest.TestCase):\n    def test_off(self):\n        self.assertEqual(total([5], off=1), WANT)\n";

#[test]
fn an_objection_is_a_test_that_fails_and_the_fix_makes_it_pass() {
    let place = Place::new();
    let (lead, checker) = two_people(&place);
    place.write("wrong.py", &BOTH.replace("- off", "+ off"));
    place.claude(&format!(
        "cp '{}' cart.py; say 'Joined.'",
        place.at("wrong.py").display()
    ));
    go(&place, lead);
    place.write("agreed.py", &AGREED.replace("WANT", "4"));
    place.claude(&format!(
        "cp '{}' test_agreed.py; say 'NOT YET. 1 off 5 should leave 4.'",
        place.at("agreed.py").display()
    ));
    go(&place, checker);
    assert_eq!(place.fit(checker)["stage"], "waiting");
    place.claude(&join_both(&place, "The coupon now comes off."));
    go(&place, lead);
    assert!(place.prompt().contains("1 off 5 should leave 4"));
    place.claude("say 'FINE.'");
    go(&place, checker);
    place.sync(lead);
    let fit = place.fit(lead);
    assert_eq!(fit["stage"], "ready", "{fit}");
    place.doom(lead, &["fit", "use", &place.id(lead)]);
    // The test stays, so the same disagreement can't come back.
    assert!(place.at(&format!("{lead}/test_agreed.py")).exists());
}

#[test]
fn after_two_tries_both_people_get_the_same_question() {
    let place = Place::new();
    let (lead, checker) = two_people(&place);
    let wrong = join_both(&place, "Joined.");
    place.write("agreed.py", &AGREED.replace("WANT", "99"));
    let object = format!(
        "cp '{}' test_agreed.py; say 'NOT YET. It should be 99.'",
        place.at("agreed.py").display()
    );
    place.claude(&wrong);
    go(&place, lead);
    place.claude(&object);
    go(&place, checker);
    place.claude("say 'QUESTION: 4 or 99?\\nOPTION: 4. As before\\nOPTION: 99. As asked'");
    go(&place, lead);
    assert_eq!(place.fit(lead)["stage"], "question");
    place.sync(checker);
    let fit = place.fit(checker);
    assert_eq!(fit["stage"], "question", "{fit}");
    assert_eq!(fit["question"]["options"][1], "99. As asked");
    place.doom(checker, &["fit", "choose", &place.id(checker), "1"]);
    place.sync(lead);
    assert_eq!(place.fit(lead)["theirs"], 1);
    // One person's answer alone starts nothing.
    let todo = place.sync(lead)["todo"].to_string();
    assert!(!todo.contains("\"fit\""), "{todo}");
    place.doom(lead, &["fit", "choose", &place.id(lead), "1", "--wait"]);
    place.write(
        "bad.py",
        "def total(items, tax=0, off=0):\n    return 99 if off else sum(items)\n",
    );
    place.claude(&format!(
        "cp '{}' cart.py; say 'It is 99.'",
        place.at("bad.py").display()
    ));
    go(&place, lead);
    assert_eq!(place.fit(lead)["stage"], "ready");
    place.sync(checker);
    assert_eq!(place.fit(checker)["stage"], "ready");
}

#[test]
fn someone_who_waits_for_the_other_side_is_not_told_it_failed() {
    let place = Place::new();
    let (lead, checker) = two_people(&place);
    place.claude("sleep 6; say 'QUESTION: 4 or 99?\\nOPTION: 4. As before\\nOPTION: 99. As asked'");
    std::thread::scope(|all| {
        all.spawn(|| go(&place, lead));
        let all = || place.doom(checker, &["fit", "list"]);
        for _ in 0..30 {
            place.sync(lead);
            place.sync(checker);
            if all().contains("theirs:") {
                break;
            }
        }
        // As if the other side had been at it for a while.
        let saved = place.at("home/.doominator/fits");
        let saved = saved.join(place.id(checker)).join("state.json");
        let mut fit: Value = serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
        fit["at"] = json!(fit["at"].as_i64().unwrap() - 60);
        std::fs::write(&saved, fit.to_string()).unwrap();
        assert_eq!(place.fit(checker)["stage"], "working");
    });
}

#[test]
fn both_people_can_use_what_they_chose_together() {
    let place = Place::new();
    let (lead, checker) = two_people(&place);
    place.claude("say 'QUESTION: 4 or 99?\\nOPTION: 4. As before\\nOPTION: 99. As asked'");
    go(&place, lead);
    place.sync(checker);
    place.doom(checker, &["fit", "choose", &place.id(checker), "0"]);
    place.sync(lead);
    place.doom(lead, &["fit", "choose", &place.id(lead), "0"]);
    place.claude(&join_both(&place, "Joined."));
    go(&place, lead);
    place.sync(checker);
    for who in [lead, checker] {
        place.doom(who, &["fit", "use", &place.id(who)]);
        assert_eq!(place.read(&format!("{who}/cart.py")), BOTH, "{who}");
    }
    place.doom(checker, &["fit", "undo", &place.id(checker)]);
    assert_ne!(place.read(&format!("{checker}/cart.py")), BOTH);
}

#[test]
fn a_copy_is_no_part_of_the_team_and_asks_for_no_commands() {
    let place = Place::new();
    place.main_moves_on();
    let seen = place.at("seen");
    let both = join_both(&place, "Joined.");
    place.claude(&format!(
        "echo \"$@\" > '{0}'; echo \"fit=$DOOM_FIT\" >> '{0}'; '{1}' sync --json >> '{0}' 2>&1; {both}",
        seen.display(),
        env!("CARGO_BIN_EXE_doom")
    ));
    place.doom("maya", &["fit", "start", "--wait"]);
    let seen = place.read("seen");
    assert!(seen.contains("--permission-mode dontAsk"), "{seen}");
    // The person's own hooks may ask for a skill before an edit.
    assert!(
        seen.contains("Glob,Skill") && !seen.contains("Bash"),
        "{seen}"
    );
    assert!(
        seen.contains("--strict-mcp-config") && !seen.contains("Bash"),
        "{seen}"
    );
    assert!(
        seen.contains("fit=1") && seen.contains("not connected"),
        "{seen}"
    );
}
