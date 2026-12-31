//! What a direct link keeps in the project's private folder.
//!
//! `box` is a bare repository that takes the place of a shared remote: this
//! person's work is pushed there, and links swap it with teammates' boxes.
//! It borrows the project's own objects, so history is not kept twice.
//!
//! `yes` and `no` hold one empty file for each device that is in the team or
//! was taken out. Files are only ever added, so the command a person runs and
//! the link in the background can both write there without a lock.

use crate::Res;
use crate::seal::{MOST_PEOPLE, Seal};
use crate::{Invite, hex, unhex};
use doom_core::event::DeviceId;
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long an invite link works, and how long a request to join is shown.
const INVITE_LIFE: Duration = Duration::from_secs(7 * 86_400);
const MOST_ASKS: usize = 20;

/// Set when git runs doominator, as in a hook, and would point it elsewhere.
pub const NOT_OURS: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PROTOCOL",
];

#[derive(Clone)]
pub struct Folder(PathBuf);

/// Someone who used the link and waits for a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub device: DeviceId,
    pub name: String,
}

impl Folder {
    /// Nothing when this project is not linked directly.
    pub fn at(dir: &Path) -> Option<Self> {
        dir.join("box").is_dir().then(|| Self(dir.to_owned()))
    }

    /// `objects` is where the project keeps its own.
    pub fn make(dir: &Path, objects: &Path) -> Res<Self> {
        for name in ["yes", "no", "asks"] {
            std::fs::create_dir_all(dir.join(name))?;
        }
        let folder = Self(dir.to_owned());
        let mut init = clean(crate::git());
        init.args(["init", "--quiet", "--bare", "--template="])
            .arg(folder.store());
        output(&mut init, b"")?;
        let info = folder.store().join("objects/info");
        std::fs::create_dir_all(&info)?;
        // Git reads this file with forward slashes on every system.
        let objects = objects.display().to_string().replace('\\', "/");
        std::fs::write(info.join("alternates"), objects + "\n")?;
        // A person's own hooks are for their repositories, not for this one.
        folder.git(&["config", "core.hooksPath", "/dev/null"], b"")?;
        Ok(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn store(&self) -> PathBuf {
        self.0.join("box")
    }

    pub fn key(&self) -> Res<SigningKey> {
        let secret: [u8; 32] = std::fs::read(self.0.join("key"))?
            .try_into()
            .map_err(|_| "the saved key is damaged")?;
        Ok(SigningKey::from_bytes(&secret))
    }

    pub fn me(&self) -> Res<DeviceId> {
        Ok(DeviceId(self.key()?.verifying_key().to_bytes()))
    }

    pub fn space(&self) -> Res<[u8; 32]> {
        let known = std::fs::read_to_string(self.0.join("space"))?;
        let space = unhex(&known).and_then(|bytes| bytes.try_into().ok());
        space.ok_or_else(|| "the saved project id is damaged".into())
    }

    /// Tell the link in the background that there is something new.
    pub fn nudge(&self) -> std::io::Result<()> {
        self.stamp("changed")
    }

    /// Different after every nudge.
    pub fn nudged(&self) -> Option<Vec<u8>> {
        std::fs::read(self.0.join("changed")).ok()
    }

    /// Different after a nudge, and when this folder is erased or made again.
    pub fn times(&self) -> [Option<SystemTime>; 2] {
        ["changed", "key"].map(|name| self.0.join(name).metadata().ok()?.modified().ok())
    }

    /// A file that changes each time a teammate's work arrives, and what it
    /// says now.
    pub fn arrived(&self) -> (PathBuf, String) {
        let file = self.0.join("arrived");
        let mark = std::fs::read_to_string(&file).unwrap_or_default();
        (file, mark)
    }

    /// Windows leaves the time of an empty file alone when it is written empty
    /// again, so this always writes something new.
    pub fn stamp(&self, name: &str) -> std::io::Result<()> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.unwrap_or_default().as_nanos();
        std::fs::write(self.0.join(name), now.to_string())
    }

    fn marked(&self, kind: &str) -> BTreeSet<DeviceId> {
        let files = std::fs::read_dir(self.0.join(kind));
        let names = files.into_iter().flatten().flatten();
        names
            .filter_map(|file| device(file.file_name().to_str()?))
            .collect()
    }

    fn mark(&self, kind: &str, who: DeviceId) -> std::io::Result<()> {
        std::fs::write(self.0.join(kind).join(hex(&who.0)), [])
    }

    pub fn removed(&self) -> BTreeSet<DeviceId> {
        self.marked("no")
    }

    /// Everyone in the team except this device.
    pub fn team(&self) -> BTreeSet<DeviceId> {
        &self.marked("yes") - &self.removed()
    }

    pub fn add(&self, who: DeviceId) -> std::io::Result<()> {
        self.mark("yes", who)?;
        self.forget_ask(who);
        self.nudge()
    }

    pub fn remove(&self, who: DeviceId) -> std::io::Result<()> {
        self.mark("no", who)?;
        self.forget_ask(who);
        self.nudge()
    }

    fn forget_ask(&self, who: DeviceId) {
        let _ = std::fs::remove_file(self.0.join("asks").join(hex(&who.0)));
    }

    pub fn asking(&self) -> Vec<Asking> {
        let files = std::fs::read_dir(self.0.join("asks"));
        let names = files.into_iter().flatten().flatten();
        names
            .filter_map(|file| {
                let at = file.metadata().ok()?.modified().ok()?;
                (at.elapsed().unwrap_or_default() < INVITE_LIFE).then_some(())?;
                Some(Asking {
                    device: device(file.file_name().to_str()?)?,
                    name: std::fs::read_to_string(file.path()).ok()?,
                })
            })
            .collect()
    }

    /// Note that someone with a good link wants in. False when too many do.
    pub fn ask(&self, who: DeviceId, name: &str) -> bool {
        let path = self.0.join("asks").join(hex(&who.0));
        if !path.exists() && self.asking().len() >= MOST_ASKS {
            return false;
        }
        let name = name.chars().filter(|c| !c.is_control()).take(40);
        std::fs::write(path, name.collect::<String>()).is_ok()
    }

    pub fn relay(&self) -> Option<String> {
        std::fs::read_to_string(self.0.join("relay")).ok()
    }

    pub fn set_relay(&self, url: &str) -> std::io::Result<()> {
        std::fs::write(self.0.join("relay"), url)
    }

    /// The link to send. The same one until it ends, so a team can share it.
    pub fn invite(&self) -> Res<Invite> {
        let path = self.0.join("invite");
        if let Some(open) = self.open_invite() {
            // One saved by an older version does not say which project it is for.
            let project = self.space()?.first_chunk().copied();
            return Ok(Invite { project, ..open });
        }
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
        let invite = Invite {
            host: self.me()?.0,
            secret,
            relay: self.relay(),
            project: self.space()?.first_chunk().copied(),
        };
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(invite.link().as_bytes())?;
        file.persist(path)?;
        Ok(invite)
    }

    pub fn open_invite(&self) -> Option<Invite> {
        let path = self.0.join("invite");
        let at = path.metadata().ok()?.modified().ok()?;
        (at.elapsed().unwrap_or_default() < INVITE_LIFE).then_some(())?;
        Invite::read(&std::fs::read_to_string(path).ok()?)
    }

    /// The link this person is joining with, until they are let in.
    pub fn joining(&self) -> Option<Invite> {
        Invite::read(&std::fs::read_to_string(self.0.join("joining")).ok()?)
    }

    pub fn join(&self, invite: &Invite) -> Res<()> {
        if let Some(relay) = &invite.relay {
            self.set_relay(relay)?;
        }
        self.add(DeviceId(invite.host))?;
        Ok(std::fs::write(self.0.join("joining"), invite.link())?)
    }

    pub fn joined(&self) {
        let _ = std::fs::remove_file(self.0.join("joining"));
    }

    // From here on: what is in the box.

    fn git(&self, args: &[&str], input: &[u8]) -> Res<Vec<u8>> {
        output(
            clean(crate::git()).current_dir(self.store()).args(args),
            input,
        )
    }

    /// Put what one of this person's own names points at, and the new objects
    /// that needs, straight into the box. Git would start eight programs to
    /// move the same few files. False when Git has to do it after all.
    pub fn put(&self, fresh: &Path, refs: &[(String, Option<String>)]) -> Res<bool> {
        let packs = std::fs::read_dir(fresh.join("pack"));
        if packs.is_ok_and(|mut packs| packs.next().is_some()) {
            return Ok(false);
        }
        let into = self.store().join("objects");
        for folder in std::fs::read_dir(fresh)? {
            let folder = folder?;
            // Objects are kept by the first two digits of their id.
            if folder.file_name().len() != 2 {
                continue;
            }
            let to = into.join(folder.file_name());
            std::fs::create_dir_all(&to)?;
            for file in std::fs::read_dir(folder.path())? {
                let file = file?;
                let there = to.join(file.file_name());
                if there.exists() {
                    continue;
                }
                // Copied under another name first, so half of one is never seen.
                let part = tempfile::Builder::new()
                    .prefix("tmp_obj_")
                    .tempfile_in(&to)?;
                std::fs::copy(file.path(), part.path())?;
                part.persist(there)?;
            }
        }
        let changes = refs.iter().fold(String::new(), |all, (name, id)| match id {
            Some(id) => all + &format!("update {name} {id}\n"),
            None => all + &format!("delete {name}\n"),
        });
        // Git refuses a name for something that is not there.
        self.git(&["update-ref", "--stdin"], changes.as_bytes())?;
        Ok(true)
    }

    /// What teammates share, by name without `refs/doom/`.
    pub fn theirs(&self) -> Res<BTreeMap<String, String>> {
        let mut refs = self.refs("refs/doom/")?;
        let me = hex(&self.me()?.0);
        refs.retain(|name, _| !name.starts_with("seal/") && !name.ends_with(&me));
        Ok(refs)
    }

    /// What each name under `prefix` points at.
    fn refs(&self, prefix: &str) -> Res<BTreeMap<String, String>> {
        let format = "--format=%(objectname) %(refname)";
        let found = self.git(&["for-each-ref", format, prefix], b"")?;
        let found = String::from_utf8_lossy(&found);
        let pair = |line: &str| {
            let (id, name) = line.split_once(' ')?;
            Some((name.strip_prefix(prefix)?.to_owned(), id.to_owned()))
        };
        Ok(found.lines().filter_map(pair).collect())
    }

    /// The seals among those names, skipping any that are not in order.
    fn seals(&self, refs: &BTreeMap<String, String>) -> Res<BTreeMap<DeviceId, (Seal, String)>> {
        let space = self.space()?;
        let mut found = BTreeMap::new();
        for (name, id) in refs {
            let Some(who) = name.strip_prefix("seal/").and_then(device) else {
                continue;
            };
            let bytes = self.git(&["cat-file", "blob", id], b"").unwrap_or_default();
            if let Some(seal) = Seal::open(&bytes, &space).filter(|seal| seal.device == who) {
                found.insert(who, (seal, id.clone()));
            }
        }
        Ok(found)
    }

    /// Seal what is new here, and drop the work of anyone who was taken out.
    /// Returns how new each person's latest is.
    pub fn settle(&self) -> Res<BTreeMap<DeviceId, u64>> {
        let me = self.me()?;
        let refs = self.refs("refs/doom/")?;
        let seals = self.seals(&refs)?;
        let mut latest: BTreeMap<_, _> = seals.iter().map(|(who, (s, _))| (*who, s.at)).collect();
        let mut changes = String::new();
        let removed = self.removed();
        for who in &removed {
            let work = format!("work/{}", hex(&who.0));
            if refs.contains_key(&work) {
                changes += &format!("delete refs/doom/{work}\n");
            }
        }
        let mine = |kind: &str| refs.get(&format!("{kind}/{}", hex(&me.0))).cloned();
        let last = seals.get(&me).map(|(seal, _)| seal);
        let next = Seal {
            space: self.space()?,
            device: me,
            at: last.map_or(0, |seal| seal.at),
            log: mine("log"),
            work: mine("work"),
            team: self.marked("yes"),
            removed,
        };
        if last != Some(&next) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
            let at = u64::try_from(now)?.max(next.at + 1);
            let bytes = Seal { at, ..next }.sign(&self.key()?);
            let id = self.git(&["hash-object", "-w", "--stdin"], &bytes)?;
            let id = String::from_utf8(id)?;
            changes += &format!("update refs/doom/seal/{} {}\n", hex(&me.0), id.trim());
            latest.insert(me, at);
        }
        if !changes.is_empty() {
            self.git(&["update-ref", "--stdin"], changes.as_bytes())?;
        }
        Ok(latest)
    }

