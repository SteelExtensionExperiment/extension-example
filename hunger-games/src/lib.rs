//! Hunger games: loot tables in `loot.toml` and map setup commands.
//!
//! See `specs/001-hunger-games/plan.md`.
#![recursion_limit = "256"]

mod commands;
mod config;
mod loot;
mod scan;
mod selection;
mod state;
mod timeline;

use std::{path::PathBuf, time::Instant};

use arena_manager_api::{MatchState, MatchesDyn as _};

use steel_extension_api::{
    ApiResultExt as _, BlockPos, BlockState, ExtensionContext, Hooks, PlayerId, Server, World,
    block_key,
    content::ContentRegistry,
    events::{ChunkLoadEvent, DamageEvent, EntityInfo, EventPriority, InteractEvent},
    log,
    loot::ContainerLoot,
};

use crate::{
    loot::LootFile,
    scan::{CONTAINER_BLOCKS, Container},
    selection::{PickAction, take_container_click},
    state::HungerGames,
    timeline::{RunningMatch, Step},
};

/// Ticks between progress messages of a running `/hg chests find` (5 s at 20 ticks per second).
const SCAN_PROGRESS_INTERVAL_TICKS: u64 = 100;
/// Smallest border size vanilla's `/worldborder set` accepts, in blocks.
const MIN_BORDER_SIZE: f64 = 1.0;

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_server_tick(run_scans);
    hooks.on_server_tick(update_matches);
    hooks.on_damage_with(EventPriority::Normal, true, cancel_pvp_in_grace);
    hooks.on_chunk_load(EventPriority::Monitor, resume_scans);
    hooks.on_interact(EventPriority::Normal, pick_container);
    hooks.on_content(register_loot)?;
    hooks.on_commands(commands::register)
}

/// Registers the tables of `loot.toml`. A corrupt file or a table the host refuses fails startup.
fn register_loot(registry: &mut ContentRegistry<'_>) -> Result<(), String> {
    let path = PathBuf::from(registry.data_directory().as_str()).join(loot::LOOT_FILE);
    LootFile::load(&path)?.register(registry)
}

/// A corrupt `config.toml` fails init, so the extension refuses to start.
fn init(context: ExtensionContext<'_>) -> Result<(), String> {
    let config = config::Config::from_toml(context.config().as_str())
        .map_err(|error| format!("invalid config.toml: {error}"))?;
    let loot_file = PathBuf::from(context.data_directory().as_str()).join(loot::LOOT_FILE);
    HungerGames::install(config, loot_file)
}

/// Requeues the chunk in every scan of its world that waits for it.
fn resume_scans(event: &mut ChunkLoadEvent<'_>) {
    let Ok(state) = HungerGames::get() else {
        return;
    };
    let world = event.world();
    for scan in state.scans().values_mut() {
        if scan.world() == world.as_str() {
            scan.chunk_loaded((event.x(), event.z()));
        }
    }
}

