//! What agents have agreed with each other, worked out from their messages.
//!
//! An exchange is at most a proposal, one counter-offer and an answer. After
//! that, or whenever either side asks, it belongs to the people. Every device
//! with the same events gets the same answer.

use crate::event::{Act, DeviceId, EventId, Payload};
use crate::log::{Entry, Log};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting(DeviceId),
    Agreed,
    People,
    /// Both sides proposed at once, and the other proposal is the one to answer.
    Replaced,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Talk {
    pub from: DeviceId,
    pub to: DeviceId,
    pub about: BTreeSet<String>,
    pub state: State,
    /// Who writes the shared code. `None` when nothing was proposed.
    pub writer: Option<DeviceId>,
    /// The plan as last put forward.
    pub plan: String,
    /// The message to answer.
    pub last: EventId,
    messages: Vec<EventId>,
}

impl Talk {
    pub fn between(&self, one: DeviceId, two: DeviceId) -> bool {
        [(one, two), (two, one)].contains(&(self.from, self.to))
    }
}

/// Everything in the log, in the same order on every device.
fn in_order(log: &Log) -> Vec<&Entry> {
    let mut entries: Vec<_> = log.ids().filter_map(|id| log.get(id)).collect();
    entries.sort_by_key(|entry| (entry.rank, entry.event.id()));
    entries
}

pub struct Message<'a> {
    pub id: EventId,
    pub from: DeviceId,
    pub to: DeviceId,
    pub act: Act,
    pub text: &'a str,
}

/// Every message between agents, oldest first.
pub fn messages<'a>(log: &'a Log) -> Vec<Message<'a>> {
    let message = |entry: &'a Entry| {
        let body = entry.event.body();
        let Payload::Say { to, act, text, .. } = &body.payload else {
            return None;
        };
        Some(Message {
            id: entry.event.id(),
            from: body.author,
            to: *to,
            act: *act,
            text,
        })
    };
    in_order(log).into_iter().filter_map(message).collect()
}

/// Every exchange, oldest first.
pub fn talks(log: &Log) -> Vec<Talk> {
    let entries = in_order(log);
    let mut found: Vec<Talk> = vec![];
    for entry in entries {
        let (id, author) = (entry.event.id(), entry.event.body().author);
        let Payload::Say {
            to,
            act,
            about,
            text,
        } = &entry.event.body().payload
        else {
            continue;
        };
        let state = match act {
            Act::Tell => State::Agreed,
            Act::Propose { .. } => State::Waiting(*to),
            Act::People(None) => State::People,
            Act::Ask | Act::Answer(_) => continue,
            Act::Accept(of) | Act::Counter { of, .. } | Act::People(Some(of)) => {
                let talk = found
                    .iter_mut()
                    .find(|t| t.messages.contains(of) && t.between(author, *to));
                if let Some(talk) = talk {
                    reply(talk, id, author, *act, text);
                }
                continue;
            }
        };
        found.push(Talk {
            from: author,
            to: *to,
            about: about.clone(),
            state,
            writer: match act {
                Act::Propose { mine } => Some(if *mine { author } else { *to }),
                _ => None,
            },
            plan: text.clone(),
            last: id,
            messages: vec![id],
        });
    }
    let waiting = |t: &Talk| matches!(t.state, State::Waiting(_)) && t.messages.len() == 1;
    let replaced: Vec<bool> = found
        .iter()
        .map(|one| {
            waiting(one)
                && found.iter().any(|two| {
                    waiting(two)
                        && (two.from, two.to) == (one.to, one.from)
                        && !two.about.is_disjoint(&one.about)
                        && two.last < one.last
                })
        })
        .collect();
    for (talk, replaced) in found.iter_mut().zip(replaced) {
        if replaced {
            talk.state = State::Replaced;
        }
    }
    found
}

