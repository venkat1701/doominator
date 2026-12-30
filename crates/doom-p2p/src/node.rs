//! The link that runs in the background while someone works.
//!
//! Each device asks every teammate "tell me when you have something newer than
//! this" and gets the answer the moment there is one. What moves is ordinary
//! Git data, so only what is missing is sent.

use crate::Res;
use crate::folder::{Folder, clean};
use crate::wire::{Answer, Ask, NoReason, hear, tell};
use doom_core::event::DeviceId;
use iroh::endpoint::{Connection, RecvStream, RelayMode, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMap, RelayUrl, SecretKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy};
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::time::{sleep, timeout};

const ALPN: &[u8] = b"doominator/1";
const TICK: Duration = Duration::from_millis(250);
/// How many ticks pass before a full look when nothing was said to be new.
const REST: u32 = 8;
/// How long a question stays open when there is nothing new.
const HOLD: Duration = Duration::from_secs(25);
const DIAL: Duration = Duration::from_secs(20);
/// A first copy of a large project can take a while.
const FETCH: Duration = Duration::from_secs(600);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
const MOST_FETCHES: usize = 8;

/// What the link last knew, for the commands a person runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// Whether teammates could reach this computer.
    pub online: bool,
    /// By device, in hexadecimal.
    pub people: BTreeMap<String, Contact>,
    /// How asking to join is going.
    pub join: Option<Join>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contact {
    pub online: bool,
    /// Straight to their computer, not through a relay.
    pub direct: bool,
    pub seen: u64,
    /// How new the latest is that they have from this device.
    pub has: u64,
    /// Why the last try failed.
    pub trouble: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Join {
    Waiting,
    /// The link is wrong or too old.
    BadLink,
    /// It is for a different project.
    OtherProject,
    /// They said no.
    Refused,
}

struct Node {
    folder: Folder,
    me: DeviceId,
    space: [u8; 32],
    endpoint: Endpoint,
    relay: Option<RelayUrl>,
    /// How new the latest from each person is.
    latest: watch::Sender<BTreeMap<DeviceId, u64>>,
    status: Mutex<Status>,
    /// Who is being followed, with a way to say they are back.
    following: Mutex<BTreeMap<DeviceId, Arc<Notify>>>,
    fetches: Semaphore,
}

/// Link up until `stop` says so, or this project is no longer connected.
pub async fn run(folder: Folder, stop: impl Fn() -> bool) -> Res<()> {
    let key = folder.key()?;
    let relay: Option<RelayUrl> = folder.relay().map(|url| url.parse()).transpose()?;
    let mut builder = match &relay {
        // A team with its own relay meets there, so nobody else is told anything.
        Some(url) => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Custom(RelayMap::from(url.clone()))),
        None => Endpoint::builder(presets::N0),
    };
    // The key that signs messages also proves who is calling. What TLS signs
    // starts with its own fixed text and is never as short as a message id, so
    // neither can be passed off as the other.
    builder = builder
        .secret_key(SecretKey::from_bytes(&key.to_bytes()))
        .alpns(vec![ALPN.to_vec()]);
    let node = Arc::new(Node {
        me: folder.me()?,
        space: folder.space()?,
        endpoint: builder.bind().await?,
        relay,
        latest: watch::Sender::new(BTreeMap::new()),
        status: Mutex::default(),
        following: Mutex::default(),
        fetches: Semaphore::new(MOST_FETCHES),
        folder,
    });
    let answering = tokio::spawn(node.clone().answer_everyone());
    let ended = node.clone().keep_up(stop).await;
    answering.abort();
    // With the relay out of reach, a proper goodbye could take a long time.
    let _ = timeout(3 * TICK, node.endpoint.close()).await;
    ended
}

fn mine<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().expect("nothing panics while holding this")
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

impl Node {
    async fn keep_up(self: Arc<Self>, stop: impl Fn() -> bool) -> Res<()> {
        let mut seen = None;
        let mut written = None;
        let mut times = None;
        let mut rested = REST;
        if self.folder.joining().is_some() {
            tokio::spawn(self.clone().ask_to_join());
        }
        loop {
            // Most of the time nothing happens, and then a look at the times of
            // two files is all it does.
            let last = Some(self.folder.times());
            rested += 1;
            if last == times && rested < REST {
                self.tell(&mut written);
                sleep(TICK).await;
                continue;
            }
            times = last;
            rested = 0;
            // Someone who leaves and joins again at once has a new key and a
            // new link. This one must not write there.
            if !self.folder.me().is_ok_and(|me| me == self.me) || stop() {
                return Ok(());
            }
            let mark = (
                self.folder.nudged(),
                self.folder.team().len(),
                self.folder.removed().len(),
            );
            if seen.as_ref() != Some(&mark) {
                let folder = self.folder.clone();
                let latest = tokio::task::spawn_blocking(move || folder.settle()).await?;
                // The next look tries again if this one met a half-done change.
                if let Ok(latest) = latest {
                    self.latest.send_if_modified(|now| {
                        let is_new = *now != latest;
                        *now = latest;
                        is_new
                    });
                    seen = Some(mark);
                } else {
                    rested = REST;
                }
            }
            if self.folder.joining().is_none() {
                self.follow_all();
            }
            mine(&self.status).online = self.endpoint.addr().relay_urls().next().is_some();
            self.tell(&mut written);
            sleep(TICK).await;
        }
    }

