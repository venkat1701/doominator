//! Finds the few skills and team decisions that fit what a person just asked,
//! without a model. A miss costs nothing, and a wrong one costs tokens and
//! attention on every request, so this stays silent unless it is fairly sure.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};

const MOST_SKILLS: usize = 4;
const MOST_NOTES: usize = 3;
/// How much of a skill's file is read: its description sits at the top.
const HEAD: u64 = 16 * 1024;
const MOST_ABOUT: usize = 140;
/// A word in a skill's own name says more than one in its description.
const NAME_WEIGHT: f64 = 2.5;
/// Tuned on 38 labelled requests against 200 installed skills, then checked on
/// 36 others: of 23 that needed a skill it found 17 and got 1 wrong; of 13 that
/// needed none it spoke up for 1.
const LEAST_SCORE: f64 = 8.0;
/// How rare a word is gets judged as if at least this many skills were
/// installed, so the score above means the same for someone with only a few.
const USUAL_COUNT: f64 = 200.0;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Skill {
    name: String,
    about: String,
}

#[derive(Deserialize)]
struct Asked {
    text: String,
    #[serde(default)]
    notes: Vec<Note>,
}

#[derive(Deserialize)]
struct Note {
    id: String,
    text: String,
}

#[derive(Serialize)]
struct Found {
    skills: Vec<Fit>,
    notes: Vec<String>,
    /// Whether it may hold something worth remembering.
    lasting: bool,
}

#[derive(Serialize)]
struct Fit {
    name: String,
    about: String,
}

/// Reads `{text, notes}` as JSON and prints what fits, best first.
pub fn recall(mut input: impl Read) -> Result<String, crate::git::Error> {
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    let asked: Asked = serde_json::from_str(&text)
        .map_err(|_| crate::git::Error::Refused("that was not the JSON this expects".into()))?;
    let home = crate::system::home().unwrap_or_default();
    let here = std::env::current_dir()?;
    let all = skills(&home, &here);
    let found = Found {
        skills: fitting(&asked.text, &all)
            .into_iter()
            .take(MOST_SKILLS)
            .map(|(skill, _)| Fit {
                name: skill.name.clone(),
                about: short(&skill.about),
            })
            .collect(),
        notes: relevant(&asked.text, asked.notes.iter().map(|n| (&*n.id, &*n.text)))
            .into_iter()
            .take(MOST_NOTES)
            .map(str::to_owned)
            .collect(),
        lasting: lasting(&asked.text),
    };
    Ok(serde_json::to_string(&found).expect("plain data always encodes") + "\n")
}

fn short(about: &str) -> String {
    let mut out = String::new();
    for word in about.split_whitespace() {
        if out.chars().count() + word.chars().count() > MOST_ABOUT {
            return out + "…";
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|c| !c.is_control()));
    }
    out
}

/// Words that say what kind of thing is meant, cut to a common stem.
fn words(text: &str) -> Vec<String> {
    const EMPTY: &str = " a about after again all also am an and any are as ask asks at be because been before being best better between both but by can check come could create did do does doing done each else etc even every file files find first fix for from get give go going good had has have he help here how i if in into is it its just keep know let like ll look make makes making may maybe me more most much must my need needs new no not now of ok on one only or other our out over please put re really right run same say see set she should show so some something start still such sure take tell than that the their them then there these they thing things this those through time to too trigger triggers try up us use used user users uses using ve very via want wants was way we well were what when where whether which while who whole why will with without work working works would write yes yet you your ";
    let mut out = vec![];
    let mut word = String::new();
    let mut was_small = false;
    for c in text.chars().chain([' ']) {
        // `createRefund` is two words.
        if !word.is_empty() && (!c.is_alphanumeric() || (was_small && c.is_uppercase())) {
            let whole = std::mem::take(&mut word);
            if whole.len() > 1 && !EMPTY.contains(&format!(" {whole} ")) {
                out.push(stem(whole));
            }
        }
        was_small = c.is_lowercase();
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
    }
    out
}

/// Enough to join "reviews", "reviewed" and "reviewing". English only.
fn stem(mut word: String) -> String {
    if !word.is_ascii() || word.len() < 4 {
        return word;
    }
    for (end, instead) in [
        ("ies", "y"),
        ("sses", "ss"),
        ("ing", ""),
        ("ed", ""),
        ("es", ""),
        ("s", ""),
    ] {
        if word.ends_with(end) && !word.ends_with("ss") && word.len() - end.len() >= 3 {
            word.truncate(word.len() - end.len());
            word.push_str(instead);
            break;
        }
    }
    let bytes = word.as_bytes();
    let twice = bytes.len() > 3 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2];
    if word.ends_with('e') || (twice && !word.ends_with("ss") && !word.ends_with("ll")) {
        word.pop();
    }
    // "replicate" and "replication" part ways after this.
    word.truncate(7);
    word
}

