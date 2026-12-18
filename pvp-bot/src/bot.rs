//! Realistic PvP bot AI with two-way ping simulation, W-tapping, strafing, and combo modes.

use std::collections::VecDeque;

use steel_extension_api::{BotInput, PlayerControls, PlayerId, PlayerInfo, Position};

use crate::settings::{BotSettings, ComboMode};

const PLAYER_EYE_HEIGHT: f64 = 1.62;
const PLAYER_HALF_WIDTH: f64 = 0.3;
const PLAYER_HEIGHT: f64 = 1.8;
const SNAPSHOT_RETENTION_MS: u64 = 1500;
const SERVER_REACH_LATENCY_TOLERANCE: f64 = 0.25;
const W_TAP_PAUSE_TICKS: u8 = 2;
const STRAFE_ENGAGE_DISTANCE: f64 = 5.5;
const MIN_APPROACH_DISTANCE: f64 = 0.4;
const STUCK_DELTA_SQ_THRESHOLD: f64 = 0.002;
const MS_PER_TICK: u64 = 50;

/// Historical snapshot of a target player's position for inbound ping simulation.
#[derive(Debug, Clone, Copy)]
struct TargetSnapshot {
    timestamp_ms: u64,
    target: PlayerId,
    pos: Position,
}

/// Outbound click/attack queued to simulate client-to-server latency.
#[derive(Debug, Clone, Copy)]
struct DelayedAttack {
    execute_at_ms: u64,
    target: PlayerId,
    was_hit_on_client: bool,
}

/// Actions produced by one bot AI tick, executed outside the manager mutex to avoid
/// re-entrant locking when `bot_attack` synchronously fires `DamageEvent`.
#[derive(Default)]
pub struct BotTickActions {
    /// Bot identity.
    pub bot_id: Option<PlayerId>,
    /// Movement/look input to apply this tick.
    pub input: Option<BotInput>,
    /// Whether to heal the bot back to max health (`immortal`).
    pub heal_to_max: bool,
    /// Whether to visibly swing the bot's arm.
    pub swing: bool,
    /// Target players to attack this tick via `server.bot_attack`.
    pub attacks: Vec<PlayerId>,
}

/// Runtime state of one active PvP bot.
#[derive(Debug)]
pub struct PvPBot {
    /// Bot's live player identity.
    pub id: PlayerId,
    /// Bot's display name.
    pub name: String,
    /// World key where the bot was spawned.
    pub world: String,
    /// Mutable bot configuration.
    pub settings: BotSettings,
    /// Optional locked target player.
    pub fixed_target: Option<PlayerId>,

    combo_hits_taken: u32,
    last_hit_taken_ms: u64,
    last_click_ms: u64,
    current_ping_ms: u32,
    last_ping_update_ms: u64,
    w_tap_pause_ticks: u8,
    strafe_dir: i8,
    next_strafe_switch_tick: u64,
    last_pos: Option<Position>,
    last_attempted_forward: bool,
    rng_state: u64,

    target_history: VecDeque<TargetSnapshot>,
    pending_attacks: VecDeque<DelayedAttack>,
}