    /// Write down how things are, when that changed.
    fn tell(&self, written: &mut Option<Status>) {
        let mut status = mine(&self.status);
        status.online |= status.people.values().any(|one| one.online);
        if written.as_ref() != Some(&*status) {
            write_status(self.folder.path(), &status);
            *written = Some(status.clone());
        }
    }

    fn follow_all(self: &Arc<Self>) {
        let mut following = mine(&self.following);
        for who in self.folder.team() {
            following.entry(who).or_insert_with(|| {
                let back = Arc::new(Notify::new());
                tokio::spawn(self.clone().follow(who, back.clone()));
                back
            });
        }
    }

    fn contact(&self, who: DeviceId, change: impl FnOnce(&mut Contact)) {
        let mut status = mine(&self.status);
        change(status.people.entry(crate::hex(&who.0)).or_default());
    }

    async fn dial(&self, who: DeviceId) -> Res<Connection> {
        let mut to = EndpointAddr::new(EndpointId::from_bytes(&who.0)?);
        if let Some(relay) = &self.relay {
            to = to.with_relay_url(relay.clone());
        }
        Ok(timeout(DIAL, self.endpoint.connect(to, ALPN)).await??)
    }

    /// Stay in touch with one teammate for as long as they are in the team.
    async fn follow(self: Arc<Self>, who: DeviceId, back: Arc<Notify>) {
        let mut pause = TICK;
        while self.folder.team().contains(&who) {
            let started = now();
            let trouble = match self.visit(who).await {
                Ok(()) => None,
                Err(error) => Some(error.to_string()),
            };
            self.contact(who, |one| {
                one.online = false;
                one.trouble = trouble;
            });
            if now() - started > LONGEST_PAUSE.as_secs() {
                pause = TICK;
            }
            tokio::select! {
                () = sleep(pause) => pause = (pause * 2).min(LONGEST_PAUSE),
                () = back.notified() => pause = TICK,
            }
        }
        mine(&self.following).remove(&who);
        mine(&self.status).people.remove(&crate::hex(&who.0));
    }

    async fn visit(&self, who: DeviceId) -> Res<()> {
        let link = self.dial(who).await?;
        loop {
            let have = self.latest.borrow().clone();
            let answer = ask(&link, &Ask::Newer { than: have }).await?;
            let is_direct = link.paths().iter().any(|p| p.is_selected() && p.is_ip());
            self.contact(who, |one| {
                one.online = true;
                one.direct = is_direct;
                one.seen = now();
                one.trouble = None;
            });
            match answer {
                Answer::Same => {}
                Answer::News => {
                    timeout(FETCH, self.fetch(&link, who)).await??;
                    let folder = self.folder.clone();
                    let taken = tokio::task::spawn_blocking(move || folder.take(who)).await??;
                    // It can change on the way, or be about someone who was
                    // taken out here. Either way there is no point in rushing.
                    let pause = if taken == 0 { 5 * TICK } else { TICK };
                    let mut latest = self.latest.subscribe();
                    let _ = timeout(pause, latest.changed()).await;
                }
                Answer::No(why) => return Err(format!("they said no: {why:?}").into()),
                Answer::Wait | Answer::Welcome => return Err("an answer out of turn".into()),
            }
            if !self.folder.team().contains(&who) {
                return Ok(());
            }
        }
    }

