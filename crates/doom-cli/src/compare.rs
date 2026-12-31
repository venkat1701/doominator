//! Compares one person's work with many others', doing shared work once.

use crate::git::{Edit, Error, Repo};
use doom_map::{Change, Clash, Effect, changes, clashes};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Someone's files, and where in the history they work from.
pub struct Snapshot {
    /// The commit whose history counts.
    pub at: String,
    pub tree: String,
    /// Those files as a commit, made only when Git has to try a merge.
    commit: OnceCell<String>,
}

impl Snapshot {
    pub fn new(at: String, tree: String, commit: Option<String>) -> Self {
        Self {
            at,
            tree,
            commit: commit.map_or_else(OnceCell::new, OnceCell::from),
        }
    }

    pub fn commit(&self, repo: &Repo) -> Result<&str, Error> {
        if self.commit.get().is_none() {
            let made = repo.commit_tree(&self.tree, Some(&self.at))?;
            let _ = self.commit.set(made);
        }
        Ok(self.commit.get().expect("just made"))
    }
}

/// What changed between two trees.
#[derive(Default)]
pub struct Side {
    pub changes: Vec<Change>,
    /// Every file that differs, and whether it was deleted.
    pub files: BTreeMap<String, bool>,
}

type Pair = (String, String);

pub struct Comparison<'a> {
    repo: &'a Repo,
    sides: RefCell<BTreeMap<Pair, Rc<Side>>>,
    starts: RefCell<BTreeMap<Pair, Rc<Vec<String>>>>,
}

impl<'a> Comparison<'a> {
    pub fn new(repo: &'a Repo) -> Self {
        Self {
            repo,
            sides: RefCell::default(),
            starts: RefCell::default(),
        }
    }

    /// Read what these comparisons will need in one go. A side that cannot be
    /// read is left for its own comparison to report.
    pub fn prepare(&self, meetings: &[(&Snapshot, &Snapshot)], main: Option<&str>) {
        let mut pairs = BTreeSet::new();
        let mut add = |start: Option<&String>, side: &Snapshot| {
            if let Some(Ok(tree)) = start.map(|start| self.repo.tree_of(start)) {
                pairs.insert((tree, side.tree.clone()));
            }
        };
        for (one, two) in meetings {
            if let Ok(starts) = self.starts(&one.at, &two.at) {
                add(starts.first(), one);
                add(starts.first(), two);
            }
        }
        for one in meetings.iter().flat_map(|(one, two)| [one, two]) {
            if let Some(Ok(starts)) = main.map(|main| self.starts(main, &one.at)) {
                add(starts.first(), one);
            }
        }
        let pairs: Vec<Pair> = pairs.into_iter().collect();
        let Ok(edits) = self.repo.edits(&pairs) else {
            return;
        };
        if let Ok(sides) = self.read(edits) {
            let sides = pairs.into_iter().zip(sides.into_iter().map(Rc::new));
            self.sides.borrow_mut().extend(sides);
        }
    }

    /// Clashes between two people's work, and the files Git cannot merge.
    pub fn find(
        &self,
        mine: &Snapshot,
        theirs: &Snapshot,
    ) -> Result<(Vec<Clash>, Vec<String>), Error> {
        let starts = self.starts(&mine.at, &theirs.at)?;
        let start = &starts[0];
        let (one, two) = (self.side(start, mine)?, self.side(start, theirs)?);
        let found = clashes(&one.changes, &two.changes);
        let conflicts = if starts.len() == 1 && apart(&one.files, &two.files) {
            vec![]
        } else {
            let (one, two) = (mine.commit(self.repo)?, theirs.commit(self.repo)?);
            self.repo.conflicts(one, two)?
        };
        Ok((found, conflicts))
    }

