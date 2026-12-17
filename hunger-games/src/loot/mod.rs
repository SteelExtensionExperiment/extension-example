//! `loot.toml`: hunger-games loot tables and pools appended to other tables.
//!
//! The shape follows spec 008's `LootTableSpec` (table, pools, entries, modifiers); `spec` converts
//! it field by field. Only the parse and unique table names are checked here; the host validates
//! keys, items and references at registration.
pub mod edit;
mod spec;

use std::{collections::HashSet, fs, io::ErrorKind, path::Path};

use serde::{Deserialize, Serialize};

use steel_extension_api::items::{DataEntry, EnchantmentLevel, Glint, ItemSpec};

/// File inside the data directory.
pub const LOOT_FILE: &str = "loot.toml";
/// Namespace of the tables in this file: `name = "normal"` is `hungergames:normal`.
pub const TABLE_NAMESPACE: &str = "hungergames";

/// The whole file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LootFile {
    pub tables: Vec<LootTable>,
    /// Pools appended to an existing table, vanilla or from another extension.
    pub extend: Vec<LootExtension>,
}

/// A table registered as `hungergames:<name>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootTable {
    pub name: String,
    #[serde(default)]
    pub pools: Vec<LootPool>,
}

/// An `[[extend]]` block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootExtension {
    /// Full key of the extended table, such as `minecraft:chests/simple_dungeon`.
    pub table: String,
    #[serde(default)]
    pub pools: Vec<LootPool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootPool {
    pub rolls: Number,
    #[serde(default)]
    pub entries: Vec<LootEntry>,
}

/// One weighted pick: `item`, `loot_table`, or neither for nothing (vanilla `minecraft:empty`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootEntry {
    #[serde(default = "LootEntry::default_weight")]
    pub weight: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<LootItem>,
    /// Full key of a table that runs with the same random (chooser tables).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loot_table: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<Modifier>,
}

impl LootEntry {
    /// Vanilla `UniformContainerBase.DEFAULT_WEIGHT`.
    const fn default_weight() -> i32 {
        1
    }
}

/// A constant, or uniform between `[min, max]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    Constant(f32),
    Uniform([f32; 2]),
}

impl Number {
    /// A constant when both ends match.
    pub fn range(min: f32, max: f32) -> Self {
        if min.to_bits() == max.to_bits() {
            Self::Constant(min)
        } else {
            Self::Uniform([min, max])
        }
    }
}

/// Item modifiers available in the file; every one is a spec 008 phase 1 kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Modifier {
    SetCount {
        count: Number,
        #[serde(default, skip_serializing_if = "is_false")]
        add: bool,
    },
    SetDamage {
        damage: Number,
        #[serde(default, skip_serializing_if = "is_false")]
        add: bool,
    },
    /// One random enchantment out of `options`.
    EnchantRandomly {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: EnchantmentOptions,
    },
    /// Enchants as an enchanting table spending `levels`.
    EnchantWithLevels {
        levels: Number,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: EnchantmentOptions,
    },
}

/// Enchantment keys, or one `#tag`; empty for the vanilla default set.
pub type EnchantmentOptions = Vec<String>;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// A serialized `ItemSpec` without its count (counts come from `set_count`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootItem {
    pub item: String,
    /// JSON text or plain; empty for the default name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lore: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enchantments: Vec<LootEnchantment>,
    /// Private extension data entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<LootData>,
    #[serde(default, skip_serializing_if = "LootGlint::is_default")]
    pub glint: LootGlint,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unbreakable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootEnchantment {
    pub key: String,
    pub level: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootData {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LootGlint {
    #[default]
    Default,
    On,
    Off,
}

impl LootGlint {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes a reference"
    )]
    fn is_default(&self) -> bool {
        *self == Self::Default
    }
}

impl From<&ItemSpec> for LootItem {
    fn from(spec: &ItemSpec) -> Self {
        Self {
            item: spec.item.to_string(),
            name: spec.name.to_string(),
            lore: spec.lore.iter().map(ToString::to_string).collect(),
            enchantments: spec
                .enchantments
                .iter()
                .map(|EnchantmentLevel { key, level }| LootEnchantment {
                    key: key.to_string(),
                    level: *level,
                })
                .collect(),
            data: spec
                .data
                .iter()
                .map(|DataEntry { key, value }| LootData {
                    key: key.to_string(),
                    value: value.to_string(),
                })
                .collect(),
            glint: match spec.glint {
                Glint::Default => LootGlint::Default,
                Glint::On => LootGlint::On,
                Glint::Off => LootGlint::Off,
            },
            unbreakable: spec.unbreakable,
        }
    }
}

