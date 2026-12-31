//! Reads a repository through the `git` program. It never changes your files,
//! branches or index; only `share` and `fetch_team` touch doominator's own refs.
//!
//! Starting a program costs more than most of the questions asked here, so one
//! `git cat-file` stays open to read every object.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use tempfile::TempDir;

/// A changed file larger than this is left as it was: reading it again after
/// every edit would cost more than comparing it could tell.
const MAX_FILE: u64 = 10_000_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this is not inside a git repository")]
    NoRepository,
    #[error("there is no branch or commit called {0:?}")]
    Unknown(String),
    #[error("the two sides share no history, so they cannot be compared")]
    NoCommonHistory,
    #[error("this repository has no remote to share through")]
    NoRemote,
    #[error("this is a partial copy of the history; run `git fetch --unshallow` first")]
    Shallow,
    #[error(
        "not connected yet; run `doom invite`, or `doom join LINK` with the link a teammate sent you"
    )]
    NotJoined,
    #[error("{0}")]
    Refused(String),
    #[error("git failed: {0}")]
    Git(String),
    #[error("could not run git: {0}")]
    Io(#[from] std::io::Error),
}

/// Says which version made with a teammate the files hold.
pub const FITTED: &str = "doom-fitted";

/// A file that differs between two trees: its contents by id, `None` where it
/// does not exist or is not a plain file.
pub struct Edit {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub deleted: bool,
}

/// The working copy as it is now, without reading any file.
pub struct Work {
    pub root: PathBuf,
    pub head: String,
    /// Commits whose work is in these files though HEAD does not have them:
    /// a merge not committed yet, or a version made with a teammate.
    joined: Vec<String>,
    pub branch: Option<String>,
    /// Everything that may differ from HEAD, tracked or not.
    files: Vec<String>,
    /// Those of them that Git already keeps.
    pub tracked: Vec<String>,
    /// Changes whenever HEAD or one of those files does.
    pub mark: String,
}

/// A name in the repository and what it points at.
pub struct Ref {
    pub name: String,
    pub commit: String,
    pub at: i64,
    pub tree: String,
    pub parent: String,
    pub author: String,
    /// What follows the first line of the commit message.
    pub note: String,
    pub is_link: bool,
}

pub struct Repo {
    root: PathBuf,
    git_dir: PathBuf,
    /// New objects go here instead of into the repository.
    scratch: TempDir,
    objects: PathBuf,
    reader: RefCell<Option<Reader>>,
}

