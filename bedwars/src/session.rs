mod bed_notice;
mod hud;
mod inventory;

use crate::Mutex;
use std::collections::{BTreeMap, BTreeSet};

use arena_manager_api::{MatchInfo, managed::PlayerOutcome};
use steel_extension_api::{
    Billboard, BlockPos, GameMode, PlayerId, Position, Server, default_block_state,
    events::Location, players::Uuid,
};

use crate::{
    api,
    config::{Arena, Marker},
    economy::Economy,
    lock,
    round::{Life, Round, TICKS_PER_SECOND},
    shop::ShopState,
};

const GENERATOR_LABEL_HEIGHT_BLOCKS: f64 = 2.0;

pub(crate) struct Session {
    pub id: arena_manager_api::MatchId,
    pub arena: &'static Arena,
    pub world: String,
    pub rules: Mutex<Round>,
    pub upgrades: Mutex<ShopState>,
    pub sword_checks: Mutex<BTreeMap<Uuid, bool>>,
    pub merchants: BTreeMap<Uuid, bool>,
    economy: Mutex<Economy>,
    bases: Mutex<BTreeMap<Uuid, usize>>,
    pub special: Mutex<crate::special::SpecialState>,
    reconnect_after: Mutex<BTreeMap<Uuid, u64>>,
    deferred_drops: Mutex<std::collections::VecDeque<inventory::PendingDrop>>,
    pending_kit: Mutex<BTreeSet<Uuid>>,
    reported: Mutex<BTreeMap<Uuid, bool>>,
    pub waiting: Mutex<BTreeSet<Uuid>>,
}

pub(crate) fn position([x, y, z]: Marker) -> Position {
    Position {
        x: f64::from(x) + 0.5,
        y: f64::from(y),
        z: f64::from(z) + 0.5,
    }
}

pub(crate) fn block([x, y, z]: Marker) -> BlockPos {
    BlockPos { x, y, z }
}

impl Session {
    pub fn start(
        arena: &'static Arena,
        info: &MatchInfo,
        server: &Server<'_>,
        tick: u64,
    ) -> Result<Self, String> {
        let roster: Vec<_> = info.players.iter().map(|p| p.uuid).collect();
        let team_size = arena.modes[info.game_type.as_str()];
        let rules = Round::new(&roster, arena.teams.len(), team_size)?;
        let key = info.world.as_str();
        let mut merchants = BTreeMap::new();

        server.with_world(key, |world| -> Result<(), String> {
            for base in &arena.teams {
                base.check_layout(&world)?;
            }

            for base in &arena.teams {
                for (marker, title, upgrades) in [
                    (base.shop, "Item Shop", false),
                    (base.upgrades, "Team Upgrades", true),
                ] {
                    let mut pos = position(marker);
                    let merchant = api(world.spawn_entity("minecraft:interaction".into(), pos))?;
                    merchants.insert(merchant, upgrades);
                    pos.y += 1.0;
                    api(server.create_hologram(key.into(), pos, title.into(), Billboard::Center))?;
                }
            }

            for &site in &arena.diamonds {
                let mut pos = position(site);
                pos.y += GENERATOR_LABEL_HEIGHT_BLOCKS;
                let label = r#"{"text":"Diamond Generator","color":"aqua"}"#;
                api(server.create_hologram(key.into(), pos, label.into(), Billboard::Center))?;
            }

            Ok(())
        })??;

        let session = Self {
            id: info.id,
            arena,
            world: key.to_owned(),
            rules: Mutex::new(rules),
            sword_checks: Mutex::default(),
            upgrades: Mutex::default(),
            merchants,
            bases: Mutex::default(),
            economy: Mutex::new(Economy::new(tick, team_size)),
            waiting: Mutex::default(),
            reported: Mutex::default(),
            pending_kit: Mutex::new(roster.into_iter().collect()),
            reconnect_after: Mutex::default(),
            special: Mutex::default(),
            deferred_drops: Mutex::default(),
        };
        Ok(session)
    }

    fn teleport(
        &self,
        server: &Server<'_>,
        player: PlayerId,
        marker: Marker,
    ) -> Result<(), String> {
        let Position { x, y, z } = position(marker);
        let center = position(self.arena.spectator);
        let yaw = (x - center.x).atan2(center.z - z).to_degrees() as f32;
        api(server.teleport_to(
            player,
            Location {
                x,
                y,
                z,
                yaw,
                pitch: 0.0,
                world: self.world.as_str().into(),
            },
        ))
    }

    fn equip(&self, server: &Server<'_>, player: PlayerId, team: usize) -> Result<(), String> {
        let base = &self.arena.teams[team];
        self.teleport(server, player, base.spawn)?;
        api(server.clear_inventory(player))?;
        api(server.set_game_mode(player, GameMode::Survival))?;
        lock(&self.upgrades).respawn(server, player, team, &base.color)
    }

