//! The `/hg` command tree. Handlers read arguments, then call the plain edit and scan functions.
use std::path::Path;

use steel_extension_api::{
    ApiResultExt as _, Commands,
    command::{Arg, CommandBuilder, Invocation, Node, argument, literal},
};

use crate::{
    loot::{
        LOOT_FILE, LootEntry, LootFile, LootItem, Modifier, Number,
        edit::{self, table_key},
    },
    scan::{BoxPositions, ChestScan},
    state::HungerGames,
};

const PERMISSION_LOOT: &str = "hungergames.loot";
const PERMISSION_SETUP: &str = "hungergames.setup";

const PLAYER_ONLY: &str = "this command needs a player";
const NO_SCAN: &str = "you have no running chest scan";

/// Loot `set_count` cap (plan O10).
const MAX_SET_COUNT: u8 = 64;

/// Loads `loot.toml`, applies `change` and saves at once, so hand edits made while the server
/// runs are kept. The reply says that loot changes need a restart.
fn commit(
    path: &Path,
    change: impl FnOnce(&mut LootFile) -> Result<String, String>,
) -> Result<String, String> {
    let mut file = LootFile::load(path)?;
    let reply = change(&mut file)?;
    file.save(path)
        .map_err(|error| format!("{reply}, but it is not saved: {error}"))?;
    Ok(format!(
        "{reply} (saved to {LOOT_FILE}; applies after a restart)"
    ))
}

fn edit_loot(
    ctx: &Invocation<'_, '_>,
    change: impl FnOnce(&mut LootFile) -> Result<String, String>,
) -> Result<i32, String> {
    let state = HungerGames::get()?;
    let reply = commit(&state.loot_file(), change)?;
    ctx.send(&reply);
    Ok(1)
}

fn index(ctx: &Invocation<'_, '_>, name: &str) -> Result<usize, String> {
    usize::try_from(ctx.integer(name)?).map_err(|_| format!("{name} must be 1 or higher"))
}

/// A whole number argument as the `f32` loot numbers use; the `u16` range converts exactly.
fn whole_number(ctx: &Invocation<'_, '_>, name: &str) -> Result<f32, String> {
    let value = u16::try_from(ctx.integer(name)?)
        .map_err(|_| format!("{name} must be from 0 to {}", u16::MAX))?;
    Ok(f32::from(value))
}

fn stack_count(ctx: &Invocation<'_, '_>, name: &str) -> Result<f32, String> {
    let value = u8::try_from(ctx.integer(name)?)
        .map_err(|_| format!("{name} must be from 1 to {MAX_SET_COUNT}"))?;
    Ok(f32::from(value))
}

/// `min..=max` from two arguments.
fn range(min: f32, max: f32) -> Result<Number, String> {
    if min > max {
        return Err("min must not be greater than max".into());
    }
    Ok(Number::range(min, max))
}

fn table_arg() -> Node {
    argument("table", Arg::word())
}

fn pool_arg() -> Node {
    argument("pool", Arg::integer(1, i32::MAX))
}

fn weight_arg() -> Node {
    argument("weight", Arg::integer(1, i32::MAX))
}

fn whole_number_arg(name: &str) -> Node {
    argument(name, Arg::integer(0, i32::from(u16::MAX)))
}

fn count_arg(name: &str) -> Node {
    argument(name, Arg::integer(1, i32::from(MAX_SET_COUNT)))
}

/// Adds the main-hand item with a `set_count` modifier.
fn add_held_item(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = ctx.player().map_err(|_| PLAYER_ONLY.to_owned())?;
    let table = ctx.string("table")?;
    let pool = index(ctx, "pool")?;
    let weight = ctx.integer("weight")?;
    let count = range(
        stack_count(ctx, "min_count")?,
        stack_count(ctx, "max_count")?,
    )?;
    let server = ctx.server();
    let slot = server.held_slot(player).into_result()?;
    let held = server.slot(player, slot).into_result()?;
    if held.is_empty() {
        return Err("hold the item to add in your main hand".into());
    }
    let entry = LootEntry {
        weight,
        item: Some(LootItem::from(&held)),
        loot_table: None,
        modifiers: vec![Modifier::SetCount { count, add: false }],
    };
    edit_loot(ctx, |file| edit::add_entry(file, &table, pool, entry))
}

fn add_table_entry(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let table = ctx.string("table")?;
    let pool = index(ctx, "pool")?;
    let entry = LootEntry {
        weight: ctx.integer("weight")?,
        item: None,
        loot_table: Some(table_key(&ctx.string("other_table")?)),
        modifiers: Vec::new(),
    };
    edit_loot(ctx, |file| edit::add_entry(file, &table, pool, entry))
}

fn set_rolls(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let table = ctx.string("table")?;
    let pool = index(ctx, "pool")?;
    let rolls = range(whole_number(ctx, "min")?, whole_number(ctx, "max")?)?;
    edit_loot(ctx, |file| edit::set_rolls(file, &table, pool, rolls))
}

fn list(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let table = ctx.string("table")?;
    let state = HungerGames::get()?;
    let file = LootFile::load(&state.loot_file())?;
    ctx.send(&edit::list(&file, &table)?);
    Ok(1)
}

