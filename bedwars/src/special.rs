mod explosions;
mod visibility;
pub(crate) use visibility::{clear_armor, sync_armor};

use std::collections::{BTreeMap, VecDeque};

use steel_extension_api::{
    BlockState, Hooks, PlayerId, Server, World, block_key, default_block_state,
    events::{EventPriority, Hand, InteractAction},
    items::{ExchangeOutcome, ExchangeSlot, ItemSpec},
    parse_block_state,
    players::Uuid,
    projectiles::{Impact, ProjectileSpec},
};

use crate::{
    GAME, api,
    config::Marker,
    lock,
    round::TICKS_PER_SECOND,
    session::{Session, block},
};

const TAG: &str = "bedwars:special";
const OFFHAND_SLOT: i32 = 40;
const MILK_TICKS: u64 = 30 * TICKS_PER_SECOND;
const FIREBALL_COOLDOWN: u64 = TICKS_PER_SECOND / 2;
const FIREBALL_RADIUS: f32 = 3.0;
const TNT_FUSE: i32 = 45;
const EGG: ProjectileSpec = ProjectileSpec {
    speed: 1.5,
    uncertainty: 1.0,
    gravity: 0.03,
    lifetime: 100,
};
const FIREBALL: ProjectileSpec = ProjectileSpec {
    speed: 1.0,
    uncertainty: 0.0,
    gravity: 0.0,
    lifetime: 200,
};
const BLOCKS_PER_TOWER_TICK: usize = 2;

#[derive(Default)]
pub struct SpecialState {
    hidden_armor: BTreeMap<Uuid, PlayerId>,
    milk: BTreeMap<Uuid, u64>,
    fireballs: BTreeMap<Uuid, u64>,
    blasts: explosions::Blasts,
    eggs: Vec<Egg>,
    placements: Vec<Placement>,
    towers: Vec<Tower>,
}
struct Egg {
    id: i32,
    owner: PlayerId,
    wool: BlockState,
}
struct Placement {
    pos: Marker,
    kind: PlacedSpecial,
}
enum PlacedSpecial {
    Tower { team: usize, yaw: f32 },
    Tnt(PlayerId),
}
struct Tower {
    work: VecDeque<(Marker, BlockState)>,
}

impl SpecialState {
    pub fn milk_active(&self, player: Uuid, tick: u64) -> bool {
        self.milk.get(&player).is_some_and(|&until| tick < until)
    }
    pub fn on_death(&mut self, player: Uuid) {
        self.milk.remove(&player);
    }
}

fn slot(server: &Server<'_>, player: PlayerId, hand: Hand) -> Result<i32, String> {
    match hand {
        Hand::MainHand => api(server.held_slot(player)),
        Hand::OffHand => Ok(OFFHAND_SLOT),
    }
}

fn consume(
    server: &Server<'_>,
    player: PlayerId,
    slot: i32,
    stack: ItemSpec,
) -> Result<(), String> {
    use steel_extension_api::block_behavior::types::ItemStack;
    let expected = api(server.capture_slot(player, slot))?;
    if expected.describe() != stack {
        return Err("The item in your hand changed.".into());
    }
    let replacement = api(expected.with_count(stack.count - 1))?;
    let exchange = ExchangeSlot {
        slot,
        expected,
        replacement,
    };
    let result = api(server.exchange_inventory(
        player,
        api(ItemStack::from_spec(ItemSpec::empty()))?,
        api(ItemStack::from_spec(ItemSpec::empty()))?,
        [exchange].into_iter().collect(),
    ))?;
    if result != ExchangeOutcome::Completed {
        return Err("The item in your hand changed.".into());
    }
    Ok(())
}