    /// Where a fetch from this teammate is put until it is checked.
    pub fn inbox(peer: DeviceId) -> String {
        format!("refs/in/{}/", hex(&peer.0))
    }

    /// Take what is newer and properly sealed from what `peer` handed over.
    /// Returns how many people had something new.
    pub fn take(&self, peer: DeviceId) -> Res<usize> {
        let me = self.me()?;
        let inbox = Self::inbox(peer);
        let refs = self.refs(&inbox)?;
        let ours = self.refs("refs/doom/")?;
        let known = self.seals(&ours)?;
        let mut offered = self.seals(&refs)?;
        // The teammate's own word comes first: it says who else is in.
        let first = offered.remove_entry(&peer);
        let mut changes = String::new();
        let mut taken = 0;
        for (who, (seal, id)) in first.into_iter().chain(offered) {
            let is_new = known.get(&who).is_none_or(|(old, _)| old.at < seal.at);
            if who == me || !is_new || !self.team().contains(&who) {
                continue;
            }
            let name = hex(&who.0);
            let here = |kind: &str| refs.get(&format!("{kind}/{name}"));
            // They may have shared again while this was on its way.
            if here("log") != seal.log.as_ref() || here("work") != seal.work.as_ref() {
                continue;
            }
            for (kind, commit) in [("log", &seal.log), ("work", &seal.work)] {
                if let Some(id) = commit {
                    changes += &format!("update refs/doom/{kind}/{name} {id}\n");
                } else if ours.contains_key(&format!("{kind}/{name}")) {
                    changes += &format!("delete refs/doom/{kind}/{name}\n");
                }
            }
            changes += &format!("update refs/doom/seal/{name} {id}\n");
            taken += 1;
            for other in &seal.team {
                if *other != me && self.marked("yes").len() < MOST_PEOPLE {
                    self.mark("yes", *other)?;
                }
            }
            for other in seal.removed.iter().filter(|other| **other != me) {
                self.mark("no", *other)?;
            }
        }
        if !changes.is_empty() {
            self.git(&["update-ref", "--stdin"], changes.as_bytes())?;
            self.nudge()?;
            self.stamp("arrived")?;
        }
        Ok(taken)
    }
}

fn device(name: &str) -> Option<DeviceId> {
    Some(DeviceId(unhex(name)?.try_into().ok()?))
}

/// A program that works on the box, whatever was set around doominator.
pub fn clean(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    for name in NOT_OURS {
        command.env_remove(name);
    }
    command
}

fn output(command: &mut Command, input: &[u8]) -> Res<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Always small enough for the pipe, so this cannot wait on itself.
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input)?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().into());
    }
    Ok(out.stdout)
}
