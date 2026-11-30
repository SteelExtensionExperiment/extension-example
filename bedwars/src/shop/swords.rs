use crate::api;
use steel_extension_api::{PlayerId, Server, block_behavior::types::ItemStack};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SwordTier {
    Wood,
    Stone,
    Iron,
    Diamond,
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
