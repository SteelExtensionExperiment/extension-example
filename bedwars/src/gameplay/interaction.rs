use steel_extension_api::{
    BlockPos, Hooks, block_key,
    events::{EventPriority::Highest, InteractAction},
};

use super::{blocks::marker, playable, session};
use crate::{
    api,
    config::Marker,
    lock,
    round::{Life, Round},
};

pub(super) fn register(hooks: &mut Hooks<'_>) {
    hooks.on_interact_with(Highest, true, |event| {
        if event.action() != InteractAction::RightClickBlock {
            return;
        }
        let world = event.world();
        let Some(session) = playable(world.key().as_str(), || event.set_cancelled(true)) else {
            return;
        };
        let Some(pos) = Option::<BlockPos>::from(event.pos()) else {
            return;
        };
        let Some(team) = session.active_team(event.player()) else {
            event.set_cancelled(true);
            return;
        };
        let pos_marker = marker(pos);
        // A held item and secondary use bypass block interaction in Steel, so players
        // can place their defense against beds, chests and workbenches.
        if event.is_secondary_use_active() && event.item().as_str() != "minecraft:air" {
            return;
        }
        if let Some(owner) = session
            .arena
            .teams
            .iter()
            .position(|base| base.chest == pos_marker)
        {
            if !may_open_chest(&lock(&session.rules), team, owner) {
                event.set_cancelled(true);
            }
            return;
        }
        match api(world.block(pos)) {
            Ok(state) => {
                let key = block_key(state);
                if key.as_str() == "minecraft:crafting_table"
                    || (key.as_str().ends_with("_bed")
                        && Round::bed_at(session.arena, pos_marker).is_some())
                {
                    event.set_cancelled(true);
                }
            }
            Err(error) => {
                steel_extension_api::log::warn(error);
                event.set_cancelled(true);
            }
        }
    });

    // A second chest could expose a protected team's inventory through its other half.
    hooks.on_block_place_with(Highest, true, |event| {
        if let Some(session) = session(event.world().key().as_str())
            && block_key(event.state()).as_str() == "minecraft:chest"
            && session
                .arena
                .teams
                .iter()
                .any(|base| alongside(marker(event.pos()), base.chest))
        {
            event.set_cancelled(true);
        }
    });
}

fn alongside(a: Marker, b: Marker) -> bool {
    a[1] == b[1] && u64::from(a[0].abs_diff(b[0])) + u64::from(a[2].abs_diff(b[2])) == 1
}

fn may_open_chest(round: &Round, visitor: usize, owner: usize) -> bool {
    visitor == owner
        || (!round.teams[owner].has_bed
            && !round.players.values().any(|member| {
                member.team == owner
                    && matches!(member.life, Life::Playing | Life::Respawning { .. })
            }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use steel_extension_api::players::Uuid;

    #[test]
    fn chest_unlocks_only_after_the_last_defender_is_eliminated() {
        let players = [0, 1, 2, 3].map(|n| Uuid { bytes: [n; 16] });
        let mut round = Round::new(&players, 2, 2).unwrap();
        round.death(players[0], None, 0);
        round.remove_bed(0);
        round.death(players[1], None, 1);
        assert!(may_open_chest(&round, 0, 0));
        assert!(!may_open_chest(&round, 1, 0));

        assert!(round.respawn(players[0], 200));
        round.death(players[0], None, 201);
        assert!(may_open_chest(&round, 1, 0));
    }
}
