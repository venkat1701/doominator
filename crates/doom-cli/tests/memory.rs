//! Notes only one person has, and decisions that hold in every project.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git").current_dir(dir).args(args).output();
    assert!(done.unwrap().status.success(), "git {args:?}");
}

/// `home` stands in for one person's computer.
fn doom(home: &Path, dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_doom"))
        .current_dir(dir)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(args)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(text).unwrap())
}

fn all(home: &Path, dir: &Path) -> Vec<Value> {
    let (ok, text) = doom(home, dir, &["memory", "--json"]);
    assert!(ok, "{text}");
    let found: Value = serde_json::from_str(&text).unwrap();
    found["memory"].as_array().unwrap().clone()
}

#[test]
fn a_private_note_needs_no_project_and_stays_on_this_computer() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let doom = |args: &[&str]| doom(home.path(), dir.path(), args);
    assert!(doom(&["note", "I like  small commits"]).0);
    let found = all(home.path(), dir.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["text"], "I like small commits");
    assert_eq!(
        (&found[0]["scope"], &found[0]["state"]),
        (&"me".into(), &"agreed".into())
    );
    assert!(doom(&["memory"]).1.contains("Only you"));
    assert!(!doom(&["note", "the password: hunter2hunter2"]).0);
    assert!(!doom(&["agree", "me-../../x"]).0);
    assert!(!doom(&["forget", "me-../../x"]).0);
    assert!(doom(&["forget", found[0]["id"].as_str().unwrap()]).0);
    assert!(all(home.path(), dir.path()).is_empty());
}

#[test]
fn a_decision_for_every_project_reaches_people_who_share_no_project() {
    let place = tempfile::tempdir().unwrap();
    let at = |name: &str| place.path().join(name);
    git(place.path(), &["init", "-q", "--bare", "shared.git"]);
    let (maya, arjun, off) = (at("maya"), at("arjun"), at("elsewhere"));
    for dir in [&maya, &arjun, &off] {
        std::fs::create_dir(dir).unwrap();
    }
    let address = at("shared.git").display().to_string();
    assert!(!doom(&maya, &off, &["remember", "--everywhere", "Use UTC"]).0);
    assert!(
        !doom(
            &maya,
            &off,
            &["connect", "/no/such/place", "--name", "Maya"]
        )
        .0
    );
    for (home, name) in [(&maya, "Maya"), (&arjun, "Arjun")] {
        let (ok, said) = doom(home, &off, &["connect", &address, "--name", name]);
        assert!(ok, "{said}");
    }
    doom(&maya, &off, &["note", "only for Maya"]);
    // Maya looked before Arjun came, so asking has to look again.
    let (ok, said) = doom(
        &maya,
        &off,
        &["remember", "--everywhere", "Dates are stored in UTC"],
    );
    assert!(ok && said.contains("Asked Arjun"), "{said}");
    let waits = all(&maya, &off);
    assert_eq!(waits.len(), 2);

    // Arjun's own regular check is not due yet; `memory` typed by hand looks.
    doom(&arjun, &off, &["memory"]);
    let found = all(&arjun, &off);
    assert_eq!(found.len(), 1, "Maya's private note stays with Maya");
    assert_eq!(
        (&found[0]["scope"], &found[0]["state"]),
        (&"everywhere".into(), &"yours".into())
    );
    let id = found[0]["id"].as_str().unwrap();
    assert!(doom(&arjun, &off, &["agree", id]).0);
    doom(&maya, &off, &["memory"]);
    for home in [&maya, &arjun] {
        let found = all(home, &off);
        let one = found.iter().find(|m| m["scope"] == "everywhere").unwrap();
        assert_eq!(one["state"], "agreed");
    }
    assert!(doom(&arjun, &off, &["disconnect"]).0);
    assert!(all(&arjun, &off).is_empty());
}

#[test]
fn what_claude_notices_is_kept_once_and_can_be_replaced() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let doom = |args: &[&str]| doom(home.path(), dir.path(), args);
    let notice = |text: &str| doom(&["note", "--noticed", "--when-it-fits", "--", text]);
    assert!(notice("Refund amounts are stored in cents").0);
    let found = all(home.path(), dir.path());
    assert_eq!(
        (&found[0]["noticed"], &found[0]["always"]),
        (&true.into(), &false.into())
    );
    let id = found[0]["id"].as_str().unwrap();

    // Nearly the same again: Claude is shown what is there already.
    let (ok, said) = notice("The refund amount is stored in whole cents");
    assert!(!ok && said.contains(id), "{said}");
    assert!(
        notice("Release notes go out on Fridays").0,
        "a different note is fine"
    );
    let newer = "Refund amounts are stored in euros";
    assert!(doom(&["note", "--noticed", "--replaces", id, "--", newer]).0);
    let texts: Vec<Value> = all(home.path(), dir.path())
        .iter()
        .map(|m| m["text"].clone())
        .collect();
    assert_eq!(texts, ["Release notes go out on Fridays", newer]);

    // A person may write down an address for themselves. Claude may not.
    assert!(!notice("Ask pat@example.com about refunds").0);
    assert!(doom(&["note", "Ask pat@example.com about refunds"]).0);
    let typed = all(home.path(), dir.path()).pop().unwrap();
    assert_eq!(
        (&typed["noticed"], &typed["always"]),
        (&false.into(), &true.into())
    );
    assert!(!doom(&["note", "--replaces", "me-../../x", "--", "anything"]).0);
}
