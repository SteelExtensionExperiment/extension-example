use std::collections::BTreeMap;

use steel_extension_api::{Position, Server, World, items::ItemSpec, players::Uuid};

use crate::{
    config::{Arena, Marker},
    round::TICKS_PER_SECOND,
};

// Generator tier countdowns restart on each upgrade of the same resource.
const DIAMOND_II: u64 = 360;
const EMERALD_II: u64 = 720;
const DIAMOND_III: u64 = DIAMOND_II + 1080;
const EMERALD_III: u64 = EMERALD_II + 1440;
const BEDS_GONE: u64 = EMERALD_III + 360;
const SUDDEN_DEATH: u64 = BEDS_GONE + 600;
const MATCH_END: u64 = SUDDEN_DEATH + 120;
const EVENTS: [(u64, &str); 7] = [
    (DIAMOND_II, "Diamond II"),
    (EMERALD_II, "Emerald II"),
    (DIAMOND_III, "Diamond III"),
    (EMERALD_III, "Emerald III"),
    (BEDS_GONE, "Bed Destruction"),
    (SUDDEN_DEATH, "Sudden Death"),
    (MATCH_END, "Game Over"),
];
const ITEM_QUERY_RADIUS: f64 = 3.0;
const FORGE_SPLIT_RADIUS: f64 = 1.0;
const BORDER_MARGIN_BLOCKS: f64 = 16.0;
const FINAL_DIAMETER_BLOCKS: f64 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Resource {
    Iron,
    Gold,
    Diamond,
    Emerald,
}

impl Resource {
    fn item(self) -> &'static str {
        match self {
            Self::Iron => "minecraft:iron_ingot",
            Self::Gold => "minecraft:gold_ingot",
            Self::Diamond => "minecraft:diamond",
            Self::Emerald => "minecraft:emerald",
        }
    }
}

#[derive(Clone, Copy)]
struct Rate {
    delay_seconds: u64,
    amount: u32,
    cap: u32,
}

impl Rate {
    const fn new(delay_seconds: u64, amount: u32, cap: u32) -> Self {
        Self {
            delay_seconds,
            amount,
            cap,
        }
    }
    // The generator checks for zero before decreasing its one-second countdown.
    fn next(self, second: u64) -> u64 {
        second + self.delay_seconds + 1
    }
}

const IRON: [Rate; 5] = [
    Rate::new(2, 2, 32),
    Rate::new(2, 2, 41),
    Rate::new(1, 2, 48),
    Rate::new(1, 2, 64),
    Rate::new(1, 4, 120),
];
const GOLD: [Rate; 5] = [
    Rate::new(6, 2, 7),
    Rate::new(3, 1, 14),
    Rate::new(3, 2, 21),
    Rate::new(3, 2, 29),
    Rate::new(2, 4, 80),
];
const FORGE_EMERALDS: [Rate; 2] = [Rate::new(10, 1, 10), Rate::new(10, 2, 20)];
const DIAMONDS: [Rate; 3] = [
    Rate::new(30, 1, 4),
    Rate::new(20, 1, 6),
    Rate::new(15, 1, 8),
];
const EMERALDS: [Rate; 3] = [
    Rate::new(70, 1, 4),
    Rate::new(50, 1, 6),
    Rate::new(30, 1, 8),
];

#[derive(Default)]
pub struct PhaseEvents {
    pub beds_gone: bool,
    pub time_up: bool,
}

pub struct Economy {
    team_size: usize,
    start: u64,
    last_second: Option<u64>,
    due: BTreeMap<(Marker, Resource), u64>,
}

macro_rules! api {
    ($result:expr) => {
        $result.match_owned(Ok, |e| Err(e.to_string()))
    };
}

fn center([x, y, z]: Marker) -> Position {
    Position {
        x: f64::from(x) + 0.5,
        y: f64::from(y),
        z: f64::from(z) + 0.5,
    }
}

impl Economy {
    pub fn new(start: u64, team_size: usize) -> Self {
        Self {
            team_size,
            start,
            last_second: None,
            due: BTreeMap::new(),
        }
    }

    /// Next phase and seconds remaining on this match's clock.
    pub fn next_event(&self, tick: u64) -> Option<(&'static str, u64)> {
        let second = tick.saturating_sub(self.start) / TICKS_PER_SECOND;
        let &(deadline, name) = EVENTS.iter().find(|(deadline, _)| *deadline > second)?;
        Some((name, deadline - second))
    }

