//! Runs the real `doom` program against real git repositories.

use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

const AUTH: &str = "def sign_in(user):\n    return check(user)\n\n\n\n\ndef sign_out(user):\n    forget(user)\n\n\n\n\ndef renew(user):\n    return user\n";

fn git(dir: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let out = Command::new("git")
        .args(who)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn doom(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_doom"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = String::from_utf8([stdout, stderr].concat()).unwrap();
    (status.code(), text)
}

/// A repository on `main`, with a teammate's branch that makes one edit.
fn repo(from: &str, to: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let auth = dir.path().join("auth.py");
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(&auth, AUTH).unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-qm", "start"]);
    git(dir.path(), &["switch", "-qc", "theirs"]);
    std::fs::write(&auth, AUTH.replace(from, to)).unwrap();
    git(dir.path(), &["commit", "-qam", "theirs", "--allow-empty"]);
    git(dir.path(), &["switch", "-q", "main"]);
    dir
}

fn edit(dir: &TempDir, from: &str, to: &str) {
    std::fs::write(dir.path().join("auth.py"), AUTH.replace(from, to)).unwrap();
}

#[test]
fn uncommitted_work_is_compared_with_a_branch() {
    let dir = repo("check(user)", "check(user, 1)");
    edit(&dir, "check(user)", "check(user, 2)");
    let (code, text) = doom(dir.path(), &["clash", "theirs"]);
    assert_eq!(code, Some(1), "{text}");
    let expected = "Clashes with theirs:\n  auth.py: you both change `sign_in`\n";
    assert_eq!(text, expected, "a named clash explains the git conflict");
}

#[test]
fn a_clean_merge_that_would_break_is_caught() {
    let dir = repo("def renew(user):", "def renew(user, device):");
    edit(&dir, "forget(user)", "forget(renew(user))");
    let (code, text) = doom(dir.path(), &["clash", "theirs"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("`renew`") && text.contains("sign_out"),
        "{text}"
    );
    assert!(!text.contains("Git cannot merge"), "{text}");
}

#[test]
fn unrelated_work_is_met_with_silence_and_success() {
    let dir = repo("check(user)", "check(user, 1)");
    edit(&dir, "return user", "return user or None");
    let (code, text) = doom(dir.path(), &["clash", "theirs"]);
    assert_eq!((code, text.as_str()), (Some(0), "No clash with theirs.\n"));
}

#[test]
fn a_conflict_in_a_file_it_cannot_read_is_still_reported() {
    let dir = repo("", "");
    git(dir.path(), &["switch", "-q", "theirs"]);
    std::fs::write(dir.path().join("config.yml"), "a: 1\n").unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-qm", "config"]);
    git(dir.path(), &["switch", "-q", "main"]);
    std::fs::write(dir.path().join("config.yml"), "a: 2\n").unwrap();
    let (code, text) = doom(dir.path(), &["clash", "theirs"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("Git cannot merge") && text.contains("config.yml"),
        "{text}"
    );
}

#[test]
fn it_leaves_no_trace() {
    let dir = repo("check(user)", "check(user, 1)");
    edit(&dir, "check(user)", "check(user, 2)");
    std::fs::write(dir.path().join("new.py"), "x = 1\n").unwrap();
    let look = || {
        let index = std::fs::read(dir.path().join(".git/index")).unwrap();
        (
            index,
            git(dir.path(), &["count-objects", "-v"]),
            git(dir.path(), &["stash", "list"]),
        )
    };
    let before = look();
    doom(dir.path(), &["clash", "theirs"]);
    assert_eq!(before, look());
    let status = git(dir.path(), &["status", "--short"]);
    assert_eq!(status, " M auth.py\n?? new.py\n");
}

#[test]
fn a_branch_name_cannot_be_an_option_and_errors_are_plain() {
    let dir = repo("check(user)", "check(user, 1)");
    for name in ["nothing", "--output=x"] {
        let (code, text) = doom(dir.path(), &["clash", "--", name]);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("no branch or commit called"), "{text}");
    }
    let outside = tempfile::tempdir().unwrap();
    let (code, text) = doom(outside.path(), &["clash", "main"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("not inside a git repository"), "{text}");
}

#[test]
fn a_teammates_file_name_cannot_control_the_terminal() {
    let dir = repo("", "");
    let name = "bad\u{1b}[2Jname.yml";
    git(dir.path(), &["switch", "-q", "theirs"]);
    std::fs::write(dir.path().join(name), "a: 1\n").unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-qm", "x"]);
    git(dir.path(), &["switch", "-q", "main"]);
    std::fs::write(dir.path().join(name), "a: 2\n").unwrap();
    let (code, text) = doom(dir.path(), &["clash", "theirs"]);
    assert_eq!(code, Some(1), "{text:?}");
    assert!(!text.contains('\u{1b}'), "{text:?}");
}
