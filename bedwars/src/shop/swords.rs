use std::collections::btree_map::Entry;
use std::sync::Arc;

use super::{
    catalog::{BOUND, item},
    upgrades::{enchantment_edit, takes_sharpness},
};
use crate::{GAME, api, lock, session::Session};
use steel_extension_api::{
    Hooks, PlayerId, Server,
    block_behavior::types::ItemStack,
    events::{ClickKind, EventPriority},
    items::{ExchangeOutcome, ExchangeSlot, ItemSpec},
    scheduler,
};

const OUTSIDE_CONTAINER: i16 = -999;
const DRAG_PHASE_MASK: i8 = 0b11;
const DRAG_END: i8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SwordTier {
    Wood,
    Stone,
    Iron,
    Diamond,
}

pub(super) fn starter(sharpness: bool) -> ItemSpec {
    let sword = item("wooden_sword")
        .unbreakable(true)
        .with_data(BOUND, "starter");
    if sharpness {
        sword.enchant("minecraft:sharpness", 1)
    } else {
        sword
    }
}

pub(crate) fn register(hooks: &mut Hooks<'_>) {
    hooks.enable_scheduler();
    hooks.on_drop_item_with(EventPriority::Monitor, true, |event| {
        if SwordTier::from_item(event.item().item.as_str()).is_some() {
            queue_check(&event.server(), event.player(), true);
        }
    });
    hooks.on_pickup_item_with(EventPriority::Monitor, true, |event| {
        if takes_sharpness(event.item().item.as_str()) {
            queue_check(&event.server(), event.player(), false);
        }
    });
    hooks.on_inventory_click_with(EventPriority::Monitor, true, |event| {
        let carried = event.carried_item();
        if takes_sharpness(carried.item.as_str()) {
            match event.click() {
                ClickKind::Pickup if event.slot() == OUTSIDE_CONTAINER => {
                    queue_check(&event.server(), event.player(), true)
                }
                ClickKind::Pickup if event.player_slot().as_ref().is_some() => {
                    queue_check(&event.server(), event.player(), false)
                }
                // The native menu commits a drag on its final packet.
                ClickKind::QuickCraft if event.button() & DRAG_PHASE_MASK == DRAG_END => {
                    queue_check(&event.server(), event.player(), false)
                }
                _ => {}
            }
        }
        if event.click() == ClickKind::Throw
            && let Some(slot) = Option::from(event.player_slot())
            && let Ok(stack) = api(event.server().slot(event.player(), slot))
            && SwordTier::from_item(stack.item.as_str()).is_some()
        {
            queue_check(&event.server(), event.player(), true);
        }
    });
    hooks.on_inventory_close(EventPriority::Monitor, |event| {
        queue_check(&event.server(), event.player(), true);
    });
}

fn queue_check(server: &Server<'_>, player: PlayerId, restore: bool) {
    let Ok(location) = api(server.player_location(player)) else {
        return;
    };
    let Some(session) = GAME.get().and_then(|g| g.world(location.world.as_str())) else {
        return;
    };
    if session.active_team(player).is_none() {
        return;
    }
    match lock(&session.sword_checks).entry(player.uuid()) {
        Entry::Occupied(mut job) => {
            *job.get_mut() |= restore;
            return;
        }
        Entry::Vacant(job) => {
            job.insert(restore);
        }
    }
    let session = Arc::downgrade(&session);
    scheduler::run_later(1, move |server| {
        let Some(session) = session.upgrade() else {
            return;
        };
        let restore = lock(&session.sword_checks)
            .remove(&player.uuid())
            .unwrap_or(false);
        if let Err(message) = update_swords(server, &session, player, restore) {
            steel_extension_api::log::warn(format!("Could not update melee equipment: {message}"));
        }
    });
}