/// Skills that fit, best first, with how well (BM25).
fn fitting<'a>(text: &str, all: &'a [Skill]) -> Vec<(&'a Skill, f64)> {
    let asked: BTreeSet<String> = words(text).into_iter().collect();
    let read: Vec<(BTreeSet<String>, Vec<String>)> = all
        .iter()
        .map(|s| {
            let own = s.name.rsplit(':').next().unwrap_or_default();
            (words(own).into_iter().collect(), words(&wanted(&s.about)))
        })
        .collect();
    let mut seen_in: HashMap<&str, f64> = HashMap::new();
    for (name, about) in &read {
        let both: BTreeSet<&str> = name.iter().chain(about).map(String::as_str).collect();
        for word in both {
            *seen_in.entry(word).or_default() += 1.0;
        }
    }
    let count = (all.len() as f64).max(USUAL_COUNT);
    let usual = read.iter().map(|(_, about)| about.len()).sum::<usize>() as f64;
    let usual = usual / (all.len() as f64).max(1.0);
    let mut found: Vec<(&Skill, f64)> = all
        .iter()
        .zip(&read)
        .filter_map(|(skill, (name, about))| {
            let mut score = 0.0;
            let mut matched = 0;
            for word in &asked {
                let times = about.iter().filter(|w| *w == word).count() as f64;
                let named = name.contains(word);
                if times == 0.0 && !named {
                    continue;
                }
                matched += 1;
                let rare = (1.0 + (count - seen_in[&**word] + 0.5) / (seen_in[&**word] + 0.5)).ln();
                let long = 0.4 + 0.6 * about.len() as f64 / usual;
                score += rare * (times * 2.2 / (times + 1.2 * long));
                score += if named {
                    rare * NAME_WEIGHT / name.len() as f64
                } else {
                    0.0
                };
            }
            let whole_name = !name.is_empty() && name.is_subset(&asked);
            let sure = score >= LEAST_SCORE && (matched > 1 || whole_name);
            sure.then_some((skill, score))
        })
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
    // Those far behind the best only matched its leftovers.
    let best = found.first().map_or(0.0, |one| one.1);
    found.retain(|one| one.1 >= best * 0.7);
    found
}

/// A description without the part about when not to use it.
fn wanted(about: &str) -> String {
    const NOT: [&str; 5] = ["Do NOT", "Do not", "SKIP", "Not for", "Differentiate"];
    about
        .split_inclusive(". ")
        .filter(|part| !NOT.iter().any(|not| part.trim_start().starts_with(not)))
        .collect()
}

/// Whether this sounds like a preference, a correction or a decision that will
/// still matter later. Claude then judges; this only decides when to ask it to.
fn lasting(text: &str) -> bool {
    const SAID: [&str; 24] = [
        "from now on",
        "going forward",
        "in future",
        "in the future",
        "next time",
        "remember that",
        "remember to",
        "remember this",
        "keep in mind",
        "we decided",
        "we agreed",
        "we've decided",
        "we've agreed",
        "our convention",
        "the rule is",
        "we always",
        "we never",
        "i prefer",
        "i don't like",
        "i hate",
        "i told you",
        "i already told",
        "every time you",
        "how many times",
    ];
    const STARTS: [&str; 5] = [
        "always ",
        "never ",
        "please always ",
        "please never ",
        "stop ",
    ];
    const FEWEST: usize = 4;
    let text = text.to_lowercase().replace('’', "'");
    text.split_inclusive(['.', '!', '?', '\n', ';'])
        .map(str::trim)
        .filter(|part| !part.ends_with('?') && part.split_whitespace().count() >= FEWEST)
        .any(|part| {
            let corrects = part.starts_with("no, ") || part.starts_with("no i ");
            corrects
                || STARTS.iter().any(|start| part.starts_with(start))
                || SAID.iter().any(|said| part.contains(said))
        })
}

/// Whether two notes say nearly the same.
pub fn alike(a: &str, b: &str) -> bool {
    const ENOUGH: f64 = 0.6;
    let [a, b]: [BTreeSet<String>; 2] = [a, b].map(|text| words(text).into_iter().collect());
    let all = a.union(&b).count();
    all > 0 && a.intersection(&b).count() as f64 / all as f64 >= ENOUGH
}

