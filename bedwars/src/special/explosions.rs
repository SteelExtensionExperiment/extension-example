use std::collections::BTreeMap;

use steel_extension_api::{Hooks, events::EventPriority};

use crate::{GAME, lock};

use super::FIREBALL;

#[derive(Clone, Copy)]
enum Blast {
    Fireball { expires: u64 },
    Tnt,
}

#[derive(Default)]
pub(super) struct Blasts(BTreeMap<i32, Blast>);

impl Blasts {
    pub fn fireball(&mut self, id: i32, tick: u64) {
        let expires = tick + u64::from(FIREBALL.lifetime) + 1;
        self.0.insert(id, Blast::Fireball { expires });
    }

    pub fn tnt(&mut self, id: i32) {
        self.0.insert(id, Blast::Tnt);
    }

    pub fn expire_fireballs(&mut self, tick: u64) {
        self.0
            .retain(|_, blast| !matches!(blast, Blast::Fireball { expires } if *expires < tick));
    }
}

pub(super) fn register(hooks: &mut Hooks<'_>) {
    hooks.on_damage_with(EventPriority::Highest, true, |event| {
        if !matches!(
            event.cause().as_str(),
            "minecraft:player_explosion" | "minecraft:explosion"
        ) {
            return;
        }
        let Some(victim) = event.victim().player.as_ref().copied() else {
            return;
        };
        let Some(source_id) = event.direct_entity().as_ref().map(|source| source.id) else {
            return;
        };
        let Some(session) = GAME.get().and_then(|g| g.world(event.world().as_str())) else {
            return;
        };
        let blast = lock(&session.special).blasts.0.get(&source_id).copied();
        let self_hit = event
            .attacker()
            .as_ref()
            .is_some_and(|who| who.uuid == victim.uuid());
        match blast {
            Some(Blast::Fireball { .. }) => event.set_amount(2.0),
            Some(Blast::Tnt) if self_hit => event.set_amount(1.0),
            Some(Blast::Tnt) => event.set_amount(10.0),
            None => {}
        }
    });

    // The block event follows entity damage for the same explosion.
    hooks.on_explosion_with(EventPriority::Monitor, false, |event| {
        if let Some(source) = event.source().as_ref()
            && let Some(session) = GAME
                .get()
                .and_then(|g| g.world(event.world().key().as_str()))
        {
            lock(&session.special).blasts.0.remove(&source.id);
        }
    });
}
