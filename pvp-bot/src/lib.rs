//! Realistic Classic 1.8 & Modern PvP training/testing bot extension for SteelMC.

mod bot;
mod commands;
mod settings;

use std::sync::{Mutex, OnceLock};

use steel_extension_api::{
    ApiResultExt as _, ExtensionContext, Hooks, PlayerId, Server,
    events::{DamageEvent, EventPriority},
    stabby,
};

use crate::{bot::PvPBot, settings::BotSettings};

mod state {
    use super::{BotSettings, Mutex, OnceLock, PlayerId, PvPBot};

    pub struct BotManager {
        pub defaults: BotSettings,
        pub bots: Vec<PvPBot>,
    }

    static MANAGER: OnceLock<Mutex<BotManager>> = OnceLock::new();

    pub fn install(defaults: BotSettings) -> Result<(), String> {
        MANAGER
            .set(Mutex::new(BotManager {
                defaults,
                bots: Vec::new(),
            }))
            .map_err(|_| "pvp-bot was initialized twice".to_owned())
    }

    pub fn with_manager<T>(f: impl FnOnce(&mut BotManager) -> T) -> Result<T, String> {
        let lock = MANAGER.get().ok_or("pvp-bot is not initialized")?;
        let mut guard = lock.lock().map_err(|_| "pvp-bot state lock poisoned")?;
        Ok(f(&mut guard))
    }

    pub fn default_settings() -> Result<BotSettings, String> {
        with_manager(|m| m.defaults.clone())
    }

    pub fn add_bot(bot: PvPBot) -> Result<(), String> {
        with_manager(|m| m.bots.push(bot))
    }

    pub fn take_all_bots() -> Result<Vec<PvPBot>, String> {
        with_manager(|m| std::mem::take(&mut m.bots))
    }

    pub fn update_settings(f: impl Fn(&mut BotSettings)) -> Result<(), String> {
        with_manager(|m| {
            f(&mut m.defaults);
            for bot in &mut m.bots {
                f(&mut bot.settings);
            }
        })
    }

    pub fn update_settings_and_collect_ids(
        f: impl Fn(&mut BotSettings),
    ) -> Result<Vec<PlayerId>, String> {
        with_manager(|m| {
            f(&mut m.defaults);
            let mut ids = Vec::with_capacity(m.bots.len());
            for bot in &mut m.bots {
                f(&mut bot.settings);
                ids.push(bot.id);
            }
            ids
        })
    }

    pub fn format_info(now_ms: u64) -> Result<String, String> {
        with_manager(|m| {
            let (label, s, combo_line) = if let Some(bot) = m.bots.first_mut() {
                let in_combo = bot.is_in_combo(now_ms);
                let hits = bot.combo_hits_taken(now_ms);
                let live_ping = bot.current_ping_ms();
                let line = format!(
                    " | active='{}' ping={}ms in_combo={} ({hits} hits)",
                    bot.name, live_ping, in_combo
                );
                ("active", bot.settings.clone(), line)
            } else {
                ("defaults", m.defaults.clone(), String::new())
            };
            format!(
                "[PvPBot ({label})] style={}, reach={:.2}, cps={:.1}, ping={}ms (+/-{}ms), combomode={} (threshold={}, combo_reach={:.2}), immortal={}, deal_damage={}, wtap={}, strafe={}, training={}{combo_line}",
                s.combat_style.as_str(),
                s.reach,
                s.cps,
                s.ping_ms,
                s.ping_jitter_ms,
                s.combo_mode.as_str(),
                s.combo_threshold,
                s.combo_reach,
                s.immortal,
                s.deal_damage,
                s.w_tap,
                s.strafe,
                s.training,
            )
        })
    }
}

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_commands(commands::register)?;
    hooks.register_server_tick(on_tick);
    hooks.on_damage_with(EventPriority::Normal, true, on_damage);
    Ok(())
}

fn init(context: ExtensionContext<'_>) -> Result<(), String> {
    let settings = BotSettings::from_toml(context.config().as_str())
        .map_err(|error| format!("invalid config.toml: {error}"))?;
    state::install(settings)
}

#[stabby::export(callback)]
fn on_tick(server: Server<'_>, tick: u64) {
    let players = server.players();
    let players_slice: Vec<_> = players.into_iter().collect();

    // Phase 1: Plan bot actions while holding the manager mutex, then release it BEFORE
    // calling any `server.*` methods (which synchronously fire `DamageEvent` -> `on_damage`).
    let planned = state::with_manager(|manager| {
        let mut actions = Vec::with_capacity(manager.bots.len());
        manager.bots.retain_mut(|bot| {
            if let Some(action) = bot.plan_tick(tick, &players_slice) {
                actions.push(action);
                true
            } else {
                false
            }
        });
        actions
    })
    .unwrap_or_default();

    // Phase 2: Execute host actions completely outside the manager mutex.
    let mut landed_bots = Vec::new();
    for action in planned {
        let Some(bot_id) = action.bot_id else {
            continue;
        };
        if action.heal_to_max
            && let (Ok(health), Ok(max_health)) = (
                server.health(bot_id).into_result(),
                server.max_health(bot_id).into_result(),
            )
            && health < max_health
        {
            let _ = server.set_health(bot_id, max_health);
        }
        let _ = server.set_food(bot_id, 20, 20.0);

        if let Some(input) = action.input {
            let _ = server.control_bot(bot_id, input);
        }
        if action.swing {
            let _ = server.bot_swing(bot_id);
        }
        for target_id in action.attacks {
            if let Ok(true) = server.bot_attack(bot_id, target_id).into_result() {
                landed_bots.push(bot_id);
            }
        }
    }

    // Phase 3: Record landed hits (W-tap trigger + combo reset).
    if !landed_bots.is_empty() {
        let _ = state::with_manager(|manager| {
            for bot_id in landed_bots {
                if let Some(bot) = manager.bots.iter_mut().find(|b| b.id == bot_id) {
                    bot.on_landed_hit();
                }
            }
        });
    }
}

fn on_damage(event: &mut DamageEvent<'_>) {
    let victim_player: Option<PlayerId> = event.victim().player.into();
    let attacker: Option<steel_extension_api::events::EntityInfo> = event.attacker().into();
    let has_attacker = attacker.is_some();
    let attacker_player: Option<PlayerId> = attacker.and_then(|info| info.player.into());
    let now_ms = Option::<Server<'_>>::from(event.player_server())
        .map_or(0, |s| s.current_tick().saturating_mul(50));

    let zero_damage = state::with_manager(|manager| {
        // 1. If a bot was hit by a player, record combo hit.
        if let Some(victim_id) = victim_player
            && let Some(bot) = manager.bots.iter_mut().find(|b| b.id == victim_id)
            && has_attacker
        {
            bot.on_hit_by_player(now_ms);
        }
        // 2. If a bot attacked a player and `deal_damage` is false, deal 0.0 damage (full KB).
        if let Some(attacker_id) = attacker_player
            && let Some(bot) = manager.bots.iter().find(|b| b.id == attacker_id)
            && !bot.settings.deal_damage
        {
            return true;
        }
        false
    })
    .unwrap_or(false);

    if zero_damage {
        event.set_amount(0.0);
    }
}

steel_extension_api::export_extension! {
    name: "pvp-bot",
    version: "0.1.0",
    depends: [],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}
