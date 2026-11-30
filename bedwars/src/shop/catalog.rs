use serde::{Deserialize, Serialize};
use steel_extension_api::{effects::Effect, items::ItemSpec};

use super::upgrades::{Gear, Team};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Product {
    Wool,
    Clay,
    Glass,
    EndStone,
    Ladder,
    Wood,
    Obsidian,
    StoneSword,
    IronSword,
    DiamondSword,
    Stick,
    ChainArmor,
    IronArmor,
    DiamondArmor,
    Shears,
    Pickaxe,
    Axe,
    Arrows,
    Bow,
    PowerBow,
    PunchBow,
    Speed,
    Jump,
    Invisibility,
    Apple,
    Fireball,
    Tnt,
    Pearl,
    Water,
    BridgeEgg,
    MagicMilk,
    Sponge,
    Tower,
}
use Product::*;

pub(super) const CATEGORIES: &[(&str, &str, &[Product])] = &[
    (
        "Blöcke",
        "red_wool",
        &[Wool, Clay, Glass, EndStone, Ladder, Wood, Obsidian],
    ),
    (
        "Nahkampf",
        "stone_sword",
        &[StoneSword, IronSword, DiamondSword, Stick],
    ),
    (
        "Rüstung",
        "iron_boots",
        &[ChainArmor, IronArmor, DiamondArmor],
    ),
    ("Werkzeuge", "wooden_pickaxe", &[Shears, Pickaxe, Axe]),
    ("Fernkampf", "bow", &[Arrows, Bow, PowerBow, PunchBow]),
    ("Tränke", "potion", &[Speed, Jump, Invisibility]),
    (
        "Ausrüstung",
        "tnt",
        &[
            Apple, Fireball, Tnt, Pearl, Water, BridgeEgg, MagicMilk, Sponge, Tower,
        ],
    ),
];
pub(super) const DEFAULT_QUICK: &[Product] = &[
    Wool, StoneSword, ChainArmor, Bow, Speed, Tnt, Wood, IronSword, IronArmor, Shears, Arrows,
    Jump, Water,
];
pub(super) const BOUND: &str = "bedwars:bound";
const SPECIAL: &str = "bedwars:special";

pub(super) fn item(key: &str) -> ItemSpec {
    ItemSpec::new(&format!("minecraft:{key}"))
}

pub(super) struct Offer {
    pub name: &'static str,
    pub cost: ItemSpec,
    pub item: ItemSpec,
    pub potion: Option<Effect>,
    pub available: bool,
}

impl Product {
    pub fn armor(self) -> Option<u8> {
        match self {
            ChainArmor => Some(1),
            IronArmor => Some(2),
            DiamondArmor => Some(3),
            _ => None,
        }
    }