impl LootFile {
    /// Reads and checks the file; a missing file is empty.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
        };
        Self::parse(&text).map_err(|error| format!("{} is invalid: {error}", path.display()))
    }

    fn parse(text: &str) -> Result<Self, String> {
        let file: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        file.validate()?;
        Ok(file)
    }

    /// Writes a temporary file next to `path` and renames it over the old one.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self)
            .map_err(|error| format!("cannot serialize {}: {error}", path.display()))?;
        let temporary = path.with_extension("toml.tmp");
        let write = || {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&temporary, &text)?;
            fs::rename(&temporary, path)
        };
        write().map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    /// Unique table names and at most one target per entry; everything else is the host's job.
    fn validate(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        for table in &self.tables {
            if !names.insert(table.name.as_str()) {
                return Err(format!("duplicate table {}", table.name));
            }
            check_pools(&format!("table {}", table.name), &table.pools)?;
        }
        for extension in &self.extend {
            check_pools(&format!("extend {}", extension.table), &extension.pools)?;
        }
        Ok(())
    }
}

fn check_pools(owner: &str, pools: &[LootPool]) -> Result<(), String> {
    for (pool_index, pool) in pools.iter().enumerate() {
        for (entry_index, entry) in pool.entries.iter().enumerate() {
            if entry.item.is_some() && entry.loot_table.is_some() {
                return Err(format!(
                    "{owner}, pool {}, entry {}: set at most one of item and loot_table",
                    pool_index + 1,
                    entry_index + 1,
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN_EXAMPLE: &str = r#"
[[tables]]
name = "normal"

[[tables.pools]]
rolls = [4, 8]
[[tables.pools.entries]]
weight = 10
item = { item = "minecraft:arrow" }
modifiers = [{ type = "set_count", count = [1, 3] }]
[[tables.pools.entries]]
weight = 2
item = { item = "minecraft:iron_sword" }
modifiers = [{ type = "enchant_randomly" }, { type = "set_damage", damage = [0.5, 1.0] }]

[[tables]]
name = "random"
[[tables.pools]]
rolls = 1
entries = [
  { loot_table = "hungergames:normal", weight = 60 },
  { loot_table = "hungergames:good",   weight = 25 },
]

[[extend]]
table = "minecraft:chests/simple_dungeon"
[[extend.pools]]
rolls = 1
entries = [{ weight = 1, item = { item = "minecraft:golden_apple" } }]
"#;

    #[test]
    fn plan_example_parses_and_round_trips() -> Result<(), String> {
        let file = LootFile::parse(PLAN_EXAMPLE)?;
        let normal = &file.tables[0].pools[0];
        // Integer TOML values are accepted for the f32 numbers.
        assert_eq!(normal.rolls, Number::Uniform([4.0, 8.0]));
        assert_eq!(
            normal.entries[1].modifiers,
            [
                Modifier::EnchantRandomly {
                    options: Vec::new()
                },
                Modifier::SetDamage {
                    damage: Number::Uniform([0.5, 1.0]),
                    add: false
                }
            ]
        );
        assert_eq!(file.tables[1].pools[0].rolls, Number::Constant(1.0));
        assert_eq!(file.extend[0].pools[0].entries[0].weight, 1);

        let text = toml::to_string(&file).map_err(|error| error.to_string())?;
        assert_eq!(LootFile::parse(&text)?, file);
        Ok(())
    }

    #[test]
    fn duplicate_table_names_are_rejected() {
        let text = "[[tables]]\nname = \"a\"\n[[tables]]\nname = \"a\"\n";
        assert_eq!(LootFile::parse(text), Err("duplicate table a".into()));
    }

    #[test]
    fn entry_takes_at_most_one_target() {
        let both = r#"
[[tables]]
name = "a"
[[tables.pools]]
rolls = 1
entries = [{ weight = 1 }, { item = { item = "minecraft:stone" }, loot_table = "x:y" }]
"#;
        assert_eq!(
            LootFile::parse(both),
            Err("table a, pool 1, entry 2: set at most one of item and loot_table".into())
        );
    }

    #[test]
    fn typos_and_unsupported_modifiers_fail_instead_of_being_ignored() {
        let typo = "[[tables]]\nname = \"a\"\n[[tables.pools]]\nroll = 1\n";
        assert!(LootFile::parse(typo).is_err());
        let modifier = r#"
[[tables]]
name = "a"
[[tables.pools]]
rolls = 1
entries = [{ item = { item = "minecraft:stone" }, modifiers = [{ type = "set_potion" }] }]
"#;
        let error = LootFile::parse(modifier).unwrap_err();
        assert!(error.contains("set_potion"), "{error}");
    }
}
