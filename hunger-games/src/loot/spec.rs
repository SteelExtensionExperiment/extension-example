//! `loot.toml` → spec 008 registrations. The host validates keys, items and references.
use steel_extension_api::{
    ApiResultExt as _,
    content::ContentRegistry,
    items::{DataEntry, EnchantmentLevel, Glint, ItemSpec},
    loot::{LootEntrySpec, LootModifierSpec, LootPoolSpec, LootTableSpec, NumberSpec},
};

use super::{
    LootEntry, LootFile, LootGlint, LootItem, LootPool, LootTable, Modifier, Number,
    TABLE_NAMESPACE,
};

/// Context parameters of a container's table: vanilla `LootContextParamSets.CHEST`.
const CHEST_PARAM_SET: &str = "minecraft:chest";

impl LootFile {
    /// Registers every table and appends every `[[extend]]` block's pools.
    pub fn register(&self, registry: &mut ContentRegistry<'_>) -> Result<(), String> {
        for table in &self.tables {
            registry.register_loot_table(table.to_spec()).into_result()?;
        }
        for extension in &self.extend {
            let pools = extension.pools.iter().map(LootPool::to_spec).collect();
            registry
                .add_loot_pools(extension.table.as_str().into(), pools)
                .into_result()?;
        }
        Ok(())
    }
}

impl LootTable {
    /// No `random_sequence`, so seed 0 rolls from the world's live loot random: a chest gets
    /// different contents in every match.
    fn to_spec(&self) -> LootTableSpec {
        LootTableSpec {
            key: format!("{TABLE_NAMESPACE}:{}", self.name).as_str().into(),
            param_set: CHEST_PARAM_SET.into(),
            random_sequence: None.into(),
            pools: self.pools.iter().map(LootPool::to_spec).collect(),
            modifiers: Default::default(),
        }
    }
}

impl LootPool {
    fn to_spec(&self) -> LootPoolSpec {
        LootPoolSpec {
            rolls: self.rolls.to_spec(),
            bonus_rolls: NumberSpec::Constant(0.0),
            entries: self.entries.iter().map(LootEntry::to_spec).collect(),
            conditions: Default::default(),
            modifiers: Default::default(),
        }
    }
}

impl LootEntry {
    fn to_spec(&self) -> LootEntrySpec {
        // `validate` guarantees exactly one target; an item wins should both be set by mistake.
        let mut spec = match (&self.item, &self.loot_table) {
            (Some(item), _) => LootEntrySpec::item(ItemSpec::from(item), self.weight),
            (None, Some(table)) => LootEntrySpec::table(table.as_str(), self.weight),
            (None, None) => LootEntrySpec::empty(self.weight),
        };
        spec.modifiers = self.modifiers.iter().map(Modifier::to_spec).collect();
        spec
    }
}

impl Modifier {
    fn to_spec(&self) -> LootModifierSpec {
        match *self {
            Self::SetCount { count, add } => LootModifierSpec::SetCount {
                count: count.to_spec(),
                add,
            },
            Self::SetDamage { damage, add } => LootModifierSpec::SetDamage {
                damage: damage.to_spec(),
                add,
            },
            // Vanilla `EnchantRandomlyFunction` codec defaults.
            Self::EnchantRandomly => LootModifierSpec::EnchantRandomly {
                options: None.into(),
                only_compatible: true,
                include_additional_cost_component: false,
            },
        }
    }
}

impl Number {
    const fn to_spec(self) -> NumberSpec {
        match self {
            Self::Constant(value) => NumberSpec::Constant(value),
            Self::Uniform([min, max]) => NumberSpec::Uniform { min, max },
        }
    }
}

impl From<&LootItem> for ItemSpec {
    fn from(item: &LootItem) -> Self {
        let mut spec = Self::new(&item.item);
        spec.name = item.name.as_str().into();
        spec.lore = item.lore.iter().map(|line| line.as_str().into()).collect();
        spec.enchantments = item
            .enchantments
            .iter()
            .map(|enchantment| EnchantmentLevel {
                key: enchantment.key.as_str().into(),
                level: enchantment.level,
            })
            .collect();
        spec.data = item
            .data
            .iter()
            .map(|entry| DataEntry {
                key: entry.key.as_str().into(),
                value: entry.value.as_str().into(),
            })
            .collect();
        spec.glint = match item.glint {
            LootGlint::Default => Glint::Default,
            LootGlint::On => Glint::On,
            LootGlint::Off => Glint::Off,
        };
        spec.unbreakable = item.unbreakable;
        spec
    }
}

#[cfg(test)]
mod tests {
    use steel_extension_api::loot::LootEntryKind;

    use super::*;

    #[test]
    fn chooser_and_item_entries_convert_with_vanilla_defaults() -> Result<(), String> {
        let file = LootFile::parse(
            r#"
[[tables]]
name = "random"
[[tables.pools]]
rolls = [2, 4]
entries = [
  { loot_table = "hungergames:normal", weight = 60 },
  { item = { item = "minecraft:iron_sword", name = "Blade", enchantments = [{ key = "minecraft:sharpness", level = 2 }] }, modifiers = [{ type = "enchant_randomly" }, { type = "set_count", count = 3 }] },
]
"#,
        )?;
        let spec = file.tables[0].to_spec();
        assert_eq!(spec.key.as_str(), "hungergames:random");
        assert_eq!(spec.param_set.as_str(), "minecraft:chest");
        assert_eq!(spec.random_sequence, None.into());

        let pool = &spec.pools[0];
        assert_eq!(pool.rolls, NumberSpec::Uniform { min: 2.0, max: 4.0 });
        assert_eq!(pool.entries[0], LootEntrySpec::table("hungergames:normal", 60));

        let sword = &pool.entries[1];
        assert_eq!(sword.weight, 1);
        let LootEntryKind::Item(item) = &sword.kind else {
            return Err(format!("expected an item entry, got {:?}", sword.kind));
        };
        assert_eq!((item.item.as_str(), item.name.as_str(), item.count), ("minecraft:iron_sword", "Blade", 1));
        assert_eq!(item.enchantments[0].level, 2);
        assert_eq!(
            sword.modifiers.as_slice(),
            [
                LootModifierSpec::EnchantRandomly {
                    options: None.into(),
                    only_compatible: true,
                    include_additional_cost_component: false,
                },
                LootModifierSpec::SetCount {
                    count: NumberSpec::Constant(3.0),
                    add: false,
                },
            ]
        );
        Ok(())
    }
}
