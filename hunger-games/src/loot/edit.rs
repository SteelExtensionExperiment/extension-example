//! Edits behind `/hg loot`. Pools and entries are numbered from 1, as `list` shows them.
use std::fmt::Write as _;

use super::{LootEntry, LootFile, LootPool, LootTable, Modifier, Number, TABLE_NAMESPACE};

const PERCENT: f64 = 100.0;

/// Full key for a table argument: a bare name is one of ours.
pub fn table_key(reference: &str) -> String {
    if reference.contains(':') {
        reference.to_owned()
    } else {
        format!("{TABLE_NAMESPACE}:{reference}")
    }
}

/// Characters vanilla allows in an identifier path (`Identifier.validPathChar`).
fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '.' | '/'))
}

fn table_mut<'a>(file: &'a mut LootFile, name: &str) -> Result<&'a mut LootTable, String> {
    file.tables
        .iter_mut()
        .find(|table| table.name == name)
        .ok_or_else(|| format!("unknown table {}", table_key(name)))
}

fn pool_mut<'a>(
    file: &'a mut LootFile,
    name: &str,
    pool: usize,
) -> Result<&'a mut LootPool, String> {
    pool.checked_sub(1)
        .and_then(|index| table_mut(file, name).ok()?.pools.get_mut(index))
        .ok_or_else(|| format!("{} has no pool {pool}", table_key(name)))
}

const fn single_roll_pool() -> LootPool {
    LootPool {
        rolls: Number::Constant(1.0),
        entries: Vec::new(),
    }
}

pub fn create(file: &mut LootFile, name: &str) -> Result<String, String> {
    if !is_valid_name(name) {
        return Err(format!("invalid table name {name}: use a-z, 0-9, _ - . /"));
    }
    if file.tables.iter().any(|table| table.name == name) {
        return Err(format!("table {} already exists", table_key(name)));
    }
    file.tables.push(LootTable {
        name: name.to_owned(),
        pools: vec![single_roll_pool()],
    });
    Ok(format!("created {} with one empty pool", table_key(name)))
}

pub fn delete(file: &mut LootFile, name: &str) -> Result<String, String> {
    let before = file.tables.len();
    file.tables.retain(|table| table.name != name);
    if file.tables.len() == before {
        return Err(format!("unknown table {}", table_key(name)));
    }
    Ok(format!("deleted {}", table_key(name)))
}

pub fn set_rolls(
    file: &mut LootFile,
    name: &str,
    pool: usize,
    rolls: Number,
) -> Result<String, String> {
    pool_mut(file, name, pool)?.rolls = rolls;
    Ok(format!(
        "pool {pool} of {} now rolls {}",
        table_key(name),
        number_text(rolls)
    ))
}

pub fn add_pool(file: &mut LootFile, name: &str) -> Result<String, String> {
    let pools = &mut table_mut(file, name)?.pools;
    pools.push(single_roll_pool());
    Ok(format!("added pool {} to {}", pools.len(), table_key(name)))
}

pub fn remove_pool(file: &mut LootFile, name: &str, pool: usize) -> Result<String, String> {
    let pools = &mut table_mut(file, name)?.pools;
    if pool == 0 || pool > pools.len() {
        return Err(format!("{} has no pool {pool}", table_key(name)));
    }
    pools.remove(pool - 1);
    Ok(format!("removed pool {pool} from {}", table_key(name)))
}

pub fn add_entry(
    file: &mut LootFile,
    name: &str,
    pool: usize,
    entry: LootEntry,
) -> Result<String, String> {
    let reply = format!("{} added", entry_text(&entry));
    let entries = &mut pool_mut(file, name, pool)?.entries;
    entries.push(entry);
    Ok(format!(
        "{reply} to pool {pool} of {} as entry {}",
        table_key(name),
        entries.len()
    ))
}

pub fn remove_entry(
    file: &mut LootFile,
    name: &str,
    pool: usize,
    entry: usize,
) -> Result<String, String> {
    let entries = &mut pool_mut(file, name, pool)?.entries;
    if entry == 0 || entry > entries.len() {
        return Err(format!(
            "pool {pool} of {} has no entry {entry}",
            table_key(name)
        ));
    }
    let removed = entries.remove(entry - 1);
    Ok(format!(
        "removed entry {entry} ({}) from pool {pool} of {}",
        entry_text(&removed),
        table_key(name)
    ))
}

