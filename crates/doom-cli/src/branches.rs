//! Compares this person's work with teammates' pushed branches.

use crate::cache::{Cache, Key};
use crate::compare::{Comparison, Snapshot};
use crate::describe;
use crate::git::{Error, Ref, Repo};
use crate::team::MAIN;
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

const RECENT_SECONDS: i64 = 14 * 86_400;
const MOST: usize = 10;

#[derive(Serialize)]
struct Branch {
    branch: String,
    who: String,
    at: i64,
    /// `clear`, `clash`, or `unknown` when it cannot be compared.
    state: &'static str,
    lines: Vec<String>,
    text: String,
}

/// Every branch pushed lately that is not merged here and is not this one.
pub fn check() -> Result<String, Error> {
    let repo = Repo::open()?;
    let work = repo.work()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let options = ["--no-merged=HEAD", "--sort=-committerdate", "--count=100"];
    let mut found = repo.refs(&options, &["refs/remotes"])?;
    found.retain(|one| {
        let own = short(one).split_once('/').map(|(_, name)| name);
        !one.is_link && now - one.at < RECENT_SECONDS && own != work.branch.as_deref()
    });
    found.truncate(MOST);
    let (cache, mut key) = (Cache::new(&repo), Key::new());
    key.add(&work.mark);
    for one in &found {
        key.add(&one.name);
        key.add(&one.commit);
    }
    if let Some(known) = cache.get("branches", &key) {
        return Ok(known);
    }
    let mut list = vec![];
    if !found.is_empty() {
        let mine = Snapshot::new(work.head.clone(), repo.tree(&work, |_| true)?, None);
        let theirs: Vec<Snapshot> = found
            .iter()
            .map(|one| {
                let commit = one.commit.clone();
                Snapshot::new(commit.clone(), one.tree.clone(), Some(commit))
            })
            .collect();
        let all = Comparison::new(&repo);
        all.prepare(
            &theirs.iter().map(|one| (&mine, one)).collect::<Vec<_>>(),
            None,
        );
        for (one, theirs) in found.iter().zip(&theirs) {
            let name = short(one).to_owned();
            let (state, lines, text) = match all.find(&mine, theirs) {
                Ok((found, conflicts)) => {
                    let told = describe(&name, &found, &conflicts);
                    let state = if told.clash { "clash" } else { "clear" };
                    (state, told.lines, told.text)
                }
                Err(error) => ("unknown", vec![], format!("doom: {error}")),
            };
            // A name comes from someone else's commit, so it must stay plain text.
            let who: String = one.author.chars().filter(|c| !c.is_control()).collect();
            let who: String = who.chars().take(40).collect();
            list.push(Branch {
                who: if MAIN.contains(&name.as_str()) {
                    "The main branch".into()
                } else if who.is_empty() {
                    name.clone()
                } else {
                    who
                },
                branch: name,
                at: one.at,
                state,
                lines,
                text: text.trim().to_owned(),
            });
        }
    }
    let list = serde_json::to_string(&list).expect("plain data always encodes") + "\n";
    cache.put("branches", &key, &list);
    Ok(list)
}

fn short(one: &Ref) -> &str {
    one.name.trim_start_matches("refs/remotes/")
}
