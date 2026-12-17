//! Game orchestrator for Steel: game types, kits, queues, signs and tournament control.
#![recursion_limit = "256"]

mod access;
mod arena;
mod commands;
mod config;
mod host;
mod kits;
mod orchestrator;
mod queues;
mod service;
mod signs;
mod store;

use std::path::PathBuf;

use arena_manager_api::{MatchFailed, MatchFinished};
use game_orchestrator_api::{DynGames, GAMES};

use steel_extension_api::{
    ExtensionContext, Hooks,
    events::{EventPriority, Hand, InteractAction, SignChangeEvent},
    log, services, stabby,
};

use crate::{
    commands::PERM_SIGN,
    config::Config,
    orchestrator::Orchestrator,
    service::{OrchestratorGames, on_match_failed, on_match_finished},
    signs::{KIT_HEADER, QUEUE_HEADER, SignKind, SignPos},
    store::Store,
};

/// Block keys of signs end like this (`oak_sign`, `oak_wall_sign`, `oak_hanging_sign`).
const SIGN_KEY_SUFFIX: &str = "_sign";

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.enable_scheduler();
    hooks.on_commands(commands::register)?;
    hooks.on_server_tick(arena::tick);
    hooks.on_join(EventPriority::Monitor, |event| {
        if let Err(error) =
            host::with(|orchestrator| orchestrator.joined_server(event.player().uuid()))
        {
            log::error(error);
        }
    });
    hooks.on_quit(EventPriority::Monitor, |event| {
        let player = event.player().uuid();
        match host::with(|orchestrator| orchestrator.quit(player)) {
            Ok(notices) => {
                host::deliver(&event.server(), notices);
                arena::pump(
                    &event.server(),
                    steel_extension_api::scheduler::current_tick(),
                );
            }
            Err(error) => log::error(error),
        }
    });
    hooks.on_interact_with(EventPriority::Normal, true, |event| {
        if event.action() != InteractAction::RightClickBlock || event.hand() != Hand::MainHand {
            return;
        }
        let Some(pos) = Option::<steel_extension_api::BlockPos>::from(event.pos()) else {
            return;
        };
        let world = event.world();
        let is_sign = world.block(pos).match_owned(Ok, Err).is_ok_and(|state| {
            steel_extension_api::block_key(state)
                .as_str()
                .ends_with(SIGN_KEY_SUFFIX)
        });
        if !is_sign {
            return;
        }
        let at = SignPos {
            world: world.key().to_string(),
            x: pos.x,
            y: pos.y,
            z: pos.z,
        };
        let player = event.player().uuid();
        let Ok(Some(result)) = host::with(|orchestrator| orchestrator.click_sign(player, &at))
        else {
            return;
        };
        event.set_cancelled(true);
        let server = event.server();
        match result {
            Ok((text, notices)) => {
                host::deliver(&server, notices);
                host::tell(&server, player, &format!("&a{text}"));
                arena::pump(&server, steel_extension_api::scheduler::current_tick());
            }
            Err(text) => host::tell(&server, player, &format!("&c{text}")),
        }
    });
    hooks.on_sign_change(EventPriority::Normal, on_sign_change);
    hooks
        .add_action::<arena_manager_api::managed::PlayerDeparted>(service::on_player_departed)
        .register()
        .match_owned(Ok, |error| Err(error.to_string()))?;
    hooks
        .add_action::<MatchFinished>(on_match_finished)
        .register()
        .match_owned(Ok, |error| Err(error.to_string()))?;
    hooks
        .add_action::<MatchFailed>(on_match_failed)
        .register()
        .match_owned(Ok, |error| Err(error.to_string()))?;
    Ok(())
}

/// Registers `[Queue]`/`[Kit]` signs. Sign text stays plain: the canonical header is written back
/// without color codes.
fn on_sign_change(event: &mut SignChangeEvent<'_>) {
    if !event.front() {
        return;
    }
    let lines = [0, 1, 2, 3].map(|index| event.line(index).to_string());
    let pos = event.pos();
    let at = SignPos {
        world: event.world().key().to_string(),
        x: pos.x,
        y: pos.y,
        z: pos.z,
    };
    let (server, player) = (event.server(), event.player());
    let outcome = host::with(|orchestrator| {
        let parsed = signs::parse(
            [&lines[0], &lines[1], &lines[2], &lines[3]],
            &orchestrator.store,
        );
        match parsed {
            Ok(Some(kind)) => {
                if !server.has_permission(player, PERM_SIGN.into(), false) {
                    return Some(Err(format!("you need {PERM_SIGN} to place this sign")));
                }
                let message = orchestrator.register_sign(at, kind.clone());
                Some(message.map(|id| (id, kind)))
            }
            Ok(None) => {
                let _ = orchestrator.unregister_sign_at(&at);
                None
            }
            Err(error) => Some(Err(error.to_string())),
        }
    });
    let message = match outcome {
        Ok(Some(Ok((id, kind)))) => {
            let (header, game_type, kit) = match kind {
                SignKind::Queue { game_type } => (QUEUE_HEADER, game_type, String::new()),
                SignKind::Kit { game_type, kit } => (KIT_HEADER, game_type, kit),
            };
            for (index, text) in (0u8..).zip([header, &game_type, &kit]) {
                event.set_line(index, text.into());
            }
            format!("&aregistered sign {id}")
        }
        Ok(Some(Err(error))) => {
            event.set_cancelled(true);
            format!("&c{error}")
        }
        Ok(None) => return,
        Err(error) => format!("&c{error}"),
    };
    host::tell(&server, player.uuid(), &message);
}

fn init(context: ExtensionContext<'_>) -> Result<(), String> {
    let config =
        Config::parse(Some(context.config().as_str())).map_err(|error| error.to_string())?;
    let store = Store::load(PathBuf::from(context.data_directory().as_str()))
        .map_err(|error| error.to_string())?;
    let interval = config.retry_interval_ticks;
    host::install(Orchestrator::new(store, config))?;
    arena::install_retry(interval);
    services::register::<DynGames>(
        &context,
        GAMES,
        0,
        stabby::boxed::Box::new(OrchestratorGames).into(),
    )?;
    log::info("Game orchestrator ready");
    Ok(())
}

steel_extension_api::export_extension! {
    name: "game-orchestrator",
    version: "0.1.0",
    depends: ["arena-manager"],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}