fn reply(talk: &mut Talk, id: EventId, author: DeviceId, act: Act, text: &str) {
    let answers_last = |of| of == talk.last && talk.state == State::Waiting(author);
    match act {
        // Asking for the people always wins, even over an answer sent at the
        // same moment.
        Act::People(_) => talk.state = State::People,
        Act::Accept(of) if answers_last(of) => talk.state = State::Agreed,
        Act::Counter { of, mine } if answers_last(of) && talk.messages.len() == 1 => {
            let other = if author == talk.from {
                talk.to
            } else {
                talk.from
            };
            talk.state = State::Waiting(other);
            talk.writer = Some(if mine { author } else { other });
            text.clone_into(&mut talk.plan);
            talk.last = id;
        }
        // A second counter-offer means they do not agree.
        Act::Counter { of, .. } if answers_last(of) => talk.state = State::People,
        _ => return,
    }
    talk.messages.push(id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Event, SpaceId};
    use ed25519_dalek::SigningKey;

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    fn device(n: u8) -> DeviceId {
        DeviceId(key(n).verifying_key().to_bytes())
    }

    fn say(log: &Log, from: u8, to: u8, act: Act, text: &str) -> Event {
        let payload = Payload::Say {
            to: device(to),
            act,
            about: ["a.py#f".to_owned()].into(),
            text: text.into(),
        };
        log.next(&key(from), payload).unwrap()
    }

    fn add(log: &mut Log, from: u8, to: u8, act: Act, text: &str) -> EventId {
        let event = say(log, from, to, act, text);
        let id = event.id();
        log.insert(event).unwrap();
        id
    }

    fn log() -> Log {
        Log::new(SpaceId([0; 32]))
    }

    fn states(log: &Log) -> Vec<State> {
        talks(log).into_iter().map(|t| t.state).collect()
    }

    #[test]
    fn a_proposal_waits_for_the_other_side_and_only_they_can_accept() {
        let mut log = log();
        let plan = add(&mut log, 1, 2, Act::Propose { mine: true }, "I go first");
        add(&mut log, 1, 2, Act::Accept(plan), "");
        assert_eq!(states(&log), [State::Waiting(device(2))]);
        add(&mut log, 3, 1, Act::Accept(plan), "");
        assert_eq!(states(&log), [State::Waiting(device(2))]);
        add(&mut log, 2, 1, Act::Accept(plan), "");
        assert_eq!(states(&log), [State::Agreed]);
    }

    #[test]
    fn one_counter_offer_is_allowed_and_a_second_goes_to_the_people() {
        let mut log = log();
        let plan = add(&mut log, 1, 2, Act::Propose { mine: true }, "I go first");
        let other = add(
            &mut log,
            2,
            1,
            Act::Counter {
                of: plan,
                mine: true,
            },
            "no, me",
        );
        let now = &talks(&log)[0];
        assert_eq!(
            (now.state, now.writer, &*now.plan),
            (State::Waiting(device(1)), Some(device(2)), "no, me")
        );
        add(
            &mut log,
            1,
            2,
            Act::Counter {
                of: other,
                mine: true,
            },
            "no, me!",
        );
        assert_eq!(states(&log), [State::People]);
    }

    #[test]
    fn asking_for_the_people_beats_an_answer_sent_at_the_same_time() {
        let mut start = log();
        let plan = add(&mut start, 1, 2, Act::Propose { mine: true }, "I go first");
        let yes = say(&start, 2, 1, Act::Accept(plan), "");
        let people = say(&start, 1, 2, Act::People(Some(plan)), "");
        for order in [[&yes, &people], [&people, &yes]] {
            let mut log = log();
            log.insert(start.get(&plan).unwrap().event.clone()).unwrap();
            for event in order {
                log.insert(event.clone()).unwrap();
            }
            assert_eq!(states(&log), [State::People]);
        }
    }

    #[test]
    fn two_proposals_at_once_leave_exactly_one_to_answer() {
        let empty = log();
        let one = say(&empty, 1, 2, Act::Propose { mine: true }, "I go first");
        let two = say(&empty, 2, 1, Act::Propose { mine: true }, "I go first");
        let mut results = vec![];
        for order in [[&one, &two], [&two, &one]] {
            let mut log = log();
            for event in order {
                log.insert(event.clone()).unwrap();
            }
            let found = talks(&log);
            let open = |t: &&Talk| matches!(t.state, State::Waiting(_));
            assert_eq!(found.iter().filter(open).count(), 1);
            results.push(found);
        }
        assert_eq!(results[0], results[1]);
    }
}
