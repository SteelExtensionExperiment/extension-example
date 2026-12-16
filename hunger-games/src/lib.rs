//! Hunger games: loot tables in `loot.toml` and map setup commands.
//!
//! Registering the tables and assigning them to chests waits for host spec 008; see
//! `specs/001-hunger-games/plan.md`.
#![recursion_limit = "256"]

mod commands;
mod config;
mod loot;
mod scan;
mod selection;
mod state;

use std::path::PathBuf;

use steel_extension_api::{
    ApiResultExt as _, BlockPos, BlockState, ExtensionContext, Hooks, Server, block_key,
    events::{ChunkLoadEvent, EventPriority},
};

use crate::{loot::LootFile, scan::CONTAINER_BLOCKS, state::HungerGames};

/// Ticks between progress messages of a running `/hg chests find` (5 s at 20 ticks per second).
const SCAN_PROGRESS_INTERVAL_TICKS: u64 = 100;

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_server_tick(run_scans);
    hooks.on_chunk_load(EventPriority::Monitor, resume_scans);
    hooks.on_commands(commands::register)
}

/// A corrupt `config.toml` or `loot.toml` fails init, so the extension refuses to start.
fn init(context: ExtensionContext<'_>) -> Result<(), String> {
    let config = config::Config::from_toml(context.config().as_str())
        .map_err(|error| format!("invalid config.toml: {error}"))?;
    let loot_file = PathBuf::from(context.data_directory().as_str()).join(loot::LOOT_FILE);
    LootFile::load(&loot_file)?;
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

/// The container block at `pos`, reading each block state's key only once.
fn classify(
    server: &Server<'_>,
    cache: &mut Vec<(BlockState, Option<&'static str>)>,
    world: &str,
    pos: BlockPos,
) -> Result<Option<&'static str>, String> {
    let state = server.block(world.into(), pos).into_result()?;
    if let Some((_, kind)) = cache.iter().find(|(known, _)| *known == state) {
        return Ok(*kind);
    }
    let key = block_key(state);
    let kind = CONTAINER_BLOCKS
        .into_iter()
        .find(|container| *container == key.as_str());
    cache.push((state, kind));
    Ok(kind)
}

/// Advances every running `/hg chests find`, reports the finished ones and the progress of the
/// ones waiting for chunks.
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
            let done = scan.step(budget, |world, pos| {
                classify(server, &mut cache, world, pos)
            });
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

steel_extension_api::export_extension! {
    name: "hungergames",
    version: "0.1.0",
    depends: [],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}