impl PvPBot {
    /// Creates a new bot state wrapper around an already-spawned server-controlled player.
    #[must_use]
    pub fn new(
        id: PlayerId,
        name: String,
        world: String,
        settings: BotSettings,
        fixed_target: Option<PlayerId>,
        initial_tick: u64,
    ) -> Self {
        let initial_ping = settings.ping_ms;
        Self {
            id,
            name,
            world,
            settings,
            fixed_target,
            combo_hits_taken: 0,
            last_hit_taken_ms: 0,
            last_click_ms: 0,
            current_ping_ms: initial_ping,
            last_ping_update_ms: 0,
            w_tap_pause_ticks: 0,
            strafe_dir: 1,
            next_strafe_switch_tick: initial_tick + 25,
            last_pos: None,
            last_attempted_forward: false,
            rng_state: initial_tick.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1),
            target_history: VecDeque::new(),
            pending_attacks: VecDeque::new(),
        }
    }

    /// Records that this bot took a hit from a player, updating combo state.
    pub fn on_hit_by_player(&mut self, now_ms: u64) {
        self.combo_hits_taken = self.combo_hits_taken.saturating_add(1);
        self.last_hit_taken_ms = now_ms;
        if self.is_in_combo(now_ms) && self.settings.combo_mode == ComboMode::NoHit {
            self.pending_attacks.clear();
        }
    }

    /// Returns whether the bot is currently in a combo.
    pub fn is_in_combo(&mut self, now_ms: u64) -> bool {
        if self.combo_hits_taken == 0 {
            return false;
        }
        let elapsed = now_ms.saturating_sub(self.last_hit_taken_ms);
        if elapsed > self.settings.combo_reset_time_ms {
            self.combo_hits_taken = 0;
            return false;
        }
        self.combo_hits_taken >= self.settings.combo_threshold
    }

    /// Returns current combo hit streak (after refreshing timeout).
    pub fn combo_hits_taken(&mut self, now_ms: u64) -> u32 {
        let _ = self.is_in_combo(now_ms);
        self.combo_hits_taken
    }

    /// Returns the currently simulated ping (base +/- jitter).
    #[must_use]
    pub const fn current_ping_ms(&self) -> u32 {
        self.current_ping_ms
    }

    /// Records that this bot landed a server attack, resetting combo streak and triggering W-tap.
    pub fn on_landed_hit(&mut self) {
        self.combo_hits_taken = 0;
        if self.settings.w_tap {
            self.w_tap_pause_ticks = W_TAP_PAUSE_TICKS;
        }
    }

    /// Computes this bot's tick actions without calling any `Server` methods that could
    /// synchronously re-enter extension event hooks. Returns `None` if the bot is offline.
    pub fn plan_tick(
        &mut self,
        tick: u64,
        players: &[PlayerInfo],
    ) -> Option<BotTickActions> {
        let me = players.iter().find(|p| p.id == self.id)?;
        let now_ms = tick.saturating_mul(MS_PER_TICK);
        let mut actions = BotTickActions {
            bot_id: Some(self.id),
            heal_to_max: self.settings.immortal,
            ..BotTickActions::default()
        };

        // Find target player in the same world.
        let Some(target) = self.find_target(me, players) else {
            self.target_history.clear();
            self.pending_attacks.clear();
            actions.input = Some(BotInput {
                yaw: 0.0,
                pitch: 0.0,
                movement: PlayerControls::default(),
                dig: None.into(),
            });
            return Some(actions);
        };

        self.record_target_snapshot(target, now_ms);

        // Two-way ping split: inbound (ping/2) for perceived position, outbound (ping/2) for attacks.
        let effective_ping = u64::from(self.update_effective_ping(now_ms));
        let inbound_delay = effective_ping / 2;
        let outbound_delay = effective_ping.saturating_sub(inbound_delay);

        let perceived_pos =
            self.perceived_target_position(target, now_ms.saturating_sub(inbound_delay));
        let (yaw, pitch) = aim_angles(me.position, perceived_pos);
        let perceived_dist = eye_to_hitbox_distance(me.position, perceived_pos);
        let in_combo = self.is_in_combo(now_ms);

        // Movement: approach, W-tap sprint reset, strafe, and stuck-jump.
        let should_move_forward = (!in_combo || self.settings.sprint_during_combo)
            && perceived_dist > MIN_APPROACH_DISTANCE;

        let mut movement = PlayerControls::default();
        if should_move_forward {
            if self.w_tap_pause_ticks > 0 {
                self.w_tap_pause_ticks -= 1;
                // Brief W-tap release: drop sprint & forward for 2 ticks so `bot.rs` re-arms sprint KB.
                movement.forward = false;
                movement.sprint = false;
            } else {
                movement.forward = true;
                movement.sprint = true;
            }

            let suppress_evasive = self.settings.training && in_combo;

            if self.settings.strafe && !suppress_evasive && perceived_dist <= STRAFE_ENGAGE_DISTANCE
            {
                if tick >= self.next_strafe_switch_tick {
                    self.strafe_dir = -self.strafe_dir;
                    let interval = 18 + (self.next_rand() % 20);
                    self.next_strafe_switch_tick = tick + interval;
                }
                movement.left = self.strafe_dir < 0;
                movement.right = self.strafe_dir > 0;
            }

            // Auto-jump if stuck against a 1-block ledge while trying to move forward.
            if !suppress_evasive
                && self.last_attempted_forward
                && let Some(prev) = self.last_pos
            {
                let dx = me.position.x - prev.x;
                let dz = me.position.z - prev.z;
                if dx * dx + dz * dz < STUCK_DELTA_SQ_THRESHOLD {
                    movement.jump = true;
                }
            }
        }

        self.last_pos = Some(me.position);
        self.last_attempted_forward = movement.forward;
        actions.input = Some(BotInput {
            yaw,
            pitch,
            movement,
            dig: None.into(),
        });

        // Client-side click attempt (immediate or queued by outbound_delay).
        self.plan_click_attempt(
            target.id,
            perceived_dist,
            in_combo,
            now_ms,
            outbound_delay,
            &mut actions,
        );

        // Process any outbound attacks whose simulated latency has elapsed.
        self.plan_delayed_attacks(me.position, players, now_ms, &mut actions);

        Some(actions)
    }

    fn find_target<'a>(&self, me: &PlayerInfo, players: &'a [PlayerInfo]) -> Option<&'a PlayerInfo> {
        if let Some(fixed) = self.fixed_target {
            return players
                .iter()
                .find(|p| p.id == fixed && p.world.as_str() == self.world);
        }
        let max_dist_sq = self.settings.search_radius * self.settings.search_radius;
        players
            .iter()
            .filter(|p| p.id != self.id && !p.bot && p.world.as_str() == self.world)
            .filter_map(|p| {
                let d_sq = dist_sq(me.position, p.position);
                (d_sq <= max_dist_sq).then_some((d_sq, p))
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, p)| p)
    }

    fn update_effective_ping(&mut self, now_ms: u64) -> u32 {
        let base = self.settings.ping_ms;
        if base == 0 {
            self.current_ping_ms = 0;
            return 0;
        }
        if now_ms.saturating_sub(self.last_ping_update_ms) >= 250 {
            self.last_ping_update_ms = now_ms;
            let jitter = self.settings.ping_jitter_ms;
            if jitter > 0 {
                let span = u64::from(jitter) * 2 + 1;
                let offset = (self.next_rand() % span) as i64 - i64::from(jitter);
                let adjusted = (i64::from(base) + offset).max(0) as u32;
                self.current_ping_ms = adjusted;
            } else {
                self.current_ping_ms = base;
            }
        }
        self.current_ping_ms
    }

    fn record_target_snapshot(&mut self, target: &PlayerInfo, now_ms: u64) {
        if self
            .target_history
            .back()
            .is_some_and(|last| last.target != target.id)
        {
            self.target_history.clear();
        }
        self.target_history.push_back(TargetSnapshot {
            timestamp_ms: now_ms,
            target: target.id,
            pos: target.position,
        });
        while self.target_history.len() > 1
            && self
                .target_history
                .front()
                .is_some_and(|front| now_ms.saturating_sub(front.timestamp_ms) > SNAPSHOT_RETENTION_MS)
        {
            self.target_history.pop_front();
        }
    }

    fn perceived_target_position(&self, target: &PlayerInfo, target_time_ms: u64) -> Position {
        let mut chosen = None;
        for snap in &self.target_history {
            if snap.target == target.id && snap.timestamp_ms <= target_time_ms {
                chosen = Some(snap.pos);
            }
        }
        chosen
            .or_else(|| self.target_history.front().map(|s| s.pos))
            .unwrap_or(target.position)
    }

    fn active_reach(&self, in_combo: bool) -> Option<f64> {
        if !in_combo {
            return Some(self.settings.reach);
        }
        match self.settings.combo_mode {
            ComboMode::NoHit => None,
            ComboMode::ReducedReach => Some(self.settings.combo_reach),
            ComboMode::Normal => Some(self.settings.reach),
        }
    }

    fn plan_click_attempt(
        &mut self,
        target_id: PlayerId,
        perceived_dist: f64,
        in_combo: bool,
        now_ms: u64,
        outbound_delay: u64,
        actions: &mut BotTickActions,
    ) {
        if self.settings.cps <= 0.0 {
            return;
        }
        let Some(active_reach) = self.active_reach(in_combo) else {
            return;
        };
        let click_interval_ms = (1000.0 / self.settings.cps).round().max(1.0) as u64;
        if now_ms.saturating_sub(self.last_click_ms) < click_interval_ms {
            return;
        }

        let max_swing = active_reach.max(self.settings.swing_range);
        if perceived_dist > max_swing {
            return;
        }

        self.last_click_ms = now_ms;
        let hit_on_client = perceived_dist <= active_reach;

        if outbound_delay == 0 {
            actions.swing = true;
            if hit_on_client {
                actions.attacks.push(target_id);
            }
        } else {
            self.pending_attacks.push_back(DelayedAttack {
                execute_at_ms: now_ms.saturating_add(outbound_delay),
                target: target_id,
                was_hit_on_client: hit_on_client,
            });
        }
    }

    fn plan_delayed_attacks(
        &mut self,
        my_pos: Position,
        players: &[PlayerInfo],
        now_ms: u64,
        actions: &mut BotTickActions,
    ) {
        while let Some(front) = self.pending_attacks.front().copied() {
            if now_ms < front.execute_at_ms {
                break;
            }
            self.pending_attacks.pop_front();

            let in_combo = self.is_in_combo(now_ms);
            let Some(active_reach) = self.active_reach(in_combo) else {
                continue;
            };

            actions.swing = true;
            if !front.was_hit_on_client {
                continue;
            }

            let Some(target) = players
                .iter()
                .find(|p| p.id == front.target && p.world.as_str() == self.world)
            else {
                continue;
            };

            let server_dist = eye_to_hitbox_distance(my_pos, target.position);
            let max_allowed = if in_combo && self.settings.combo_mode == ComboMode::ReducedReach {
                active_reach
            } else {
                active_reach + SERVER_REACH_LATENCY_TOLERANCE
            };

            if server_dist <= max_allowed {
                actions.attacks.push(front.target);
            }
        }
    }

    fn next_rand(&mut self) -> u64 {
        // Simple deterministic xorshift64* (no external rand dependency needed).
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

fn dist_sq(a: Position, b: Position) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let dz = a.z - b.z;
    dx * dx + dy * dy + dz * dz
}