fn update_swords(
    server: &Server<'_>,
    session: &Session,
    player: PlayerId,
    restore: bool,
) -> Result<(), String> {
    let Some(team) = session.active_team(player) else {
        return Ok(());
    };
    if !server.is_connected(player)
        || api(server.player_location(player))?.world.as_str() != session.world
    {
        return Ok(());
    }
    let sharpness = lock(&session.upgrades)
        .teams
        .get(&team)
        .is_some_and(|team| team.sharpness);
    let mut weapons = Vec::new();
    let mut has_paid_sword = false;
    let mut has_sword = false;
    for slot in (0..36).chain([40]) {
        let expected = api(server.capture_slot(player, slot))?;
        let spec = expected.describe();
        let key = spec.item.as_str();
        if SwordTier::from_item(key).is_some() {
            has_sword = true;
            has_paid_sword |= spec.data(BOUND) != Some("starter");
        } else if !sharpness || !takes_sharpness(key) {
            continue;
        }
        weapons.push((slot, expected, spec));
    }

    let empty = || api(ItemStack::from_spec(ItemSpec::empty()));
    let mut edits = Vec::new();
    for (slot, expected, spec) in weapons {
        if has_paid_sword && spec.data(BOUND) == Some("starter") {
            edits.push(ExchangeSlot {
                slot,
                expected,
                replacement: empty()?,
            });
        } else if sharpness
            && let Some(edit) = enchantment_edit(slot, expected, &spec, "minecraft:sharpness", 1)?
        {
            edits.push(edit);
        }
    }
    let reward = if restore && !has_sword {
        starter(sharpness)
    } else {
        ItemSpec::empty()
    };
    if edits.is_empty() && reward.count == 0 {
        return Ok(());
    }
    let outcome = api(server.exchange_inventory(
        player,
        empty()?,
        api(ItemStack::from_spec(reward))?,
        edits.into_iter().collect(),
    ))?;
    // A completely full backpack has no free slot for a replacement sword.
    match outcome {
        ExchangeOutcome::Completed | ExchangeOutcome::InventoryFull => Ok(()),
        ExchangeOutcome::InsufficientItems => Err("unexpected payment for a starter sword".into()),
    }
}

impl SwordTier {
    pub(super) fn from_item(key: &str) -> Option<Self> {
        match key {
            "minecraft:wooden_sword" => Some(Self::Wood),
            "minecraft:stone_sword" => Some(Self::Stone),
            "minecraft:iron_sword" => Some(Self::Iron),
            "minecraft:diamond_sword" => Some(Self::Diamond),
            _ => None,
        }
    }

    pub(super) fn upgrade_slot(
        self,
        server: &Server<'_>,
        player: PlayerId,
    ) -> Result<Option<(i32, ItemStack)>, String> {
        self.best_lower_slot(|slot| {
            let stack = api(server.capture_slot(player, slot))?;
            Ok((Self::from_item(stack.describe().item.as_str()), stack))
        })
    }

    fn best_lower_slot<T>(
        self,
        mut capture: impl FnMut(i32) -> Result<(Option<Self>, T), String>,
    ) -> Result<Option<(i32, T)>, String> {
        let mut best = None;
        for slot in (0..36).chain([40]) {
            let (tier, stack) = capture(slot)?;
            let Some(tier) = tier else { continue };
            if tier < self && best.as_ref().is_none_or(|(higher, _, _)| tier > *higher) {
                best = Some((tier, slot, stack));
            }
        }
        Ok(best.map(|(_, slot, stack)| (slot, stack)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replacement(purchase: SwordTier, slots: &[(i32, &str)]) -> Option<i32> {
        purchase
            .best_lower_slot(|slot| {
                let item = slots.iter().find(|(i, _)| *i == slot);
                Ok((item.and_then(|(_, key)| SwordTier::from_item(key)), ()))
            })
            .expect("test inventory is readable")
            .map(|(slot, ())| slot)
    }

    #[test]
    fn each_tier_replaces_the_best_weaker_sword_in_its_original_slot() {
        let inventory = [
            (0, "minecraft:wooden_sword"),
            (7, "minecraft:stone_sword"),
            (40, "minecraft:iron_sword"),
        ];
        assert_eq!(replacement(SwordTier::Stone, &inventory), Some(0));
        assert_eq!(replacement(SwordTier::Iron, &inventory), Some(7));
        assert_eq!(replacement(SwordTier::Diamond, &inventory), Some(40));
    }

    #[test]
    fn keeps_equal_or_stronger_swords_and_unrelated_items() {
        let inventory = [
            (0, "minecraft:iron_sword"),
            (4, "minecraft:wooden_pickaxe"),
            (40, "minecraft:diamond_sword"),
        ];
        assert_eq!(replacement(SwordTier::Iron, &inventory), None);
        assert_eq!(replacement(SwordTier::Stone, &inventory), None);
    }

    #[test]
    fn ties_prefer_the_first_slot_and_exclude_equipped_armor_slots() {
        let inventory = [
            (4, "minecraft:stone_sword"),
            (15, "minecraft:stone_sword"),
            (38, "minecraft:iron_sword"),
            (40, "minecraft:stone_sword"),
        ];
        assert_eq!(replacement(SwordTier::Diamond, &inventory), Some(4));
    }
}