/// Starts a scan of the sender's world; the server tick finishes it. Y is clamped to the world, so a
/// box from bedrock to the sky reads no block outside it.
fn find(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = ctx.player().map_err(|_| PLAYER_ONLY.to_owned())?;
    let world = ctx.world();
    let (mut from, mut to) = (ctx.block_pos("from")?, ctx.block_pos("to")?);
    let (min_y, max_y) = (world.min_y(), world.max_y());
    if from.y.max(to.y) < min_y || from.y.min(to.y) > max_y {
        return Err(format!(
            "the box is outside the world's height {min_y}..{max_y}"
        ));
    }
    from.y = from.y.clamp(min_y, max_y);
    to.y = to.y.clamp(min_y, max_y);
    let positions = BoxPositions::new(from, to);
    let volume = positions.volume();
    let world = world.key().to_string();
    let state = HungerGames::get()?;
    let replaced = state
        .scans()
        .insert(player, ChestScan::new(world.clone(), positions))
        .is_some();
    let note = if replaced {
        ", replacing your previous scan"
    } else {
        ""
    };
    ctx.send(&format!(
        "scanning {volume} blocks in {world}, {} per tick{note}; unloaded chunks are read once they load",
        state.config.scan_blocks_per_tick
    ));
    Ok(1)
}

fn status(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = ctx.player().map_err(|_| PLAYER_ONLY.to_owned())?;
    let progress = HungerGames::get()?
        .scans()
        .get(&player)
        .map(ChestScan::progress)
        .ok_or(NO_SCAN)?;
    ctx.send(&progress);
    Ok(1)
}

fn cancel(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = ctx.player().map_err(|_| PLAYER_ONLY.to_owned())?;
    let scan = HungerGames::get()?.scans().remove(&player).ok_or(NO_SCAN)?;
    ctx.send(&format!("scan stopped at {}", scan.progress()));
    Ok(1)
}

fn loot_node() -> Node {
    let create = literal("create").then(table_arg().executes(|ctx| {
        let table = ctx.string("table")?;
        edit_loot(ctx, |file| edit::create(file, &table))
    }));
    let delete = literal("delete").then(table_arg().executes(|ctx| {
        let table = ctx.string("table")?;
        edit_loot(ctx, |file| edit::delete(file, &table))
    }));
    let rolls = literal("rolls").then(table_arg().then(
        pool_arg().then(whole_number_arg("min").then(whole_number_arg("max").executes(set_rolls))),
    ));
    let pool = literal("pool")
        .then(literal("add").then(table_arg().executes(|ctx| {
            let table = ctx.string("table")?;
            edit_loot(ctx, |file| edit::add_pool(file, &table))
        })))
        .then(
            literal("remove").then(table_arg().then(pool_arg().executes(|ctx| {
                let table = ctx.string("table")?;
                let pool = index(ctx, "pool")?;
                edit_loot(ctx, |file| edit::remove_pool(file, &table, pool))
            }))),
        );
    let add =
        literal("add").then(table_arg().then(
            pool_arg().then(
                weight_arg().then(
                    count_arg("min_count").then(count_arg("max_count").executes(add_held_item)),
                ),
            ),
        ));
    let add_table = literal("addtable").then(table_arg().then(pool_arg().then(
        weight_arg().then(argument("other_table", Arg::string()).executes(add_table_entry)),
    )));
    let remove = literal("remove").then(table_arg().then(pool_arg().then(
        argument("index", Arg::integer(1, i32::MAX)).executes(|ctx| {
            let table = ctx.string("table")?;
            let pool = index(ctx, "pool")?;
            let entry = index(ctx, "index")?;
            edit_loot(ctx, |file| edit::remove_entry(file, &table, pool, entry))
        }),
    )));
    literal("loot")
        .permission(PERMISSION_LOOT)
        .then(create)
        .then(delete)
        .then(rolls)
        .then(pool)
        .then(add)
        .then(add_table)
        .then(remove)
        .then(literal("list").then(table_arg().executes(list)))
}

fn chests_node() -> Node {
    literal("chests")
        .permission(PERMISSION_SETUP)
        .then(
            literal("find").then(
                argument("from", Arg::block_pos())
                    .then(argument("to", Arg::block_pos()).executes(find)),
            ),
        )
        .then(literal("status").executes(status))
        .then(literal("cancel").executes(cancel))
}

pub fn register(commands: &mut Commands<'_>) -> Result<(), String> {
    commands.register(
        CommandBuilder::new("hungergames:hg")
            .default_access()
            .then(loot_node())
            .then(chests_node()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_keeps_hand_written_parts_and_failed_edit_writes_nothing() -> Result<(), String> {
        let directory =
            std::env::temp_dir().join(format!("hunger-games-commit-{}", std::process::id()));
        let path = directory.join(LOOT_FILE);
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let hand_written = "[[extend]]\ntable = \"minecraft:chests/simple_dungeon\"\n";
        std::fs::write(&path, hand_written).map_err(|error| error.to_string())?;

        let reply = commit(&path, |file| edit::create(file, "normal"))?;
        assert_eq!(
            reply,
            "created hungergames:normal with one empty pool (saved to loot.toml; applies after a restart)"
        );
        let saved = LootFile::load(&path)?;
        assert_eq!(saved.extend.len(), 1);
        assert_eq!(saved.tables.len(), 1);

        assert!(commit(&path, |file| edit::create(file, "normal")).is_err());
        assert_eq!(LootFile::load(&path)?, saved);
        Ok(())
    }
}
