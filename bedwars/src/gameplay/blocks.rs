use super::{playable, session};
use crate::{config::Marker, lock, round::Round};
use steel_extension_api::{
    BlockPos, Hooks, block_key,
    events::EventPriority::{Highest, Monitor},
};

pub(super) fn marker(pos: BlockPos) -> Marker {
    [pos.x, pos.y, pos.z]
}

pub(super) fn register(hooks: &mut Hooks<'_>) {
    hooks.on_bucket_empty_with(Highest, true, |event| {
        let Some(session) = playable(event.world().key().as_str(), || event.set_cancelled(true))
        else {
            return;
        };
        if session.active_team(event.player()).is_none() || !session.buildable(marker(event.pos()))
        {
            event.set_cancelled(true);
        }
    });

    hooks.on_block_place_with(Highest, true, |event| {
        let Some(session) = playable(event.world().key().as_str(), || event.set_cancelled(true))
        else {
            return;
        };
        if session.active_team(event.player()).is_none() || !session.buildable(marker(event.pos()))
        {
            event.set_cancelled(true);
        }
    });
    hooks.on_block_place_with(Monitor, true, |event| {
        if let Some(session) = session(event.world().key().as_str()) {
            lock(&session.rules).placed.insert(marker(event.pos()));
        }
    });

    hooks.on_block_break_with(Highest, true, |event| {
        let Some(session) = playable(event.world().key().as_str(), || event.set_cancelled(true))
        else {
            return;
        };
        let pos = marker(event.pos());
        let Some(team) = session.active_team(event.player()) else {
            event.set_cancelled(true);
            return;
        };

        if let Some(owner) = Round::bed_at(session.arena, pos)
            && block_key(event.state()).as_str().ends_with("_bed")
        {
            if owner == team || !lock(&session.rules).teams[owner].has_bed {
                event.set_cancelled(true);
            }
            event.set_drop_items(false);
        } else if !lock(&session.rules).placed.contains(&pos) {
            event.set_cancelled(true);
        }
    });
    hooks.on_block_break_with(Monitor, true, |event| {
        let Some(session) = session(event.world().key().as_str()) else {
            return;
        };
        let pos = marker(event.pos());
        let broken = {
            let mut rules = lock(&session.rules);
            rules.placed.remove(&pos);
            Round::bed_at(session.arena, pos)
                .filter(|&owner| rules.break_bed(event.player().uuid(), owner))
        };
        if let Some(owner) = broken {
            session.notify_bed_destroyed(&event.server(), owner, Some(event.player()));
            let color = &session.arena.teams[owner].color;
            session.announce(
                &event.server(),
                &format!("The {color} team's bed was destroyed!"),
            );
        }
    });

    hooks.on_explosion_with(Highest, true, |event| {
        let world = event.world();
        let Some(session) = session(world.key().as_str()) else {
            return;
        };
        let rules = lock(&session.rules);
        let blocks: Vec<_> = event
            .blocks()
            .iter()
            .copied()
            .filter(|pos| rules.placed.contains(&marker(*pos)))
            .collect();
        event.set_blocks(blocks.as_slice().into());
    });
    hooks.on_explosion_with(Monitor, true, |event| {
        let Some(session) = session(event.world().key().as_str()) else {
            return;
        };
        let mut rules = lock(&session.rules);
        for pos in event.blocks().iter() {
            rules.placed.remove(&marker(*pos));
        }
    });
}