    pub fn tool(self) -> Option<&'static str> {
        match self {
            Pickaxe => Some("pickaxe"),
            Axe => Some("axe"),
            Shears => Some("shears"),
            _ => None,
        }
    }

    pub fn is_sword(self) -> bool {
        matches!(self, StoneSword | IronSword | DiamondSword)
    }

    pub fn offer(self, gear: &Gear, team: &Team, color: &str) -> Offer {
        const IRON: &str = "iron_ingot";
        const GOLD: &str = "gold_ingot";
        const EMERALD: &str = "emerald";
        let (name, currency, price, count, icon) = match self {
            Wool => ("Teamwolle", IRON, 4, 16, item(&format!("{color}_wool"))),
            Clay => (
                "Terrakotta",
                IRON,
                12,
                16,
                item(&format!("{color}_terracotta")),
            ),
            Glass => (
                "Explosionsfestes Glas",
                IRON,
                12,
                4,
                ItemSpec::new(&crate::glass::key(color)),
            ),
            EndStone => ("Endstein", IRON, 24, 16, item("end_stone")),
            Ladder => ("Leitern", IRON, 4, 16, item("ladder")),
            Wood => ("Eichenholz", GOLD, 4, 16, item("oak_wood")),
            Obsidian => ("Obsidian", EMERALD, 4, 4, item("obsidian")),
            StoneSword => ("Steinschwert", IRON, 10, 1, item("stone_sword")),
            IronSword => ("Eisenschwert", GOLD, 7, 1, item("iron_sword")),
            DiamondSword => ("Diamantschwert", EMERALD, 4, 1, item("diamond_sword")),
            Stick => (
                "Rückstoßstock",
                GOLD,
                10,
                1,
                item("stick").enchant("minecraft:knockback", 1),
            ),
            ChainArmor => ("Kettenrüstung", IRON, 40, 1, item("chainmail_boots")),
            IronArmor => ("Eisenrüstung", GOLD, 12, 1, item("iron_boots")),
            DiamondArmor => ("Diamantrüstung", EMERALD, 6, 1, item("diamond_boots")),
            Shears => (
                "Schere",
                IRON,
                20,
                1,
                item("shears").with_data(BOUND, "shears").unbreakable(true),
            ),
            Pickaxe | Axe => {
                let (name, tool, level) = if self == Pickaxe {
                    ("Spitzhacke", "pickaxe", gear.pickaxe)
                } else {
                    ("Axt", "axe", gear.axe)
                };
                let next = (level + 1).min(4);
                let (currency, price) = match next {
                    1 | 2 => (IRON, 10),
                    3 => (GOLD, 3),
                    _ => (GOLD, 6),
                };
                (
                    name,
                    currency,
                    price,
                    1,
                    tool_item(tool, next, team.sharpness),
                )
            }
            Arrows => ("Pfeile", GOLD, 2, 8, item("arrow")),
            Bow => ("Bogen", GOLD, 12, 1, item("bow")),
            PowerBow => (
                "Stärkebogen",
                GOLD,
                24,
                1,
                item("bow").enchant("minecraft:power", 1),
            ),
            PunchBow => (
                "Schlagbogen",
                EMERALD,
                6,
                1,
                item("bow")
                    .enchant("minecraft:power", 1)
                    .enchant("minecraft:punch", 1),
            ),
            Speed => ("Schnelligkeit II", EMERALD, 1, 1, item("potion")),
            Jump => ("Sprungkraft V", EMERALD, 1, 1, item("potion")),
            Invisibility => ("Unsichtbarkeit", EMERALD, 2, 1, item("potion")),
            Apple => ("Goldener Apfel", GOLD, 3, 1, item("golden_apple")),
            Fireball => (
                "Feuerball",
                IRON,
                40,
                1,
                item("fire_charge").with_data(SPECIAL, "fireball"),
            ),
            Tnt => ("TNT", GOLD, 4, 1, item("tnt").with_data(SPECIAL, "tnt")),
            Pearl => ("Enderperle", EMERALD, 4, 1, item("ender_pearl")),
            Water => ("Wassereimer", GOLD, 4, 1, item("water_bucket")),
            BridgeEgg => (
                "Brückenei",
                EMERALD,
                3,
                1,
                item("egg").with_data(SPECIAL, "bridge_egg"),
            ),
            MagicMilk => (
                "Magische Milch",
                GOLD,
                4,
                1,
                item("milk_bucket").with_data(SPECIAL, "magic_milk"),
            ),
            Sponge => ("Schwamm", GOLD, 3, 1, item("sponge")),
            Tower => (
                "Verteidigungsturm",
                IRON,
                24,
                1,
                item("chest").with_data(SPECIAL, "tower"),
            ),
        };
        let potion = match self {
            Speed => Some(Effect::new("minecraft:speed", 45 * 20, 1)),
            Jump => Some(Effect::new("minecraft:jump_boost", 45 * 20, 4)),
            Invisibility => Some(Effect::new("minecraft:invisibility", 30 * 20, 0)),
            _ => None,
        };
        let mut reward = icon.count(count);
        if self.is_sword() && team.sharpness {
            reward = reward.enchant("minecraft:sharpness", 1);
        }
        if potion.is_some() || reward.data(SPECIAL).is_some() {
            reward = reward.name(name);
        }
        let available = match self {
            Pickaxe => gear.pickaxe < 4,
            Axe => gear.axe < 4,
            Shears => !gear.shears,
            _ => self.armor().is_none_or(|level| level > gear.armor),
        };
        Offer {
            name,
            cost: item(currency).count(price),
            item: reward,
            potion,
            available,
        }
    }
}

pub(super) fn tool_item(tool: &str, level: u8, sharpness: bool) -> ItemSpec {
    let (material, efficiency) = match level {
        1 => ("wooden", u32::from(tool == "axe")),
        2 => ("iron", if tool == "axe" { 1 } else { 2 }),
        3 => ("golden", if tool == "axe" { 2 } else { 3 }),
        _ => ("diamond", 3),
    };
    let mut stack = item(&format!("{material}_{tool}"))
        .unbreakable(true)
        .with_data(BOUND, tool);
    if efficiency > 0 {
        stack = stack.enchant("minecraft:efficiency", efficiency);
    }
    if tool == "pickaxe" && level == 3 {
        stack = stack.enchant("minecraft:sharpness", 2);
    } else if tool == "axe" && sharpness {
        stack = stack.enchant("minecraft:sharpness", 1);
    }
    stack
}
