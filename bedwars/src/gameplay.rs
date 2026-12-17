mod blocks;
mod interaction;

use std::sync::Arc;

use steel_extension_api::{Hooks, PlayerId, Server, events::EventPriority};

use crate::{GAME, api, lock, round::Life, session::Session};

fn session(world: &str) -> Option<Arc<Session>> {
    GAME.get()?.world(world)
}

fn playable(world: &str, cancel: impl FnOnce()) -> Option<Arc<Session>> {
    let game = GAME.get()?;
    let session = game.world(world);
    if session.is_none()
        && lock(&game.arena_chunks)
            .values()
            .any(|entry| entry.world == world)
    {
        cancel();
    }
    session
}

fn player_session(server: &Server<'_>, player: PlayerId) -> Option<Arc<Session>> {
    let location = api(server.player_location(player)).ok()?;
    session(location.world.as_str())
}

fn playing(server: &Server<'_>, player: PlayerId) -> bool {
    player_session(server, player).is_some_and(|session| session.active_team(player).is_some())
}

pub fn register(hooks: &mut Hooks<'_>) {
    use EventPriority::{Highest, Monitor};

    blocks::register(hooks);
    interaction::register(hooks);
    crate::shop::register_sword_events(hooks);

    hooks.on_interact_entity_with(Highest, true, |event| {
        let player = event.player();
        let Some(session) = player_session(&event.server(), player) else {
            return;
        };
        let Some(&upgrades) = session.merchants.get(&event.target().uuid) else {
            return;
        };
        event.set_cancelled(true);
        let Some(team) = session.active_team(player) else {
            return;
        };
        let Some(game) = GAME.get() else { return };
        let result = game.shop.open(
            &event.server(),
            player,
            upgrades,
            &lock(&session.upgrades),
            team,
            &session.arena.teams[team].color,
        );
        if let Err(error) = result {
            eprintln!("Bed Wars shop: {error}")
        }
    });

    hooks.on_damage_with(Highest, true, |event| {
        let Some(session) = playable(event.world().as_str(), || event.set_cancelled(true)) else {
            return;
        };
        let victim = event.victim();
        let Some(player) = victim.player.as_ref().copied() else {
            return;
        };
        let attacker = event
            .attacker()
            .as_ref()
            .and_then(|a| a.player.as_ref().copied());
        let mut rules = lock(&session.rules);
        let Some(member) = rules.players.get(&player.uuid()) else {
            return;
        };
        let team = member.team;
        if let Some(server) = event.player_server().as_ref().copied()
            && member.protected_until > server.current_tick()
        {
            event.set_cancelled(true);
            return;
        }
        if let Some(attacker) = attacker
            && attacker != player
            && let Some(member) = rules.players.get_mut(&attacker.uuid())
        {
            if member.team == team {
                event.set_cancelled(true);
            } else {
                member.protected_until = 0;
            }
        }
    });

    hooks.on_drop_item_with(Highest, true, |event| {
        if event.item().data("bedwars:bound").is_some() && playing(&event.server(), event.player())
        {
            event.set_cancelled(true);
        }
    });
    hooks.on_inventory_click_with(Highest, true, |event| {
        if playing(&event.server(), event.player()) {
            crate::shop::protect_click(event);
        }
    });

    hooks.on_death(Highest, |event| {
        let Some(session) = session(event.location().world.as_str()) else {
            return;
        };
        let player = event.player();
        if session.active_team(player).is_none() {
            return;
        }
        let killer = event.killer().as_ref().map(|k| k.uuid);
        let server = event.server();
        lock(&session.rules).death(player.uuid(), killer, server.current_tick());
        lock(&session.upgrades).on_death(player.uuid());

        session.drop_resources(event);
        event.clear_message();
        event.set_drop_items(false);
        event.set_immediate_respawn(true);

        if let Ok(name) = api(server.player_name(player)) {
            let final_death =
                lock(&session.rules).players[&player.uuid()].life == crate::round::Life::Eliminated;
            let message = if final_death {
                format!("{name} was eliminated.")
            } else {
                format!("{name} died.")
            };
            session.announce(&server, &message);
        }
    });
    hooks.on_respawn(Monitor, |event| {
        let id = event.player().uuid();
        if let Some(session) = session(event.location().world.as_str())
            && lock(&session.rules).players.get(&id).is_some_and(|member| {
                matches!(member.life, Life::Respawning { .. } | Life::Eliminated)
            })
        {
            lock(&session.waiting).insert(id);
        }
    });
    hooks.on_quit(Monitor, |event| {
        if let Some(game) = GAME.get() {
            game.shop.forget(event.player());
        }
        let id = event.player().uuid();
        if let Some(session) = player_session(&event.server(), event.player()) {
            lock(&session.rules).disconnect(id, event.server().current_tick());
            lock(&session.waiting).remove(&id);
        }
    });
}
