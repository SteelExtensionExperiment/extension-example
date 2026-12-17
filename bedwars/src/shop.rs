//! Purchases and equipment changes are applied in a single native inventory transaction.
mod catalog;
mod menu;
mod preferences;
mod protection;
mod swords;
mod upgrades;

use steel_extension_api::{
    PlayerId, Server,
    block_behavior::types::ItemStack,
    effects::Effect,
    events::ClickKind,
    items::{ExchangeOutcome, ExchangeSlot, ItemSpec},
    menus::MenuClick,
};

use crate::api;
use catalog::{BOUND, Product};
use menu::Action;
pub(crate) use menu::Shop;
pub(crate) use protection::protect_click;
use swords::SwordTier;
pub(crate) use swords::register as register_sword_events;
pub(crate) use upgrades::ShopState;
use upgrades::Team;

fn price_text(item: &str, count: i32) -> String {
    let currency = match item {
        "minecraft:iron_ingot" => "iron",
        "minecraft:gold_ingot" => "gold",
        "minecraft:diamond" if count == 1 => "diamond",
        "minecraft:diamond" => "diamonds",
        "minecraft:emerald" if count == 1 => "emerald",
        "minecraft:emerald" => "emeralds",
        key => key,
    };
    format!("{count} {currency}")
}

pub(super) fn exchange(
    server: &Server<'_>,
    player: PlayerId,
    cost: ItemSpec,
    reward: ItemSpec,
    potion: Option<Effect>,
    slots: Vec<ExchangeSlot>,
) -> Result<(), String> {
    let cost_text = price_text(cost.item.as_str(), cost.count);
    let cost = api(ItemStack::from_spec(cost))?;
    let mut reward = api(ItemStack::from_spec(reward))?;
    if let Some(effect) = potion {
        reward = api(reward.with_potion_effect(effect))?;
    }
    match api(server.exchange_inventory(player, cost, reward, slots.into_iter().collect()))? {
        ExchangeOutcome::Completed => Ok(()),
        ExchangeOutcome::InventoryFull => Err("Your inventory is full.".into()),
        ExchangeOutcome::InsufficientItems => Err(format!("You need {cost_text}.")),
    }
}
pub(super) fn replace(
    server: &Server<'_>,
    player: PlayerId,
    slot: i32,
    replacement: ItemStack,
) -> Result<ExchangeSlot, String> {
    Ok(ExchangeSlot {
        slot,
        expected: api(server.capture_slot(player, slot))?,
        replacement,
    })
}

/// Returns true when the active team's equipment or status effects must be refreshed.
pub(crate) fn purchase(
    shop: &Shop,
    state: &mut ShopState,
    server: &Server<'_>,
    click: MenuClick,
    team: usize,
    color: &str,
) -> Result<bool, String> {
    if !matches!(click.kind, ClickKind::Pickup | ClickKind::QuickMove)
        || !matches!(click.button, 0 | 1)
    {
        return Ok(false);
    }
    let Some((action, page)) = shop.action(click) else {
        return Ok(false);
    };
    let mut refresh = false;
    let page = match action {
        Action::Page(target) => target,
        Action::Buy(product) if click.kind == ClickKind::QuickMove => {
            shop.preferences.toggle(click.player.uuid(), product)?;
            page
        }
        Action::Buy(product) => {
            buy_product(state, server, click.player, product, team, color)?;
            page
        }
        Action::Upgrade(upgrade) => {
            refresh = upgrade.buy(server, click.player, state.teams.entry(team).or_default())?;
            page
        }
    };
    // A committed team purchase still needs its effects even if its menu closed during payment.
    if let Err(error) = shop.refresh(server, click, page, state, team, color) {
        eprintln!("Bed Wars shop: {error}");
    }
    Ok(refresh)
}

fn buy_product(
    state: &mut ShopState,
    server: &Server<'_>,
    player: PlayerId,
    product: Product,
    team: usize,
    color: &str,
) -> Result<(), String> {
    let default = Team::default();
    let team = state.teams.get(&team).unwrap_or(&default);
    let original = state.gear.get(&player.uuid()).copied().unwrap_or_default();
    let mut next = original;
    let offer = product.offer(&original, team, color);
    if !offer.available {
        return Err("You already own this tier.".into());
    }
    let mut reward = offer.item;
    let mut edits = Vec::new();
    if let Some(level) = product.armor() {
        edits = upgrades::armor(server, player, level, team.protection, color)?;
        reward = ItemSpec::empty();
        next.armor = level;
    } else {
        let previous = if let Some(tier) = SwordTier::from_item(reward.item.as_str()) {
            tier.upgrade_slot(server, player)?
        } else if let Some(bound) = product.tool() {
            let mut found = None;
            for slot in (0..36).chain([40]) {
                let stack = api(server.capture_slot(player, slot))?;
                if stack.describe().data(BOUND) == Some(bound) {
                    found = Some((slot, stack));
                    break;
                }
            }
            found
        } else {
            None
        };
        if let Some((slot, expected)) = previous {
            edits.push(ExchangeSlot {
                slot,
                expected,
                replacement: api(ItemStack::from_spec(reward))?,
            });
            reward = ItemSpec::empty();
        }
        match product {
            Product::Pickaxe => next.pickaxe += 1,
            Product::Axe => next.axe += 1,
            Product::Shears => next.shears = true,
            _ => {}
        }
    }
    exchange(server, player, offer.cost, reward, offer.potion, edits)?;
    state.gear.insert(player.uuid(), next);
    Ok(())
}
