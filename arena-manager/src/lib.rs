//! Arena manager: arenas per game type, match state machine, world limit and cleanup.
#![recursion_limit = "256"]

mod allocator;
mod commands;
mod config;
mod host;
mod managed;
mod matches;
mod runtime;
mod service;
mod state;
mod store;
mod transfer;
mod worlds;

use std::path::PathBuf;

use steel_extension_api::{
    ExtensionContext, Hooks, PlayerId,
    events::{EntityInfo, EventPriority},
    services, stabby,
};

use runtime::Incoming;

/// Handlers only enqueue; the tick resolves the batch (research R8). The freeze handlers only
/// read the frozen set.
fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_death(EventPriority::Monitor, |event| {
        enqueue(Incoming::Death(event.player()));
    });
    hooks.on_quit(EventPriority::Monitor, |event| {
        enqueue(Incoming::Quit(event.player()));
    });
    hooks.on_respawn(EventPriority::Monitor, |event| {
        enqueue(Incoming::Respawn(event.player()));
    });
    hooks.on_server_tick(service::on_tick);
    freeze_during_start_countdown(&mut hooks);
    hooks.on_commands(commands::register)
}

/// Cancels moving out of the block, damage, block changes and every interaction of players in a
/// start countdown. Moves fire per block, so looking around stays free.
fn freeze_during_start_countdown(hooks: &mut Hooks<'_>) {
    hooks.on_move_with(EventPriority::Normal, true, |event| {
        if event.from().block() != event.to().block() && is_frozen(event.player()) {
            event.set_cancelled(true);
        }
    });
    hooks.on_damage_with(EventPriority::Normal, true, |event| {
        let attacker: Option<EntityInfo> = event.attacker().into();
        let involved = [Some(event.victim()), attacker];
        if involved
            .into_iter()
            .flatten()
            .filter_map(|entity| Option::<PlayerId>::from(entity.player))
            .any(is_frozen)
        {
            event.set_cancelled(true);
        }
    });
    hooks.on_block_break_with(EventPriority::Normal, true, |event| {
        if is_frozen(event.player()) {
            event.set_cancelled(true);
        }
    });
    hooks.on_block_place_with(EventPriority::Normal, true, |event| {
        if is_frozen(event.player()) {
            event.set_cancelled(true);
        }
    });
    hooks.on_interact_with(EventPriority::Normal, true, |event| {
        if is_frozen(event.player()) {
            event.set_cancelled(true);
        }
    });
    hooks.on_interact_entity_with(EventPriority::Normal, true, |event| {
        if is_frozen(event.player()) {
            event.set_cancelled(true);
        }
    });
}

fn is_frozen(player: PlayerId) -> bool {
    state::ArenaManager::get().is_ok_and(|manager| manager.is_frozen(player))
}

fn enqueue(item: Incoming<PlayerId>) {
    if let Ok(manager) = state::ArenaManager::get() {
        manager.push_incoming(item);
    }
}

/// A corrupt `arenas.toml` or `config.toml` fails init, so the extension refuses to start.
fn init(context: ExtensionContext<'_>) -> Result<(), String> {
    let config = config::Config::from_toml(context.config().as_str())
        .map_err(|error| format!("invalid config.toml: {error}"))?;
    let data_directory = PathBuf::from(context.data_directory().as_str());
    let store = store::ArenaStore::load(&data_directory.join(state::ARENAS_FILE))?;
    let lifecycle = minigame_api::lifecycle()?;
    state::ArenaManager::install(config, store, data_directory, lifecycle)?;
    services::register::<arena_manager_api::managed::DynManagedMatches>(
        &context,
        arena_manager_api::managed::MANAGED_MATCHES,
        0,
        stabby::boxed::Box::new(managed::ManagedService).into(),
    )?;
    services::register::<arena_manager_api::DynMatches>(
        &context,
        arena_manager_api::MATCHES,
        0,
        stabby::boxed::Box::new(service::MatchService).into(),
    )
}

steel_extension_api::export_extension! {
    name: "arena-manager",
    version: "0.1.0",
    depends: ["world-cloner", "minigame"],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}
