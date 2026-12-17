//! The match runtime: reserves arenas and worlds, moves players, applies the match rules and
//! cleans up, advanced once per server tick.
//!
//! Generic over the player and operation handles of [`Host`] so it runs against the test fake.
//! Locks: the runtime is locked before the arena store; nothing here calls hook actions, which
//! the caller emits from the returned [`Emission`]s after releasing every lock.
use std::collections::{BTreeMap, BTreeSet};

use arena_manager_api::{
    MatchFailed, MatchFinished, MatchId, MatchInfo, MatchPlayer, MatchState, Participant,
};

use steel_extension_api::{
    inventory_snapshot::InventorySnapshot, log, players::Uuid, stabby::string::String as ApiString,
};

use crate::{
    allocator::{Allocation, allocate, pick_spawns},
    config::Config,
    host::Host,
    matches::{Effect, LeaveKind, Match, PlayerEvent, State},
    store::ArenaStore,
    transfer::{Arrival, LobbyReturn, Progress},
    worlds::{WorldEvent, Worlds},
};

/// Server tick rate. The host exposes none to extensions.
const TICKS_PER_SECOND: u32 = 20;
/// Big title shown to the last player standing during the lobby countdown.
const WIN_TITLE: &str = r#"{"text":"You won!","color":"gold","bold":true}"#;
/// Outlasts the one-second countdown refresh so the title never fades between updates.
const WIN_TITLE_STAY_TICKS: i32 = 2 * TICKS_PER_SECOND.cast_signed();
const TITLE_FADE_OUT_TICKS: i32 = 10;
/// One second per number; the fade-out overlaps the next number, and the last one is gone soon
/// after the start.
const START_TITLE_STAY_TICKS: i32 = TICKS_PER_SECOND.cast_signed();
const START_TITLE_SUBTITLE: &str = "The match starts soon";
/// Idle worlds are checked for removal once per second.
const CLEANUP_INTERVAL_TICKS: u64 = TICKS_PER_SECOND as u64;

/// Something a handler saw; resolved on the next tick (research R8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Incoming<P> {
    Death(P),
    Quit(P),
    Respawn(P),
}

/// A hook action to emit after every lock is released.
#[derive(Debug, Clone)]
pub enum Emission {
    Finished(MatchFinished),
    Failed(MatchFailed),
}

/// Shared inputs of one runtime call.
pub struct Context<'a> {
    pub store: &'a ArenaStore,
    pub config: &'a Config,
}

/// A validated match request: game type and players with their kits, in slot order.
pub struct Request<'a> {
    pub game_type: &'a str,
    pub players: Vec<(Uuid, Option<InventorySnapshot>)>,
    pub managed: bool,
}

struct Member<P> {
    player: P,
    uuid: Uuid,
    name: String,
    arrival: Arrival<P>,
    placed: bool,
    eliminated: bool,
    departed: bool,
}

struct Record<P> {
    id: MatchId,
    game_type: String,
    arena: String,
    world_key: String,
    rules: Match<P>,
    managed: bool,
    completion: Option<Result<Vec<arena_manager_api::managed::PlayerOutcome>, String>>,
    members: Vec<Member<P>>,
}

impl<P: Copy + PartialEq> Record<P> {
    fn member(&self, player: P) -> Option<&Member<P>> {
        self.members.iter().find(|member| member.player == player)
    }
}

pub struct Runtime<P, O> {
    worlds: Worlds<O>,
    records: Vec<Record<P>>,
    managed_games: BTreeSet<String>,
    last_arena: BTreeMap<String, String>,
    /// Dead players, moved to the lobby once they respawn.
    waiting_respawn: Vec<Uuid>,
    lobby_returns: Vec<LobbyReturn<P>>,
    next_match_id: MatchId,
    ticks: u64,
}

impl<P, O> Default for Runtime<P, O> {
    fn default() -> Self {
        Self {
            worlds: Worlds::default(),
            records: Vec::new(),
            managed_games: BTreeSet::new(),
            last_arena: BTreeMap::new(),
            waiting_respawn: Vec::new(),
            lobby_returns: Vec::new(),
            next_match_id: 1,
            ticks: 0,
        }
    }
}

fn timeout_ticks(config: &Config) -> u32 {
    let ticks = config
        .player_ready_timeout_seconds
        .saturating_mul(u64::from(TICKS_PER_SECOND));
    u32::try_from(ticks).unwrap_or(u32::MAX)
}

impl<P: Copy + PartialEq + std::fmt::Debug, O: Copy + std::fmt::Debug> Runtime<P, O> {
    pub fn register_game(&mut self, game: &str) -> Result<(), String> {
        if game.trim().is_empty() || !self.managed_games.insert(game.to_owned()) {
            return Err(format!("empty or already claimed game type {game:?}"));
        }
        Ok(())
    }

