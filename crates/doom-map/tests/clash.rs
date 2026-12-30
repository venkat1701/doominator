//! Two people's edits to the same starting code, and what should be said.

use doom_map::{Clash, Effect, Level, changes, clashes};

/// What each side's edit of one file does to the other's.
fn between(path: &str, base: &str, one: &str, two: &str) -> Vec<Clash> {
    clashes(
        &changes(path, Some(base), Some(one)),
        &changes(path, Some(base), Some(two)),
    )
}

fn effects(found: &[Clash]) -> Vec<(Level, &Effect, &str)> {
    found
        .iter()
        .map(|c| (c.level, &c.effect, c.name.as_str()))
        .collect()
}

const PY: &str = "
import os

def sign_in(user):
    return check(user)

def sign_out(user):
    forget(user)

class Session:
    limit = 3
    def renew(self):
        return sign_in(self.user)
";

#[test]
fn edits_to_different_functions_do_not_clash() {
    let one = PY.replace("return check(user)", "return check(user, strict=True)");
    let two = PY.replace("forget(user)", "forget(user, now=True)");
    assert_eq!(between("a.py", PY, &one, &two), []);
}

#[test]
fn formatting_and_comments_are_not_changes() {
    let one = PY.replace("def sign_out(user):", "# leaves\ndef sign_out( user ):");
    assert_eq!(changes("a.py", Some(PY), Some(&one)), []);
}

#[test]
fn two_different_edits_to_one_function_clash() {
    let one = PY.replace("check(user)", "check(user, 1)");
    let two = PY.replace("check(user)", "check(user, 2)");
    let found = between("a.py", PY, &one, &two);
    assert_eq!(
        effects(&found),
        [(Level::Clash, &Effect::BothChange, "sign_in")]
    );
}

#[test]
fn the_same_edit_twice_does_not_clash() {
    let one = PY.replace("check(user)", "check(user, 1)");
    assert_eq!(between("a.py", PY, &one, &one), []);
}

#[test]
fn editing_what_the_other_deletes_clashes() {
    let one = PY.replace("def sign_out(user):\n    forget(user)\n", "");
    let two = PY.replace("forget(user)", "forget(user, now=True)");
    let found = between("a.py", PY, &one, &two);
    assert_eq!(
        effects(&found),
        [(Level::Clash, &Effect::RemovedVersusChanged, "sign_out")]
    );
}

#[test]
fn a_new_call_to_a_deleted_function_clashes() {
    let one = PY.replace("def sign_out(user):\n    forget(user)\n", "");
    let two = PY.replace(
        "limit = 3",
        "limit = 3\n    def end(self):\n        sign_out(self.user)",
    );
    let found = between("a.py", PY, &one, &two);
    assert_eq!(
        effects(&found),
        [(Level::Clash, &Effect::UsesRemoved, "sign_out")]
    );
    assert_eq!(found[0].used_by, ["a.py#Session.end"]);
}

#[test]
fn a_new_call_to_a_function_with_new_parameters_clashes() {
    let one = PY
        .replace("def sign_in(user):", "def sign_in(user, device):")
        .replace("sign_in(self.user)", "sign_in(self.user, None)");
    let two = PY.replace("forget(user)", "forget(user)\n    sign_in(None)");
    let found = between("a.py", PY, &one, &two);
    assert_eq!(
        effects(&found),
        [(Level::Clash, &Effect::UsesReshaped, "sign_in")]
    );
}

#[test]
fn a_rename_says_the_new_name() {
    let one = PY.replace("sign_in", "log_in");
    let two = PY.replace("forget(user)", "forget(user)\n    sign_in(None)");
    let found = between("a.py", PY, &one, &two);
    let to = Effect::UsesRenamed {
        to: "a.py#log_in".into(),
    };
    assert_eq!(effects(&found), [(Level::Clash, &to, "sign_in")]);
}