/// The loot container at `pos` and its table, reading each block state's key only once.
fn classify(
    world: &World<'_>,
    cache: &mut Vec<(BlockState, Option<&'static str>)>,
    pos: BlockPos,
) -> Result<Option<Container>, String> {
    let state = world.block(pos).into_result()?;
    let kind = if let Some((_, kind)) = cache.iter().find(|(known, _)| *known == state) {
        *kind
    } else {
        let key = block_key(state);
        let kind = CONTAINER_BLOCKS
            .into_iter()
            .find(|container| *container == key.as_str());
        cache.push((state, kind));
        kind
    };
    let Some(kind) = kind else {
        return Ok(None);
    };
    let loot: Option<ContainerLoot> = world.container_loot(pos).into_result()?.into();
    Ok(Some(Container {
        kind,
        table: loot.map(|loot| loot.table.to_string()),
    }))
}

/// Sets `table` with seed 0, so the chest rolls from the world's live loot random when opened.
pub(crate) fn set_table(
    world: &World<'_>,
    pos: BlockPos,
    table: Option<&str>,
) -> Result<(), String> {
    let loot = table.map(|table| ContainerLoot {
        table: table.into(),
        seed: 0,
    });
    world.set_container_loot(pos, loot.into()).into_result()
}

/// Advances every running `/hg chests find|setall`, reports the finished ones and the progress of
/// the ones waiting for chunks.
fn run_scans(server: &Server<'_>, tick: u64) {
    let Ok(state) = HungerGames::get() else {
        return;
    };
    let budget = state.config.scan_blocks_per_tick;
    let report_progress = tick.is_multiple_of(SCAN_PROGRESS_INTERVAL_TICKS);
    let mut messages = Vec::new();
    {
        let mut cache = state.container_states();
        state.scans().retain(|player, scan| {
            let world_key = scan.world().to_owned();
            let stepped = server.with_world(&world_key, |world| {
                let done = scan.step(budget, |_, pos| classify(&world, &mut cache, pos));
                // Emptied first: loot only fills empty slots, so a full container would get none.
                scan.assign_new(|pos, table| {
                    world.clear_container(pos).into_result()?;
                    set_table(&world, pos, Some(table))
                });
                done
            });
            let done = match stepped {
                Ok(done) => done,
                Err(error) => {
                    messages.push((*player, format!("scan stopped: {error}")));
                    return false;
                }
            };
            if done {
                messages.push((*player, scan.report().to_json()));
            } else if report_progress && scan.is_waiting() {
                messages.push((
                    *player,
                    format!("{}; fly over the rest to load it", scan.progress()),
                ));
            }
            !done
        });
    }
    for (player, message) in messages {
        // The player may have left; the result is dropped then.
        let _ = server.send_message(player, message.as_str().into());
    }
}

/// Runs the timeline of the configured game type's matches: PvP grace period and border moves.
fn update_matches(server: &Server<'_>, tick: u64) {
    let Ok(state) = HungerGames::get() else {
        return;
    };
    let config = &state.config;
    // arena-manager not loaded: no matches to run.
    let Ok(arena) = arena_manager_api::matches() else {
        return;
    };
    let running: Vec<_> = arena
        .matches(*server)
        .into_iter()
        .filter(|info| {
            info.state == MatchState::Running && info.game_type.as_str() == config.game_type
        })
        .map(|info| RunningMatch {
            id: info.id,
            world: info.world.to_string(),
            alive: info
                .players
                .iter()
                .filter(|player| player.alive)
                .map(|player| player.uuid)
                .collect(),
        })
        .collect();
    let schedule = config.schedule();
    let steps = state.timeline().update(tick, &schedule, &running);
    for (running, step) in steps {
        let message = match step {
            Step::PvpOff => format!("PvP is off for the first {} s", config.pvp_grace_seconds),
            Step::PvpOn => "PvP is on".to_owned(),
            Step::BorderWarning => {
                let can_shrink = server.with_world(&running.world, |world| {
                    world.world_border_size() > MIN_BORDER_SIZE
                });
                if can_shrink != Ok(true) {
                    continue;
                }
                format!(
                    "The border shrinks by {} blocks in {} s",
                    config.border_shrink_blocks, config.border_warning_seconds
                )
            }
            Step::ShrinkBorder => {
                let shrunk = server.with_world(&running.world, |world| {
                    shrink_border(
                        &world,
                        config.border_shrink_blocks,
                        schedule.shrink_duration,
                    )
                });
                match shrunk {
                    Ok(Ok(Some(size))) => format!(
                        "The border is shrinking to {size} blocks over {} s",
                        config.border_shrink_seconds
                    ),
                    Ok(Ok(None)) => continue,
                    Ok(Err(error)) | Err(error) => {
                        log::error(format!("border of {} not moved: {error}", running.world));
                        continue;
                    }
                }
            }
        };
        for uuid in &running.alive {
            let Some(player) = Option::<PlayerId>::from(server.player_by_uuid(*uuid)) else {
                continue;
            };
            // The player may have left; the message is dropped then.
            let _ = server.send_message(player, message.as_str().into());
        }
    }
}

/// Starts moving the border `blocks` inwards over `ticks`; returns the target size, or `None` when
/// the border is already at its minimum.
fn shrink_border(world: &World<'_>, blocks: u32, ticks: u64) -> Result<Option<f64>, String> {
    let size = world.world_border_size();
    if size <= MIN_BORDER_SIZE {
        return Ok(None);
    }
    let target = (size - f64::from(blocks)).max(MIN_BORDER_SIZE);
    let ticks = i64::try_from(ticks).map_err(|error| error.to_string())?;
    world.set_world_border_size(target, ticks).into_result()?;
    Ok(Some(target))
}

/// Cancels damage a player deals to another player while either is in a PvP grace period.
fn cancel_pvp_in_grace(event: &mut DamageEvent<'_>) {
    let Ok(state) = HungerGames::get() else {
        return;
    };
    let attacker: Option<EntityInfo> = event.attacker().into();
    let player = |entity: EntityInfo| Option::<PlayerId>::from(entity.player);
    let (Some(victim), Some(attacker)) = (player(event.victim()), attacker.and_then(player)) else {
        return;
    };
    let timeline = state.timeline();
    if timeline.protects(victim.uuid()) || timeline.protects(attacker.uuid()) {
        event.set_cancelled(true);
    }
}

/// Applies an armed `/hg chests set|clear ... here` to the loot container the player right-clicks.
fn pick_container(event: &mut InteractEvent<'_>) {
    let Ok(state) = HungerGames::get() else {
        return;
    };
    let picked = take_container_click(&mut state.selections(), event, Instant::now());
    let Some((action, pos)) = picked else {
        return;
    };
    let table = match &action {
        PickAction::Set(table) => Some(table.as_str()),
        PickAction::Clear => None,
    };
    let reply = match set_table(&event.world(), pos, table) {
        Ok(()) => commands::assigned_text(table, pos),
        Err(error) => format!("not changed: {error}"),
    };
    // The player is online: they just clicked.
    let _ = event
        .server()
        .send_message(event.player(), reply.as_str().into());
}

steel_extension_api::export_extension! {
    name: "hungergames",
    version: "0.1.0",
    depends: [],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}