fn eye_to_hitbox_distance(bot_pos: Position, target_pos: Position) -> f64 {
    let eye_x = bot_pos.x;
    let eye_y = bot_pos.y + PLAYER_EYE_HEIGHT;
    let eye_z = bot_pos.z;

    let min_x = target_pos.x - PLAYER_HALF_WIDTH;
    let max_x = target_pos.x + PLAYER_HALF_WIDTH;
    let min_y = target_pos.y;
    let max_y = target_pos.y + PLAYER_HEIGHT;
    let min_z = target_pos.z - PLAYER_HALF_WIDTH;
    let max_z = target_pos.z + PLAYER_HALF_WIDTH;

    let clamped_x = eye_x.clamp(min_x, max_x);
    let clamped_y = eye_y.clamp(min_y, max_y);
    let clamped_z = eye_z.clamp(min_z, max_z);

    let dx = eye_x - clamped_x;
    let dy = eye_y - clamped_y;
    let dz = eye_z - clamped_z;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn aim_angles(bot_pos: Position, target_pos: Position) -> (f32, f32) {
    let dx = target_pos.x - bot_pos.x;
    let dy = (target_pos.y + PLAYER_EYE_HEIGHT * 0.85) - (bot_pos.y + PLAYER_EYE_HEIGHT);
    let dz = target_pos.z - bot_pos.z;
    let horiz = (dx * dx + dz * dz).sqrt().max(1.0e-6);
    let yaw = (-dx.atan2(dz).to_degrees()) as f32;
    let pitch = (-dy.atan2(horiz).to_degrees()).clamp(-90.0, 90.0) as f32;
    (yaw, pitch)
}