pub fn register(hooks: &mut Hooks<'_>) {
    explosions::register(hooks);
    hooks.on_finish_use_with(EventPriority::Highest, true, |event| {
        let stack = event.item();
        if stack.data(TAG) != Some("magic_milk") {
            return;
        }
        let (server, player) = (event.server(), event.player());
        let result = (|| {
            let at = api(server.player_location(player))?;
            let Some(session) = GAME.get().and_then(|g| g.world(at.world.as_str())) else {
                return Ok(());
            };
            event.set_cancelled(true);
            if session.active_team(player).is_none() {
                return Ok(());
            }
            consume(&server, player, slot(&server, player, event.hand())?, stack)?;
            lock(&session.special)
                .milk
                .insert(player.uuid(), server.current_tick() + MILK_TICKS);
            Ok::<_, String>(())
        })();
        if let Err(e) = result {
            steel_extension_api::log::warn(e);
        }
    });

    hooks.on_death(EventPriority::Monitor, |event| {
        if let Some(session) = GAME
            .get()
            .and_then(|g| g.world(event.location().world.as_str()))
        {
            lock(&session.special).on_death(event.player().uuid());
        }
    });
    hooks.on_block_place_with(EventPriority::Monitor, true, |event| {
        let item = event.item();
        let tower = match item.data(TAG) {
            Some("tnt") => false,
            Some("tower") => true,
            _ => return,
        };
        let Some(session) = GAME
            .get()
            .and_then(|g| g.world(event.world().key().as_str()))
        else {
            return;
        };
        let player = event.player();
        let Some(team) = session.active_team(player) else {
            return;
        };
        let pos = event.pos();
        let kind = if tower {
            match api(event.server().player_location(player)) {
                Ok(at) => PlacedSpecial::Tower { team, yaw: at.yaw },
                Err(message) => {
                    steel_extension_api::log::warn(message);
                    return;
                }
            }
        } else {
            PlacedSpecial::Tnt(player)
        };
        lock(&session.special).placements.push(Placement {
            pos: [pos.x, pos.y, pos.z],
            kind,
        });
    });
    hooks.on_interact_with(EventPriority::Highest, true, |event| {
        if !matches!(
            event.action(),
            InteractAction::RightClickAir | InteractAction::RightClickBlock
        ) || !matches!(
            event.item().as_str(),
            "minecraft:fire_charge" | "minecraft:egg"
        ) {
            return;
        }
        let world = event.world();
        let Some(session) = GAME.get().and_then(|g| g.world(world.key().as_str())) else {
            return;
        };
        let (server, player) = (event.server(), event.player());
        let result = (|| {
            let slot = slot(&server, player, event.hand())?;
            let stack = api(server.slot(player, slot))?;
            let is_egg = match stack.data(TAG) {
                Some("fireball") => false,
                Some("bridge_egg") => true,
                _ => return Ok(()),
            };
            event.set_cancelled(true);
            let Some(team) = session.active_team(player) else {
                return Ok(());
            };
            let tick = server.current_tick();
            if !is_egg
                && lock(&session.special)
                    .fireballs
                    .get(&player.uuid())
                    .is_some_and(|&until| tick < until)
            {
                return Ok(());
            }
            let wool = if is_egg {
                Some(team_wool(&session, team)?)
            } else {
                None
            };
            let id = api(world.throw_projectile(
                player,
                ItemSpec::new(stack.item.as_str()),
                if is_egg { EGG } else { FIREBALL },
                on_impact,
                u64::from(!is_egg),
            ))?;
            if let Err(e) = consume(&server, player, slot, stack) {
                api(world.remove_entity(id))?;
                return Err(e);
            }
            let mut state = lock(&session.special);
            if let Some(wool) = wool {
                state.eggs.push(Egg {
                    id,
                    owner: player,
                    wool,
                })
            } else {
                state.blasts.fireball(id, tick);
                state
                    .fireballs
                    .insert(player.uuid(), tick + FIREBALL_COOLDOWN);
            }
            Ok::<_, String>(())
        })();
        if let Err(e) = result {
            steel_extension_api::log::warn(e)
        }
    });
}

