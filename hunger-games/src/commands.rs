//! The `/hg` command tree. Handlers read arguments, then call the plain edit and scan functions.
use std::{path::Path, time::Instant};

use steel_extension_api::{
    ApiResultExt as _, BlockPos, Commands, block_key,
    command::{Arg, CommandBuilder, Invocation, Node, argument, literal},
};

use crate::{
    loot::{
        LOOT_FILE, LootEntry, LootFile, LootItem, Modifier, Number, TABLE_NAMESPACE,
        edit::{self, table_key},
    },
    scan::{BoxPositions, CONTAINER_BLOCKS, ChestScan, ScanMode},
    selection::{PickAction, SELECTION_TIMEOUT},
    set_table,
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
fn start_scan(ctx: &Invocation<'_, '_>, mode: ScanMode) -> Result<i32, String> {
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
        .insert(player, ChestScan::new(world.clone(), positions, mode))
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

fn set_all(ctx: &Invocation<'_, '_>, only_unassigned: bool) -> Result<i32, String> {
    let table = table_key(&ctx.string("table")?);
    warn_random_sequence(ctx, &table);
    start_scan(
        ctx,
        ScanMode::Assign {
            table,
            only_unassigned,
        },
    )
}

/// Vanilla chest tables have a `random_sequence`: with seed 0 they draw from that named sequence,
/// which every world clone starts from its seed, so one chest can give the same items every match.
/// A `hungergames:` table that wraps them uses the world's live loot random instead (plan.md).
fn warn_random_sequence(ctx: &Invocation<'_, '_>, table: &str) {
    if !table.starts_with(&format!("{TABLE_NAMESPACE}:")) {
        ctx.send(&format!(
            "warning: if {table} has a random_sequence (every vanilla chest table has one), a \
             chest can roll the same items in every match; wrap it in a {TABLE_NAMESPACE}: table \
             with a loot_table entry to avoid that"
        ));
    }
}

/// Reply after a container got `table` (`None`: its table was removed).
pub fn assigned_text(table: Option<&str>, pos: BlockPos) -> String {
    let BlockPos { x, y, z } = pos;
    match table {
        Some(table) => format!("set {table} on the container at {x} {y} {z}"),
        None => format!("removed the table from the container at {x} {y} {z}"),
    }
}

/// Sets or clears the table of the loot container at `pos` in the sender's world.
fn set_at(ctx: &Invocation<'_, '_>, action: &PickAction) -> Result<i32, String> {
    let pos = ctx.block_pos("pos")?;
    let world = ctx.world();
    let key = block_key(world.block(pos).into_result()?);
    if !CONTAINER_BLOCKS.contains(&key.as_str()) {
        return Err(format!(
            "{key} is not a loot container ({})",
            CONTAINER_BLOCKS.join(", ")
        ));
    }
    let table = match action {
        PickAction::Set(table) => Some(table.as_str()),
        PickAction::Clear => None,
    };
    set_table(&world, pos, table)?;
    ctx.send(&assigned_text(table, pos));
    Ok(1)
}

/// Arms `action` for the sender's next right-click on a loot container.
fn arm(ctx: &Invocation<'_, '_>, action: PickAction) -> Result<i32, String> {
    let player = ctx.player().map_err(|_| PLAYER_ONLY.to_owned())?;
    HungerGames::get()?
        .selections()
        .arm(player.uuid(), action, Instant::now());
    ctx.send(&format!(
        "right-click a container within {} s",
        SELECTION_TIMEOUT.as_secs()
    ));
    Ok(1)
}

fn set_action(ctx: &Invocation<'_, '_>) -> Result<PickAction, String> {
    let table = table_key(&ctx.string("table")?);
    warn_random_sequence(ctx, &table);
    Ok(PickAction::Set(table))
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

/// Table key argument: a bare name of `loot.toml` or a quoted full key.
fn table_ref_arg() -> Node {
    argument("table", Arg::string())
}

fn chests_node() -> Node {
    let find = literal("find").then(
        argument("from", Arg::block_pos()).then(
            argument("to", Arg::block_pos()).executes(|ctx| start_scan(ctx, ScanMode::Find)),
        ),
    );
    let set = literal("set").then(
        table_ref_arg()
            .then(argument("pos", Arg::block_pos()).executes(|ctx| set_at(ctx, &set_action(ctx)?)))
            .then(literal("here").executes(|ctx| arm(ctx, set_action(ctx)?))),
    );
    let set_all = literal("setall").then(
        table_ref_arg().then(
            argument("from", Arg::block_pos()).then(
                argument("to", Arg::block_pos())
                    .executes(|ctx| set_all(ctx, false))
                    .then(literal("unassigned").executes(|ctx| set_all(ctx, true))),
            ),
        ),
    );
    let clear = literal("clear")
        .then(argument("pos", Arg::block_pos()).executes(|ctx| set_at(ctx, &PickAction::Clear)))
        .then(literal("here").executes(|ctx| arm(ctx, PickAction::Clear)));
    literal("chests")
        .permission(PERMISSION_SETUP)
        .then(find)
        .then(set)
        .then(set_all)
        .then(clear)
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
