use super::{
    catalog::{BOUND, item, tool_item},
    exchange, replace,
};
use crate::api;
use std::collections::{BTreeMap, VecDeque};
use steel_extension_api::{
    PlayerId, Server,
    block_behavior::types::ItemStack,
    effects::Effect,
    items::{ExchangeSlot, ItemSpec},
    players::Uuid,
};

#[derive(Default, Copy, Clone)]
pub(super) struct Gear {
    pub armor: u8,
    pub pickaxe: u8,
    pub axe: u8,
    pub shears: bool,
}

#[derive(Default)]
pub(super) struct Team {
    pub sharpness: bool,
    pub protection: u8,
    pub haste: u8,
    pub forge: u8,
    pub heal_pool: bool,
    traps: VecDeque<Trap>,
}

#[derive(Default)]
pub(crate) struct ShopState {
    pub(super) gear: BTreeMap<Uuid, Gear>,
    pub(super) teams: BTreeMap<usize, Team>,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Upgrade {
    Sharpness,
    Protection,
    Haste,
    Forge,
    HealPool,
    BaseTrap(Trap),
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Trap {
    Blind,
    Counter,
    Alarm,
    Fatigue,
}
use Upgrade::*;
pub(super) const UPGRADES: &[Upgrade] = &[
    Sharpness,
    Protection,
    Haste,
    Forge,
    HealPool,
    BaseTrap(Trap::Blind),
    BaseTrap(Trap::Counter),
    BaseTrap(Trap::Alarm),
    BaseTrap(Trap::Fatigue),
];
pub(super) fn takes_sharpness(item: &str) -> bool {
    item.ends_with("_sword") || item.ends_with("_axe")
}

pub(super) fn enchantment_edit(
    slot: i32,
    expected: ItemStack,
    spec: &ItemSpec,
    key: &str,
    level: u32,
) -> Result<Option<ExchangeSlot>, String> {
    if spec
        .enchantments
        .iter()
        .any(|e| e.key.as_str() == key && e.level >= level)
    {
        return Ok(None);
    }
    let replacement = api(expected.with_enchantment(key.into(), level))?;
    Ok(Some(ExchangeSlot {
        slot,
        expected,
        replacement,
    }))
}

impl Upgrade {
    pub fn display(self) -> (&'static str, &'static str) {
        match self {
            Sharpness => ("Sharpness", "iron_sword"),
            Protection => ("Protection", "iron_chestplate"),
            Haste => ("Haste", "golden_pickaxe"),
            Forge => ("Forge", "furnace"),
            HealPool => ("Heal Pool", "beacon"),
            BaseTrap(Trap::Blind) => ("Blindness Trap", "tripwire_hook"),
            BaseTrap(Trap::Counter) => ("Counter-Offensive Trap", "feather"),
            BaseTrap(Trap::Alarm) => ("Alarm Trap", "redstone_torch"),
            BaseTrap(Trap::Fatigue) => ("Mining Fatigue Trap", "iron_pickaxe"),
        }
    }

    pub fn price(self, team: &Team) -> Option<i32> {
        match self {
            Sharpness => (!team.sharpness).then_some(4),
            Protection => [2, 4, 8, 16].get(usize::from(team.protection)).copied(),
            Haste => [2, 4].get(usize::from(team.haste)).copied(),
            Forge => [2, 4, 6, 8].get(usize::from(team.forge)).copied(),
            HealPool => (!team.heal_pool).then_some(1),
            BaseTrap(_) => [1, 2, 3].get(team.traps.len()).copied(),
        }
    }

    pub fn buy(
        self,
        server: &Server<'_>,
        player: PlayerId,
        team: &mut Team,
    ) -> Result<bool, String> {
        let price = self.price(team).ok_or(match self {
            BaseTrap(_) => "Your trap queue is full.",
            _ => "Your team already has the highest tier.",
        })?;
        exchange(
            server,
            player,
            item("diamond").count(price),
            ItemSpec::empty(),
            None,
            vec![],
        )?;
        match self {
            Sharpness => team.sharpness = true,
            Protection => team.protection += 1,
            Haste => team.haste += 1,
            Forge => team.forge += 1,
            HealPool => team.heal_pool = true,
            BaseTrap(trap) => team.traps.push_back(trap),
        }
        Ok(matches!(self, Sharpness | Protection | Haste))
    }
}

const ARMOR_SLOTS: [(i32, &str); 4] = [
    (36, "boots"),
    (37, "leggings"),
    (38, "chestplate"),
    (39, "helmet"),
];
pub(super) fn armor(
    server: &Server<'_>,
    player: PlayerId,
    level: u8,
    protection: u8,
    color: &str,
) -> Result<Vec<ExchangeSlot>, String> {
    let material = match level {
        0 => "leather",
        1 => "chainmail",
        2 => "iron",
        3 => "diamond",
        _ => return Err("Unknown armor tier".into()),
    };
    let mut edits = Vec::new();
    for (slot, part) in ARMOR_SLOTS {
        let material = if slot <= 37 { material } else { "leather" };
        let mut stack = item(&format!("{material}_{part}"))
            .unbreakable(true)
            .with_data(BOUND, "armor");
        if protection > 0 {
            stack = stack.enchant("minecraft:protection", u32::from(protection));
        }
        let mut native = api(ItemStack::from_spec(stack))?;
        if material == "leather" {
            native = api(native.with_dye(color.into()))?;
        }
        edits.push(replace(server, player, slot, native)?);
    }
    Ok(edits)
}

impl ShopState {
    pub fn forge_level(&self, team: usize) -> u8 {
        self.teams.get(&team).map_or(0, |t| t.forge)
    }

    pub fn on_death(&mut self, uuid: Uuid) {
        if let Some(gear) = self.gear.get_mut(&uuid) {
            if gear.pickaxe > 1 {
                gear.pickaxe -= 1;
            }
            if gear.axe > 1 {
                gear.axe -= 1;
            }
        }
    }

    pub fn respawn(
        &self,
        server: &Server<'_>,
        player: PlayerId,
        team: usize,
        color: &str,
    ) -> Result<(), String> {
        let default = Team::default();
        let team = self.teams.get(&team).unwrap_or(&default);
        let gear = self.gear.get(&player.uuid()).copied().unwrap_or_default();
        let mut edits = armor(server, player, gear.armor, team.protection, color)?;
        edits.push(replace(
            server,
            player,
            0,
            api(ItemStack::from_spec(super::swords::starter(team.sharpness)))?,
        )?);
        for (slot, name, level) in [(1, "pickaxe", gear.pickaxe), (2, "axe", gear.axe)] {
            if level > 0 {
                edits.push(replace(
                    server,
                    player,
                    slot,
                    api(ItemStack::from_spec(tool_item(name, level, team.sharpness)))?,
                )?);
            }
        }
        if gear.shears {
            edits.push(replace(
                server,
                player,
                3,
                api(ItemStack::from_spec(
                    item("shears").unbreakable(true).with_data(BOUND, "shears"),
                ))?,
            )?);
        }
        exchange(
            server,
            player,
            ItemSpec::empty(),
            ItemSpec::empty(),
            None,
            edits,
        )?;
        add_haste(server, player, team.haste)
    }

    pub fn refresh_upgrades(
        &self,
        server: &Server<'_>,
        player: PlayerId,
        team: usize,
    ) -> Result<(), String> {
        let Some(team) = self.teams.get(&team) else {
            return Ok(());
        };
        let mut edits = Vec::new();
        for slot in 0..=40 {
            let expected = api(server.capture_slot(player, slot))?;
            let spec = expected.describe();
            let item_key = spec.item.as_str();
            let (key, level) = if team.sharpness && takes_sharpness(item_key) {
                ("minecraft:sharpness", 1)
            } else if spec.data(BOUND) == Some("armor") && team.protection > 0 {
                ("minecraft:protection", u32::from(team.protection))
            } else {
                continue;
            };
            if let Some(edit) = enchantment_edit(slot, expected, &spec, key, level)? {
                edits.push(edit);
            }
        }
        if !edits.is_empty() {
            exchange(
                server,
                player,
                ItemSpec::empty(),
                ItemSpec::empty(),
                None,
                edits,
            )?;
        }
        add_haste(server, player, team.haste)
    }

    pub fn has_heal_pool(&self, owner: usize) -> bool {
        self.teams.get(&owner).is_some_and(|team| team.heal_pool)
    }

    pub fn take_trap(&mut self, owner: usize) -> Option<Trap> {
        self.teams.get_mut(&owner)?.traps.pop_front()
    }
}

impl Trap {
    pub fn trigger(
        self,
        server: &Server<'_>,
        visitor: PlayerId,
        attacking_color: &str,
        defenders: impl IntoIterator<Item = (PlayerId, bool)>,
    ) {
        fn notify_error<T>(result: Result<T, String>) {
            if let Err(message) = result {
                steel_extension_api::log::warn(format!("Bed Wars trap: {message}"));
            }
        }
        match self {
            Self::Blind => {
                for kind in ["minecraft:blindness", "minecraft:slowness"] {
                    notify_error(api(server.add_effect(visitor, Effect::new(kind, 5 * 20, 1))));
                }
            }
            Self::Alarm => notify_error(api(
                server.remove_effect(visitor, "minecraft:invisibility".into())
            )),
            Self::Fatigue => notify_error(api(
                server.add_effect(visitor, Effect::new("minecraft:mining_fatigue", 15 * 20, 1))
            )),
            Self::Counter => {}
        }

        let message = if self == Self::Alarm {
            match api(server.player_name(visitor)) {
                Ok(name) => {
                    format!("Alarm! {name} from the {attacking_color} team entered your base.")
                }
                Err(_) => {
                    format!("Alarm! A player from the {attacking_color} team entered your base.")
                }
            }
        } else {
            format!("{} triggered!", BaseTrap(self).display().0)
        };
        for (defender, defending_home) in defenders {
            notify_error(api(server.send_message(defender, message.as_str().into())));
            if self == Self::Counter && defending_home {
                notify_error(api(
                    server.add_effect(defender, Effect::new("minecraft:speed", 15 * 20, 1))
                ));
            }
        }
    }
}

fn add_haste(server: &Server<'_>, player: PlayerId, level: u8) -> Result<(), String> {
    if level > 0 {
        api(server.add_effect(
            player,
            Effect::new("minecraft:haste", -1, i32::from(level) - 1),
        ))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharpness_adds_to_the_axes_existing_mining_enchantment() {
        use super::super::catalog::Product;

        let gear = Gear {
            axe: 2,
            ..Gear::default()
        };
        let team = Team {
            sharpness: true,
            ..Team::default()
        };
        let axe = Product::Axe.offer(&gear, &team, "red").item;
        let enchants = |key: &str| {
            axe.enchantments
                .iter()
                .find(|e| e.key.as_str() == key)
                .map(|e| e.level)
        };

        assert_eq!(enchants("minecraft:efficiency"), Some(2));
        assert_eq!(enchants("minecraft:sharpness"), Some(1));
    }

    #[test]
    fn permanent_tools_downgrade_one_tier_on_death_but_keep_the_first_purchase() {
        let uuid = Uuid::default();
        let mut state = ShopState::default();
        state.gear.insert(
            uuid,
            Gear {
                axe: 4,
                pickaxe: 1,
                armor: 2,
                shears: true,
            },
        );
        state.on_death(uuid);
        let gear = state.gear[&uuid];
        assert_eq!(
            (gear.axe, gear.pickaxe, gear.armor, gear.shears),
            (3, 1, 2, true)
        );
    }
}
