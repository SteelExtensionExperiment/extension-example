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
    traps: VecDeque<Upgrade>,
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
    Blind,
    Counter,
    Alarm,
    Fatigue,
}
use Upgrade::*;
pub(super) const UPGRADES: &[Upgrade] = &[
    Sharpness, Protection, Haste, Forge, HealPool, Blind, Counter, Alarm, Fatigue,
];
impl Upgrade {
    pub fn display(self) -> (&'static str, &'static str) {
        match self {
            Sharpness => ("Schärfe", "iron_sword"),
            Protection => ("Schutz", "iron_chestplate"),
            Haste => ("Eile", "golden_pickaxe"),
            Forge => ("Schmiede", "furnace"),
            HealPool => ("Heilbereich", "beacon"),
            Blind => ("Blendfalle", "tripwire_hook"),
            Counter => ("Gegenangriff", "feather"),
            Alarm => ("Alarmfalle", "redstone_torch"),
            Fatigue => ("Ermüdungsfalle", "iron_pickaxe"),
        }
    }

    pub fn price(self, team: &Team) -> Option<i32> {
        match self {
            Sharpness => (!team.sharpness).then_some(4),
            Protection => [2, 4, 8, 16].get(usize::from(team.protection)).copied(),
            Haste => [2, 4].get(usize::from(team.haste)).copied(),
            Forge => [2, 4, 6, 8].get(usize::from(team.forge)).copied(),
            HealPool => (!team.heal_pool).then_some(1),
            _ => [1, 2, 3].get(team.traps.len()).copied(),
        }
    }

    pub fn buy(
        self,
        server: &Server<'_>,
        player: PlayerId,
        team: &mut Team,
    ) -> Result<bool, String> {
        let price = self
            .price(team)
            .ok_or("Höchste Stufe oder volle Fallenwarteschlange")?;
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
            trap => team.traps.push_back(trap),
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
        _ => return Err("Unbekannte Rüstungsstufe".into()),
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
        let mut sword = item("wooden_sword")
            .unbreakable(true)
            .with_data(BOUND, "starter");
        if team.sharpness {
            sword = sword.enchant("minecraft:sharpness", 1);
        }
        let mut edits = armor(server, player, gear.armor, team.protection, color)?;
        edits.push(replace(
            server,
            player,
            0,
            api(ItemStack::from_spec(sword))?,
        )?);
        for (slot, name, level) in [(1, "pickaxe", gear.pickaxe), (2, "axe", gear.axe)] {
            if level > 0 {
                edits.push(replace(
                    server,
                    player,
                    slot,
                    api(ItemStack::from_spec(tool_item(name, level)))?,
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
            let (key, level) = if spec.item.as_str().ends_with("_sword") && team.sharpness {
                ("minecraft:sharpness", 1)
            } else if spec.data(BOUND) == Some("armor") && team.protection > 0 {
                ("minecraft:protection", u32::from(team.protection))
            } else {
                continue;
            };
            if spec
                .enchantments
                .iter()
                .any(|e| e.key.as_str() == key && e.level >= level)
            {
                continue;
            }
            let replacement = api(expected.with_enchantment(key.into(), level))?;
            edits.push(ExchangeSlot {
                slot,
                expected,
                replacement,
            });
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

    pub fn enter_base(
        &mut self,
        server: &Server<'_>,
        owner_team: usize,
        visitor_team: usize,
        visitor: PlayerId,
        defenders: &[PlayerId],
        _tick: u64,
    ) -> Result<(), String> {
        let Some(team) = self.teams.get_mut(&owner_team) else {
            return Ok(());
        };
        if visitor_team == owner_team {
            if team.heal_pool {
                api(server.add_effect(visitor, Effect::new("minecraft:regeneration", 40, 1)))?;
            }
            return Ok(());
        }
        let Some(trap) = team.traps.pop_front() else {
            return Ok(());
        };
        match trap {
            Blind => {
                for kind in ["minecraft:blindness", "minecraft:slowness"] {
                    api(server.add_effect(visitor, Effect::new(kind, 5 * 20, 1)))?;
                }
            }
            Counter => {
                for &defender in defenders {
                    api(server.add_effect(defender, Effect::new("minecraft:speed", 15 * 20, 1)))?;
                }
            }
            Alarm => {
                api(server.remove_effect(visitor, "minecraft:invisibility".into()))?;
            }
            Fatigue => {
                api(
                    server.add_effect(visitor, Effect::new("minecraft:mining_fatigue", 15 * 20, 1))
                )?;
            }
            _ => return Err("Ungültiger Fallentyp".into()),
        }
        let message = format!("{} ausgelöst!", trap.display().0);
        for &defender in defenders {
            api(server.send_message(defender, message.as_str().into()))?;
        }
        Ok(())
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