    /// Get Git data from a teammate. Git runs `doom pipe` to reach them, which
    /// comes back here over a port only this computer can see.
    async fn fetch(&self, link: &Connection, who: DeviceId) -> Res<()> {
        let door = TcpListener::bind("127.0.0.1:0").await?;
        let mut password = [0; 16];
        getrandom::fill(&mut password).map_err(|e| e.to_string())?;
        let password = crate::hex(&password);
        let program = std::env::current_exe()?.display().to_string();
        // How a helper's name is written in a Git address.
        let program = program.replace('%', "%%").replace(' ', "% ");
        let mut git: tokio::process::Command = clean(crate::git()).into();
        let mut git = git
            .current_dir(self.folder.store())
            .args(["-c", "protocol.ext.allow=always", "fetch", "--quiet"])
            .args(["--prune", "--no-tags", "--no-write-fetch-head"])
            .arg(format!("ext::{program} pipe"))
            .arg(format!("+refs/doom/*:{}*", Folder::inbox(who)))
            .env("DOOM_PIPE", format!("{} {password}", door.local_addr()?))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut said = git.stderr.take().expect("stderr is piped");
        let told = tokio::spawn(async move {
            let mut text = String::new();
            let _ = said.read_to_string(&mut text).await;
            text
        });
        let carry = async {
            let (mut pipe, _) = timeout(DIAL, door.accept()).await??;
            let mut said = vec![0; password.len()];
            timeout(DIAL, pipe.read_exact(&mut said)).await??;
            if said != password.as_bytes() {
                return Err("someone else came to the door".into());
            }
            let (mut send, mut recv) = link.open_bi().await?;
            tell(&mut send, &Ask::Fetch).await?;
            let (mut from_git, mut to_git) = pipe.split();
            let up = async {
                copy(&mut from_git, &mut send).await?;
                Res::Ok(send.finish()?)
            };
            let down = async {
                copy(&mut recv, &mut to_git).await?;
                Res::Ok(to_git.shutdown().await?)
            };
            tokio::try_join!(up, down)?;
            Res::Ok(())
        };
        // Git ending is what counts; the pipe may still have bytes to drop.
        let ended = tokio::select! {
            ended = git.wait() => ended?,
            carried = carry => {
                let ended = timeout(DIAL, git.wait()).await??;
                if !ended.success() { carried?; }
                ended
            }
        };
        if ended.success() {
            return Ok(());
        }
        Err(format!("git could not get their work: {}", told.await?.trim()).into())
    }

