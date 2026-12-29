//! Compares two people's changes to the same starting code.

use crate::symbols::{Symbol, symbols};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Added,
    /// `to` is the same code under a new name or in a new place.
    Removed {
        to: Option<String>,
    },
    /// What its users see has changed, such as its parameters.
    Reshaped,
    /// Only what it does has changed.
    Reworked,
}

/// One named piece of code that somebody changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    before: Arc<Symbol>,
    after: Arc<Symbol>,
    file: Arc<Names>,
}

/// Every name in a file as its author left it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Names {
    /// Outside any named piece, which is where imports are.
    top: BTreeSet<String>,
    all: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The two changes do not work together as they are.
    Clash,
    /// They may well work together, but one relies on what the other changes.
    Notice,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    BothChange,
    BothAdd,
    RemovedVersusChanged,
    UsesRemoved,
    UsesRenamed { to: String },
    UsesReshaped,
    UsesChanged,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Clash {
    pub level: Level,
    pub path: String,
    pub name: String,
    pub effect: Effect,
    /// For one-sided effects: whether the first person made the change that
    /// the other one runs into.
    pub by_first: bool,
    /// The pieces of code that rely on it, as `path#name`.
    pub used_by: Vec<String>,
}

/// The named pieces of one file that differ. Empty for files it cannot read.
pub fn changes(path: &str, before: Option<&str>, after: Option<&str>) -> Vec<Change> {
    let read = |source: Option<&str>| source.map_or(Some(BTreeMap::new()), |s| symbols(path, s));
    let (Some(mut before), Some(mut after)) = (read(before), read(after)) else {
        return vec![];
    };
    let file = Arc::new(Names {
        top: after.get("").map(|s| s.uses.clone()).unwrap_or_default(),
        all: after.values().flat_map(|s| s.uses.clone()).collect(),
    });
    let names: BTreeSet<String> = before.keys().chain(after.keys()).cloned().collect();
    names
        .into_iter()
        // Go's `_` throws a value away. It can be repeated and never used.
        .filter(|name| name != "_")
        .filter_map(|name| {
            let (old, new) = (before.remove(&name), after.remove(&name));
            let kind = match (&old, &new) {
                (None, _) => Kind::Added,
                (_, None) => Kind::Removed { to: None },
                (Some(old), Some(new)) if old == new => return None,
                (Some(old), Some(new)) if old.shape == new.shape => Kind::Reworked,
                _ => Kind::Reshaped,
            };
            Some(Change {
                path: path.to_owned(),
                name,
                kind,
                before: Arc::new(old.unwrap_or_default()),
                after: Arc::new(new.unwrap_or_default()),
                file: file.clone(),
            })
        })
        .collect()
}

/// What each person's changes do to the other's, most serious first.
pub fn clashes(one: &[Change], two: &[Change]) -> Vec<Clash> {
    let (one, two) = (with_moves(one), with_moves(two));
    let mut found = same_place(&one, &two);
    let told: BTreeSet<_> = found
        .iter()
        .map(|c| (c.path.clone(), c.name.clone()))
        .collect();
    for (changed, users, by_first) in [(&one, &two, true), (&two, &one, false)] {
        found.extend(
            relied_on(changed, users, by_first)
                .into_iter()
                .filter(|c| !told.contains(&(c.path.clone(), c.name.clone()))),
        );
    }
    found.sort();
    found
}

/// Both people changed the same piece of code, differently.
fn same_place(one: &[Change], two: &[Change]) -> Vec<Clash> {
    let theirs: BTreeMap<_, _> = two.iter().map(|c| ((&c.path, &c.name), c)).collect();
    one.iter()
        // Code outside any named piece is mostly imports. Git judges those.
        .filter(|mine| !mine.name.is_empty())
        .filter_map(|mine| {
            let theirs = theirs.get(&(&mine.path, &mine.name))?;
            let effect = match (mine.removed(), theirs.removed()) {
                (true, true) => return None,
                (false, false) if mine.after == theirs.after => return None,
                (false, false) if mine.kind == Kind::Added => Effect::BothAdd,
                (false, false) => Effect::BothChange,
                _ => Effect::RemovedVersusChanged,
            };
            Some(Clash {
                level: Level::Clash,
                path: mine.path.clone(),
                name: mine.name.clone(),
                effect,
                by_first: mine.removed(),
                used_by: vec![],
            })
        })
        .collect()
}