    pub fn active_team(&self, id: PlayerId) -> Option<usize> {
        let round = lock(&self.rules);
        let member = round.players.get(&id.uuid())?;
        (member.life == Life::Playing).then_some(member.team)
    }

    pub fn buildable(&self, marker: Marker) -> bool {
        const SPAWN_RADIUS: i32 = 5;
        const MERCHANT_RADIUS: i32 = 1;
        const GENERATOR_RADIUS: i32 = 1;

        if (0..3).any(|i| !(self.arena.build_min[i]..=self.arena.build_max[i]).contains(&marker[i]))
        {
            return false;
        }
        let near = |center: Marker, radius: i32| {
            let squared: f64 = (0..3)
                .map(|i| (f64::from(marker[i]) - f64::from(center[i])).powi(2))
                .sum();
            squared <= f64::from(radius).powi(2)
        };
        !self.arena.teams.iter().any(|base| {
            base.bed.contains(&marker)
                || near(base.spawn, SPAWN_RADIUS)
                || near(base.shop, MERCHANT_RADIUS)
                || near(base.upgrades, MERCHANT_RADIUS)
                || near(base.forge, GENERATOR_RADIUS)
        }) && !self
            .arena
            .diamonds
            .iter()
            .chain(&self.arena.emeralds)
            .any(|&pos| near(pos, GENERATOR_RADIUS))
    }

    pub fn remove_bed(&self, server: &Server<'_>, team: usize) -> Result<(), String> {
        let base = &self.arena.teams[team];
        let air = api(default_block_state("minecraft:air".into()))?;
        server.with_world(&self.world, |world| {
            for marker in base.bed {
                api(world.set_block(block(marker), air))?;
            }
            Ok::<_, String>(())
        })??;
        Ok(())
    }

    pub fn advance(
        &self,
        server: &Server<'_>,
        tick: u64,
    ) -> Result<Option<Vec<PlayerOutcome>>, String> {
        let active: Vec<_> = lock(&self.rules)
            .players
            .iter()
            .filter(|(_, p)| p.life == Life::Playing)
            .map(|(&id, _)| id)
            .collect();
        let forge_levels = {
            let upgrades = lock(&self.upgrades);
            (0..self.arena.teams.len())
                .map(|team| usize::from(upgrades.forge_level(team)))
                .collect::<Vec<_>>()
        };
        let events = server.with_world(&self.world, |world| {
            lock(&self.economy).tick(&world, self.arena, tick, &forge_levels, server, &active)
        })??;
        let beds = {
            let mut round = lock(&self.rules);
            let expired = if events.beds_gone {
                (0..round.teams.len()).collect()
            } else {
                round.expired_beds(tick)
            };
            expired
                .into_iter()
                .filter(|&team| round.remove_bed(team))
                .collect::<Vec<_>>()
        };
        for team in beds {
            self.remove_bed(server, team)?;
            self.notify_bed_destroyed(server, team, None);
        }

        let roster: Vec<_> = lock(&self.rules).players.keys().copied().collect();
        for uuid in roster {
            if let Err(error) = self.advance_player(server, uuid, tick) {
                steel_extension_api::log::warn(format!(
                    "Bed Wars match #{}, player {uuid}: {error}",
                    self.id
                ));
            }
        }
        self.retry_drops(server, tick)?;
        crate::special::tick(self, server, tick)?;
        let outcomes = lock(&self.rules).results(events.time_up);
        if let Some(scores) = &outcomes {
            let winner = scores
                .iter()
                .find(|score| score.outcome == arena_manager_api::Outcome::Won);
            let message = winner.map_or_else(
                || "The match ended in a draw.".to_owned(),
                |winner| {
                    let team = lock(&self.rules).players[&winner.uuid].team;
                    format!("The {} team wins!", self.arena.teams[team].color)
                },
            );
            self.announce(server, &message);
        }
        Ok(outcomes)
    }