    pub fn eliminate(&mut self, id: MatchId, uuid: Uuid, departed: bool) -> Result<bool, String> {
        let member = self
            .records
            .iter_mut()
            .find(|r| r.id == id && r.managed && r.rules.state() == State::Running)
            .and_then(|record| record.members.iter_mut().find(|m| m.uuid == uuid))
            .ok_or_else(|| format!("unknown managed participant {uuid:?} in match {id}"))?;
        member.eliminated = true;
        let released = departed && !member.departed;
        member.departed |= departed;
        Ok(released)
    }

    pub fn complete_managed(
        &mut self,
        id: MatchId,
        outcome: Result<Vec<arena_manager_api::managed::PlayerOutcome>, String>,
    ) -> Result<(), String> {
        let record = self
            .records
            .iter_mut()
            .find(|r| r.id == id && r.managed)
            .ok_or_else(|| format!("unknown managed match {id}"))?;
        if record.rules.state() != State::Running || record.completion.is_some() {
            return Err(format!("match {id} is not accepting an outcome"));
        }
        record.completion = Some(match outcome {
            Err(reason) => Err(reason),
            Ok(results) => {
                if results.len() != record.members.len() {
                    return Err("result must cover the entire roster".into());
                }
                let ordered = record
                    .members
                    .iter()
                    .map(|member| {
                        results
                            .iter()
                            .find(|result| result.uuid == member.uuid)
                            .copied()
                            .ok_or_else(|| format!("missing result for {:?}", member.uuid))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(ordered)
            }
        });
        Ok(())
    }

    /// Reserves an arena (and a world when none is free) or rejects at once.
    pub fn start_match<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
        request: &Request<'_>,
    ) -> Result<MatchId, String> {
        if ctx.store.lobby.is_none() {
            return Err("no lobby is set; run /arena lobby set".to_owned());
        }
        if self.managed_games.contains(request.game_type) != request.managed {
            return Err(format!(
                "game type {} requires its registered match controller",
                request.game_type
            ));
        }
        let players = self.resolve_players(host, request)?;
        let allocation = allocate(
            ctx.store,
            &mut self.worlds.worlds,
            ctx.config.max_worlds,
            request.game_type,
            players.len(),
            request.managed,
            self.last_arena.get(request.game_type).map(String::as_str),
        )
        .map_err(|rejection| rejection.to_string())?;
        let (arena, world_key, world_ready) = match allocation {
            Allocation::Existing { world, arena } => (arena, world, true),
            Allocation::NewWorld {
                arena,
                template,
                reusable,
            } => {
                let key =
                    self.request_world(host, request.game_type, &arena, &template, reusable)?;
                if request.managed {
                    self.last_arena
                        .insert(request.game_type.to_owned(), arena.clone());
                }
                (arena, key, false)
            }
        };
        let spawns = pick_spawns(ctx.store.arena(request.game_type, &arena)?, players.len());
        let delay = u32::try_from(ctx.config.winner_return_delay_seconds).unwrap_or(u32::MAX);
        let start_countdown = ctx
            .store
            .game_type(request.game_type)
            .map_or(0, |entry| entry.start_countdown_seconds);
        let mut rules = Match::new(
            players.iter().map(|player| player.0),
            TICKS_PER_SECOND,
            delay,
            start_countdown,
        )
        .ok_or("the tick rate must be above zero")?;
        if world_ready {
            rules.world_ready();
        }
        let members = players
            .into_iter()
            .zip(spawns)
            .zip(request.players.iter())
            .map(|(((player, uuid, name), spawn), (_, kit))| Member {
                player,
                uuid,
                name,
                arrival: Arrival::new(player, world_key.clone(), spawn, kit.clone()),
                placed: false,
                eliminated: false,
                departed: false,
            })
            .collect();
        let id = self.next_match_id;
        self.next_match_id += 1;
        self.records.push(Record {
            id,
            game_type: request.game_type.to_owned(),
            arena,
            world_key,
            rules,
            managed: request.managed,
            completion: None,
            members,
        });
        Ok(id)
    }

    /// Online, ready, distinct players that are not in a match: handle, uuid and name.
    fn resolve_players<H: Host<Player = P, Operation = O>>(
        &self,
        host: &H,
        request: &Request<'_>,
    ) -> Result<Vec<(P, Uuid, String)>, String> {
        if request.players.is_empty() {
            return Err("a match needs at least one player".to_owned());
        }
        let mut players: Vec<(P, Uuid, String)> = Vec::new();
        for (uuid, _) in &request.players {
            let player = host
                .player_by_uuid(*uuid)
                .ok_or_else(|| format!("player {uuid:?} is not online"))?;
            let name = host.player_name(player)?;
            if players.iter().any(|known| known.0 == player) {
                return Err(format!("player {name} is listed twice"));
            }
            if self.waiting_respawn.contains(uuid)
                || self
                    .lobby_returns
                    .iter()
                    .any(|transfer| H::uuid(transfer.player) == *uuid)
                || !host.player_ready(player)
            {
                return Err(format!("{}{name}", arena_manager_api::PLAYER_NOT_READY));
            }
            if self.records.iter().any(|record| {
                record
                    .members
                    .iter()
                    .any(|member| member.uuid == *uuid && !member.departed)
            }) {
                return Err(format!("player {name} is already in a match"));
            }
            players.push((player, *uuid, name));
        }
        Ok(players)
    }

    /// Clones the arena's template, which must be ready.
    fn request_world<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        game_type: &str,
        arena: &str,
        template: &str,
        reusable: bool,
    ) -> Result<String, String> {
        let info = host
            .templates()?
            .into_iter()
            .find(|info| info.name == template)
            .ok_or_else(|| format!("unknown template {template}"))?;
        match info.state {
            steel_extension_api::TemplateState::Ready => {}
            steel_extension_api::TemplateState::Loading => {
                return Err(format!("template {template} is still loading"));
            }
            steel_extension_api::TemplateState::Failed => {
                return Err(format!(
                    "template {template} failed to load: {}",
                    info.message
                ));
            }
        }
        self.worlds
            .request_world(host, template, game_type, arena, reusable)
    }