    pub fn tick(
        &mut self,
        world: &World<'_>,
        arena: &Arena,
        tick: u64,
        forge_levels: &[usize],
        server: &Server<'_>,
        active: &[Uuid],
    ) -> Result<PhaseEvents, String> {
        let second = tick.saturating_sub(self.start) / TICKS_PER_SECOND;
        let previous = self.last_second.replace(second);
        if previous == Some(second) {
            return Ok(PhaseEvents::default());
        }
        let crossed = |deadline| previous.is_none_or(|last| last < deadline) && second >= deadline;
        if crossed(SUDDEN_DEATH) && second < MATCH_END {
            let center = center(arena.spectator);
            let range = arena
                .teams
                .iter()
                .flat_map(|base| {
                    [
                        base.spawn,
                        base.forge,
                        base.shop,
                        base.upgrades,
                        base.bed[0],
                        base.bed[1],
                    ]
                })
                .chain(arena.diamonds.iter().chain(&arena.emeralds).copied())
                .map(|point| {
                    let p = self::center(point);
                    (p.x - center.x).abs().max((p.z - center.z).abs())
                })
                .fold(0.0, f64::max);
            let diameter = 2.0 * (range + BORDER_MARGIN_BLOCKS);
            api!(world.set_border_center(center.x, center.z))?;
            api!(world.set_border_size(diameter))?;
            let ticks = ((MATCH_END - second) * TICKS_PER_SECOND).cast_signed();
            api!(world.lerp_border_size(diameter, FINAL_DIAMETER_BLOCKS, ticks))?;
        }
        let events = PhaseEvents {
            beds_gone: crossed(BEDS_GONE),
            time_up: second >= MATCH_END,
        };
        if events.time_up {
            return Ok(events);
        }
        if forge_levels.len() != arena.teams.len() {
            return Err("The number of forges must match the number of teams.".into());
        }
        let drop = DropContext {
            world,
            server,
            active,
            second,
        };
        for (base, &level) in arena.teams.iter().zip(forge_levels) {
            let iron = IRON.get(level).ok_or("Invalid forge tier")?;
            self.produce(&drop, base.forge, Resource::Iron, *iron, self.team_size > 1)?;
            self.produce(
                &drop,
                base.forge,
                Resource::Gold,
                GOLD[level],
                self.team_size > 1,
            )?;
            if let Some(rate) = level.checked_sub(3).and_then(|i| FORGE_EMERALDS.get(i)) {
                self.produce(
                    &drop,
                    base.forge,
                    Resource::Emerald,
                    *rate,
                    self.team_size > 1,
                )?;
            }
        }
        for (&resource, sites, rates, thresholds) in [
            (
                &Resource::Diamond,
                &arena.diamonds,
                &DIAMONDS,
                [DIAMOND_II, DIAMOND_III],
            ),
            (
                &Resource::Emerald,
                &arena.emeralds,
                &EMERALDS,
                [EMERALD_II, EMERALD_III],
            ),
        ] {
            let tier = thresholds
                .iter()
                .filter(|deadline| second >= **deadline)
                .count();
            for &site in sites {
                self.produce(&drop, site, resource, rates[tier], false)?;
            }
        }
        Ok(events)
    }

    fn produce(
        &mut self,
        ctx: &DropContext<'_, '_, '_>,
        site: Marker,
        resource: Resource,
        rate: Rate,
        split: bool,
    ) -> Result<(), String> {
        let deadline = self
            .due
            .entry((site, resource))
            .or_insert_with(|| rate.next(ctx.second));
        if ctx.second < *deadline {
            return Ok(());
        }
        *deadline = rate.next(ctx.second);
        let pos = center(site);
        let key = resource.item();
        let existing = api!(
            ctx.world
                .count_dropped_items(pos, ITEM_QUERY_RADIUS, key.into())
        )?;
        if existing >= rate.cap {
            return Ok(());
        }
        let amount = rate.amount.min(rate.cap - existing).cast_signed();
        if split {
            let nearby = api!(ctx.world.entities_near(pos, FORGE_SPLIT_RADIUS))?;
            let players: Vec<_> = nearby
                .iter()
                .filter_map(|entity| entity.player.as_ref().copied())
                .filter(|player| ctx.active.contains(&player.uuid()))
                .collect();
            if players.len() > 1 {
                let mut delivered = false;
                for player in players {
                    match api!(ctx.server.give_item(player, key.into(), amount, "".into())) {
                        Ok(_) => delivered = true,
                        Err(error) => steel_extension_api::log::warn(format!(
                            "Could not give forge resources to {}: {error}",
                            player.uuid()
                        )),
                    }
                }
                if delivered {
                    return Ok(());
                }
            }
        }
        api!(ctx.world.drop_item_with_velocity(
            pos,
            ItemSpec::new(key).count(amount),
            Position::default(),
        ))?;
        Ok(())
    }
}

struct DropContext<'a, 'world, 'server> {
    world: &'a World<'world>,
    server: &'a Server<'server>,
    active: &'a [Uuid],
    second: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countdown_uses_the_round_clock_and_restarts_at_each_transition() {
        let start = 100_000;
        let economy = Economy::new(start, 1);
        assert_eq!(economy.next_event(start), Some(("Diamond II", 360)));
        assert_eq!(
            economy.next_event(start + DIAMOND_II * TICKS_PER_SECOND),
            Some(("Emerald II", 360))
        );
        assert_eq!(
            economy.next_event(start + EMERALD_III * TICKS_PER_SECOND),
            Some(("Bed Destruction", 360))
        );
        assert_eq!(
            economy.next_event(start + SUDDEN_DEATH * TICKS_PER_SECOND),
            Some(("Game Over", 120))
        );
        assert_eq!(
            economy.next_event(start + MATCH_END * TICKS_PER_SECOND),
            None
        );
    }
}
