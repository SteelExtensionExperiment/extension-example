//! Calls to arena-manager: building the request with a kit per player, the capacity retry and
//! the handling of rejections. Runs on the tick thread; nothing here waits.

use arena_manager_api::{MatchesDyn as _, PlayerEntry, StartRequest};
use steel_extension_api::{Server, log, players::Uuid, scheduler};

use crate::{
    host::{self, deliver, tell},
    orchestrator::Pending,
};

/// Arena-manager rejects a request for capacity with this text (its spec D7). The contract has no
/// typed cause, so the retry decision depends on this wording.
const CAPACITY_REJECTION: &str = "no capacity";

/// Forms matches from every full queue and submits them in game type order.
pub(crate) fn pump(server: &Server<'_>) {
    if let Err(error) = host::with(|o| {
        for formed in o.form_requests() {
            o.hold(&formed.game_type, formed.players);
        }
    }) {
        log::error(error);
        return;
    }
    retry_pending(server);
}

/// Where a request ended up, decided after the state lock is released.
enum Outcome {
    Started(u64),
    /// A temporary admission failure that preserves the queued roster.
    Wait(&'static str),
    /// Players are told and go back to the front of the queue.
    Refused(String),
}

/// Asks arena-manager for a match. `players` are out of every queue and match when this runs.
pub(crate) fn submit(server: &Server<'_>, game_type: &str, players: Vec<Uuid>) {
    if let Err(error) = host::with(|o| o.hold(game_type, players)) {
        log::error(error);
        return;
    }
    retry_pending(server);
}

/// A newly formed roster also visits all older requests before it may reserve capacity.
fn retry_pending(server: &Server<'_>) {
    let Ok(ids) = host::with(|o| o.pending_ids()) else {
        return;
    };
    let mut waiting = std::collections::BTreeSet::new();
    for id in ids {
        let Ok(Some(mut group)) = host::with(|o| o.take_pending(id)) else {
            continue;
        };
        if !waiting.contains(&group.game_type) {
            match attempt(server, &group) {
                Some(Outcome::Wait(reason)) => {
                    if !group.notified {
                        for player in &group.players {
                            tell(server, *player, reason);
                        }
                    }
                    group.notified = true;
                    waiting.insert(group.game_type.clone());
                }
                Some(Outcome::Started(match_id)) => {
                    for &player in &group.players {
                        tell(
                            server,
                            player,
                            &format!("&amatch found for {}", group.game_type),
                        );
                    }
                    if let Err(error) = host::with(|orchestrator| {
                        orchestrator.begin_match(match_id, &group.game_type, group.players);
                    }) {
                        log::error(error);
                    }
                    continue;
                }
                Some(Outcome::Refused(message)) => {
                    match host::with(|orchestrator| {
                        orchestrator.refuse(&group.game_type, group.players, &message)
                    }) {
                        Ok(notices) => deliver(server, notices),
                        Err(error) => log::error(error),
                    }
                    continue;
                }
                None => continue,
            }
        }
        if let Err(error) = host::with(|o| o.retry_later(id, group)) {
            log::error(error);
        }
    }
}

pub(crate) fn install_retry(interval: u32) {
    let period = u64::from(interval);
    scheduler::run_repeating(period, period, retry_pending);
}

fn attempt(server: &Server<'_>, group: &Pending) -> Option<Outcome> {
    let game_type = group.game_type.as_str();
    let players = &group.players;
    let prepared = host::with(|o| {
        if o.is_managed(game_type) {
            Ok(None)
        } else {
            o.prepare_request(game_type, players).map(Some)
        }
    });
    let entries = match prepared {
        Ok(Ok(entries)) => entries,
        Ok(Err(notices)) => {
            deliver(server, notices);
            return None;
        }
        Err(error) => {
            log::error(error);
            return None;
        }
    };
    let answer = match entries {
        Some(entries) => arena_manager_api::matches().map(|arena| {
            arena.start_match(
                *server,
                StartRequest {
                    game_type: game_type.into(),
                    players: entries
                        .into_iter()
                        .map(|(uuid, kit)| PlayerEntry { uuid, kit })
                        .collect(),
                },
            )
        }),
        None => arena_manager_api::managed::matches().map(|arena| {
            use arena_manager_api::managed::ManagedMatchesDyn as _;
            arena.start(*server, game_type.into(), players.iter().copied().collect())
        }),
    };
    let outcome = match answer {
        Err(message) => Outcome::Refused(message),
        Ok(result) => result.match_owned(Outcome::Started, |error| {
            let message = error.to_string();
            if message == CAPACITY_REJECTION {
                Outcome::Wait("&eall arenas are busy, you will start when one is free")
            } else if message.starts_with(arena_manager_api::PLAYER_NOT_READY) {
                Outcome::Wait("&ewaiting for all players to be ready")
            } else {
                Outcome::Refused(message)
            }
        }),
    };
    Some(outcome)
}
