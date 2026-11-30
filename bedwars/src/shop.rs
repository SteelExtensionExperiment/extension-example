//! Purchases and equipment changes are applied in a single native inventory transaction.
mod catalog;
mod menu;
mod preferences;
mod protection;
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
pub(crate) use upgrades::ShopState;
use upgrades::Team;

fn price_text(cost: &ItemSpec) -> String {
    let currency = match cost.item.as_str() {
        "minecraft:iron_ingot" => "Eisen",
        "minecraft:gold_ingot" => "Gold",
        "minecraft:diamond" => "Diamant",
        "minecraft:emerald" => "Smaragd",
        key => key,
    };
    format!("{} {currency}", cost.count)
}

pub(super) fn exchange(
    server: &Server<'_>,
    player: PlayerId,
    cost: ItemSpec,
    reward: ItemSpec,
    potion: Option<Effect>,
    slots: Vec<ExchangeSlot>,
) -> Result<(), String> {
    let cost_text = price_text(&cost);
    let cost = api(ItemStack::from_spec(cost))?;
    let mut reward = api(ItemStack::from_spec(reward))?;
    if let Some(effect) = potion {
        reward = api(reward.with_potion_effect(effect))?;
    }
    match api(server.exchange_inventory(player, cost, reward, slots.into_iter().collect()))? {
        ExchangeOutcome::Completed => Ok(()),
        ExchangeOutcome::InventoryFull => Err("Dein Inventar ist voll".into()),
        ExchangeOutcome::InsufficientItems => Err(format!("Du brauchst {cost_text}")),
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
        eprintln!("Bedwars-Shop: {error}");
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
        return Err("Diese Stufe besitzt du bereits".into());
    }
    let mut reward = offer.item;
    let mut edits = Vec::new();
    if let Some(level) = product.armor() {
        edits = upgrades::armor(server, player, level, team.protection, color)?;
        reward = ItemSpec::empty();
        next.armor = level;
    } else {
        let bound = if product.is_sword() {
            Some("starter")
        } else {
            product.tool()
        };
        if let Some(bound) = bound {
            // Upgrade the item where it is currently carried, including a full inventory.
            for slot in (0..36).chain([40]) {
                let expected = api(server.capture_slot(player, slot))?;
                if expected.describe().data(BOUND) == Some(bound) {
                    let replacement = api(ItemStack::from_spec(reward))?;
                    edits.push(ExchangeSlot {
                        slot,
                        expected,
                        replacement,
                    });
                    reward = ItemSpec::empty();
                    break;
                }
            }
            match product {
                Product::Pickaxe => next.pickaxe += 1,
                Product::Axe => next.axe += 1,
                Product::Shears => next.shears = true,
                _ => {}
            }
        }
    }
    exchange(server, player, offer.cost, reward, offer.potion, edits)?;
    state.gear.insert(player.uuid(), next);
    Ok(())
}
