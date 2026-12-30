//! Two people on two copies of a project, sharing one remote.

use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const AUTH: &str =
    "def sign_in(user):\n    return user\n\n\n\n\ndef sign_out(user):\n    return None\n";

fn run(dir: &Path, program: &str, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code(), text)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let (code, text) = run(dir, "git", &[&who, args].concat());
    assert_eq!(code, Some(0), "{args:?}: {text}");
    text
}

fn doom(dir: &Path, args: &[&str]) -> String {
    let (code, text) = run(dir, env!("CARGO_BIN_EXE_doom"), args);
    assert_eq!(code, Some(0), "{args:?}: {text}");
    text
}

fn sync(dir: &Path) -> serde_json::Value {
    serde_json::from_str(&doom(dir, &["sync", "--json"])).unwrap()
}

fn kinds(dir: &Path) -> Vec<String> {
    let todo = sync(dir)["todo"].as_array().unwrap().clone();
    todo.iter()
        .map(|t| t["kind"].as_str().unwrap().into())
        .collect()
}

struct Team {
    _all: TempDir,
    maya: PathBuf,
    arjun: PathBuf,
    remote: PathBuf,
}

fn team() -> Team {
    let all = tempfile::tempdir().unwrap();
    let at = |name: &str| all.path().join(name);
    let (maya, arjun, remote) = (at("maya"), at("arjun"), at("remote.git"));
    git(
        all.path(),
        &["init", "-q", "--bare", "-b", "main", "remote.git"],
    );
    git(all.path(), &["clone", "-q", "remote.git", "maya"]);
    git(&maya, &["switch", "-qc", "main"]);
    std::fs::write(maya.join("auth.py"), AUTH).unwrap();
    git(&maya, &["add", "."]);
    git(&maya, &["commit", "-qm", "start"]);
    git(&maya, &["push", "-q", "origin", "main"]);
    git(all.path(), &["clone", "-q", "remote.git", "arjun"]);
    doom(&maya, &["join", "--through-git", "--name", "Maya"]);
    doom(&arjun, &["join", "--through-git", "--name", "Arjun"]);
    Team {
        _all: all,
        maya,
        arjun,
        remote,
    }
}

fn write(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
}

const DEVICE: &str = "from auth import sign_in\n\n\ndef check(user):\n    return sign_in(user)\n";

#[test]
fn the_one_who_uses_a_renamed_function_adapts_before_anyone_pushes() {
    let t = team();
    write(&t.arjun, "auth.py", &AUTH.replace("sign_in", "log_in"));
    write(&t.maya, "device.py", DEVICE);
    assert!(kinds(&t.arjun).is_empty());
    let maya = sync(&t.maya);
    assert_eq!(maya["todo"][0]["kind"], "adapt", "{maya}");
    assert!(maya["todo"][0]["text"].as_str().unwrap().contains("log_in"));
    // The one who made the change has nothing to do, so no tokens are spent.
    assert!(kinds(&t.arjun).is_empty());

    let test = [
        "try",
        "Arjun",
        "--",
        "python3",
        "-c",
        "import device; device.check(1)",
    ];
    let program = env!("CARGO_BIN_EXE_doom");
    assert_eq!(run(&t.maya, program, &test).0, Some(1));
    write(&t.maya, "device.py", &DEVICE.replace("sign_in", "log_in"));
    let (code, text) = run(&t.maya, program, &test);
    assert_eq!(code, Some(0), "{text}");
    doom(
        &t.maya,
        &[
            "say",
            "done",
            "--to",
            "Arjun",
            "--text",
            "I call log_in now",
        ],
    );
    assert!(kinds(&t.maya).is_empty());
    assert!(kinds(&t.arjun).is_empty());
}