    /// Whether a match is using the arena.
    #[must_use]
    pub fn arena_in_use(&self, game_type: &str, arena: &str) -> bool {
        self.records
            .iter()
            .any(|record| record.game_type == game_type && record.arena == arena)
    }

    /// Players frozen by a start countdown.
    #[must_use]
    pub fn frozen_players(&self) -> Vec<P> {
        self.records
            .iter()
            .filter(|record| matches!(record.rules.state(), State::Countdown { .. }))
            .flat_map(|record| {
                record
                    .members
                    .iter()
                    .map(|member| member.player)
                    .filter(|player| record.rules.is_alive(*player))
            })
            .collect()
    }

    /// Snapshot of every current match.
    #[must_use]
    pub fn infos(&self) -> Vec<MatchInfo> {
        self.records
            .iter()
            .map(|record| MatchInfo {
                id: record.id,
                game_type: record.game_type.as_str().into(),
                arena: record.arena.as_str().into(),
                world: match record.rules.state() {
                    State::Preparing => "",
                    _ => record.world_key.as_str(),
                }
                .into(),
                state: match_state(record.rules.state()),
                players: record
                    .members
                    .iter()
                    .map(|member| MatchPlayer {
                        uuid: member.uuid,
                        alive: !member.eliminated && record.rules.is_alive(member.player),
                    })
                    .collect(),
            })
            .collect()
    }