extern "C" fn on_impact(_server: Server<'_>, impact: Impact<'_>, fireball: u64) {
    if fireball != 0
        && GAME
            .get()
            .and_then(|g| g.world(impact.world().key().as_str()))
            .is_some()
        && let Err(e) = api(impact.explode(FIREBALL_RADIUS, false))
    {
        steel_extension_api::log::warn(e);
    }
}

fn team_wool(session: &Session, team: usize) -> Result<BlockState, String> {
    api(default_block_state(
        format!("minecraft:{}_wool", session.arena.teams[team].color)
            .as_str()
            .into(),
    ))
}

fn place(
    session: &Session,
    world: &World<'_>,
    pos: Marker,
    state: BlockState,
) -> Result<(), String> {
    if !session.buildable(pos)
        || block_key(api(world.block(block(pos)))?).as_str() != "minecraft:air"
    {
        return Ok(());
    }
    api(world.set_block(block(pos), state))?;
    lock(&session.rules).placed.insert(pos);
    Ok(())
}

fn bridge(
    session: &Session,
    server: &Server<'_>,
    world: &World<'_>,
    egg: &Egg,
) -> Result<bool, String> {
    let Some(pos) = Option::<steel_extension_api::Position>::from(
        world.thrown_position(egg.owner.uuid(), egg.id),
    ) else {
        return Ok(false);
    };
    if !server.is_connected(egg.owner) || session.active_team(egg.owner).is_none() {
        return Ok(false);
    }
    let at = api(server.player_location(egg.owner))?;
    let dx = at.x - pos.x;
    let dy = at.y - pos.y;
    let dz = at.z - pos.z;
    let distance = dx * dx + dy * dy + dz * dz;
    const MAX_BRIDGE_DISTANCE: f64 = 27.0;
    const MAX_DROP: f64 = 9.0;
    const START_DISTANCE: f64 = 4.0;
    if at.world.as_str() != session.world || distance > MAX_BRIDGE_DISTANCE.powi(2) || dy > MAX_DROP
    {
        return Ok(false);
    }
    if distance > START_DISTANCE.powi(2) {
        let (x, y, z) = (
            pos.x.floor() as i32,
            pos.y.floor() as i32 - 2,
            pos.z.floor() as i32,
        );
        for p in [[x, y, z], [x - 1, y, z], [x, y, z - 1]] {
            place(session, world, p, egg.wool)?;
        }
    }
    Ok(true)
}

// A two-block doorway in the north wall, ladder on the south wall, and a crenellated parapet.
fn tower_shape() -> Vec<([i32; 3], bool)> {
    let mut shape = Vec::new();
    for y in 0..5 {
        for [x, z] in [
            [-1, -2],
            [-2, -1],
            [-2, 0],
            [-1, 1],
            [0, 1],
            [1, 1],
            [2, 0],
            [2, -1],
            [1, -2],
        ] {
            shape.push(([x, y, z], false));
        }
        if y >= 3 {
            shape.push(([0, y, -2], false));
        }
        shape.push(([0, y, 0], true));
    }
    for x in -2..=2 {
        for z in -2..=1 {
            shape.push(([x, 5, z], x == 0 && z == 0));
        }
    }
    for x in -3i32..=3 {
        for z in -3i32..=2 {
            let side = x.abs() == 3 && (-2..=1).contains(&z);
            let end = (z == 2 || z == -3) && x.abs() <= 2;
            if !side && !end {
                continue;
            }
            let raised = if side { z == -2 || z == 1 } else { x % 2 == 0 };
            shape.push(([x, 6, z], false));
            if raised {
                shape.push(([x, 5, z], false));
                shape.push(([x, 7, z], false));
            }
        }
    }
    shape
}