/// Team decisions that share enough with `text`, best first.
pub fn relevant<'a>(text: &str, notes: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<&'a str> {
    let asked: BTreeSet<String> = words(text).into_iter().collect();
    let notes: Vec<(&str, BTreeSet<String>)> = notes
        .map(|(id, text)| (id, words(text).into_iter().collect()))
        .collect();
    let mut found: Vec<(&str, f64)> = notes
        .iter()
        .filter_map(|(id, has)| {
            let shared: Vec<&String> = has.intersection(&asked).collect();
            // A word in many decisions says little about any one of them.
            let score: f64 = shared
                .iter()
                .map(|word| 1.0 / notes.iter().filter(|(_, n)| n.contains(*word)).count() as f64)
                .sum();
            (shared.len() > 1 || (shared.len() == 1 && has.len() < 4)).then_some((*id, score))
        })
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.into_iter().map(|(id, _)| id).collect()
}

/// Every skill installed for this person or this project, by the name Claude
/// loads it with.
fn skills(home: &Path, here: &Path) -> Vec<Skill> {
    let claude = home.join(".claude");
    let mut out = vec![];
    let mut add = |dir: PathBuf, before: &str| {
        for dir in folders(&dir) {
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            if let Some(about) = about(&dir.join("SKILL.md")) {
                out.push(Skill {
                    name: format!("{before}{name}"),
                    about,
                });
            }
        }
    };
    for dir in here.ancestors().take_while(|dir| *dir != home) {
        add(dir.join(".claude/skills"), "");
        if dir.join(".git").exists() {
            break;
        }
    }
    add(claude.join("skills"), "");
    for account in folders(&claude.join("skills/synced")) {
        add(account, "anthropic-skills:");
    }
    for dir in plugins(&claude) {
        let named = json(&dir.join(".claude-plugin/plugin.json"));
        if let Some(name) = named["name"].as_str() {
            add(dir.join("skills"), &format!("{name}:"));
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

fn plugins(claude: &Path) -> Vec<PathBuf> {
    let on = json(&claude.join("settings.json"));
    let installed = json(&claude.join("plugins/installed_plugins.json"));
    let installed = installed["plugins"].as_object().into_iter().flatten();
    installed
        .filter(|(name, _)| on["enabledPlugins"][name.as_str()] == true)
        .filter_map(|(_, copies)| Some(copies.as_array()?.last()?["installPath"].as_str()?.into()))
        .chain(
            folders(&claude.join("plugins/synced"))
                .iter()
                .flat_map(|account| folders(account)),
        )
        .collect()
}

fn json(path: &Path) -> serde_json::Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    paths.filter(|path| path.is_dir()).collect()
}

/// What a skill's file says it is for. Nothing when only a person may start it.
fn about(path: &Path) -> Option<String> {
    let mut head = vec![];
    let file = std::fs::File::open(path).ok()?;
    file.take(HEAD).read_to_end(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.lines();
    (lines.next()?.trim_end() == "---").then_some(())?;
    let mut out = String::new();
    let mut inside = false;
    for line in lines.take_while(|line| line.trim_end() != "---") {
        if let Some((key, value)) = line
            .split_once(':')
            .filter(|_| !line.starts_with([' ', '\t']))
        {
            if key == "disable-model-invocation" && value.trim() == "true" {
                return None;
            }
            inside = ["description", "when_to_use"].contains(&key);
            if inside {
                out.push(' ');
                out.push_str(value.trim().trim_start_matches(['>', '|', '-']));
            }
        } else if inside {
            out.push(' ');
            out.push_str(line.trim());
        }
    }
    let out = out.trim().trim_matches(['"', '\'']).trim().to_owned();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Skill> {
        [
            ("xlsx", "Use when a spreadsheet file is the input or output, such as .xlsx or .csv."),
            ("humanizer", "Rewrite AI-sounding text so it reads like the writer. Use when editing prose."),
            ("eng:incident-response", "Run an incident response and write a postmortem of the incident."),
            ("runbook", "Create a runbook for a recurring operational task. Do NOT use for a spreadsheet of tasks."),
            ("sales:forecast", "Generate a weighted sales forecast with a commit and upside breakdown."),
            ("tdd", "Test-driven development. Use to build features test-first."),
            ("capacity-plan", "Plan resource capacity and forecast utilization."),
            ("pdf", "Read, fill or merge PDF files and forms."),
        ]
        .map(|(name, about)| Skill { name: name.into(), about: about.into() })
        .into()
    }

    fn first(text: &str) -> Option<String> {
        let all = some();
        let found = fitting(text, &all);
        found.first().map(|(skill, _)| skill.name.clone())
    }

    #[test]
    fn finds_the_skill_a_request_is_about_and_otherwise_says_nothing() {
        let fits = |text: &str| first(text).unwrap_or_default();
        assert_eq!(
            fits("write a postmortem for the incident last night"),
            "eng:incident-response"
        );
        assert_eq!(fits("fill in this pdf form"), "pdf");
        for text in [
            "yes, go on",
            "rename total to sum in cart.py",
            "",
            "make it blue",
        ] {
            assert_eq!(first(text), None, "{text}");
        }
    }

    #[test]
    fn words_are_joined_by_what_they_mean() {
        assert_eq!(words("createRefund"), words("create refunds"));
        assert_eq!(
            words("replicating replication"),
            ["replic"; 2].map(|_| words("replicate")[0].clone())
        );
        assert_eq!(words("planning"), words("plans"));
    }

    #[test]
    fn a_decision_needs_more_than_one_common_word() {
        let notes = [
            ("a", "Refund amounts are sent in cents"),
            ("b", "Names are stored without spaces"),
        ];
        let ask = |text: &str| relevant(text, notes.into_iter());
        assert_eq!(ask("show the refund amount on the page"), ["a"]);
        assert!(ask("show the refund button").is_empty());
    }

    #[test]
    fn reads_every_kind_of_skill_but_not_those_only_a_person_may_start() {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("code/shop");
        let put = |path: &str, text: &str| {
            let path = home.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        put("code/shop/.git/x", "");
        put(
            "code/shop/.claude/skills/ship/SKILL.md",
            "---\nname: ship\ndescription: >\n  Ships\n  it.\nother: no\n---\nbody",
        );
        put(
            ".claude/skills/mine/SKILL.md",
            "---\ndescription: \"Does mine\"\n---\n",
        );
        put(
            ".claude/skills/never/SKILL.md",
            "---\ndescription: x\ndisable-model-invocation: true\n---\n",
        );
        put("p/on/.claude-plugin/plugin.json", "{\"name\":\"kit\"}");
        put("p/on/skills/go/SKILL.md", "---\ndescription: Goes\n---\n");
        put("p/off/.claude-plugin/plugin.json", "{\"name\":\"off\"}");
        put("p/off/skills/go/SKILL.md", "---\ndescription: Goes\n---\n");
        let at = |name: &str| home.path().join(name).display().to_string();
        put(
            ".claude/plugins/installed_plugins.json",
            &serde_json::json!({ "plugins": {
                "kit@m": [{ "installPath": at("p/on") }],
                "off@m": [{ "installPath": at("p/off") }],
            } })
            .to_string(),
        );
        put(
            ".claude/settings.json",
            r#"{"enabledPlugins":{"kit@m":true,"off@m":false}}"#,
        );
        let found = skills(home.path(), &project);
        let found: Vec<(&str, &str)> = found.iter().map(|s| (&*s.name, &*s.about)).collect();
        assert_eq!(
            found,
            [
                ("kit:go", "Goes"),
                ("mine", "Does mine"),
                ("ship", "Ships it.")
            ]
        );
    }

    #[test]
    fn only_words_that_sound_lasting_are_pointed_out() {
        for text in [
            "From now on write the tests first",
            "No, one should agree. And of course the other one knows more",
            "Fix the header. Always use pnpm here, never npm",
            "we decided to keep refunds in cents",
            "I prefer short answers",
            "I told you to stop adding comments",
            "remember that the staging server is slow",
        ] {
            assert!(lasting(text), "{text}");
        }
        for text in [
            "Why does this always fail?",
            "Add a refund button to the order page",
            "Don't change anything yet",
            "no",
            "do you remember what we did?",
            "the test never finishes, please look",
            "yes, go on",
        ] {
            assert!(!lasting(text), "{text}");
        }
    }

    #[test]
    fn two_notes_are_alike_when_they_say_nearly_the_same() {
        let a = "Refund amounts are stored in cents";
        assert!(alike(a, "The refund amount is stored in whole cents"));
        assert!(!alike(a, "Refund tests use the fake payment server"));
        assert!(!alike("yes", "no"));
    }
}