#[test]
fn a_new_call_to_a_function_whose_behaviour_changes_is_only_worth_knowing() {
    let one = PY.replace("check(user)", "check(user, 1)");
    let two = PY.replace("forget(user)", "forget(user)\n    sign_in(None)");
    let found = between("a.py", PY, &one, &two);
    assert_eq!(
        effects(&found),
        [(Level::Notice, &Effect::UsesChanged, "sign_in")]
    );
}

#[test]
fn adding_the_same_name_with_different_code_clashes() {
    let one = format!("{PY}\ndef expire():\n    return 1\n");
    let two = format!("{PY}\ndef expire():\n    return 2\n");
    let found = between("a.py", PY, &one, &two);
    assert_eq!(
        effects(&found),
        [(Level::Clash, &Effect::BothAdd, "expire")]
    );
}

#[test]
fn a_decorator_is_part_of_the_function() {
    let base = "@route('/a')\ndef page():\n    return 1\n";
    let found = changes("a.py", Some(base), Some(&base.replace("/a", "/b")));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "page");
}

#[test]
fn clashes_do_not_depend_on_who_is_first() {
    let one = PY.replace("def sign_out(user):\n    forget(user)\n", "");
    let two = PY.replace(
        "limit = 3",
        "limit = 3\n    def end(self):\n        sign_out(1)",
    );
    let (ab, ba) = (
        between("a.py", PY, &one, &two),
        between("a.py", PY, &two, &one),
    );
    assert_eq!(effects(&ab), effects(&ba));
    assert_ne!(ab[0].by_first, ba[0].by_first, "it says whose change it is");
}

/// One person edits `lib` while the other writes a new file.
fn new_file(lib: &str, base: &str, one: &str, user: &str, code: &str) -> Vec<Clash> {
    clashes(
        &changes(lib, Some(base), Some(one)),
        &changes(user, None, Some(code)),
    )
}

#[test]
fn a_name_from_another_file_counts_only_if_that_file_can_mean_it() {
    let one = PY.replace("def sign_in(user):", "def sign_in(user, device):");
    let clash = |code| new_file("lib/auth.py", PY, &one, "web.py", code).len();
    assert_eq!(
        clash("from auth import sign_in\ndef go():\n    sign_in(1)\n"),
        1
    );
    assert_eq!(clash("import auth\ndef go():\n    auth.sign_in(1)\n"), 1);
    assert_eq!(clash("def go(sign_in):\n    return sign_in\n"), 0);
}

#[test]
fn a_method_from_another_file_counts_only_if_its_class_is_mentioned() {
    let one = PY.replace("def renew(self):", "def renew(self, now):");
    let clash = |code| new_file("lib/auth.py", PY, &one, "web.py", code).len();
    assert_eq!(
        clash("from auth import Session\ndef go():\n    Session().renew()\n"),
        1
    );
    assert_eq!(
        clash("from shop import Lease\ndef go():\n    Lease().renew()\n"),
        0
    );
}

#[test]
fn go_files_in_one_folder_share_names_without_importing() {
    let base = "package a\nfunc Load(a int) {}\n";
    let one = base.replace("a int", "a, b int");
    let code = "package a\nfunc go1() { Load(1) }\n";
    let elsewhere = code.replace("package a", "package b");
    assert_eq!(new_file("a/x.go", base, &one, "a/y.go", code).len(), 1);
    assert_eq!(
        new_file("a/x.go", base, &one, "b/y.go", &elsewhere).len(),
        0
    );
}

#[test]
fn gos_blank_name_is_not_a_name() {
    let base = "package a\nvar _ = f(1)\n";
    let found = between(
        "a.go",
        base,
        &base.replace('1', "2"),
        &base.replace('1', "3"),
    );
    assert_eq!(found, []);
}