impl Tower {
    fn new(pos: Marker, yaw: f32, wool: BlockState) -> Result<Self, String> {
        let rotation = ((yaw.rem_euclid(360.0) + 45.0) / 90.0).floor() as usize % 4;
        let face = ["north", "east", "south", "west"][rotation];
        let ladder = api(parse_block_state(
            format!("minecraft:ladder[facing={face}]").as_str().into(),
        ))?;
        let work = tower_shape()
            .into_iter()
            .map(|([x, y, z], is_ladder)| {
                let (dx, dz) = match rotation {
                    0 => (x, z),
                    1 => (-z, x),
                    2 => (-x, -z),
                    _ => (z, -x),
                };
                (
                    [pos[0] + dx, pos[1] + y, pos[2] + dz],
                    if is_ladder { ladder } else { wool },
                )
            })
            .collect();
        Ok(Self { work })
    }
}

pub fn tick(session: &Session, server: &Server<'_>, tick: u64) -> Result<(), String> {
    let (placements, eggs, mut towers) = {
        let mut state = lock(&session.special);
        if tick.is_multiple_of(TICKS_PER_SECOND) {
            state.blasts.expire_fireballs(tick);
        }
        (
            std::mem::take(&mut state.placements),
            std::mem::take(&mut state.eggs),
            std::mem::take(&mut state.towers),
        )
    };
    if placements.is_empty() && eggs.is_empty() && towers.is_empty() {
        return Ok(());
    }
    server.with_world(&session.world, |world| {
        for action in placements {
            let key = match action.kind {
                PlacedSpecial::Tower { .. } => "minecraft:chest",
                PlacedSpecial::Tnt(_) => "minecraft:tnt",
            };
            let pos = block(action.pos);
            if !session.buildable(action.pos)
                || block_key(api(world.block(pos))?).as_str() != key
                || !lock(&session.rules).placed.contains(&action.pos)
            {
                continue;
            }
            match action.kind {
                PlacedSpecial::Tower { team, yaw } => {
                    towers.push(Tower::new(action.pos, yaw, team_wool(session, team)?)?);
                }
                PlacedSpecial::Tnt(owner) => {
                    if api(server.player_location(owner))
                        .is_ok_and(|at| at.world.as_str() == session.world)
                    {
                        let entity = api(world.spawn_primed_tnt(owner, pos, TNT_FUSE))?;
                        lock(&session.special).blasts.tnt(entity);
                    }
                }
            }
            api(world.set_block(pos, api(default_block_state("minecraft:air".into()))?))?;
            lock(&session.rules).placed.remove(&action.pos);
        }
        let mut flying = Vec::new();
        for egg in eggs {
            if bridge(session, server, &world, &egg)? {
                flying.push(egg);
            }
        }
        for tower in &mut towers {
            for _ in 0..BLOCKS_PER_TOWER_TICK {
                if let Some((pos, state)) = tower.work.pop_front() {
                    place(session, &world, pos, state)?
                }
            }
        }
        towers.retain(|t| !t.work.is_empty());
        let mut state = lock(&session.special);
        state.eggs.extend(flying);
        state.towers.extend(towers);
        Ok::<_, String>(())
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn tower_has_a_climbable_shaft_through_the_roof_and_an_open_door() {
        let shape = tower_shape();
        let wool: BTreeSet<_> = shape
            .iter()
            .filter(|(_, ladder)| !*ladder)
            .map(|(pos, _)| *pos)
            .collect();
        let ladders: BTreeSet<_> = shape
            .iter()
            .filter(|(_, ladder)| *ladder)
            .map(|(pos, _)| *pos)
            .collect();
        assert_eq!(ladders.len() + wool.len(), shape.len());
        assert!(ladders.is_disjoint(&wool));
        for y in 0..=5 {
            assert!(ladders.contains(&[0, y, 0]));
            assert!(wool.contains(&[0, y, 1]));
        }
        assert!(!wool.contains(&[0, 0, -2]));
        assert!(!wool.contains(&[0, 1, -2]));
        assert!(wool.contains(&[0, 3, -2]));
    }
}
