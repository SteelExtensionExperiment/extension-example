use super::{Session, position};
use crate::{
    api, lock,
    round::Life,
    shop::{self, Shop},
};
use steel_extension_api::{
    Position, Server, World, block_behavior::types::ItemStack, events::DeathEvent, items::ItemSpec,
    menus::MenuClick, players::Uuid, worlds::StoredStack,
};

pub(super) enum PendingDrop {
    Stack(Position, StoredStack),
    EnderChest(Position, Uuid),
}

impl Session {
    pub fn purchase(
        &self,
        shop: &Shop,
        server: &Server<'_>,
        click: MenuClick,
    ) -> Result<(), String> {
        let Some(team) = self.active_team(click.player) else {
            return Ok(());
        };
        let base = &self.arena.teams[team];
        let changed = shop::purchase(
            shop,
            &mut lock(&self.upgrades),
            server,
            click,
            team,
            &base.color,
        )?;
        if changed {
            let members: Vec<_> = lock(&self.rules)
                .players
                .iter()
                .filter(|(_, member)| member.team == team && member.life == Life::Playing)
                .map(|(&id, _)| id)
                .collect();
            for member in members {
                if let Some(player) = Option::from(server.player_by_uuid(member))
                    && let Err(error) = lock(&self.upgrades).refresh_upgrades(server, player, team)
                    && server.is_connected(player)
                {
                    steel_extension_api::log::warn(format!(
                        "Could not apply team upgrades to {member:?}: {error}"
                    ));
                }
            }
        }
        Ok(())
    }
    fn drop_or_queue(&self, world: &World<'_>, at: Position, stack: ItemStack) {
        if let Err(error) = api(world.drop_stack(at, &stack)) {
            let item = stack.describe();
            steel_extension_api::log::warn(format!(
                "Queued a loot drop ({} × {}): {error}",
                item.count,
                item.item.as_str()
            ));
            lock(&self.deferred_drops).push_back(PendingDrop::Stack(at, stack.store()));
        }
    }

    pub(super) fn retry_drops(&self, server: &Server<'_>, tick: u64) -> Result<(), String> {
        const RETRY_INTERVAL: u64 = 5 * crate::round::TICKS_PER_SECOND;
        const MAX_ATTEMPTS: usize = 16;
        if !tick.is_multiple_of(RETRY_INTERVAL) || lock(&self.deferred_drops).is_empty() {
            return Ok(());
        }
        server.with_world(&self.world, |world| {
            let batch = {
                let mut queue = lock(&self.deferred_drops);
                let count = queue.len().min(MAX_ATTEMPTS);
                queue.drain(..count).collect::<Vec<_>>()
            };
            for pending in batch {
                let failed = match &pending {
                    PendingDrop::Stack(at, stored) => {
                        api(world.drop_stack(*at, &stored.copy_stack())).is_err()
                    }
                    PendingDrop::EnderChest(at, uuid) => {
                        // The chest follows its owner across a death respawn. A player
                        // who leaves the match retains its remaining contents.
                        Option::from(server.player_by_uuid(*uuid)).is_some_and(|player| {
                            api(server.player_location(player))
                                .is_ok_and(|at| at.world.as_str() == self.world)
                                && api(world.drop_ender_chest(player, *at)).is_err()
                        })
                    }
                };
                if failed {
                    lock(&self.deferred_drops).push_back(pending);
                }
            }
        })
    }

