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

use steel_extension_api::{ApiResultExt as _, ExtensionContext, Hooks, Server, block_key};

use crate::{loot::LootFile, state::HungerGames};

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_server_tick(run_scans);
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

/// Advances every running `/hg chests find` and reports the finished ones.
fn run_scans(server: &Server<'_>, _tick: u64) {
    let Ok(state) = HungerGames::get() else {
        return;
    };
    let budget = state.config.scan_blocks_per_tick;
    let mut finished = Vec::new();
    state.scans().retain(|player, scan| {
        let step = scan.step(budget, |world, pos| {
            let block = server.block(world.into(), pos).into_result()?;
            Ok(block_key(block).to_string())
        });
        match step {
            Ok(false) => true,
            Ok(true) => {
                finished.push((*player, scan.report()));
                false
            }
            Err(error) => {
                finished.push((*player, format!("chest scan stopped: {error}")));
                false
            }
        }
    });
    for (player, message) in finished {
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