/// `users` newly mention something that `changed` alters.
fn relied_on(changed: &[Change], users: &[Change], by_first: bool) -> Vec<Clash> {
    // Everything each name is newly used by, so that each change is looked up
    // instead of held against everything.
    let mut new_uses: HashMap<&str, Vec<&Change>> = HashMap::new();
    for user in users {
        for name in user.after.uses.difference(&user.before.uses) {
            new_uses.entry(name).or_default().push(user);
        }
    }
    let mut found = vec![];
    for change in changed.iter().filter(|c| !c.name.is_empty()) {
        let (level, effect) = match &change.kind {
            Kind::Added => continue,
            Kind::Removed { to: None } => (Level::Clash, Effect::UsesRemoved),
            Kind::Removed { to: Some(to) } => {
                (Level::Clash, Effect::UsesRenamed { to: to.clone() })
            }
            Kind::Reshaped => (Level::Clash, Effect::UsesReshaped),
            Kind::Reworked => (Level::Notice, Effect::UsesChanged),
        };
        let users = new_uses.get(change.last_name()).into_iter().flatten();
        let used_by: Vec<&&Change> = users.filter(|u| u.starts_using(change)).collect();
        // An import adds nothing when the code below it is already listed.
        let named = |path: &str| used_by.iter().any(|u| u.path == path && !u.name.is_empty());
        let used_by: Vec<String> = used_by
            .iter()
            .filter(|u| !u.name.is_empty() || !named(&u.path))
            .map(|u| u.place())
            .collect();
        if !used_by.is_empty() {
            found.push(Clash {
                level,
                path: change.path.clone(),
                name: change.name.clone(),
                effect,
                by_first,
                used_by,
            });
        }
    }
    found
}

/// Pair each removed piece with the same code added elsewhere.
fn with_moves(changes: &[Change]) -> Vec<Change> {
    let mut changes = changes.to_vec();
    let added: Vec<Change> = changes
        .iter()
        .filter(|c| c.kind == Kind::Added && !c.name.is_empty())
        .cloned()
        .collect();
    for change in &mut changes {
        if change.kind == (Kind::Removed { to: None }) {
            let same = |new: &&Change| {
                let old = nameless(&change.before, change.last_name());
                old.eq(nameless(&new.after, new.last_name()))
            };
            let to = added.iter().find(same).map(Change::place);
            change.kind = Kind::Removed { to };
        }
    }
    changes
}

/// The code without its own name, so a rename still matches.
fn nameless<'a>(symbol: &'a Symbol, name: &'a str) -> impl Iterator<Item = &'a str> {
    let all = symbol.shape.iter().chain(symbol.body.iter());
    all.filter(move |token| *token != name)
}

impl Change {
    /// `path#name`, or just the path for code outside any named piece.
    pub fn place(&self) -> String {
        match self.name.as_str() {
            "" => self.path.clone(),
            name => format!("{}#{name}", self.path),
        }
    }

    /// The name its users write: `renew` for `Session.renew`.
    fn last_name(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or_default()
    }

    /// Whether the name of `other`, newly mentioned here, means that one.
    fn starts_using(&self, other: &Change) -> bool {
        let itself = (&self.path, &self.name) == (&other.path, &other.name);
        !itself && self.can_mean(other)
    }

    /// Common names are everywhere, so the file must also show that it knows
    /// the other file, or the class a method belongs to. This misses a method
    /// called on a value whose class is never named.
    fn can_mean(&self, other: &Change) -> bool {
        let (folder, file) = other.path.rsplit_once('/').unwrap_or(("", &other.path));
        let (stem, extension) = file.rsplit_once('.').unwrap_or((file, ""));
        let my_folder = self.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let owner = other.name.rsplit_once('.').map(|(outer, _)| outer);
        let owner = owner.map(|outer| outer.rsplit('.').next().unwrap_or(outer));
        self.path == other.path
            || match owner {
                Some(class) => self.file.all.contains(class),
                None if extension == "go" => {
                    folder == my_folder
                        || self
                            .file
                            .all
                            .contains(folder.rsplit('/').next().unwrap_or_default())
                }
                None => self.file.top.contains(other.last_name()) || self.file.all.contains(stem),
            }
    }

    fn removed(&self) -> bool {
        matches!(self.kind, Kind::Removed { .. })
    }

    /// Whether its users see a difference.
    pub fn reshaped(&self) -> bool {
        self.kind == Kind::Reshaped
    }
}