/// Pools and entries with index, weight, count range and chance per pick.
pub fn list(file: &LootFile, name: &str) -> Result<String, String> {
    let table = file
        .tables
        .iter()
        .find(|table| table.name == name)
        .ok_or_else(|| format!("unknown table {}", table_key(name)))?;
    let mut text = table_key(name);
    if table.pools.is_empty() {
        text.push_str(": no pools");
    }
    for (pool_index, pool) in table.pools.iter().enumerate() {
        let _ = write!(
            text,
            "\npool {} (rolls {}):",
            pool_index + 1,
            number_text(pool.rolls)
        );
        if pool.entries.is_empty() {
            text.push_str(" no entries");
        }
        let total: i64 = pool
            .entries
            .iter()
            .map(|entry| i64::from(entry.weight.max(0)))
            .sum();
        for (entry_index, entry) in pool.entries.iter().enumerate() {
            let _ = write!(
                text,
                "\n  {}. {}, weight {}, {}",
                entry_index + 1,
                entry_text(entry),
                entry.weight,
                chance_text(entry.weight, total),
            );
        }
    }
    Ok(text)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "the total is a sum of i32 weights; display precision is enough"
)]
fn chance_text(weight: i32, total: i64) -> String {
    if weight <= 0 || total <= 0 {
        return "never".to_owned();
    }
    format!("{:.1}%", f64::from(weight) * PERCENT / total as f64)
}

fn number_text(number: Number) -> String {
    match number {
        Number::Constant(value) => value.to_string(),
        Number::Uniform([min, max]) => format!("{min}-{max}"),
    }
}

/// Target, count and the modifiers besides the count.
fn entry_text(entry: &LootEntry) -> String {
    let mut text = match (&entry.item, &entry.loot_table) {
        (Some(item), _) => item.item.clone(),
        (None, Some(table)) => format!("table {table}"),
        (None, None) => "nothing".to_owned(),
    };
    let mut others = Vec::new();
    for modifier in &entry.modifiers {
        match modifier {
            Modifier::SetCount { count, add: false } => {
                let _ = write!(text, " x{}", number_text(*count));
            }
            Modifier::SetCount { add: true, .. } => others.push("set_count (add)"),
            Modifier::SetDamage { .. } => others.push("set_damage"),
            Modifier::EnchantRandomly { .. } => others.push("enchant_randomly"),
            Modifier::EnchantWithLevels { .. } => others.push("enchant_with_levels"),
        }
    }
    if !others.is_empty() {
        let _ = write!(text, " [{}]", others.join(", "));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loot::LootItem;

    fn item(key: &str, weight: i32, count: Number) -> LootEntry {
        LootEntry {
            weight,
            item: Some(LootItem {
                item: key.into(),
                name: String::new(),
                lore: Vec::new(),
                enchantments: Vec::new(),
                data: Vec::new(),
                glint: crate::loot::LootGlint::Default,
                unbreakable: false,
            }),
            loot_table: None,
            modifiers: vec![Modifier::SetCount { count, add: false }],
        }
    }

    #[test]
    fn indices_are_one_based_and_out_of_range_is_an_error() -> Result<(), String> {
        let mut file = LootFile::default();
        create(&mut file, "normal")?;
        assert_eq!(
            pool_mut(&mut file, "normal", 0).err(),
            Some("hungergames:normal has no pool 0".into())
        );
        add_entry(
            &mut file,
            "normal",
            1,
            item("minecraft:arrow", 3, Number::range(1.0, 3.0)),
        )?;
        assert!(remove_entry(&mut file, "normal", 1, 2).is_err());
        assert!(remove_pool(&mut file, "normal", 2).is_err());
        remove_entry(&mut file, "normal", 1, 1)?;
        assert_eq!(file.tables[0].pools[0].entries.len(), 0);
        Ok(())
    }

    #[test]
    fn list_shows_counts_and_chance_per_pick() -> Result<(), String> {
        let mut file = LootFile::default();
        create(&mut file, "normal")?;
        set_rolls(&mut file, "normal", 1, Number::range(4.0, 8.0))?;
        add_entry(
            &mut file,
            "normal",
            1,
            item("minecraft:arrow", 3, Number::range(1.0, 3.0)),
        )?;
        add_entry(
            &mut file,
            "normal",
            1,
            LootEntry {
                weight: 1,
                item: None,
                loot_table: Some(table_key("rare")),
                modifiers: Vec::new(),
            },
        )?;
        add_pool(&mut file, "normal")?;
        assert_eq!(
            list(&file, "normal")?,
            "hungergames:normal\n\
             pool 1 (rolls 4-8):\n  \
             1. minecraft:arrow x1-3, weight 3, 75.0%\n  \
             2. table hungergames:rare, weight 1, 25.0%\n\
             pool 2 (rolls 1): no entries"
        );
        Ok(())
    }

    #[test]
    fn create_rejects_names_the_host_would_refuse() {
        let mut file = LootFile::default();
        assert!(create(&mut file, "Normal").is_err());
        assert!(create(&mut file, "").is_err());
        assert!(create(&mut file, "tier/1").is_ok());
        assert!(create(&mut file, "tier/1").is_err());
    }
}