    /// Like `find`, but only what is between these two. Someone who has all of
    /// main carries its changes too, and those are main's to clash with.
    pub fn between(
        &self,
        first: &Snapshot,
        second: &Snapshot,
        main: Option<&str>,
    ) -> Result<(Vec<Clash>, Vec<String>), Error> {
        let (mut found, mut conflicts) = self.find(first, second)?;
        let own = |side| main.and_then(|main| self.since(main, side).ok());
        if let (Some(one), Some(two)) = (own(first), own(second)) {
            found.retain(|clash| {
                let made = |side: &Side| {
                    let is_it = |c: &Change| c.path == clash.path && c.name == clash.name;
                    side.changes.iter().any(is_it)
                };
                let uses = |side: &Side| {
                    let is_it = |c: &Change| {
                        clash.used_by.iter().any(|by| {
                            by.strip_prefix(c.path.as_str()).is_some_and(|rest| {
                                rest.is_empty() || rest.strip_prefix('#') == Some(c.name.as_str())
                            })
                        })
                    };
                    side.changes.iter().any(is_it)
                };
                match (&clash.effect, clash.by_first) {
                    (Effect::BothChange | Effect::BothAdd | Effect::RemovedVersusChanged, _) => {
                        made(&one) && made(&two)
                    }
                    (_, true) => made(&one) && uses(&two),
                    (_, false) => made(&two) && uses(&one),
                }
            });
            conflicts.retain(|file| one.files.contains_key(file) && two.files.contains_key(file));
        }
        Ok((found, conflicts))
    }

    /// What `side` changes since it left the history of `from`.
    pub fn since(&self, from: &str, side: &Snapshot) -> Result<Rc<Side>, Error> {
        self.side(&self.starts(from, &side.at)?[0], side)
    }

    fn starts(&self, one: &str, two: &str) -> Result<Rc<Vec<String>>, Error> {
        let pair = (one.to_owned(), two.to_owned());
        if let Some(known) = self.starts.borrow().get(&pair) {
            return Ok(known.clone());
        }
        let found = Rc::new(self.repo.starts(one, two)?);
        self.starts.borrow_mut().insert(pair, found.clone());
        Ok(found)
    }

    fn side(&self, start: &str, side: &Snapshot) -> Result<Rc<Side>, Error> {
        let pair = (self.repo.tree_of(start)?, side.tree.clone());
        if let Some(known) = self.sides.borrow().get(&pair) {
            return Ok(known.clone());
        }
        let edits = self.repo.edits(std::slice::from_ref(&pair))?;
        let found = Rc::new(self.read(edits)?.pop().unwrap_or_default());
        self.sides.borrow_mut().insert(pair, found.clone());
        Ok(found)
    }

    /// Reading code takes the most time here, so every core helps.
    fn read(&self, all: Vec<Vec<Edit>>) -> Result<Vec<Side>, Error> {
        let mut sides: Vec<Side> = vec![];
        let mut todo = vec![];
        for (at, edits) in all.into_iter().enumerate() {
            let mut side = Side::default();
            for edit in edits {
                if doom_map::reads(&edit.path) {
                    let before = self.repo.content(edit.before.as_deref())?;
                    let after = self.repo.content(edit.after.as_deref())?;
                    todo.push((at, edit.path.clone(), before, after));
                }
                side.files.insert(edit.path, edit.deleted);
            }
            sides.push(side);
        }
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let next = AtomicUsize::new(0);
        let work = || {
            let mut done = vec![];
            while let Some((at, path, before, after)) = todo.get(next.fetch_add(1, Relaxed)) {
                done.push((
                    *at,
                    path,
                    changes(path, before.as_deref(), after.as_deref()),
                ));
            }
            done
        };
        let mut found = std::thread::scope(|scope| {
            // A few files are read sooner than a thread starts.
            let more = cores.min(todo.len().div_ceil(8)).saturating_sub(1);
            let others: Vec<_> = (0..more).map(|_| scope.spawn(work)).collect();
            let mut found = work();
            for other in others {
                found.extend(other.join().expect("reading code does not panic"));
            }
            found
        });
        found.sort_by_key(|(at, path, _)| (*at, *path));
        for (at, _, changes) in found {
            sides[at].changes.extend(changes);
        }
        Ok(sides)
    }
}

/// Whether Git is sure to merge these without help: nobody touched the same
/// file, or put a file where the other has a folder. A deletion can be half of
/// a rename, which reaches further, so Git has to look at those.
fn apart(one: &BTreeMap<String, bool>, two: &BTreeMap<String, bool>) -> bool {
    let deletes = |side: &BTreeMap<String, bool>| side.values().any(|deleted| *deleted);
    let meets = |side: &BTreeMap<String, bool>, other: &BTreeMap<String, bool>| {
        side.keys().any(|path| {
            let folders = path.match_indices('/').map(|(at, _)| &path[..at]);
            other.contains_key(path) || folders.into_iter().any(|dir| other.contains_key(dir))
        })
    };
    one.is_empty()
        || two.is_empty()
        || !(deletes(one) || deletes(two) || meets(one, two) || meets(two, one))
}