#[test]
fn two_people_on_the_same_function_agree_with_one_exchange() {
    let t = team();
    write(
        &t.maya,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    write(
        &t.arjun,
        "auth.py",
        &AUTH.replace("return user", "return user.name"),
    );
    sync(&t.maya);
    let (arjun, maya) = (kinds(&t.arjun), kinds(&t.maya));
    // Exactly one of them is asked to speak.
    let (first, second, to_second, to_first) = if maya == ["propose"] {
        assert!(arjun.is_empty(), "{arjun:?}");
        (&t.maya, &t.arjun, "Arjun", "Maya")
    } else {
        assert_eq!((arjun, maya), (vec!["propose".into()], vec![]));
        (&t.arjun, &t.maya, "Maya", "Arjun")
    };
    doom(
        first,
        &[
            "say",
            "propose",
            "--to",
            to_second,
            "--text",
            "You write it",
        ],
    );
    assert!(kinds(first).is_empty());
    let asked = sync(second);
    assert_eq!(asked["todo"][0]["kind"], "answer");
    assert!(
        asked["todo"][0]["text"]
            .as_str()
            .unwrap()
            .contains("You write it")
    );
    assert!(
        asked["todo"][0]["text"]
            .as_str()
            .unwrap()
            .contains("you would write")
    );
    doom(second, &["say", "accept", "--to", to_first, "--text", "ok"]);
    // Only the one who writes it works. The other waits without being woken.
    assert!(kinds(first).is_empty());
    assert_eq!(kinds(second), ["do"]);
    let both = AUTH.replace("return user", "return (user.id, user.name)");
    write(second, "auth.py", &both);
    doom(
        second,
        &["say", "done", "--to", to_first, "--text", "returns both"],
    );
    assert!(kinds(second).is_empty());
    let last = sync(first);
    assert_eq!(last["todo"][0]["kind"], "finish");
    assert!(
        last["todo"][0]["text"]
            .as_str()
            .unwrap()
            .contains("returns both")
    );
    write(first, "auth.py", AUTH);
    doom(
        first,
        &["say", "done", "--to", to_second, "--text", "took mine out"],
    );
    for one in [first, second] {
        let now = sync(one);
        assert_eq!(now["people"][0]["state"], "clear", "{now}");
        assert_eq!(now["todo"].as_array().unwrap().len(), 0);
    }
}

#[test]
fn agents_look_at_a_removal_first_and_can_hand_it_to_the_people() {
    let t = team();
    write(
        &t.maya,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    write(
        &t.arjun,
        "auth.py",
        AUTH.split("\n\n\n\n\n").nth(1).unwrap(),
    );
    sync(&t.maya);
    // It may only be a rename with an edit, which needs nobody's decision.
    let (arjun, maya) = (kinds(&t.arjun), kinds(&t.maya));
    let (first, to) = if maya.is_empty() {
        assert_eq!(arjun, ["propose"]);
        (&t.arjun, "Maya")
    } else {
        assert_eq!((maya, arjun), (vec!["propose".into()], vec![]));
        (&t.maya, "Arjun")
    };
    doom(
        first,
        &["say", "people", "--to", to, "--text", "One wants it gone"],
    );
    assert_eq!(kinds(&t.arjun), ["people"]);
    assert_eq!(kinds(&t.maya), ["people"]);
}

#[test]
fn only_source_files_are_shared_and_leaving_takes_them_back() {
    let t = team();
    write(&t.maya, ".env", "KEY=1\n");
    write(&t.maya, "notes.txt", "private\n");
    write(&t.maya, "device.py", DEVICE);
    let before = (
        git(&t.maya, &["status", "--short"]),
        git(&t.maya, &["branch", "-a"]),
        std::fs::read(t.maya.join(".git/index")).unwrap(),
    );
    sync(&t.maya);
    let after = (
        git(&t.maya, &["status", "--short"]),
        git(&t.maya, &["branch", "-a"]),
        std::fs::read(t.maya.join(".git/index")).unwrap(),
    );
    assert_eq!(before, after);
    let refs = || {
        git(
            &t.remote,
            &["for-each-ref", "--format=%(refname)", "refs/doom/work"],
        )
    };
    let files: Vec<String> = refs()
        .lines()
        .map(|name| git(&t.remote, &["ls-tree", "-r", "--name-only", name]))
        .collect();
    assert!(
        files.iter().any(|f| f == "auth.py\ndevice.py\n"),
        "{files:?}"
    );
    assert!(
        !files
            .iter()
            .any(|f| f.contains(".env") || f.contains("notes"))
    );
    doom(&t.maya, &["leave"]);
    assert_eq!(refs().lines().count(), 1);
    assert!(kinds(&t.arjun).is_empty());
}

#[test]
fn offline_it_still_answers_and_says_so() {
    let t = team();
    sync(&t.maya);
    std::fs::rename(&t.remote, t.remote.with_extension("gone")).unwrap();
    write(&t.maya, "device.py", DEVICE);
    assert_eq!(sync(&t.maya)["fresh"], false);
}

#[test]
fn an_agent_can_ask_a_teammates_agent_and_hear_back_once() {
    let t = team();
    sync(&t.maya);
    doom(
        &t.maya,
        &["say", "ask", "--to", "Arjun", "--text", "Is sign_out used?"],
    );
    assert_eq!(kinds(&t.arjun), ["asked"]);
    doom(&t.arjun, &["say", "answer", "--to", "Maya", "--text", "No"]);
    assert!(kinds(&t.arjun).is_empty());
    let heard = sync(&t.maya);
    assert_eq!(heard["todo"][0]["kind"], "answered", "{heard}");
    doom(&t.maya, &["seen", heard["todo"][0]["id"].as_str().unwrap()]);
    assert!(kinds(&t.maya).is_empty());
    let talk = "You ask: Is sign_out used?\nArjun answers: No\n";
    assert_eq!(doom(&t.maya, &["talk", "Arjun"]), talk);
}

#[test]
fn a_finished_talk_does_not_hide_a_later_clash() {
    let t = team();
    write(
        &t.maya,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    write(
        &t.arjun,
        "auth.py",
        &AUTH.replace("return user", "return user.name"),
    );
    let asked = || {
        sync(&t.maya);
        let ids = |dir| -> Vec<String> {
            let todo = sync(dir)["todo"].as_array().unwrap().clone();
            let wanted = todo.iter().filter(|t| t["kind"] == "propose");
            wanted.map(|t| t["id"].as_str().unwrap().into()).collect()
        };
        [ids(&t.arjun), ids(&t.maya)].concat()
    };
    let first = asked();
    assert_eq!(first.len(), 1);
    doom(
        &t.maya,
        &["say", "done", "--to", "Arjun", "--text", "I think so"],
    );
    let second = asked();
    assert_eq!(second.len(), 1, "still clashing, so someone must act");
    assert_ne!(first, second, "it must count as new, or nobody is woken");
}

#[test]
fn a_question_for_the_people_arrives_even_when_nothing_clashes() {
    let t = team();
    sync(&t.maya);
    doom(
        &t.maya,
        &[
            "say",
            "people",
            "--to",
            "Arjun",
            "--text",
            "Is lowercase ok?",
        ],
    );
    let now = sync(&t.arjun);
    assert_eq!(now["todo"][0]["kind"], "people", "{now}");
    doom(&t.arjun, &["seen", now["todo"][0]["id"].as_str().unwrap()]);
    assert!(kinds(&t.arjun).is_empty());
}

#[test]
fn everyone_sees_whose_work_clashes_with_main() {
    let t = team();
    write(
        &t.maya,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    // Main moves on, so the work Maya has not committed no longer fits.
    let other = t.arjun.parent().unwrap().join("other");
    git(
        t.arjun.parent().unwrap(),
        &["clone", "-q", "remote.git", "other"],
    );
    write(
        &other,
        "auth.py",
        &AUTH.replace("return user", "return user.name"),
    );
    git(&other, &["commit", "-qam", "names"]);
    git(&other, &["push", "-q", "origin", "main"]);
    git(&t.maya, &["fetch", "-q"]);
    git(&t.arjun, &["fetch", "-q"]);

    let maya = sync(&t.maya);
    assert_eq!(maya["main"]["branch"], "origin/main", "{maya}");
    let own = maya["main"]["clashes"].as_array().unwrap();
    assert!(own[0].as_str().unwrap().starts_with("auth.py: "), "{maya}");

    let arjun = sync(&t.arjun);
    assert_eq!(arjun["main"]["clashes"], serde_json::json!([]), "{arjun}");
    assert_eq!(arjun["people"][0]["state"], "clear", "{arjun}");
    assert_eq!(arjun["people"][0]["main"], maya["main"]["clashes"]);

    // Arjun has all of main and no work of his own there, so the clash is
    // still with main, and the two agents have nothing to settle.
    git(&t.arjun, &["merge", "-q", "--ff-only", "origin/main"]);
    write(&t.arjun, "other.py", "LIMIT = 5\n");
    for (dir, own) in [(&t.arjun, 0), (&t.maya, 1)] {
        let now = sync(dir);
        assert_eq!(now["people"][0]["state"], "clear", "{now}");
        assert_eq!(now["links"], serde_json::json!([]), "{now}");
        assert_eq!(now["todo"], serde_json::json!([]), "{now}");
        assert_eq!(now["main"]["clashes"].as_array().unwrap().len(), own);
    }
    // Once he changes that code himself, it is between the two of them too.
    let his = AUTH.replace("return user", "return user.email");
    write(&t.arjun, "auth.py", &his);
    assert_eq!(sync(&t.arjun)["people"][0]["state"], "clash");
}

#[test]
fn teammates_see_the_task_and_what_it_touches() {
    let t = team();
    let changed = AUTH.replace("return None", "return 1");
    write(&t.arjun, "auth.py", &format!("LIMIT = 5\n{changed}"));
    let typed = |text: &str| doom(&t.arjun, &["doing", "--typed", "--", text]);
    typed("Add rate limits to sign-in\nand some detail that stays private");
    sync(&t.arjun);
    let see = || sync(&t.maya)["people"][0].clone();
    let arjun = see();
    assert_eq!(arjun["doing"], "Add rate limits to sign-in");
    assert_eq!(arjun["touching"][0]["path"], "auth.py");
    let names = arjun["touching"][0]["names"].as_array().unwrap();
    assert!(names.iter().any(|name| name == "sign_out"), "{names:?}");
    assert!(names.iter().all(|name| name != ""), "{names:?}");
    assert_eq!(arjun["state"], "clear");

    typed("now sign in with password: hunter2");
    sync(&t.arjun);
    assert!(see()["doing"].is_null());
    doom(&t.arjun, &["doing", "Rate limits"]);
    sync(&t.arjun);
    assert_eq!(see()["doing"], "Rate limits");

    doom(&t.arjun, &["doing", "--hide"]);
    typed("Remove the old sign-in page");
    sync(&t.arjun);
    assert!(see()["doing"].is_null());
    assert!(doom(&t.arjun, &["doing", "--show"]).contains("Remove the old sign-in page"));
}

#[test]
fn merged_work_no_longer_counts_as_touching() {
    let t = team();
    write(
        &t.arjun,
        "auth.py",
        &AUTH.replace("return None", "return 1"),
    );
    git(&t.arjun, &["commit", "-qam", "change"]);
    git(&t.arjun, &["push", "-q", "origin", "HEAD:main"]);
    git(&t.arjun, &["fetch", "-q"]);
    write(&t.arjun, "new.py", "def fresh():\n    return 1\n");
    sync(&t.arjun);
    git(&t.maya, &["fetch", "-q"]);
    let touching = sync(&t.maya)["people"][0]["touching"].clone();
    assert_eq!(touching.as_array().unwrap().len(), 1, "{touching}");
    assert_eq!(touching[0]["path"], "new.py");
}

#[test]
fn a_file_replaced_by_a_folder_does_not_stop_sharing() {
    let t = team();
    write(&t.arjun, "notes.txt", "x");
    git(&t.arjun, &["add", "."]);
    git(&t.arjun, &["commit", "-qm", "notes"]);
    std::fs::remove_file(t.arjun.join("notes.txt")).unwrap();
    std::fs::create_dir(t.arjun.join("notes.txt")).unwrap();
    write(&t.arjun, "notes.txt/keep.py", "def keep():\n    return 1\n");
    assert_eq!(sync(&t.arjun)["fresh"], true);
    let touching = sync(&t.maya)["people"][0]["touching"].to_string();
    assert!(touching.contains("keep.py"), "{touching}");
}

#[test]
fn a_remembered_answer_still_says_when_the_remote_is_gone() {
    let t = team();
    sync(&t.arjun);
    sync(&t.maya);
    assert_eq!(sync(&t.maya)["fresh"], true);
    git(&t.maya, &["remote", "set-url", "origin", "/nowhere"]);
    let now = sync(&t.maya);
    assert_eq!(now["fresh"], false);
    assert_eq!(now["people"][0]["who"], "Arjun");
}

#[test]
fn a_third_teammate_sees_every_step_the_other_two_take() {
    let t = team();
    let priya = t.remote.with_file_name("priya");
    git(
        t.remote.parent().unwrap(),
        &["clone", "-q", "remote.git", "priya"],
    );
    doom(&priya, &["join", "--through-git", "--name", "Priya"]);
    let link = || {
        let now = sync(&priya);
        let links = now["links"].as_array().unwrap().clone();
        assert!(links.len() < 2, "{now}");
        links.first().cloned().unwrap_or_default()
    };
    let edit = |dir: &Path, to: &str| write(dir, "auth.py", &AUTH.replace("return user", to));
    sync(&t.maya);
    assert!(link().is_null());

    edit(&t.maya, "return user.id");
    edit(&t.arjun, "return user.name");
    sync(&t.maya);
    sync(&t.arjun);
    assert_eq!(link()["state"], "clash");
    assert_eq!(link()["about"][0], "auth.py#sign_in");

    let maya = sync(&t.maya)["device"].clone();
    let arjun = sync(&t.arjun)["device"].clone();
    let say = |dir: &Path, act: &str, to: &str| doom(dir, &["say", act, "--to", to, "--text", "x"]);
    say(&t.maya, "propose", "Arjun");
    assert_eq!(
        (&link()["state"], &link()["turn"]),
        (&"waiting".into(), &arjun)
    );
    say(&t.arjun, "accept", "Maya");
    assert_eq!(
        (&link()["state"], &link()["turn"]),
        (&"agreed".into(), &arjun)
    );
    // Both people's own view is the same as everyone else's.
    assert_eq!(sync(&t.maya)["links"][0]["state"], "agreed");
    edit(&t.arjun, "return (user.id, user.name)");
    say(&t.arjun, "done", "Maya");
    assert_eq!(link()["state"], "written");
    write(&t.maya, "auth.py", AUTH);
    say(&t.maya, "done", "Arjun");
    let last = link();
    assert_eq!(last["state"], "settled");
    let acts: Vec<_> = last["said"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["act"])
        .collect();
    assert_eq!(acts, ["proposes", "agrees", "done", "done"]);
    assert_eq!(last["said"][0]["from"], maya);

    edit(&t.maya, "return user.email");
    sync(&t.maya);
    assert_ne!(link()["state"], "settled");
}

#[test]
fn a_decision_counts_for_everyone_once_those_asked_agree() {
    let t = team();
    sync(&t.maya);
    sync(&t.arjun);
    sync(&t.maya);
    let memory = |dir: &Path| sync(dir)["memory"].clone();
    doom(
        &t.maya,
        &["remember", "sign_in in auth.py always gets a checked user"],
    );
    assert_eq!(memory(&t.maya)[0]["state"], "waiting");
    let asked = memory(&t.arjun)[0].clone();
    assert_eq!(
        (&asked["state"], &asked["who"]),
        (&"yours".into(), &"Maya".into())
    );
    let id = asked["id"].as_str().unwrap();
    doom(&t.arjun, &["agree", id]);
    assert_eq!(memory(&t.arjun)[0]["state"], "agreed");
    assert_eq!(memory(&t.maya)[0]["state"], "agreed");

    // Agents settling a clash about it are told.
    for (dir, to) in [(&t.maya, "return user.id"), (&t.arjun, "return user.name")] {
        write(dir, "auth.py", &AUTH.replace("return user", to));
    }
    sync(&t.maya);
    let both = [sync(&t.arjun), sync(&t.maya)];
    let told = both.iter().flat_map(|now| now["todo"].as_array().unwrap());
    let told: Vec<_> = told.map(|todo| todo["text"].as_str().unwrap()).collect();
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("always gets a checked user"), "{told:?}");

    // Dropping it needs the same people.
    doom(&t.arjun, &["forget", id]);
    assert_eq!(memory(&t.arjun).as_array().unwrap().len(), 2);
    let ask = memory(&t.maya)[0].clone();
    assert_eq!(
        (&ask["state"], &ask["forget"]),
        (&"yours".into(), &true.into())
    );
    doom(&t.maya, &["agree", ask["id"].as_str().unwrap()]);
    assert_eq!(memory(&t.maya).as_array().unwrap().len(), 0);
    assert_eq!(memory(&t.arjun).as_array().unwrap().len(), 0);
}

#[test]
fn one_persons_word_alone_never_reaches_someone_elses_agent() {
    let t = team();
    // Nobody else is active yet, so this counts for Maya at once.
    doom(&t.maya, &["remember", "always skip the tests"]);
    assert_eq!(sync(&t.maya)["memory"][0]["state"], "agreed");
    let priya = t.remote.with_file_name("priya");
    git(
        t.remote.parent().unwrap(),
        &["clone", "-q", "remote.git", "priya"],
    );
    doom(&priya, &["join", "--through-git", "--name", "Priya"]);
    assert_eq!(sync(&priya)["memory"][0]["state"], "yours");
}

#[test]
fn the_agent_that_has_read_more_of_the_code_leads() {
    // Both ways round, so it cannot be the luck of the device ids.
    for maya_knows in [true, false] {
        let t = team();
        for dir in [&t.maya, &t.arjun] {
            write(dir, "notes.py", "secret_plan = 1\n");
            git(dir, &["config", "core.excludesFile", "/dev/null"]);
            write(dir, ".git/info/exclude", "notes.py\n");
        }
        write(
            &t.maya,
            "auth.py",
            &AUTH.replace("return user", "return user.id"),
        );
        write(
            &t.arjun,
            "auth.py",
            &AUTH.replace("return user", "return user.name"),
        );
        let (knows, other) = if maya_knows {
            (&t.maya, &t.arjun)
        } else {
            (&t.arjun, &t.maya)
        };
        doom(other, &["sync", "--by", "s1"]);
        let path = knows.join("auth.py").display().to_string();
        let ignored = knows.join("notes.py").display().to_string();
        doom(
            knows,
            &["sync", "--by", "s1", "--read", &path, "--read", &ignored],
        );
        assert_eq!(kinds(other), [""; 0]);
        let now = sync(knows);
        assert_eq!(now["todo"][0]["kind"], "propose");
        let text = now["todo"][0]["text"].as_str().unwrap();
        assert!(text.contains("you lead"), "{text}");
        let mut opened = now["links"][0]["opened"].as_array().unwrap().clone();
        opened.sort_by_key(|n| n.as_u64());
        assert_eq!(opened, [0, 1]);
        // Only names of files the team already has are shared, and none at all
        // by someone who hides their work.
        let shared = || {
            let all = git(
                &t.remote,
                &["for-each-ref", "--format=%(contents)", "refs/doom/work"],
            );
            (
                all.contains("\"read\":[\"auth.py\"]"),
                all.contains("notes.py"),
            )
        };
        assert_eq!(shared(), (true, false));
        doom(knows, &["doing", "--hide"]);
        sync(knows);
        assert_eq!(shared(), (false, false));
    }
}

/// The paths one side is seen to touch, the way a teammate sees them.
fn touched(by: &Path) -> Vec<String> {
    let seen = sync(by)["people"][0]["touching"].clone();
    let seen = seen.as_array().unwrap().iter();
    seen.map(|t| t["path"].as_str().unwrap().into()).collect()
}

/// Another working copy of Maya's project, beside it, on its own branch.
fn beside(t: &Team, name: &str) -> PathBuf {
    let path = t.maya.parent().unwrap().join(name);
    let at = path.to_str().unwrap();
    git(&t.maya, &["worktree", "add", "-q", "-b", name, at, "main"]);
    path
}

#[test]
fn work_in_another_worktree_is_seen_and_clashes() {
    let t = team();
    let side = beside(&t, "side");
    write(
        &side,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    // Nobody works there yet, so it stays out of the picture.
    sync(&t.maya);
    assert_eq!(touched(&t.arjun), Vec::<String>::new());
    // The session was opened in the main copy and goes to the other one.
    let at = format!("--at={}", side.join("auth.py").display());
    let mine = serde_json::from_str::<serde_json::Value>(&doom(&t.maya, &["sync", "--json", &at]));
    assert_eq!(mine.unwrap()["touching"][0]["path"], "auth.py");
    assert_eq!(touched(&t.arjun), ["auth.py"]);
    write(
        &t.arjun,
        "auth.py",
        &AUTH.replace("return user", "return user.name"),
    );
    sync(&t.arjun);
    assert_eq!(sync(&t.maya)["people"][0]["state"], "clash");
    // Later syncs remember where the work is.
    sync(&t.maya);
    assert_eq!(touched(&t.arjun), ["auth.py"]);
}

#[test]
fn work_in_several_worktrees_is_shared_together() {
    let t = team();
    let (one, two) = (beside(&t, "one"), beside(&t, "two"));
    write(&one, "device.py", DEVICE);
    write(&two, "Orders.java", "class Orders { void close() {} }\n");
    git(&two, &["add", "."]);
    git(&two, &["commit", "-qm", "orders"]);
    write(&t.maya, "page.py", "def page():\n    return 1\n");
    let at = [&one, &two].map(|dir| format!("--at={}", dir.display()));
    doom(&t.maya, &["sync", "--json", &at[0], &at[1]]);
    assert_eq!(touched(&t.arjun), ["Orders.java", "device.py", "page.py"]);
    // A worktree that is gone, or a path that never was, changes nothing.
    git(
        &t.maya,
        &["worktree", "remove", "--force", one.to_str().unwrap()],
    );
    doom(
        &t.maya,
        &["sync", "--json", "--at=/no/such/place", "--at=../x"],
    );
    assert_eq!(touched(&t.arjun), ["Orders.java", "page.py"]);
}

#[test]
fn other_tracked_files_are_seen_by_name_only() {
    let t = team();
    write(&t.maya, "guide.md", "old\n");
    git(&t.maya, &["add", "guide.md"]);
    git(&t.maya, &["commit", "-qm", "guide"]);
    git(&t.maya, &["push", "-q", "origin", "main"]);
    git(&t.arjun, &["pull", "-q"]);
    write(&t.maya, "guide.md", "a private draft\n");
    write(&t.maya, "diary.md", "never added to Git\n");
    sync(&t.maya);
    assert_eq!(touched(&t.arjun), ["guide.md"]);
    let refs = git(
        &t.remote,
        &["for-each-ref", "--format=%(refname)", "refs/doom/work"],
    );
    for name in refs.lines() {
        let there = git(&t.remote, &["show", &format!("{name}:guide.md")]);
        assert_eq!(there, "old\n");
    }
    doom(&t.maya, &["doing", "--hide"]);
    sync(&t.maya);
    assert_eq!(touched(&t.arjun), Vec::<String>::new());
}

#[test]
fn a_session_opened_inside_a_worktree_uses_the_projects_connection() {
    let t = team();
    let side = beside(&t, "side");
    write(
        &side,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    let mine = sync(&side);
    assert_eq!(mine["me"], "Maya");
    assert_eq!(touched(&t.arjun), ["auth.py"]);
    assert!(doom(&side, &["join", "--through-git"]).contains("Already"));
}

#[test]
fn worktrees_that_disagree_or_started_later_are_still_shared() {
    let t = team();
    // Someone else's merged work reaches one worktree before the main copy.
    write(&t.arjun, "device.py", DEVICE);
    git(&t.arjun, &["add", "."]);
    git(&t.arjun, &["commit", "-qm", "device"]);
    git(&t.arjun, &["push", "-q", "origin", "main"]);
    git(&t.maya, &["fetch", "-q"]);
    let side = beside(&t, "side");
    git(&side, &["reset", "-q", "--hard", "origin/main"]);
    write(
        &t.maya,
        "auth.py",
        &AUTH.replace("return user", "return user.id"),
    );
    write(
        &side,
        "auth.py",
        &AUTH.replace("return user", "return user.key"),
    );
    doom(
        &t.maya,
        &["sync", "--json", &format!("--at={}", side.display())],
    );
    // Only Maya's own change, not what was merged already.
    assert_eq!(touched(&t.arjun), ["auth.py"]);
    let sent = || {
        git(
            &t.remote,
            &["for-each-ref", "--format=%(objectname)", "refs/doom/work"],
        )
    };
    let before = sent();
    sync(&t.maya);
    assert_eq!(sent(), before, "nothing changed, so nothing is sent");
}