    async fn ask_to_join(self: Arc<Self>) {
        let mut pause = TICK;
        while let Some(invite) = self.folder.joining() {
            let host = DeviceId(invite.host);
            let name = std::fs::read_to_string(self.folder.path().join("name"));
            let name = name.unwrap_or_default();
            // The first answer comes at once: the person is watching for it.
            let mut patient = false;
            let tried: Res<Join> = async {
                let link = self.dial(host).await?;
                loop {
                    let request = Ask::Join {
                        secret: invite.secret,
                        name: name.clone(),
                        space: self.space,
                        patient,
                    };
                    match ask(&link, &request).await? {
                        Answer::Wait => {
                            mine(&self.status).join = Some(Join::Waiting);
                            patient = true;
                        }
                        Answer::Welcome => {
                            self.folder.joined();
                            mine(&self.status).join = None;
                            return Ok(Join::Waiting);
                        }
                        Answer::No(NoReason::BadLink) => return Ok(Join::BadLink),
                        Answer::No(NoReason::OtherProject) => return Ok(Join::OtherProject),
                        Answer::No(NoReason::NotInTeam) => return Ok(Join::Refused),
                        Answer::Same | Answer::News => return Err("out of turn".into()),
                    }
                }
            }
            .await;
            match tried {
                Ok(Join::Waiting) => return,
                Ok(no) => {
                    mine(&self.status).join = Some(no);
                    return;
                }
                // Their computer may be off. Keep trying until they are back.
                Err(error) => self.contact(host, |one| one.trouble = Some(error.to_string())),
            }
            sleep(pause).await;
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    async fn answer_everyone(self: Arc<Self>) {
        while let Some(caller) = self.endpoint.accept().await {
            let node = self.clone();
            tokio::spawn(async move {
                // Someone who hangs up, or is not who they say, needs no answer.
                if let Ok(Ok(link)) = timeout(DIAL, caller.into_future()).await {
                    let _ = node.answer(link).await;
                }
            });
        }
    }

    async fn answer(self: Arc<Self>, link: Connection) -> Res<()> {
        let who = DeviceId(*link.remote_id().as_bytes());
        if let Some(back) = mine(&self.following).get(&who) {
            back.notify_one();
        }
        loop {
            let (send, recv) = link.accept_bi().await?;
            let reply = self.clone().reply(who, send, recv);
            if self.folder.team().contains(&who) {
                tokio::spawn(reply);
            } else {
                // One thing at a time for someone who is not in the team.
                reply.await?;
            }
        }
    }

    async fn reply(
        self: Arc<Self>,
        who: DeviceId,
        mut to: SendStream,
        from: RecvStream,
    ) -> Res<()> {
        let mut from = from;
        let asked = timeout(DIAL, hear(&mut from)).await??;
        let is_in = || self.folder.team().contains(&who);
        let answer = match asked {
            Ask::Join {
                secret,
                name,
                space,
                patient,
            } => self.let_in(who, secret, &name, space, patient).await,
            _ if !is_in() => Answer::No(NoReason::NotInTeam),
            Ask::Fetch => {
                let _turn = self.fetches.acquire().await?;
                return timeout(FETCH, self.hand_over(to, from)).await?;
            }
            Ask::Newer { than } => {
                let has = than.get(&self.me).copied().unwrap_or_default();
                self.contact(who, |one| one.has = has);
                let news = |latest: &BTreeMap<DeviceId, u64>| {
                    let team = self.folder.team();
                    latest.iter().any(|(of, at)| {
                        let counts = *of == self.me || (*of != who && team.contains(of));
                        counts && than.get(of).is_none_or(|old| old < at)
                    })
                };
                let mut latest = self.latest.subscribe();
                let waited = timeout(HOLD, latest.wait_for(|now| news(now))).await;
                match waited {
                    // They may have been taken out while they waited.
                    _ if !is_in() => Answer::No(NoReason::NotInTeam),
                    Ok(Ok(_)) => Answer::News,
                    _ => Answer::Same,
                }
            }
        };
        tell(&mut to, &answer).await?;
        Ok(to.finish()?)
    }

    async fn let_in(
        &self,
        who: DeviceId,
        secret: [u8; 16],
        name: &str,
        space: [u8; 32],
        patient: bool,
    ) -> Answer {
        if self.folder.team().contains(&who) {
            return Answer::Welcome;
        }
        if self.folder.removed().contains(&who) {
            return Answer::No(NoReason::NotInTeam);
        }
        // Compared as hashes, so the time it takes says nothing about it.
        let right = self
            .folder
            .open_invite()
            .map(|open| blake3::hash(&open.secret));
        if right != Some(blake3::hash(&secret)) {
            return Answer::No(NoReason::BadLink);
        }
        if space != self.space {
            return Answer::No(NoReason::OtherProject);
        }
        if !self.folder.ask(who, name) {
            return Answer::No(NoReason::BadLink);
        }
        let mut latest = self.latest.subscribe();
        let decided = |_: &BTreeMap<_, _>| {
            let (team, removed): (BTreeSet<_>, _) = (self.folder.team(), self.folder.removed());
            team.contains(&who) || removed.contains(&who)
        };
        if patient {
            let _ = timeout(HOLD, latest.wait_for(decided)).await;
        }
        if self.folder.team().contains(&who) {
            Answer::Welcome
        } else if self.folder.removed().contains(&who) {
            Answer::No(NoReason::NotInTeam)
        } else {
            Answer::Wait
        }
    }

    /// Let a teammate's git read the box: what is shared, and nothing else.
    async fn hand_over(&self, mut to: SendStream, mut from: RecvStream) -> Res<()> {
        let mut git: tokio::process::Command = clean(crate::git()).into();
        // Without the newer protocol, git gives out only what it has offered.
        for only in [
            "uploadpack.hideRefs=refs",
            "uploadpack.hideRefs=HEAD",
            "uploadpack.hideRefs=!refs/doom",
            "uploadpack.allowTipSHA1InWant=false",
            "uploadpack.allowReachableSHA1InWant=false",
            "uploadpack.allowAnySHA1InWant=false",
        ] {
            git.args(["-c", only]);
        }
        let mut git = git
            .args(["upload-pack", "--strict"])
            .arg(self.folder.store())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut input = git.stdin.take().expect("stdin is piped");
        let mut output = git.stdout.take().expect("stdout is piped");
        let listening = tokio::spawn(async move {
            let _ = copy(&mut from, &mut input).await;
        });
        let sent = copy(&mut output, &mut to).await;
        listening.abort();
        sent?;
        Ok(to.finish()?)
    }
}

async fn ask(link: &Connection, question: &Ask) -> Res<Answer> {
    let (mut send, mut recv) = link.open_bi().await?;
    tell(&mut send, question).await?;
    send.finish()?;
    timeout(HOLD + DIAL, hear(&mut recv)).await?
}

fn write_status(dir: &Path, status: &Status) {
    let text = serde_json::to_vec(status).expect("plain data always encodes");
    // Whoever reads this must never see half of it.
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(dir)
        && std::io::Write::write_all(&mut file, &text).is_ok()
    {
        let _ = file.persist(dir.join("status"));
    }
}