    /// Advances everything by one server tick and returns the actions to emit.
    pub fn tick<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
        incoming: Vec<Incoming<P>>,
    ) -> Vec<Emission> {
        self.ticks += 1;
        let mut emissions = Vec::new();
        self.apply_world_events(host, ctx, &mut emissions);
        self.apply_incoming(host, ctx, incoming, &mut emissions);
        for index in 0..self.records.len() {
            self.advance_record(host, ctx, index, &mut emissions);
        }
        self.records
            .retain(|record| !matches!(record.rules.state(), State::Finished | State::Failed));
        self.advance_lobby_returns(host, ctx);
        if self.ticks.is_multiple_of(CLEANUP_INTERVAL_TICKS) {
            for event in self.worlds.start_cleanup(host) {
                log_world_event(&event);
            }
        }
        emissions
    }

    fn apply_world_events<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
        emissions: &mut Vec<Emission>,
    ) {
        for event in self.worlds.poll(host) {
            match event {
                WorldEvent::Ready { key } => {
                    for record in self.records.iter_mut().filter(|r| r.world_key == key) {
                        record.rules.world_ready();
                    }
                }
                WorldEvent::CreateFailed { key, message, .. } => {
                    let message = format!("could not create the arena world: {message}");
                    let failing: Vec<usize> = (0..self.records.len())
                        .filter(|&index| self.records[index].world_key == key)
                        .collect();
                    for index in failing {
                        let effects = self.records[index].rules.fail(message.clone());
                        self.apply_effects(host, ctx, index, effects, &[], emissions);
                    }
                }
                event @ WorldEvent::CleanupFailed { .. } => log_world_event(&event),
            }
        }
    }

    fn apply_incoming<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
        incoming: Vec<Incoming<P>>,
        emissions: &mut Vec<Emission>,
    ) {
        let mut events: Vec<(usize, PlayerEvent<P>)> = Vec::new();
        for item in incoming {
            match item {
                Incoming::Respawn(player) => {
                    let Some(position) = self
                        .waiting_respawn
                        .iter()
                        .position(|p| *p == H::uuid(player))
                    else {
                        continue;
                    };
                    self.waiting_respawn.swap_remove(position);
                    self.start_lobby_return(ctx, player);
                }
                Incoming::Death(player) | Incoming::Quit(player) => {
                    let kind = if matches!(item, Incoming::Death(_)) {
                        LeaveKind::Death
                    } else {
                        self.waiting_respawn.retain(|p| *p != H::uuid(player));
                        LeaveKind::Quit
                    };
                    let Some(index) = self
                        .records
                        .iter()
                        .position(|record| record.member(player).is_some())
                    else {
                        continue;
                    };
                    events.push((index, PlayerEvent { player, kind }));
                }
            }
        }
        for index in 0..self.records.len() {
            let batch: Vec<PlayerEvent<P>> = events
                .iter()
                .filter(|(event_index, _)| *event_index == index)
                .map(|(_, event)| *event)
                .collect();
            if batch.is_empty() {
                continue;
            }
            let deaths: Vec<P> = batch
                .iter()
                .filter(|event| event.kind == LeaveKind::Death)
                .map(|event| event.player)
                .collect();
            if self.records[index].managed && self.records[index].rules.state() == State::Running {
                continue;
            }
            let effects = self.records[index].rules.resolve(&batch);
            self.apply_effects(host, ctx, index, effects, &deaths, emissions);
        }
    }

    /// Places players while `Starting` and runs the countdowns of `Countdown` and `Ending`.
    fn advance_record<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
        index: usize,
        emissions: &mut Vec<Emission>,
    ) {
        if let Some(completion) = self.records[index].completion.take() {
            let record = &mut self.records[index];
            record.rules.terminate();
            let online: Vec<P> = record
                .members
                .iter()
                .filter(|member| !member.departed)
                .filter_map(|member| host.player_by_uuid(member.uuid))
                .filter(|player| {
                    host.player_world(*player)
                        .is_ok_and(|world| world == record.world_key)
                })
                .collect();
            let emission = match completion {
                Ok(outcomes) => Emission::Finished(MatchFinished {
                    id: record.id,
                    game_type: record.game_type.as_str().into(),
                    participants: outcomes
                        .into_iter()
                        .zip(&record.members)
                        .map(|(result, member)| Participant {
                            uuid: member.uuid,
                            name: member.name.as_str().into(),
                            outcome: result.outcome,
                        })
                        .collect(),
                }),
                Err(reason) => Emission::Failed(MatchFailed {
                    id: record.id,
                    game_type: record.game_type.as_str().into(),
                    message: reason.into(),
                }),
            };
            self.worlds
                .release_arena(&record.world_key, &record.game_type, &record.arena);
            for player in online {
                self.return_after_match(host, ctx, player);
            }
            emissions.push(emission);
            return;
        }
        let timeout = timeout_ticks(ctx.config);
        if self.records[index].rules.state() == State::Starting {
            let mut failure = None;
            let record = &mut self.records[index];
            for member in record.members.iter_mut().filter(|member| !member.placed) {
                match member.arrival.advance(host, timeout) {
                    Progress::Pending => {}
                    Progress::Done => {
                        member.placed = true;
                        record.rules.player_placed(member.player);
                    }
                    Progress::Failed(message) => {
                        failure = Some(message);
                        break;
                    }
                }
            }
            if let Some(message) = failure {
                let effects = self.records[index].rules.fail(message);
                self.apply_effects(host, ctx, index, effects, &[], emissions);
                return;
            }
        }
        let effects = self.records[index].rules.tick();
        self.apply_effects(host, ctx, index, effects, &[], emissions);
    }

    fn apply_effects<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
        index: usize,
        effects: Vec<Effect<P>>,
        deaths: &[P],
        emissions: &mut Vec<Emission>,
    ) {
        for effect in effects {
            match effect {
                Effect::SendToLobby(player) => {
                    // A death waits for the respawn; a quit has nothing left to move.
                    if deaths.contains(&player) && !self.waiting_respawn.contains(&H::uuid(player))
                    {
                        self.waiting_respawn.push(H::uuid(player));
                    }
                }
                Effect::StartCountdown { seconds } => {
                    let record = &self.records[index];
                    let title = format!(r#"{{"text":"{seconds}","color":"yellow","bold":true}}"#);
                    let times = (0, START_TITLE_STAY_TICKS, TITLE_FADE_OUT_TICKS);
                    let alive = record
                        .members
                        .iter()
                        .filter(|member| record.rules.is_alive(member.player));
                    for member in alive {
                        let sent =
                            host.send_title(member.player, &title, START_TITLE_SUBTITLE, times);
                        if let Err(error) = sent {
                            log::warn(format!(
                                "start countdown for {} failed: {error}",
                                member.name
                            ));
                        }
                    }
                }
                Effect::Countdown { winner, seconds } => {
                    let subtitle = format!("Returning to the lobby in {seconds}");
                    let times = (0, WIN_TITLE_STAY_TICKS, TITLE_FADE_OUT_TICKS);
                    if let Err(error) = host.send_title(winner, WIN_TITLE, &subtitle, times) {
                        log::warn(format!("countdown for the winner failed: {error}"));
                    }
                }
                Effect::MoveWinnerToLobby(player) => self.start_lobby_return(ctx, player),
                Effect::ReleaseArena => {
                    let record = &self.records[index];
                    self.worlds
                        .release_arena(&record.world_key, &record.game_type, &record.arena);
                }
                Effect::Finished(results) => {
                    emissions.push(Emission::Finished(finished(&self.records[index], &results)));
                }
                Effect::Failed { message } => {
                    let record = &self.records[index];
                    emissions.push(Emission::Failed(MatchFailed {
                        id: record.id,
                        game_type: record.game_type.as_str().into(),
                        message: ApiString::from(message.as_str()),
                    }));
                    let transferred: Vec<_> = record
                        .members
                        .iter()
                        .filter(|member| member.arrival.transfer_started())
                        .filter_map(|member| host.player_by_uuid(member.uuid))
                        .collect();
                    for player in transferred {
                        self.return_after_match(host, ctx, player);
                    }
                }
            }
        }
    }

    fn return_after_match<H: Host<Player = P>>(&mut self, host: &H, ctx: &Context<'_>, player: P) {
        match host.is_dead(player) {
            Ok(true) => {
                let uuid = H::uuid(player);
                if !self.waiting_respawn.contains(&uuid) {
                    self.waiting_respawn.push(uuid);
                }
            }
            Ok(false) => self.start_lobby_return(ctx, player),
            Err(error) => {
                log::warn(format!(
                    "could not read player health before lobby return: {error}"
                ));
                self.start_lobby_return(ctx, player);
            }
        }
    }

    fn start_lobby_return(&mut self, ctx: &Context<'_>, player: P) {
        match &ctx.store.lobby {
            Some(lobby) => self.lobby_returns.push(LobbyReturn::new(player, lobby)),
            None => log::warn("no lobby is set; a player was not returned"),
        }
    }

    fn advance_lobby_returns<H: Host<Player = P, Operation = O>>(
        &mut self,
        host: &H,
        ctx: &Context<'_>,
    ) {
        let timeout = timeout_ticks(ctx.config);
        self.lobby_returns
            .retain_mut(|lobby_return| match lobby_return.advance(host, timeout) {
                Progress::Pending => true,
                Progress::Done => false,
                Progress::Failed(message) => {
                    log::warn(format!("could not return a player to the lobby: {message}"));
                    false
                }
            });
    }
}

fn finished<P: Copy + PartialEq>(
    record: &Record<P>,
    results: &[(P, arena_manager_api::Outcome)],
) -> MatchFinished {
    MatchFinished {
        id: record.id,
        game_type: record.game_type.as_str().into(),
        participants: results
            .iter()
            .filter_map(|(player, outcome)| {
                let member = record.member(*player)?;
                Some(Participant {
                    uuid: member.uuid,
                    name: member.name.as_str().into(),
                    outcome: *outcome,
                })
            })
            .collect(),
    }
}

fn match_state(state: State) -> MatchState {
    match state {
        State::Preparing => MatchState::Preparing,
        // Reported as `Starting` so `arena-manager:match/v1` keeps its ABI (hunger-games O4).
        State::Starting | State::Countdown { .. } => MatchState::Starting,
        State::Running => MatchState::Running,
        State::Ending { .. } | State::Finished | State::Failed => MatchState::Ending,
    }
}

fn log_world_event(event: &WorldEvent) {
    if let WorldEvent::CleanupFailed { key, message } = event {
        log::warn(format!("could not remove arena world {key}: {message}"));
    }
}

#[cfg(test)]
mod tests;
