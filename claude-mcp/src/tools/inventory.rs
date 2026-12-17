//! Reading and changing player inventories.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::inventory_snapshot::InventorySnapshot;
use steel_extension_api::items::{Glint, ItemSpec};
use steel_extension_api::{ApiResultExt, PlayerId, Server};

use super::{Outcome, Spec, spec, target};

#[derive(Deserialize, JsonSchema)]
struct PlayerInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct GiveInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Item key such as `minecraft:diamond_sword`.
    item: String,
    count: i32,
    /// Custom display name; omit for none.
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SlotInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Slot index as listed by `get_inventory`.
    slot: i32,
    /// Item key such as `minecraft:stone`; omit to empty the slot.
    item: Option<String>,
    #[serde(default = "one")]
    count: i32,
}

#[derive(Deserialize, JsonSchema)]
struct Enchantment {
    /// Enchantment key such as `minecraft:sharpness`.
    key: String,
    level: u32,
}

#[derive(Deserialize, JsonSchema)]
struct CustomItemInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Item key such as `minecraft:diamond_sword`.
    item: String,
    #[serde(default = "one")]
    count: i32,
    /// Display name.
    name: Option<String>,
    #[serde(default)]
    lore: Vec<String>,
    #[serde(default)]
    enchantments: Vec<Enchantment>,
    #[serde(default)]
    unbreakable: bool,
    /// Force the enchantment shimmer on (`true`) or off (`false`); omit for default.
    glint: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct HeldSlotInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Hotbar slot 0-8.
    slot: i32,
}

#[derive(Deserialize, JsonSchema)]
struct EquipInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Item key put in the selected hand.
    item: String,
}

#[derive(Deserialize, JsonSchema)]
struct SnapshotInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Name to save under or restore from.
    name: String,
}

/// Saved inventories by name, kept until restart.
static SNAPSHOTS: Mutex<Option<HashMap<String, InventorySnapshot>>> = Mutex::new(None);

const fn one() -> i32 {
    1
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "get_inventory",
            "List the non-empty inventory slots of a player with their index, item and count.",
            get_inventory,
        ),
        spec(
            "give_item",
            "Give items; what does not fit drops at the player's feet.",
            give_item,
        ),
        spec("set_slot", "Replace or empty one inventory slot.", set_slot),
        spec(
            "give_custom_item",
            "Give an item with name, lore, enchantments, unbreakable and glint.",
            give_custom_item,
        ),
        spec("set_held_slot", "Select a hotbar slot.", set_held_slot),
        spec(
            "equip_item",
            "Put an item into the selected hand.",
            equip_item,
        ),
        spec(
            "save_inventory",
            "Save a player's inventory, hotbar selection and game mode under a name.",
            save_inventory,
        ),
        spec(
            "restore_inventory",
            "Replace a player's inventory with a saved one.",
            restore_inventory,
        ),
        spec(
            "clear_inventory",
            "Remove every item from a player's inventory.",
            clear_inventory,
        ),
    ]
}

fn get_inventory(
    server: &Server<'_>,
    caller: PlayerId,
    input: PlayerInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    // Slots are read until the host reports an index outside the inventory.
    let lines: Vec<String> = (0..)
        .map_while(|slot| Some((slot, server.slot(player, slot).into_result().ok()?)))
        .filter(|(_, item)| !item.is_empty())
        .map(|(slot, item)| format!("{slot}: {} x{}", item.item, item.count))
        .collect();
    Ok(Outcome::Done(if lines.is_empty() {
        "inventory is empty".to_owned()
    } else {
        lines.join("\n")
    }))
}

fn give_item(server: &Server<'_>, caller: PlayerId, input: GiveInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let dropped = server
        .give_item(
            player,
            input.item.as_str().into(),
            input.count,
            input.name.as_deref().unwrap_or_default().into(),
        )
        .into_result()?;
    Ok(Outcome::Done(format!(
        "gave {} {}, {dropped} dropped",
        input.count, input.item
    )))
}

fn set_slot(server: &Server<'_>, caller: PlayerId, input: SlotInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let item = input.item.as_deref().map_or_else(ItemSpec::empty, |item| {
        ItemSpec::new(item).count(input.count)
    });
    server.set_slot(player, input.slot, item).into_result()?;
    Ok(Outcome::Done(format!("slot {} set", input.slot)))
}

fn clear_inventory(
    server: &Server<'_>,
    caller: PlayerId,
    input: PlayerInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.clear_inventory(player).into_result()?;
    Ok(Outcome::Done("inventory cleared".to_owned()))
}

fn give_custom_item(
    server: &Server<'_>,
    caller: PlayerId,
    input: CustomItemInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let mut item = ItemSpec::new(&input.item)
        .count(input.count)
        .lore(input.lore.iter().map(String::as_str))
        .unbreakable(input.unbreakable)
        .glint(match input.glint {
            None => Glint::Default,
            Some(true) => Glint::On,
            Some(false) => Glint::Off,
        });
    if let Some(name) = &input.name {
        item = item.name(name);
    }
    for enchantment in &input.enchantments {
        item = item.enchant(&enchantment.key, enchantment.level);
    }
    let dropped = server.give(player, item).into_result()?;
    Ok(Outcome::Done(format!("given, {dropped} dropped")))
}

fn set_held_slot(
    server: &Server<'_>,
    caller: PlayerId,
    input: HeldSlotInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.set_held_slot(player, input.slot).into_result()?;
    Ok(Outcome::Done(format!("slot {} selected", input.slot)))
}

fn equip_item(server: &Server<'_>, caller: PlayerId, input: EquipInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .equip_item(player, input.item.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(format!("{} equipped", input.item)))
}

fn save_inventory(
    server: &Server<'_>,
    caller: PlayerId,
    input: SnapshotInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let snapshot = server.inventory_snapshot(player).into_result()?;
    SNAPSHOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(input.name.clone(), snapshot);
    Ok(Outcome::Done(format!("saved as {}", input.name)))
}

fn restore_inventory(
    server: &Server<'_>,
    caller: PlayerId,
    input: SnapshotInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let snapshots = SNAPSHOTS.lock().unwrap_or_else(PoisonError::into_inner);
    let snapshot = snapshots
        .as_ref()
        .and_then(|snapshots| snapshots.get(&input.name))
        .ok_or_else(|| format!("no saved inventory {}", input.name))?;
    server.restore_inventory(player, snapshot).into_result()?;
    Ok(Outcome::Done(format!("restored {}", input.name)))
}
