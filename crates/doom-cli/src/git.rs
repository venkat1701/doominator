//! Reads a repository through the `git` program, and never changes it.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this is not inside a git repository")]
    NoRepository,
    #[error("there is no branch or commit called {0:?}")]
    Unknown(String),
    #[error("the two sides share no history, so they cannot be compared")]
    NoCommonHistory,
    #[error("git failed: {0}")]
    Git(String),
    #[error("could not run git: {0}")]
    Io(#[from] std::io::Error),
}

/// A file as it was, and as one side left it. `None` where it does not exist.
pub struct Edit {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

pub struct Repo {
    root: PathBuf,
    /// New objects go here instead of into the repository.
    scratch: TempDir,
    objects: PathBuf,
}

impl Repo {
    pub fn open() -> Result<Self, Error> {
        let ask = |args: &[&str]| -> Result<PathBuf, Error> {
            let out = Command::new("git").arg("rev-parse").args(args).output()?;
            if !out.status.success() {
                return Err(Error::NoRepository);
            }
            Ok(text(&out.stdout).trim_end_matches('\n').into())
        };
        let repo = Self {
            root: ask(&["--show-toplevel"])?,
            scratch: tempfile::tempdir()?,
            objects: ask(&["--path-format=absolute", "--git-path", "objects"])?,
        };
        std::fs::create_dir(repo.scratch.path().join("objects"))?;
        Ok(repo)
    }

    pub fn commit(&self, name: &str) -> Result<String, Error> {
        let wanted = format!("{name}^{{commit}}");
        let args = ["rev-parse", "--verify", "--quiet", "--end-of-options"];
        let out = self.git().args(args).arg(wanted).output()?;
        if !out.status.success() {
            return Err(Error::Unknown(name.to_owned()));
        }
        Ok(text(&out.stdout).trim().to_owned())
    }

    /// The files as they are now, committed or not, as a temporary commit.
    pub fn working_tree(&self) -> Result<String, Error> {
        let head = self.commit("HEAD")?;
        let index = self.scratch.path().join("index");
        let real = self.run(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
        // Starting from the real index saves reading unchanged files again.
        match std::fs::copy(real.trim_end_matches('\n'), &index) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let run = |args: &[&str]| {
            let out = self.git().env("GIT_INDEX_FILE", &index).args(args).output();
            checked(out?)
        };
        run(&["add", "--all"])?;
        let tree = run(&["write-tree"])?;
        let commit = run(&["commit-tree", tree.trim(), "-p", &head, "-m", "now"])?;
        Ok(commit.trim().to_owned())
    }

    pub fn common_start(&self, one: &str, two: &str) -> Result<String, Error> {
        let out = self.git().args(["merge-base", one, two]).output()?;
        match text(&out.stdout).trim() {
            "" => Err(Error::NoCommonHistory),
            base => Ok(base.to_owned()),
        }
    }

    /// The files git itself could not merge. Nothing is written to the repository.
    pub fn conflicts(&self, one: &str, two: &str) -> Result<Vec<String>, Error> {
        let args = [
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
        ];
        let out = self.git().args(args).args([one, two]).output()?;
        match out.status.code() {
            Some(0) => Ok(vec![]),
            Some(1) => {
                // The first entry is the merged tree.
                let mut files = list(&out.stdout).split_off(1);
                files.dedup();
                Ok(files)
            }
            _ => Err(Error::Git(text(&out.stderr))),
        }
    }

    /// The source files that differ between two commits. Skips binary files.
    pub fn edits(&self, from: &str, to: &str) -> Result<Vec<Edit>, Error> {
        let args = [
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--no-commit-id",
            from,
            to,
        ];
        let out = self.git().args(args).output()?;
        if !out.status.success() {
            return Err(Error::Git(text(&out.stderr)));
        }
        let fields = list(&out.stdout);
        // Each file is `:mode mode id id status`, then its path.
        let found: Vec<(String, Option<String>, Option<String>)> = fields
            .as_chunks()
            .0
            .iter()
            .map(|[entry, path]| {
                let parts: Vec<&str> = entry.trim_start_matches(':').split(' ').collect();
                let blob = |mode: usize, id: usize| {
                    let file = parts.get(mode).is_some_and(|m| m.starts_with("100"));
                    file.then(|| parts.get(id).map(|id| (*id).to_owned()))
                        .flatten()
                };
                (path.clone(), blob(0, 2), blob(1, 3))
            })
            .collect();
        let wanted = found.iter().flat_map(|(_, a, b)| [a, b]).flatten();
        let contents = self.read(wanted.cloned().collect())?;
        let get = |id: Option<String>| id.and_then(|id| contents.get(&id).cloned());
        Ok(found
            .into_iter()
            .map(|(path, before, after)| Edit {
                path,
                before: get(before),
                after: get(after),
            })
            .collect())
    }

    fn read(&self, ids: Vec<String>) -> Result<BTreeMap<String, String>, Error> {
        let mut child = self
            .git()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().expect("stdin is piped");
        // Written from another thread, or both sides could wait on full pipes.
        let request = ids.join("\n") + "\n";
        let writer = std::thread::spawn(move || input.write_all(request.as_bytes()));
        let mut output = vec![];
        let mut pipe = child.stdout.take().expect("stdout is piped");
        pipe.read_to_end(&mut output)?;
        child.wait()?;
        writer.join().expect("the writer does not panic")?;
        let mut found = BTreeMap::new();
        let mut rest = &output[..];
        // Each answer is `id type size`, a newline, the content and a newline.
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            let header = text(&rest[..end]);
            rest = &rest[end + 1..];
            let mut words = header.split(' ');
            let (id, size) = (words.next(), words.nth(1).and_then(|n| n.parse().ok()));
            let (Some(id), Some(size)) = (id, size) else {
                continue;
            };
            let content = rest.get(..size).unwrap_or_default();
            if let Ok(content) = std::str::from_utf8(content) {
                found.insert(id.to_owned(), content.to_owned());
            }
            rest = rest.get(size + 1..).unwrap_or_default();
        }
        Ok(found)
    }

    fn git(&self) -> Command {
        let mut git = Command::new("git");
        let mut others = OsString::from(&self.objects);
        if let Some(more) = std::env::var_os("GIT_ALTERNATE_OBJECT_DIRECTORIES") {
            others.push(":");
            others.push(more);
        }
        git.current_dir(&self.root)
            .env("GIT_OBJECT_DIRECTORY", self.scratch.path().join("objects"))
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", others)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .envs(["AUTHOR", "COMMITTER"].map(|who| (format!("GIT_{who}_NAME"), "doominator")))
            .envs(["AUTHOR", "COMMITTER"].map(|who| (format!("GIT_{who}_EMAIL"), "doominator")));
        git
    }

    fn run(&self, args: &[&str]) -> Result<String, Error> {
        checked(self.git().args(args).output()?)
    }
}

fn checked(out: Output) -> Result<String, Error> {
    if !out.status.success() {
        return Err(Error::Git(text(&out.stderr)));
    }
    Ok(text(&out.stdout))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn list(bytes: &[u8]) -> Vec<String> {
    let entries = bytes.split(|&b| b == 0).filter(|entry| !entry.is_empty());
    entries.map(text).collect()
}