    pub fn drop_resources(&self, event: &mut DeathEvent<'_>) {
        if !event.has_inventory_drops() {
            return;
        }
        let victim = event.player();
        let server = event.server();
        let (team, eliminated, killer) = {
            let rules = lock(&self.rules);
            let player = &rules.players[&victim.uuid()];
            let killer = event.killer().as_ref().and_then(|entity| {
                let id = entity.player.as_ref().copied()?;
                let member = rules.players.get(&id.uuid())?;
                (member.team != player.team).then_some((id, member.life))
            });
            (player.team, player.life == Life::Eliminated, killer)
        };
        let route = LootRoute::choose(killer, eliminated, event.cause().as_str());
        let death = event.location().position();
        let forge = position(self.arena.teams[team].forge);
        let result = server
            .with_world(&self.world, |world| {
                let inventory = api(event.take_inventory_drops())?;
                if matches!(route, LootRoute::Forge)
                    && let Err(error) = api(world.drop_ender_chest(victim, forge))
                {
                    steel_extension_api::log::warn(format!(
                        "Queued an ender chest drop for {:?}: {error}",
                        victim.uuid()
                    ));
                    lock(&self.deferred_drops)
                        .push_back(PendingDrop::EnderChest(forge, victim.uuid()));
                }
                for stack in inventory {
                    let item = stack.describe();
                    match route {
                        LootRoute::Forge if transferable(&item) => {
                            self.drop_or_queue(&world, forge, stack)
                        }
                        LootRoute::Ground if currency(&item) => {
                            self.drop_or_queue(&world, death, stack)
                        }
                        LootRoute::Killer(recipient) if currency(&item) => {
                            match api(server.insert_stack(recipient, &stack)) {
                                Ok(remainder) if remainder.describe().count > 0 => {
                                    let at = match api(server.player_location(recipient)) {
                                        Ok(at) if at.world.as_str() == self.world => at.position(),
                                        _ => death,
                                    };
                                    self.drop_or_queue(&world, at, remainder);
                                }
                                Ok(_) => {}
                                Err(error) => {
                                    steel_extension_api::log::warn(format!(
                                        "Could not give the killer their loot: {error}"
                                    ));
                                    self.drop_or_queue(&world, death, stack);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Ok::<_, String>(())
            })
            .and_then(|result| result);
        if let Err(error) = result {
            steel_extension_api::log::warn(format!(
                "Could not process Bed Wars death drops: {error}"
            ));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LootRoute<P> {
    Ground,
    Forge,
    Killer(P),
    None,
}

impl<P> LootRoute<P> {
    fn choose(killer: Option<(P, Life)>, eliminated: bool, cause: &str) -> Self {
        let Some((killer, life)) = killer else {
            return Self::Ground;
        };
        if cause == "minecraft:fall" {
            return Self::Ground;
        }
        if eliminated {
            return Self::Forge;
        }
        if life == Life::Playing {
            Self::Killer(killer)
        } else {
            Self::None
        }
    }
}

fn currency(item: &ItemSpec) -> bool {
    matches!(
        item.item.as_str(),
        "minecraft:iron_ingot" | "minecraft:gold_ingot" | "minecraft:diamond" | "minecraft:emerald"
    )
}

fn transferable(item: &ItemSpec) -> bool {
    let key = item.item.as_str();
    if item.data("bedwars:bound").is_some()
        || matches!(
            key,
            "minecraft:bow" | "minecraft:elytra" | "minecraft:shears"
        )
    {
        return false;
    }
    let Some(name) = key.strip_prefix("minecraft:") else {
        return true;
    };
    ![
        "_sword",
        "_pickaxe",
        "_axe",
        "_hoe",
        "_shovel",
        "_helmet",
        "_chestplate",
        "_leggings",
        "_boots",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pushed_falls_and_void_kills_have_distinct_drop_destinations() {
        let id = 7;
        let enemy = Some((id, Life::Playing));
        assert_eq!(
            LootRoute::choose(enemy, false, "minecraft:out_of_world"),
            LootRoute::Killer(id)
        );
        assert_eq!(
            LootRoute::choose(enemy, true, "minecraft:out_of_world"),
            LootRoute::Forge
        );
        assert_eq!(
            LootRoute::choose(enemy, true, "minecraft:fall"),
            LootRoute::Ground
        );
        assert_eq!(
            LootRoute::<i32>::choose(None, true, "minecraft:out_of_world"),
            LootRoute::Ground
        );
        assert!(!transferable(&ItemSpec::new("minecraft:diamond_sword")));
        assert!(!transferable(
            &ItemSpec::new("minecraft:stick").with_data("bedwars:bound", "tool")
        ));
        assert!(transferable(&ItemSpec::new("minecraft:potion")));
    }
}