    fn advance_player(&self, server: &Server<'_>, uuid: Uuid, tick: u64) -> Result<(), String> {
        let life = lock(&self.rules).players[&uuid].life;
        if life == Life::Left {
            return Ok(());
        }
        let Some(player) = Option::from(server.player_by_uuid(uuid)) else {
            lock(&self.rules).disconnect(uuid, tick);
            lock(&self.pending_kit).remove(&uuid);
            return Ok(());
        };
        if !server.player_ready(player) {
            return Ok(());
        }
        let location = api(server.player_location(player))?;
        if location.world.as_str() != self.world {
            if life == Life::Disconnected {
                self.request_rejoin(server, player, tick);
            } else {
                lock(&self.rules).leave_world(uuid, tick);
                lock(&self.bases).remove(&uuid);
                lock(&self.waiting).remove(&uuid);
                lock(&self.pending_kit).remove(&uuid);
                if let Some(game) = crate::GAME.get() {
                    game.shop.forget(player);
                }
                api(server.clear_sidebar(player))?;
            }
            return Ok(());
        }
        if life == Life::Disconnected && lock(&self.rules).rejoin(uuid, tick) {
            lock(&self.waiting).insert(uuid);
            lock(&self.reconnect_after).remove(&uuid);
        }
        if lock(&self.waiting).contains(&uuid) {
            api(server.set_game_mode(player, GameMode::Spectator))?;
            self.teleport(server, player, self.arena.spectator)?;
            lock(&self.waiting).remove(&uuid);
        }
        let (playing, team) = {
            let mut rules = lock(&self.rules);
            if rules.respawn(uuid, tick) {
                lock(&self.pending_kit).insert(uuid);
            }
            let member = &rules.players[&uuid];
            (member.life == Life::Playing, member.team)
        };
        if playing && lock(&self.pending_kit).contains(&uuid) {
            self.equip(server, player, team)?;
            lock(&self.pending_kit).remove(&uuid);
        }
        if tick.is_multiple_of(TICKS_PER_SECOND) {
            self.visit_base(server, player, tick)?;
            self.hud(server, player, tick)?;
        }
        crate::special::sync_armor(self, server, player)?;
        Ok(())
    }

    pub fn report_eliminations(&self) -> Result<(), String> {
        use arena_manager_api::managed::{self, ManagedMatchesDyn as _};
        let changes = {
            let rules = lock(&self.rules);
            let reported = lock(&self.reported);
            rules
                .players
                .iter()
                .filter(|(_, p)| !p.life.survives())
                .map(|(&id, p)| (id, p.life == Life::Left))
                .filter(|(id, departed)| reported.get(id) != Some(departed))
                .collect::<Vec<_>>()
        };
        for (id, departed) in changes {
            api(managed::matches()?.eliminate(self.id, id, departed))?;
            lock(&self.reported).insert(id, departed);
        }
        Ok(())
    }

    fn request_rejoin(&self, server: &Server<'_>, player: PlayerId, tick: u64) {
        const TRANSFER_RETRY: u64 = 15 * TICKS_PER_SECOND;
        {
            let mut attempts = lock(&self.reconnect_after);
            if attempts
                .get(&player.uuid())
                .is_some_and(|&retry| tick < retry)
            {
                return;
            }
            attempts.insert(player.uuid(), tick + TRANSFER_RETRY);
        }

        if let Err(error) = api(server.select_world(player, self.world.as_str().into())) {
            eprintln!(
                "Could not return {} to the Bed Wars match: {error}",
                player.uuid()
            );
        }
    }

    fn visit_base(&self, server: &Server<'_>, player: PlayerId, tick: u64) -> Result<(), String> {
        const ISLAND_RADIUS: f64 = 17.0;

        let Some(team) = self.active_team(player) else {
            lock(&self.bases).remove(&player.uuid());
            return Ok(());
        };
        let at_base = |bed, location: &Location| {
            let at = position(bed);
            (at.x - location.x).powi(2) + (at.y - location.y).powi(2) + (at.z - location.z).powi(2)
                <= ISLAND_RADIUS.powi(2)
        };
        let location = api(server.player_location(player))?;
        let owner = self
            .arena
            .teams
            .iter()
            .position(|base| at_base(base.bed[0], &location));
        let Some(owner) = owner else {
            lock(&self.bases).remove(&player.uuid());
            return Ok(());
        };

        let previous = lock(&self.bases).insert(player.uuid(), owner);
        if owner == team {
            if lock(&self.upgrades).has_heal_pool(owner) {
                let effect =
                    steel_extension_api::effects::Effect::new("minecraft:regeneration", 40, 1);
                api(server.add_effect(player, effect))?;
            }
            return Ok(());
        }
        if previous == Some(owner)
            || !lock(&self.rules).teams[owner].has_bed
            || lock(&self.special).milk_active(player.uuid(), tick)
        {
            return Ok(());
        }
        let Some(trap) = lock(&self.upgrades).take_trap(owner) else {
            return Ok(());
        };
        let members: Vec<_> = lock(&self.rules)
            .players
            .iter()
            .filter(|(_, member)| {
                member.team == owner
                    && matches!(member.life, Life::Playing | Life::Respawning { .. })
            })
            .map(|(&id, member)| (id, member.life))
            .collect();
        let defenders = members.into_iter().filter_map(|(id, life)| {
            let defender = Option::from(server.player_by_uuid(id))?;
            let location = api(server.player_location(defender)).ok()?;
            if location.world.as_str() != self.world {
                return None;
            }
            let defending_home =
                life == Life::Playing && at_base(self.arena.teams[owner].bed[0], &location);
            Some((defender, defending_home))
        });
        trap.trigger(server, player, &self.arena.teams[team].color, defenders);
        Ok(())
    }
}