#[test]
fn each_problem_is_told_once() {
    // Both rewrite sign_in, and the second also starts using it twice.
    let one = PY.replace("check(user)", "check(user, 1)");
    let two = PY
        .replace("check(user)", "check(user, 2)")
        .replace("forget(user)", "forget(sign_in(user))");
    assert_eq!(
        effects(&between("a.py", PY, &one, &two)),
        [(Level::Clash, &Effect::BothChange, "sign_in")]
    );
    let two = format!("{PY}\ndef x():\n    sign_in(1)\ndef y():\n    sign_in(2)\n");
    let found = between("a.py", PY, &one, &two);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].used_by, ["a.py#x", "a.py#y"]);
}

#[test]
fn every_language_is_understood() {
    for (path, base, from, to, name) in [
        (
            "a.rs",
            "impl Auth { fn sign_in(&self) -> u8 { 1 } }",
            "-> u8",
            "-> u16",
            "Auth.sign_in",
        ),
        (
            "a.go",
            "package a\nfunc (s *Auth) SignIn(a int) int { return 1 }",
            "a int",
            "a, b int",
            "Auth.SignIn",
        ),
        (
            "a.ts",
            "export const signIn = (a: string) => { return 1; };",
            "a: string",
            "a?: string",
            "signIn",
        ),
        (
            "a.tsx",
            "export class Auth { signIn(a: string) { return <b>{a}</b>; } }",
            "a: string",
            "a: number",
            "Auth.signIn",
        ),
        (
            "a.js",
            "function signIn(a) { return 1; }",
            "(a)",
            "(a, b)",
            "signIn",
        ),
        (
            "a.py",
            "class Auth:\n    def sign_in(self): pass",
            "self",
            "self, a",
            "Auth.sign_in",
        ),
    ] {
        let found = changes(path, Some(base), Some(&base.replacen(from, to, 1)));
        let got: Vec<_> = found
            .iter()
            .map(|c| (c.name.as_str(), c.reshaped()))
            .collect();
        assert_eq!(got, [(name, true)], "{path}");
    }
}

#[test]
fn unreadable_or_hostile_files_are_survived() {
    assert_eq!(changes("a.yml", Some("a: 1"), Some("a: 2")), []);
    changes("a.py", Some(PY), Some("def broken(:\n  ((("));
    let deep = format!("x = {}1{}", "(".repeat(50_000), ")".repeat(50_000));
    changes("a.py", Some("x = 1"), Some(&deep));
}

const JAVA: &str = "
package shop;

import java.util.List;

/** Orders. */
public class Orders {
    private int limit = 3;

    public Orders(Store store) { this.store = store; }

    @Override
    public Order find(String id) {
        return store.read(id);
    }

    void close() { store.close(); }

    interface Store { Order read(String id); }
}
";

#[test]
fn java_is_read_down_to_its_methods() {
    // Different methods of one class are different pieces.
    let one = JAVA.replace("store.read(id)", "store.readNow(id)");
    let two = JAVA.replace("store.close()", "store.closeAll()");
    assert_eq!(between("Orders.java", JAVA, &one, &two), []);
    let names = |after: &str| -> Vec<String> {
        let found = changes("Orders.java", Some(JAVA), Some(after));
        found.iter().map(|c| c.name.clone()).collect()
    };
    assert_eq!(names(&one), ["Orders.find"]);
    assert_eq!(
        names(&JAVA.replace("limit = 3", "limit = 4")),
        ["Orders.limit"]
    );
    assert_eq!(
        names(&JAVA.replace("Order read(String id)", "Order read(String id, int page)")),
        ["Orders.Store.read"]
    );
}

#[test]
fn a_changed_java_method_clashes_with_new_code_that_calls_it() {
    let shape = JAVA.replace("find(String id)", "find(String id, boolean isFresh)");
    let caller = "class Page { Order show(Orders all) { return all.find(\"1\"); } }";
    let found = clashes(
        &changes("Orders.java", Some(JAVA), Some(&shape)),
        &changes("Page.java", None, Some(caller)),
    );
    assert!(found.iter().any(|c| c.level == Level::Clash), "{found:?}");
}
