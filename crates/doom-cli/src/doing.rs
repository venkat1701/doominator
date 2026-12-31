//! What this person is working on, in one line their team can see.
//!
//! It comes from what they typed to Claude, so anything that might be a
//! secret is held back, and they can change it or hide it.

use serde::{Deserialize, Serialize};

const MOST: usize = 120;
/// Shorter than this is a reply such as "yes, go on", not a new task.
const FEWEST_WORDS: usize = 4;
/// Ways to start a reply. They don't count towards a task's length.
const REPLIES: [&str; 20] = [
    "yes", "yeah", "yep", "no", "ok", "okay", "sure", "cool", "great", "nice", "right", "thanks",
    "please", "then", "and", "go ahead", "go on", "do it", "do that", "merge it",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    pub text: Option<String>,
    /// The person chose to share nothing, until they say otherwise.
    pub hidden: bool,
    /// The latest task looked like it held a secret, so it was not shared.
    pub held: bool,
}

impl Doing {
    /// What teammates get.
    pub fn shared(&self) -> Option<&str> {
        self.text.as_deref().filter(|_| !self.hidden)
    }

    /// Take a new task from what the person typed.
    pub fn hear(&mut self, typed: &str) {
        let Some(line) = first_line(typed) else {
            return;
        };
        if looks_secret(typed) {
            (self.text, self.held) = (None, true);
        } else if is_task(&line) {
            (self.text, self.held) = (Some(line), false);
        }
    }
}

fn is_task(line: &str) -> bool {
    let line = line.to_lowercase();
    let mut rest = line.as_str();
    while let Some(after) = REPLIES.iter().find_map(|reply| {
        rest.strip_prefix(reply)
            .filter(|after| !after.starts_with(char::is_alphanumeric))
    }) {
        rest = after.trim_start_matches(|c: char| !c.is_alphanumeric());
    }
    // A pasted command is mostly an address and symbols.
    rest.split_whitespace()
        .filter(|word| !word.contains("://") && word.contains(char::is_alphabetic))
        .count()
        >= FEWEST_WORDS
}

pub fn first_line(typed: &str) -> Option<String> {
    let line = typed
        .lines()
        .find(|line| line.chars().any(char::is_alphabetic))?;
    let mut out = String::new();
    for word in line.split_whitespace() {
        let word: String = word.chars().filter(|c| !c.is_control()).collect();
        let word = if is_address(&word) { "(email)" } else { &word };
        if out.chars().count() + word.chars().count() + 1 > MOST {
            out.push('…');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    Some(out)
}

pub fn is_address(word: &str) -> bool {
    word.split_once('@').is_some_and(|(_, at)| at.contains('.'))
}

/// Guesses on the careful side: a task wrongly held back costs little.
pub fn looks_secret(text: &str) -> bool {
    const STARTS: [&str; 11] = [
        "sk-",
        "sk_",
        "ghp_",
        "gho_",
        "ghs_",
        "github_pat_",
        "AKIA",
        "xox",
        "AIza",
        "eyJ",
        "-----BEGIN",
    ];
    const NAMES: [&str; 8] = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "api_key",
        "key",
    ];
    let words: Vec<&str> = text.split_whitespace().collect();
    let named = words.iter().enumerate().any(|(i, word)| {
        let word = word.to_lowercase();
        let name = word.trim_end_matches([':', '=']);
        let is_name = NAMES.iter().any(|n| name.ends_with(n));
        let gives =
            name.len() < word.len() || matches!(words.get(i + 1), Some(&("is" | "=" | ":" | "=>")));
        let joined = NAMES.iter().any(|n| {
            word.split_once([':', '='])
                .is_some_and(|(before, after)| before.ends_with(n) && !after.is_empty())
        });
        (is_name && gives) || joined
    });
    named
        || words.iter().any(|word| {
            let bare = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
            let digits = bare.chars().filter(char::is_ascii_digit).count();
            let letters = bare.chars().filter(char::is_ascii_alphabetic).count();
            let is_path = bare.contains('/') || bare.contains('.');
            STARTS.iter().any(|start| bare.starts_with(start))
                || digits >= 9
                || (word.contains("://") && word.contains('@'))
                || (bare.len() >= 20 && digits >= 3 && letters >= 3 && !is_path)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_one_short_line() {
        let long = format!("\n  Add   rate limits {}\nsecond line", "word ".repeat(60));
        let line = first_line(&long).unwrap();
        assert!(line.starts_with("Add rate limits word"));
        assert!(line.chars().count() <= MOST + 1 && line.ends_with('…'));
        assert_eq!(
            first_line("mail maya@example.com about it").unwrap(),
            "mail (email) about it"
        );
        assert_eq!(first_line(" \n--\n"), None);
    }

    #[test]
    fn a_short_reply_keeps_the_task() {
        let mut doing = Doing::default();
        doing.hear("Add rate limits to sign-in");
        doing.hear("yes, go on");
        assert_eq!(doing.shared(), Some("Add rate limits to sign-in"));
    }

    #[test]
    fn a_long_yes_or_a_pasted_command_keeps_the_task() {
        let mut doing = Doing::default();
        doing.hear("Add rate limits to sign-in");
        for reply in [
            "Cool do it, yes add numbers",
            "Go ahead, merge it then",
            "irm https://example.com/releases/latest/install.ps1 | iex",
        ] {
            doing.hear(reply);
            assert_eq!(
                doing.shared(),
                Some("Add rate limits to sign-in"),
                "{reply}"
            );
        }
        for task in [
            "yes, update the architecture page and write the plan",
            "Go through every page and list what is wrong",
            "okay fix the login page on small phones",
        ] {
            doing.hear(task);
            assert_eq!(doing.shared(), Some(task));
        }
    }

    #[test]
    fn anything_like_a_secret_is_held_back() {
        for text in [
            "log in with password: hunter2 and check it",
            "the password is hunter2, try signing in",
            "set API_KEY=abc and run the tests",
            "use sk-ant-abc for the call to Claude",
            "try postgres://me:pw@db/app for this one",
            "call the patient on 9876543210 about it",
            "deploy with 8f3a9c2b7d1e4f6a8b0c please now",
            "fix this page\ntoken: abcdef",
        ] {
            assert!(looks_secret(text), "{text}");
            let mut doing = Doing::default();
            doing.hear("Add rate limits to sign-in");
            doing.hear(text);
            assert_eq!((doing.shared(), doing.held), (None, true), "{text}");
        }
        for text in [
            "Add a password reset page to the site",
            "Fix the token refresh in src/auth/token_store2024.rs",
            "Sort the keys in the settings list",
            "Upgrade to version 2.13.4 of the parser",
        ] {
            assert!(!looks_secret(text), "{text}");
        }
    }
}
