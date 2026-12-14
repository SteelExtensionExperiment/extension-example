//! `/hg chests find`: walks a box over several ticks and collects loot containers.
use std::fmt::Write as _;

use steel_extension_api::BlockPos;

/// Blocks that hold a vanilla loot table and that the setup commands handle.
pub const CONTAINER_BLOCKS: [&str; 3] = [
    "minecraft:chest",
    "minecraft:trapped_chest",
    "minecraft:barrel",
];

/// Every position in an inclusive box, x fastest, then z, then y.
#[derive(Debug, Clone)]
pub struct BoxPositions {
    min: BlockPos,
    max: BlockPos,
    next: Option<BlockPos>,
}

impl BoxPositions {
    /// The box spanned by two corners in any order.
    pub fn new(a: BlockPos, b: BlockPos) -> Self {
        let min = BlockPos {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            z: a.z.min(b.z),
        };
        let max = BlockPos {
            x: a.x.max(b.x),
            y: a.y.max(b.y),
            z: a.z.max(b.z),
        };
        Self {
            min,
            max,
            next: Some(min),
        }
    }

    /// Number of blocks in the box.
    pub fn volume(&self) -> u64 {
        let side = |min: i32, max: i32| max.abs_diff(min) + 1;
        u64::from(side(self.min.x, self.max.x))
            * u64::from(side(self.min.y, self.max.y))
            * u64::from(side(self.min.z, self.max.z))
    }
}

impl Iterator for BoxPositions {
    type Item = BlockPos;

    fn next(&mut self) -> Option<BlockPos> {
        let current = self.next?;
        let mut next = current;
        self.next = if current.x < self.max.x {
            next.x += 1;
            Some(next)
        } else if current.z < self.max.z {
            next.x = self.min.x;
            next.z += 1;
            Some(next)
        } else if current.y < self.max.y {
            next.x = self.min.x;
            next.z = self.min.z;
            next.y += 1;
            Some(next)
        } else {
            None
        };
        Some(current)
    }
}

/// A running scan of one world.
#[derive(Debug, Clone)]
pub struct ChestScan {
    world: String,
    positions: BoxPositions,
    found: Vec<(BlockPos, &'static str)>,
}

impl ChestScan {
    pub const fn new(world: String, positions: BoxPositions) -> Self {
        Self {
            world,
            positions,
            found: Vec::new(),
        }
    }

    /// Reads up to `budget` blocks through `block_key(world, pos)`; `Ok(true)` once the box is done.
    /// A read error (for example an unloaded chunk) stops the scan.
    pub fn step(
        &mut self,
        budget: usize,
        mut block_key: impl FnMut(&str, BlockPos) -> Result<String, String>,
    ) -> Result<bool, String> {
        for pos in self.positions.by_ref().take(budget) {
            let key = block_key(&self.world, pos)
                .map_err(|error| format!("cannot read {} {} {}: {error}", pos.x, pos.y, pos.z))?;
            if let Some(kind) = CONTAINER_BLOCKS.iter().find(|kind| **kind == key) {
                self.found.push((pos, kind));
            }
        }
        Ok(self.positions.next.is_none())
    }

    /// One line per container, then the count.
    pub fn report(&self) -> String {
        let mut text = String::new();
        for (pos, kind) in &self.found {
            let _ = writeln!(text, "{} {} {}: {kind}", pos.x, pos.y, pos.z);
        }
        let _ = write!(text, "{} containers in {}", self.found.len(), self.world);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn pos(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos { x, y, z }
    }

    #[test]
    fn box_visits_every_position_once_with_corners_in_any_order() {
        let positions: Vec<_> = BoxPositions::new(pos(1, 5, -1), pos(0, 4, 0)).collect();
        assert_eq!(positions.len(), 8);
        assert_eq!(positions.first(), Some(&pos(0, 4, -1)));
        assert_eq!(positions.last(), Some(&pos(1, 5, 0)));
        let mut unique = positions.clone();
        unique.sort_by_key(|p| (p.x, p.y, p.z));
        unique.dedup();
        assert_eq!(unique.len(), positions.len());
        assert_eq!(BoxPositions::new(pos(1, 5, -1), pos(0, 4, 0)).volume(), 8);
    }

    #[test]
    fn scan_split_across_ticks_reads_each_block_once() -> Result<(), String> {
        let chest = pos(2, 0, 1);
        let barrel = pos(0, 1, 0);
        let mut scan = ChestScan::new(
            "lobby:map".into(),
            BoxPositions::new(pos(0, 0, 0), pos(2, 1, 1)),
        );
        let mut reads = Vec::new();
        let mut ticks = 0;
        loop {
            ticks += 1;
            let done = scan.step(5, |_, p| {
                reads.push(p);
                Ok(match p {
                    p if p == chest => "minecraft:chest",
                    p if p == barrel => "minecraft:barrel",
                    _ => "minecraft:stone",
                }
                .to_owned())
            })?;
            if done {
                break;
            }
        }
        // 12 blocks at 5 per tick.
        assert_eq!(ticks, 3);
        assert_eq!(reads.len(), 12);
        assert_eq!(
            scan.report(),
            "2 0 1: minecraft:chest\n0 1 0: minecraft:barrel\n2 containers in lobby:map"
        );
        Ok(())
    }

    #[test]
    fn read_error_stops_the_scan_with_the_position() {
        let mut scan = ChestScan::new("w".into(), BoxPositions::new(pos(0, 0, 0), pos(3, 0, 0)));
        let result = scan.step(10, |_, p| {
            if p.x == 2 {
                Err("chunk not loaded".into())
            } else {
                Ok("minecraft:air".into())
            }
        });
        assert_eq!(result, Err("cannot read 2 0 0: chunk not loaded".into()));
    }
}