struct Reader {
    child: Child,
    ask: ChildStdin,
    answer: BufReader<ChildStdout>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Repo {
    pub fn open() -> Result<Self, Error> {
        Self::at(Path::new("."))
    }

    pub fn at(dir: &Path) -> Result<Self, Error> {
        let out = Command::new(doom_p2p::git())
            .current_dir(dir)
            .args(["rev-parse", "--git-path"])
            .args(["objects", "--absolute-git-dir", "--show-toplevel"])
            .output()?;
        let found = text(&out.stdout);
        let mut lines = found.trim_end_matches('\n').splitn(3, '\n');
        let (true, Some(objects), Some(git_dir), Some(root)) = (
            out.status.success(),
            lines.next(),
            lines.next(),
            lines.next(),
        ) else {
            return Err(Error::NoRepository);
        };
        let repo = Self {
            root: root.into(),
            git_dir: git_dir.into(),
            scratch: tempfile::tempdir()?,
            // Git answers this one from where it was asked.
            objects: std::path::absolute(dir.join(objects))?,
            reader: RefCell::new(None),
        };
        std::fs::create_dir(repo.scratch.path().join("objects"))?;
        Ok(repo)
    }

    /// The copy of this project that holds its connection. Worktrees share the
    /// one of the main copy, unless they have their own from before; then the
    /// worktree this runs in is returned too.
    pub fn joined() -> Result<(Self, Option<PathBuf>), Error> {
        Self::joined_at(Path::new("."))
    }

    pub fn joined_at(dir: &Path) -> Result<(Self, Option<PathBuf>), Error> {
        let here = Self::at(dir)?;
        if here.private_dir().join("key").exists() {
            return Ok((here, None));
        }
        let shared = here.run(&["rev-parse", "--git-common-dir"])?;
        let shared = here.root.join(shared.trim_end_matches(['\r', '\n']));
        let main = shared.canonicalize().is_ok_and(|shared| {
            shared.ends_with(".git") && here.git_dir.canonicalize().is_ok_and(|own| own != shared)
        });
        match shared.parent().filter(|_| main).map(Self::at) {
            Some(Ok(main)) => Ok((main, Some(here.root.clone()))),
            _ => Ok((here, None)),
        }
    }

    /// Every working copy of this repository, this one included.
    pub fn worktrees(&self) -> Result<Vec<PathBuf>, Error> {
        let found = self.run(&["worktree", "list", "--porcelain"])?;
        let found = found.lines().filter_map(|l| l.strip_prefix("worktree "));
        Ok(found.map(PathBuf::from).collect())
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

    /// What may have changed since HEAD, from one look at the file system.
    pub fn work(&self) -> Result<Work, Error> {
        self.work_in(&self.root)
    }

    /// The same for another working copy of this repository.
    pub fn work_in(&self, root: &Path) -> Result<Work, Error> {
        let args = ["status", "--porcelain=v2", "--branch", "-z"];
        let more = ["--untracked-files=all", "--no-renames"];
        let mut git = self.git();
        let out = git.current_dir(root).args(args).args(more).output()?;
        if !out.status.success() {
            return Err(Error::Git(text(&out.stderr)));
        }
        let mut head = String::new();
        let mut branch = None;
        let mut files = vec![];
        let mut tracked = vec![];
        for entry in list(&out.stdout) {
            // The path follows a fixed number of fields.
            let fields = match entry.as_bytes()[0] {
                b'1' => 9,
                b'u' => 11,
                b'?' => 2,
                _ => {
                    if let Some(id) = entry.strip_prefix("# branch.oid ") {
                        id.clone_into(&mut head);
                    }
                    if let Some(name) = entry.strip_prefix("# branch.head ") {
                        branch = (name != "(detached)").then(|| name.to_owned());
                    }
                    continue;
                }
            };
            // An untracked folder with its own repository ends in a slash.
            if let Some(path) = entry.splitn(fields, ' ').nth(fields - 1)
                && !path.ends_with('/')
            {
                files.push(path.to_owned());
                if fields != 2 {
                    tracked.push(path.to_owned());
                }
            }
        }
        if head.is_empty() || head.starts_with('(') {
            return Err(Error::Unknown("HEAD".into()));
        }
        files.sort_unstable();
        files.dedup();
        let joined = self.joined_in(root, &head, branch.as_deref())?;
        let mut seen = format!("{head} {}", joined.join(" "));
        for path in &files {
            let _ = match root.join(path).symlink_metadata() {
                Ok(m) => write!(seen, "\0{path}\0{}", crate::system::stamp(&m)),
                Err(_) => write!(seen, "\0{path}\0gone"),
            };
        }
        let mark = blake3::hash(seen.as_bytes()).to_hex().to_string();
        Ok(Work {
            root: root.to_owned(),
            tracked,
            joined,
            head,
            branch,
            files,
            mark,
        })
    }

    fn joined_in(
        &self,
        root: &Path,
        head: &str,
        branch: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        let dir = git_dir(root)?;
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
        let mut joined: Vec<String> = read("MERGE_HEAD").lines().map(str::to_owned).collect();
        // Counts on the branch it was used on, as long as that goes forward.
        if let [on, from, commit] = read(FITTED).lines().collect::<Vec<_>>()[..]
            && on == branch.unwrap_or_default()
            && self.has(from, head)?
            && self.commit(commit).is_ok()
        {
            joined.push(commit.to_owned());
        }
        Ok(joined)
    }

    /// Whether `commit` is part of the history of `of`.
    pub fn has(&self, commit: &str, of: &str) -> Result<bool, Error> {
        let args = ["merge-base", "--is-ancestor", commit, of];
        Ok(self.git().args(args).output()?.status.success())
    }

    /// The commit whose history these files have.
    pub fn base(&self, work: &Work) -> Result<String, Error> {
        if work.joined.is_empty() {
            return Ok(work.head.clone());
        }
        let mut parents = vec![work.head.as_str()];
        parents.extend(work.joined.iter().map(String::as_str));
        // What was joined holds all of HEAD until something is committed on
        // top. It is what both sides go on from, so its files count then.
        let mut from = &work.head;
        for one in &work.joined {
            if self.has(&work.head, one)? {
                from = one;
            }
        }
        self.joint(&self.tree_of(from)?, &parents)
    }

    /// HEAD plus the changed files `wanted` accepts, as a tree.
    pub fn tree(&self, work: &Work, wanted: impl Fn(&str) -> bool) -> Result<String, Error> {
        let files = work.files.iter().filter(|path| {
            let size = work
                .root
                .join(path)
                .symlink_metadata()
                .map_or(0, |m| m.len());
            wanted(path) && size <= MAX_FILE
        });
        // A file can also be gone because a folder took its place.
        let (there, gone): (Vec<&String>, Vec<&String>) = files.partition(|path| {
            let found = work.root.join(path).symlink_metadata();
            found.is_ok_and(|m| !m.is_dir() || work.root.join(path).join(".git").exists())
        });
        if there.is_empty() && gone.is_empty() {
            return self.tree_of(&work.head);
        }
        let index = self.scratch.path().join("index");
        let git = |args: &[&str]| {
            let mut git = self.git();
            git.env("GIT_INDEX_FILE", &index).args(args);
            git.current_dir(&work.root);
            git
        };
        checked(git(&["read-tree", &work.head]).output()?)?;
        for (how, paths) in [("--force-remove", gone), ("--replace", there)] {
            if !paths.is_empty() {
                let paths = paths.iter().fold(String::new(), |all, p| all + p + "\0");
                // Line endings from Windows are not an edit, whatever this
                // Git is set to. A file kept with them stays as it is.
                let args = ["-c", "core.autocrlf=input", "update-index", "--add"];
                let args = [&args[..], &["--remove", how, "-z", "--stdin"]].concat();
                feed(&mut git(&args), paths.as_bytes())?;
            }
        }
        Ok(checked(git(&["write-tree"]).output()?)?.trim().to_owned())
    }

    /// Where two commits parted. More than one after they merged back and forth.
    pub fn starts(&self, one: &str, two: &str) -> Result<Vec<String>, Error> {
        if one == two {
            return Ok(vec![one.to_owned()]);
        }
        let out = self
            .git()
            .args(["merge-base", "--all", one, two])
            .output()?;
        let found: Vec<String> = text(&out.stdout).lines().map(str::to_owned).collect();
        if found.is_empty() {
            return Err(Error::NoCommonHistory);
        }
        Ok(found)
    }

    /// The files git itself could not merge. Nothing is written to the repository.
    pub fn conflicts(&self, one: &str, two: &str) -> Result<Vec<String>, Error> {
        Ok(self.merge(one, two)?.1)
    }

    /// Both sides as one tree, and the files git could not merge. The tree
    /// means nothing when there are any.
    fn merge(&self, one: &str, two: &str) -> Result<(String, Vec<String>), Error> {
        let args = [
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
        ];
        let out = self.git().args(args).args([one, two]).output()?;
        match out.status.code() {
            Some(0 | 1) => {
                let mut files = list(&out.stdout);
                if files.is_empty() {
                    return Err(Error::Git(text(&out.stderr)));
                }
                let tree = files.remove(0);
                // A file whose name became a folder is listed as `name~commit`.
                // That commit is new each time, and would make an old clash
                // look like a new one.
                for file in &mut files {
                    if let Some((name, side)) = file.rsplit_once('~')
                        && (side == one || side == two)
                    {
                        *file = name.to_owned();
                    }
                }
                files.sort_unstable();
                files.dedup();
                Ok((tree, files))
            }
            // It does not know `--write-tree`, which came with Git 2.38.
            Some(129) => self.merge_before_2_38(one, two),
            _ => Err(Error::Git(text(&out.stderr))),
        }
    }

    /// Two of one person's working copies as a single one: a commit that has
    /// the history of both, and its tree. Where Git cannot merge them, the
    /// second one's files count. The same input gives the same commit.
    pub fn combine(&self, one: (&str, &str), two: (&str, &str)) -> Result<(String, String), Error> {
        let first = self.commit_tree(one.1, Some(one.0))?;
        let second = self.commit_tree(two.1, Some(two.0))?;
        let (mut tree, left) = self.merge(&first, &second)?;
        if !left.is_empty() {
            let start = self.tree_of(&self.starts(one.0, two.0)?[0])?;
            tree = self.overlay(one.1, &start, two.1)?;
        }
        let made = self.joint(&tree, &[one.0, two.0])?;
        Ok((made, tree))
    }

    /// A commit with the history of all of these. The same input gives the
    /// same commit.
    pub fn joint(&self, tree: &str, parents: &[&str]) -> Result<String, Error> {
        let show = [&["show", "-s", "--format=%ct"], parents].concat();
        let dates = self.run(&show)?;
        let date = dates.lines().filter_map(|d| d.parse::<i64>().ok()).max();
        let date = format!("@{} +0000", date.unwrap_or_default());
        let mut git = self.git();
        git.args(["commit-tree", tree, "-m", "doominator"])
            .args(parents.iter().flat_map(|parent| ["-p", parent]))
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date);
        Ok(checked(git.output()?)?.trim().to_owned())
    }

    /// `tree` with what changed between two others put over it.
    fn overlay(&self, tree: &str, from: &str, to: &str) -> Result<String, Error> {
        let index = self.scratch.path().join("overlay");
        let git = |args: &[&str]| {
            let mut git = self.git();
            git.env("GIT_INDEX_FILE", &index).args(args);
            git
        };
        checked(git(&["read-tree", tree]).output()?)?;
        let args = ["diff-tree", "-r", "-z", "--no-renames", from, to];
        let changed = list(&self.git().args(args).output()?.stdout);
        let mut entries = String::new();
        for pair in changed.as_chunks::<2>().0 {
            // `:mode mode id id status`, then the path. Mode 0 takes it out.
            if let [_, mode, _, id, _] = pair[0].split(' ').collect::<Vec<_>>()[..] {
                let _ = write!(entries, "{mode} {id}\t{}\0", pair[1]);
            }
        }
        let args = ["update-index", "--add", "--replace", "-z", "--index-info"];
        feed(&mut git(&args), entries.as_bytes())?;
        Ok(checked(git(&["write-tree"]).output()?)?.trim().to_owned())
    }

    /// A merge from older parts of git. It does not follow renamed files, so
    /// it can report a conflict where a newer git finds none.
    fn merge_before_2_38(&self, one: &str, two: &str) -> Result<(String, Vec<String>), Error> {
        let start = self.starts(one, two)?.swap_remove(0);
        let place = tempfile::tempdir_in(self.scratch.path())?;
        let index = place.path().join("index");
        let git = |args: &[&str]| {
            let mut git = self.git();
            git.env("GIT_INDEX_FILE", &index).args(args);
            git
        };
        let args = ["read-tree", "-i", "-m", "--aggressive", &start, one, two];
        checked(git(&args).output()?)?;
        // Each side of a file left to merge: `mode id stage<tab>path`.
        let left = git(&["ls-files", "--unmerged", "-z"]).output()?.stdout;
        let mut open: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for entry in list(&left) {
            if let Some((about, path)) = entry.split_once('\t')
                && let [mode, id, _] = about.split(' ').collect::<Vec<_>>()[..]
            {
                let sides = open.entry(path.to_owned()).or_default();
                sides.push((mode.to_owned(), id.to_owned()));
            }
        }
        let mut files = vec![];
        for (path, sides) in open {
            let is_plain = sides.iter().all(|(mode, _)| mode.starts_with("100"));
            let [(was, base), (mine, ours), (_, theirs)] = &sides[..] else {
                files.push(path);
                continue;
            };
            let mut merge = self.git();
            merge.args(["merge-file", "-p", "-q"]);
            // It takes them as ours, base, theirs.
            for (name, id) in [("ours", ours), ("base", base), ("theirs", theirs)] {
                let file = place.path().join(name);
                std::fs::write(
                    &file,
                    self.git().args(["cat-file", "blob", id]).output()?.stdout,
                )?;
                merge.arg(file);
            }
            let merged = merge.output()?;
            if !is_plain || !merged.status.success() {
                files.push(path);
                continue;
            }
            let id = self.ask(&["hash-object", "-w", "--stdin"], &merged.stdout)?;
            let mode = if mine == was { &sides[2].0 } else { mine };
            let entry = format!("{mode},{},{path}", id.trim());
            checked(git(&["update-index", "--cacheinfo", &entry]).output()?)?;
        }
        if !files.is_empty() {
            return Ok((String::new(), files));
        }
        let tree = checked(git(&["write-tree"]).output()?)?;
        Ok((tree.trim().to_owned(), files))
    }
    /// The files that differ in each pair of trees.
    pub fn edits(&self, pairs: &[(String, String)]) -> Result<Vec<Vec<Edit>>, Error> {
        if pairs.is_empty() {
            return Ok(vec![]);
        }
        let ask = pairs
            .iter()
            .fold(String::new(), |all, (a, b)| all + a + " " + b + "\n");
        let mut git = self.git();
        git.args(["diff-tree", "--stdin", "-r", "-z", "--no-renames"]);
        let out = feed(&mut git, ask.as_bytes())?;
        let mut all: Vec<Vec<Edit>> = vec![];
        let mut fields = list(&out).into_iter();
        // Each file is `:mode mode id id status`, then its path. The first one
        // in each pair follows a line with the two trees.
        while let Some(entry) = fields.next() {
            let mut entry = entry.as_str();
            while let Some((_, rest)) = entry.split_once('\n').filter(|_| !entry.starts_with(':')) {
                all.push(vec![]);
                entry = rest;
            }
            let Some(entry) = entry.strip_prefix(':') else {
                continue;
            };
            let parts: Vec<&str> = entry.split(' ').collect();
            let (Some(path), Some(edits), &[was, is, before, after, how]) =
                (fields.next(), all.last_mut(), &parts[..])
            else {
                return Err(Error::Git("an unexpected list of changes".into()));
            };
            let blob = |mode: &str, id: &str| mode.starts_with("100").then(|| id.to_owned());
            edits.push(Edit {
                path,
                before: blob(was, before),
                after: blob(is, after),
                deleted: how == "D",
            });
        }
        if all.len() != pairs.len() {
            return Err(Error::Git("an incomplete list of changes".into()));
        }
        Ok(all)
    }

    /// Any object by id, or by `commit:path`.
    pub fn object(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let mut reader = self.reader.borrow_mut();
        if reader.is_none() {
            let mut child = self
                .git()
                .args(["cat-file", "--batch"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            *reader = Some(Reader {
                ask: child.stdin.take().expect("stdin is piped"),
                answer: BufReader::new(child.stdout.take().expect("stdout is piped")),
                child,
            });
        }
        let reader = reader.as_mut().expect("just started");
        writeln!(reader.ask, "{name}")?;
        // The answer is `id type size`, a newline, the content and a newline.
        let mut header = String::new();
        reader.answer.read_line(&mut header)?;
        let words: Vec<&str> = header.split_whitespace().collect();
        let [_, _, size] = words[..] else {
            return Ok(None);
        };
        let Ok(size) = size.parse::<usize>() else {
            return Ok(None);
        };
        let mut content = vec![0; size + 1];
        reader.answer.read_exact(&mut content)?;
        content.pop();
        Ok(Some(content))
    }

    /// A text file's content. Nothing for a binary one.
    pub fn content(&self, id: Option<&str>) -> Result<Option<String>, Error> {
        let found = id.map(|id| self.object(id)).transpose()?.flatten();
        Ok(found.and_then(|bytes| String::from_utf8(bytes).ok()))
    }

    pub fn tree_of(&self, commit: &str) -> Result<String, Error> {
        let found = text(&self.object(commit)?.unwrap_or_default());
        let tree = found.lines().next().and_then(|l| l.strip_prefix("tree "));
        tree.map(str::to_owned)
            .ok_or_else(|| Error::Unknown(commit.to_owned()))
    }

    /// A commit holding one file.
    pub fn file_commit(&self, name: &str, content: &[u8]) -> Result<String, Error> {
        let blob = self.ask(&["hash-object", "-w", "--stdin"], content)?;
        let entry = format!("100644 blob {}\t{name}\n", blob.trim());
        let tree = self.ask(&["mktree"], entry.as_bytes())?;
        self.commit_tree(tree.trim(), None)
    }

    pub fn commit_tree(&self, tree: &str, parent: Option<&str>) -> Result<String, Error> {
        let mut args = vec!["commit-tree", tree, "-m", "doominator"];
        args.extend(parent.iter().flat_map(|p| ["-p", p]));
        Ok(self.run(&args)?.trim().to_owned())
    }

    /// Which of these paths are in a tree.
    pub fn among(&self, tree: &str, paths: &[String]) -> Result<Vec<String>, Error> {
        if paths.is_empty() {
            return Ok(vec![]);
        }
        let mut args = vec![
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            "--name-only",
            tree,
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        let found = self.run(&args)?;
        let found = found.split('\0').filter(|path| !path.is_empty());
        Ok(found.map(str::to_owned).collect())
    }

    /// Shared work, with a note for teammates. What is in `more` travels along.
    pub fn work_commit(
        &self,
        tree: &str,
        head: &str,
        more: &[String],
        note: &str,
    ) -> Result<String, Error> {
        let mut args = vec!["commit-tree", tree, "-p", head];
        args.extend(more.iter().flat_map(|one| ["-p", one]));
        args.extend(["-m", "doominator", "-m", note]);
        Ok(self.run(&args)?.trim().to_owned())
    }

    fn ask(&self, args: &[&str], input: &[u8]) -> Result<String, Error> {
        Ok(text(&feed(self.git().args(args), input)?))
    }

    /// A folder for doominator's own files, private to this working copy.
    pub fn private_dir(&self) -> PathBuf {
        self.git_dir.join("doom")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The same for every copy of this project, wherever it was cloned from.
    pub fn first_commits(&self) -> Result<String, Error> {
        if self.run(&["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
            return Err(Error::Shallow);
        }
        let found = self.run(&["rev-list", "--max-parents=0", "HEAD"])?;
        let mut roots: Vec<&str> = found.lines().collect();
        roots.sort_unstable();
        Ok(roots.join(" "))
    }

    /// What Git calls this person, or else what their computer does.
    pub fn user_name(&self) -> String {
        let name = self.run(&["config", "user.name"]).unwrap_or_default();
        if !name.trim().is_empty() {
            return name.trim().to_owned();
        }
        let login = if cfg!(windows) { "USERNAME" } else { "USER" };
        std::env::var(login).unwrap_or_default()
    }

    /// Where this project keeps its own objects.
    pub fn objects(&self) -> &Path {
        &self.objects
    }

    fn remote(&self) -> Result<String, Error> {
        // Linked directly: teammates' computers take the place of a remote.
        if let Some(folder) = doom_p2p::Folder::at(&self.private_dir()) {
            return Ok(folder.store().display().to_string());
        }
        let names = self.run(&["remote"])?;
        let mut names = names.lines();
        let first = names.next().ok_or(Error::NoRemote)?;
        let origin = first == "origin" || names.any(|name| name == "origin");
        Ok(if origin { "origin" } else { first }.to_owned())
    }

    /// Put commits (or nothing, to remove) at doominator's refs on the remote.
    pub fn share(&self, refs: &[(String, Option<String>)]) -> Result<(), Error> {
        // While Git runs a hook, new objects may be in a place of their own.
        let is_plain = std::env::var_os("GIT_ALTERNATE_OBJECT_DIRECTORIES").is_none();
        if let Some(folder) = doom_p2p::Folder::at(&self.private_dir()).filter(|_| is_plain) {
            let fresh = self.scratch.path().join("objects");
            // Whatever is wrong, Git's own way still works or says why not.
            if folder.put(&fresh, refs).is_ok_and(|done| done) {
                return Ok(());
            }
        }
        let remote = self.remote()?;
        // Skips the person's own push hooks, which may run a whole test suite.
        let mut push = self.git();
        push.args(["push", "--quiet", "--no-verify", "--force", &remote]);
        for (name, commit) in refs {
            push.arg(format!("{}:{name}", commit.as_deref().unwrap_or("")));
        }
        checked(silent(&mut push).output()?).map(|_| ())
    }

    /// Whether what teammates share is all here already.
    fn has_all(&self, folder: &doom_p2p::Folder) -> Result<bool, Error> {
        let format = "--format=%(refname:lstrip=2) %(objectname)";
        let me = folder.me().map_err(crate::direct::refused)?;
        let me = doom_p2p::hex(&me.0);
        let here = self.run(&["for-each-ref", format, "refs/doom-team"])?;
        let here = here.lines().filter_map(|line| line.split_once(' '));
        let here: BTreeMap<_, _> = here.filter(|(name, _)| !name.ends_with(&me)).collect();
        let theirs = folder.theirs().map_err(crate::direct::refused)?;
        let theirs: BTreeMap<_, _> = theirs.iter().map(|(a, b)| (&**a, &**b)).collect();
        Ok(here == theirs)
    }

    pub fn fetch_team(&self) -> Result<(), Error> {
        let direct = doom_p2p::Folder::at(&self.private_dir());
        if direct.is_some_and(|folder| self.has_all(&folder).is_ok_and(|all| all)) {
            return Ok(());
        }
        let remote = self.remote()?;
        // Objects must outlive this run, so this one uses the real repository.
        let mut fetch = Command::new(doom_p2p::git());
        fetch
            .current_dir(&self.root)
            .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
            .args(["--no-recurse-submodules", "--no-auto-maintenance", &remote])
            .args([
                "+refs/doom/log/*:refs/doom-team/log/*",
                "+refs/doom/work/*:refs/doom-team/work/*",
            ])
            .arg("--prune");
        checked(silent(&mut fetch).output()?).map(|_| ())
    }

    /// Names that match `patterns`, with what they point at.
    pub fn refs(&self, options: &[&str], patterns: &[&str]) -> Result<Vec<Ref>, Error> {
        // Authors choose names and messages, so a zero byte ends each field.
        let format = "--format=%(refname)%00%(objectname)%00%(committerdate:unix)%00%(tree)%00%(parent)%00%(authorname)%00%(symref)%00%(contents:body)%00";
        let args = ["for-each-ref", format];
        let found = self
            .git()
            .args(args)
            .args(options)
            .args(patterns)
            .output()?;
        let found = checked(found)?;
        let fields: Vec<&str> = found.split('\0').collect();
        let parse = |[name, commit, at, tree, parent, author, link, note]: &[&str; 8]| {
            Some(Ref {
                name: name.trim_start_matches('\n').to_owned(),
                commit: (*commit).to_owned(),
                at: at.parse().ok()?,
                tree: (*tree).to_owned(),
                parent: parent.split(' ').next().unwrap_or_default().to_owned(),
                author: (*author).to_owned(),
                note: note.trim().to_owned(),
                is_link: !link.is_empty(),
            })
        };
        Ok(fields.as_chunks().0.iter().filter_map(parse).collect())
    }

    /// Both sides' work merged into a new folder, or the files Git cannot merge.
    pub fn merged_copy(&self, one: &str, two: &str) -> Result<Result<TempDir, Vec<String>>, Error> {
        let (tree, files) = self.merge(one, two)?;
        if !files.is_empty() {
            return Ok(Err(files));
        }
        let copy = tempfile::Builder::new().prefix("doom-try-").tempdir()?;
        let index = self.scratch.path().join("merged");
        let prefix = format!("--prefix={}/", copy.path().display());
        for args in [
            vec!["read-tree", tree.trim()],
            vec!["checkout-index", "--all", &prefix],
        ] {
            checked(
                self.git()
                    .env("GIT_INDEX_FILE", &index)
                    .args(args)
                    .output()?,
            )?;
        }
        Ok(Ok(copy))
    }

    /// These files as a repository of their own, on `commit`. It borrows this
    /// one's objects but has no remote, no hooks and no connection to a team.
    pub fn copy(&self, to: &Path, commit: &str) -> Result<(), Error> {
        std::fs::create_dir_all(to)?;
        let format = self.run(&["rev-parse", "--show-object-format"])?;
        let format = format!("--object-format={}", format.trim());
        plain(to, &["init", "--quiet", "--template=", &format])?;
        let objects = to.join(".git/objects");
        std::fs::create_dir_all(objects.join("info"))?;
        // Git reads this file with forward slashes on every system.
        let from = self.objects.display().to_string().replace('\\', "/");
        std::fs::write(objects.join("info/alternates"), from + "\n")?;
        copy_all(&self.scratch.path().join("objects"), &objects)?;
        std::fs::create_dir_all(to.join(".git/info"))?;
        std::fs::write(
            to.join(".git/info/exclude"),
            "/node_modules\n/.venv\n/venv\n",
        )?;
        for (name, value) in [
            ("core.hooksPath", "/dev/null"),
            ("user.name", "doominator"),
            ("user.email", "doominator"),
            ("commit.gpgSign", "false"),
            ("merge.conflictStyle", "diff3"),
        ] {
            plain(to, &["config", name, value])?;
        }
        plain(to, &["checkout", "--quiet", "-B", "doominator", commit])?;
        Ok(())
    }

    /// Keep a commit that was made in a copy.
    pub fn take(&self, copy: &Path, commit: &str, name: &str) -> Result<(), Error> {
        plain(copy, &["update-ref", "refs/heads/result", commit])?;
        let mut fetch = Command::new(doom_p2p::git());
        fetch
            .current_dir(&self.root)
            .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
            .args(["--no-recurse-submodules", "--no-auto-maintenance"])
            .arg(copy)
            .arg(format!("+refs/heads/result:{name}"));
        checked(silent(&mut fetch).output()?).map(|_| ())
    }

    pub fn drop_ref(&self, name: &str) -> Result<(), Error> {
        plain(&self.root, &["update-ref", "-d", name]).map(|_| ())
    }

    /// The latest work that reached `main`: what it was called, and when.
    pub fn landed(&self, main: &str) -> Result<Vec<(String, i64)>, Error> {
        let args = ["log", "--first-parent", "--max-count=5", "--since=7.days"];
        let found = self
            .git()
            .args(args)
            .args(["--format=%ct%x00%s%x00%b%x01", main])
            .output()?;
        let found = checked(found)?;
        let read = |entry: &str| {
            let mut fields = entry.trim_start().splitn(3, '\0');
            let at = fields.next()?.parse().ok()?;
            let title = fields.next()?;
            // GitHub puts the title of a pull request below its own line.
            let body = fields.next()?.lines().find(|line| !line.trim().is_empty());
            let title = match body {
                Some(body) if title.starts_with("Merge pull request ") => body,
                _ => title,
            };
            Some((title.to_owned(), at))
        };
        Ok(found.split('\u{1}').filter_map(read).collect())
    }

    /// Put `result` into a working copy: what changed on both sides since
    /// `start`, joined. Everything it changes is kept in `keep` first.
    pub fn bring_in(
        &self,
        work: &Work,
        start: &str,
        result: &str,
        keep: &Path,
    ) -> Result<Vec<String>, Error> {
        let tree = self.tree(work, |_| true)?;
        let now = self.commit_tree(&tree, Some(start))?;
        let (merged, left) = self.merge(&now, result)?;
        let refuse = |files: &[String]| {
            Err(Error::Refused(format!(
                "you changed the same lines since: {}. Fit it together again",
                files.join(", ")
            )))
        };
        if !left.is_empty() {
            return refuse(&left);
        }
        let args = ["diff-tree", "-r", "-z", "--no-renames", "--name-only"];
        let changed = self.git().args(args).args([&tree, &merged]).output()?;
        let changed = list(&changed.stdout);
        let known = self.names(&tree, &changed)?;
        let stays = self.names(&merged, &changed)?;
        // One that Git ignores is in no tree, so nothing above looked at it.
        let hidden: Vec<String> = changed
            .iter()
            .filter(|path| !known.contains(*path))
            .filter(|path| work.root.join(path).symlink_metadata().is_ok())
            .cloned()
            .collect();
        if !hidden.is_empty() {
            return refuse(&hidden);
        }
        for path in &known {
            let to = keep.join(path);
            std::fs::create_dir_all(to.parent().expect("it is in a folder"))?;
            // A link is kept by Git alone, and a folder is another repository.
            let from = work.root.join(path);
            if from.symlink_metadata().is_ok_and(|about| about.is_file()) {
                std::fs::copy(from, to)?;
            }
        }
        for path in changed.iter().filter(|path| !stays.contains(*path)) {
            std::fs::remove_file(work.root.join(path))?;
        }
        let index = self.scratch.path().join("result");
        let git = |args: &[&str]| {
            let mut git = self.git();
            git.env("GIT_INDEX_FILE", &index).args(args);
            git.current_dir(&work.root);
            git
        };
        checked(git(&["read-tree", &merged]).output()?)?;
        let paths = stays.iter().fold(String::new(), |all, p| all + p + "\0");
        feed(
            &mut git(&["checkout-index", "--force", "-z", "--stdin"]),
            paths.as_bytes(),
        )?;
        Ok(changed)
    }

    /// Which of these paths a tree has.
    fn names(
        &self,
        tree: &str,
        paths: &[String],
    ) -> Result<std::collections::BTreeSet<String>, Error> {
        // Asked for all at once: a long list does not fit on a command line.
        let args = ["ls-tree", "-r", "-z", "--full-tree", "--name-only", tree];
        let all = list(&self.git().args(args).output()?.stdout);
        let wanted: std::collections::BTreeSet<&String> = paths.iter().collect();
        Ok(all
            .into_iter()
            .filter(|path| wanted.contains(path))
            .collect())
    }

    /// Tell Git these files hold a merge with `other`, for the next commit to
    /// record. Files it did not know before stay unknown to it.
    pub fn start_merge(
        &self,
        work: &Work,
        changed: &[String],
        other: &str,
        name: &str,
    ) -> Result<(), Error> {
        let paths = changed.iter().chain(&work.tracked);
        let paths = paths.fold(String::new(), |all, p| all + p + "\0");
        let mut git = Command::new(doom_p2p::git());
        git.current_dir(&work.root)
            .args(["update-index", "--add", "--remove", "-z", "--stdin"]);
        feed(&mut git, paths.as_bytes())?;
        let dir = git_dir(&work.root)?;
        std::fs::write(dir.join("MERGE_MSG"), format!("Merge {name}\n"))?;
        std::fs::write(dir.join("MERGE_MODE"), "no-ff")?;
        std::fs::write(dir.join("MERGE_HEAD"), format!("{other}\n"))?;
        Ok(())
    }

    /// Remember that these files hold a version made with a teammate.
    pub fn start_from(&self, work: &Work, commit: &str) -> Result<(), Error> {
        let on = work.branch.as_deref().unwrap_or_default();
        let text = format!("{on}\n{}\n{commit}\n", work.head);
        std::fs::write(git_dir(&work.root)?.join(FITTED), text)?;
        Ok(())
    }

    fn git(&self) -> Command {
        let mut git = Command::new(doom_p2p::git());
        let mut others = OsString::from(&self.objects);
        if let Some(more) = std::env::var_os("GIT_ALTERNATE_OBJECT_DIRECTORIES") {
            others.push(crate::system::LIST);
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

/// Where a working copy keeps what is its own.
pub fn git_dir(root: &Path) -> Result<PathBuf, Error> {
    let dir = root.join(".git");
    if dir.is_dir() {
        return Ok(dir);
    }
    let text = std::fs::read_to_string(dir)?;
    let to = text.trim().strip_prefix("gitdir:").unwrap_or_default();
    Ok(root.join(to.trim()))
}

/// Something half done here that a merge would get mixed up with.
pub fn is_busy(root: &Path) -> Result<bool, Error> {
    let dir = git_dir(root)?;
    let names = ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"];
    let more = ["rebase-merge", "rebase-apply"];
    Ok(names
        .iter()
        .chain(&more)
        .any(|name| dir.join(name).exists()))
}

/// Git in another folder, whatever was set around doominator.
pub fn plain(dir: &Path, args: &[&str]) -> Result<String, Error> {
    let mut git = Command::new(doom_p2p::git());
    for name in doom_p2p::NOT_OURS {
        git.env_remove(name);
    }
    checked(silent(git.current_dir(dir).args(args)).output()?)
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for one in std::fs::read_dir(from)? {
        let one = one?;
        let to = to.join(one.file_name());
        if one.file_type()?.is_dir() {
            copy_all(&one.path(), &to)?;
        } else if !to.exists() {
            std::fs::copy(one.path(), to)?;
        }
    }
    Ok(())
}

/// Never asks for a password: with nobody watching, it would hang.
fn silent(git: &mut Command) -> &mut Command {
    git.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "false")
        .env("SSH_ASKPASS", "false")
        .env("SSH_ASKPASS_REQUIRE", "force")
        .stdin(Stdio::null())
}

/// Run `git` on `input`. Written from another thread, or both sides could wait
/// on full pipes.
fn feed(git: &mut Command, input: &[u8]) -> Result<Vec<u8>, Error> {
    let mut child = git
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdin.take().expect("stdin is piped");
    let out = std::thread::scope(|scope| {
        let writer = scope.spawn(move || pipe.write_all(input));
        let out = child.wait_with_output();
        // When git stopped reading early, its own message says why.
        let _ = writer.join().expect("the writer does not panic");
        out
    })?;
    if !out.status.success() {
        return Err(Error::Git(text(&out.stderr)));
    }
    Ok(out.stdout)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_git_merges_the_same_way() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let who = [
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "core.autocrlf=false",
            ];
            let out = Command::new("git")
                .current_dir(dir.path())
                .args(who)
                .args(args)
                .output();
            let out = out.unwrap();
            assert!(out.status.success(), "{args:?} {}", text(&out.stderr));
        };
        let put = |name: &str, what: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, what).unwrap();
        };
        let long = |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n7\n8\n{last}\n");
        git(&["init", "-q", "-b", "main"]);
        for name in [
            "both.txt",
            "clash.txt",
            "gone.txt",
            "left.txt",
            "d/same.txt",
        ] {
            put(name, &long("1", "9"));
        }
        git(&["add", "."]);
        git(&["commit", "-qm", "start"]);
        for (side, first, last) in [("one", "one", "9"), ("two", "1", "two")] {
            git(&["switch", "-qc", side, "main"]);
            put("both.txt", &long(first, last));
            put("d/same.txt", &long("same", "9"));
            put(&format!("new-{side}.txt"), side);
            git(&["add", "."]);
            git(&["commit", "-qm", side]);
        }
        let repo = Repo::at(dir.path()).unwrap();
        let both = |repo: &Repo| {
            let ids = ["one", "two"].map(|side| repo.commit(side).unwrap());
            (
                repo.merge(&ids[0], &ids[1]).unwrap(),
                repo.merge_before_2_38(&ids[0], &ids[1]).unwrap(),
            )
        };
        let (new, old) = both(&repo);
        assert_eq!(new.1, [""; 0]);
        assert_eq!(new, old);

        put("clash.txt", &long("two", "9"));
        git(&["rm", "-q", "gone.txt", "left.txt"]);
        put("added.txt", "two");
        git(&["add", "."]);
        git(&["commit", "-qm", "two again"]);
        git(&["switch", "-q", "one"]);
        put("clash.txt", &long("one", "9"));
        put("gone.txt", &long("changed", "9"));
        put("added.txt", "one");
        git(&["add", "."]);
        git(&["commit", "-qm", "one again"]);
        let (new, old) = both(&repo);
        assert_eq!(new.1, ["added.txt", "clash.txt", "gone.txt"]);
        assert_eq!(new.1, old.1);
    }
}
