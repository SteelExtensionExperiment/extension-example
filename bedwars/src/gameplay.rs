mod blocks;

use std::sync::Arc;

use steel_extension_api::{
    BlockPos, Hooks,
    events::{EventPriority, InteractAction},
    players::Uuid,
};

use crate::{GAME, api, lock, round::Round, session::Session};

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

fn participant(uuid: Uuid) -> Option<Arc<Session>> {
    let sessions = lock(&GAME.get()?.sessions);
    sessions
        .values()
        .find(|s| lock(&s.rules).players.contains_key(&uuid))
        .map(Arc::clone)
}

pub fn register(hooks: &mut Hooks<'_>) {
    use EventPriority::{Highest, Monitor};

    blocks::register(hooks);

    hooks.on_interact_with(Highest, true, |event| {
        if event.action() != InteractAction::RightClickBlock {
            return;
        }
        let Some(session) = playable(event.world().key().as_str(), || event.set_cancelled(true))
        else {
            return;
        };
        let pos: Option<BlockPos> = event.pos().into();
        if pos
            .and_then(|p| Round::bed_at(session.arena, blocks::marker(p)))
            .is_some()
        {
            event.set_cancelled(true);
        }
    });
    hooks.on_interact_entity_with(Highest, true, |event| {
        let player = event.player();
        let Some(session) = participant(player.uuid()) else {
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
            eprintln!("Bedwars-Shop: {error}")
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
        if event.item().data("bedwars:bound").is_some()
            && participant(event.player().uuid()).is_some()
        {
            event.set_cancelled(true);
        }
    });
    hooks.on_inventory_click_with(Highest, true, |event| {
        if participant(event.player().uuid()).is_some() {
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
                format!("{name} ist ausgeschieden.")
            } else {
                format!("{name} ist gefallen.")
            };
            session.announce(&server, &message);
        }
    });
    hooks.on_respawn(Monitor, |event| {
        let id = event.player().uuid();
        if let Some(session) = participant(id) {
            lock(&session.waiting).insert(id);
        }
    });
    hooks.on_quit(Monitor, |event| {
        if let Some(game) = GAME.get() {
            game.shop.forget(event.player());
        }
        let id = event.player().uuid();
        if let Some(session) = participant(id) {
            lock(&session.rules).disconnect(id, event.server().current_tick());
            lock(&session.waiting).remove(&id);
        }
    });
}
