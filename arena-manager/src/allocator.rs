//! Picks the arena and world for a match request. Pure apart from the random arena and slot
//! choice: the caller creates worlds and applies the result.
use std::borrow::{Borrow, BorrowMut};
use std::collections::HashSet;
use std::fmt;
use std::hash::{BuildHasher, RandomState};

use crate::store::{Arena, ArenaStore, Spawn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldReadiness {
    Creating,
    Ready,
    Removing,
    DestroyingDomain,
}

/// What the allocator needs to know about an `ArenaWorld`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldView {
    pub key: String,
    /// World-cloner template the world was cloned from. Arenas with the same effective template
    /// share worlds.
    pub template: String,
    pub readiness: WorldReadiness,
    /// `(game type, arena)` pairs that have a match in this world. Arena names are only unique
    /// within a game type.
    pub busy: HashSet<(String, String)>,
    /// `false` for a world cloned for a `fresh_world` game type: no other match is placed in it
    /// and it is removed once idle.
    pub reusable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allocation {
    /// The arena is already marked busy in `world`.
    Existing { world: String, arena: String },
    /// The caller clones `template` and marks `arena` busy in the new world, which is
    /// `reusable` unless the game type wants a fresh world per match.
    NewWorld {
        arena: String,
        template: String,
        reusable: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    UnknownGameType(String),
    NoArena {
        game_type: String,
        player_count: usize,
    },
    /// Fitting arenas exist, but none has a template.
    NoTemplate(String),
    NoCapacity,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownGameType(name) => write!(f, "unknown game type {name}"),
            Self::NoArena {
                game_type,
                player_count,
            } => write!(
                f,
                "no complete arena for {game_type} with {player_count} players"
            ),
            Self::NoTemplate(game_type) => {
                write!(
                    f,
                    "game type {game_type} has no template; run /arena template"
                )
            }
            Self::NoCapacity => f.write_str("no capacity"),
        }
    }
}

/// A random number from the standard library's randomly keyed hasher. Arena and slot choice
/// are not vanilla-observable, so no seeded generator is needed.
fn random_u64() -> u64 {
    RandomState::new().hash_one(())
}

/// Shuffles `items` (Fisher-Yates).
pub fn shuffle<T>(items: &mut [T]) {
    for last in (1..items.len()).rev() {
        let bound = u64::try_from(last + 1).unwrap_or(u64::MAX);
        let pick = usize::try_from(random_u64() % bound).unwrap_or(last);
        items.swap(last, pick);
    }
}

/// `count` slots of `arena` picked at random, in slot order. Every slot when they are equal.
pub fn pick_spawns(arena: &Arena, count: usize) -> Vec<Spawn> {
    let mut indices: Vec<usize> = (0..arena.spawns.len()).collect();
    shuffle(&mut indices);
    indices.truncate(count);
    indices.sort_unstable();
    indices
        .into_iter()
        .map(|index| arena.spawns[index].clone())
        .collect()
}

/// Reserves a free complete arena with at least `player_count` slots, chosen at random.
///
/// A free arena in a reusable `Ready` world cloned from the arena's effective template is
/// preferred, so one world can hold matches of several game types. A `fresh_world` game type
/// always clones its template. Exclusive matches rotate through exact-size arenas and always
/// clone a world. Every world counts toward `max_worlds`, whatever its state.
pub fn allocate<W: BorrowMut<WorldView>>(
    store: &ArenaStore,
    worlds: &mut [W],
    max_worlds: usize,
    game_type: &str,
    player_count: usize,
    exclusive: bool,
    previous: Option<&str>,
) -> Result<Allocation, Rejection> {
    let entry = store
        .game_type(game_type)
        .ok_or_else(|| Rejection::UnknownGameType(game_type.to_owned()))?;
    let fitting: Vec<&Arena> = entry
        .arenas
        .iter()
        .filter(|arena| {
            arena.is_complete()
                && if exclusive {
                    arena.slot_count() == player_count
                } else {
                    arena.slot_count() >= player_count
                }
        })
        .collect();
    if fitting.is_empty() {
        return Err(Rejection::NoArena {
            game_type: game_type.to_owned(),
            player_count,
        });
    }
    let mut candidates: Vec<(&str, &str)> = fitting
        .iter()
        .filter_map(|arena| Some((arena.name.as_str(), entry.template_of(arena)?)))
        .collect();
    if candidates.is_empty() {
        return Err(Rejection::NoTemplate(game_type.to_owned()));
    }
    if !exclusive {
        shuffle(&mut candidates);
    }
    let reusable = !exclusive && !entry.fresh_world;

    let reusable_worlds = worlds
        .iter_mut()
        .map(BorrowMut::borrow_mut)
        .filter(|world| reusable && world.reusable)
        .filter(|world| world.readiness == WorldReadiness::Ready);
    for world in reusable_worlds {
        let Some(&(arena, _)) = candidates.iter().find(|(arena, template)| {
            world.template == *template
                && !world
                    .busy
                    .contains(&(game_type.to_owned(), (*arena).to_owned()))
        }) else {
            continue;
        };
        world.busy.insert((game_type.to_owned(), arena.to_owned()));
        return Ok(Allocation::Existing {
            world: world.key.clone(),
            arena: arena.to_owned(),
        });
    }

    if worlds.len() < max_worlds {
        let next = if exclusive {
            previous
                .and_then(|name| {
                    candidates
                        .iter()
                        .position(|&(candidate, _)| candidate == name)
                })
                .map_or(0, |last| (last + 1) % candidates.len())
        } else {
            0
        };
        let (arena, template) = candidates[next];
        return Ok(Allocation::NewWorld {
            arena: arena.to_owned(),
            template: template.to_owned(),
            reusable,
        });
    }
    Err(Rejection::NoCapacity)
}

/// Ready worlds without a match: candidates for cleanup.
pub fn idle_worlds<W: Borrow<WorldView>>(worlds: &[W]) -> impl Iterator<Item = &WorldView> {
    worlds
        .iter()
        .map(Borrow::borrow)
        .filter(|world| world.readiness == WorldReadiness::Ready && world.busy.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::GameTypeEntry;

    const GAME: &str = "duel";
    const TEMPLATE: &str = "map";

    fn arena(name: &str, slots: u32) -> Arena {
        Arena {
            name: name.to_owned(),
            template: None,
            spawns: (1..=slots)
                .map(|slot| Spawn {
                    slot,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    yaw: 0.0,
                    pitch: 0.0,
                })
                .collect(),
        }
    }

    fn store(arenas: Vec<Arena>) -> ArenaStore {
        ArenaStore {
            lobby: None,
            game_types: vec![game_type(GAME, arenas)],
        }
    }

    fn game_type(name: &str, arenas: Vec<Arena>) -> GameTypeEntry {
        GameTypeEntry {
            name: name.to_owned(),
            template: Some(TEMPLATE.to_owned()),
            start_countdown_seconds: 0,
            fresh_world: false,
            arenas,
        }
    }

    /// `busy` holds arenas of [`GAME`].
    fn world(key: &str, template: &str, readiness: WorldReadiness, busy: &[&str]) -> WorldView {
        WorldView {
            key: key.to_owned(),
            template: template.to_owned(),
            readiness,
            busy: busy
                .iter()
                .map(|name| (GAME.to_owned(), (*name).to_owned()))
                .collect(),
            reusable: true,
        }
    }

    fn no_worlds() -> Vec<WorldView> {
        Vec::new()
    }

    fn existing(world: &str, arena: &str) -> Allocation {
        Allocation::Existing {
            world: world.to_owned(),
            arena: arena.to_owned(),
        }
    }

    fn new_world(arena: &str) -> Allocation {
        Allocation::NewWorld {
            arena: arena.to_owned(),
            template: TEMPLATE.to_owned(),
            reusable: true,
        }
    }

    #[test]
    fn exclusive_games_rotate_through_all_compatible_arenas() {
        let store = store(vec![arena("a", 2), arena("large", 4), arena("b", 2)]);
        for (previous, next) in [
            (None, "a"),
            (Some("a"), "b"),
            (Some("b"), "a"),
            (Some("deleted"), "a"),
        ] {
            assert_eq!(
                allocate(&store, &mut no_worlds(), 1, GAME, 2, true, previous),
                Ok(Allocation::NewWorld {
                    arena: next.to_owned(),
                    template: TEMPLATE.to_owned(),
                    reusable: false,
                })
            );
        }
    }

    #[test]
    fn free_arena_in_ready_world_is_reused_and_reserved() {
        let store = store(vec![arena("a", 2), arena("b", 2)]);
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Ready, &["a"])];
        let result = allocate(&store, &mut worlds, 1, GAME, 2, false, None);
        assert_eq!(result, Ok(existing("w1", "b")));
        assert!(worlds[0].busy.contains(&(GAME.to_owned(), "b".to_owned())));
    }

    #[test]
    fn cap_counts_worlds_in_every_state() {
        let store = store(vec![arena("a", 2)]);
        assert_eq!(
            allocate(&store, &mut no_worlds(), 1, GAME, 2, false, None),
            Ok(new_world("a"))
        );
        for readiness in [
            WorldReadiness::Creating,
            WorldReadiness::Removing,
            WorldReadiness::DestroyingDomain,
        ] {
            let mut worlds = [world("w1", TEMPLATE, readiness, &[])];
            assert_eq!(
                allocate(&store, &mut worlds, 1, GAME, 2, false, None),
                Err(Rejection::NoCapacity)
            );
        }
    }

    #[test]
    fn last_arena_goes_to_one_request_only() {
        let store = store(vec![arena("a", 2)]);
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Ready, &[])];
        assert_eq!(
            allocate(&store, &mut worlds, 2, GAME, 2, false, None),
            Ok(existing("w1", "a"))
        );
        // Below the cap the second request gets a new world; at the cap it is rejected.
        assert_eq!(
            allocate(&store, &mut worlds, 2, GAME, 2, false, None),
            Ok(new_world("a"))
        );
        assert_eq!(
            allocate(&store, &mut worlds, 1, GAME, 2, false, None),
            Err(Rejection::NoCapacity)
        );
    }

    #[test]
    fn incomplete_arena_is_ignored() {
        let mut gap = arena("gap", 3);
        gap.spawns.remove(1);
        let store = store(vec![arena("one", 1), gap, arena("ok", 2)]);
        assert_eq!(
            allocate(&store, &mut no_worlds(), 1, GAME, 2, false, None),
            Ok(new_world("ok"))
        );
        let only_incomplete = self::store(vec![arena("one", 1)]);
        assert_eq!(
            allocate(&only_incomplete, &mut no_worlds(), 1, GAME, 1, false, None),
            Err(Rejection::NoArena {
                game_type: GAME.to_owned(),
                player_count: 1
            })
        );
    }

    #[test]
    fn slot_count_must_cover_player_count() {
        let store = store(vec![arena("a", 4)]);
        let error = allocate(&store, &mut no_worlds(), 1, GAME, 5, false, None).unwrap_err();
        assert_eq!(
            error,
            Rejection::NoArena {
                game_type: GAME.to_owned(),
                player_count: 5
            }
        );
        assert_eq!(
            error.to_string(),
            "no complete arena for duel with 5 players"
        );
        for players in [2, 4] {
            assert_eq!(
                allocate(&store, &mut no_worlds(), 1, GAME, players, false, None),
                Ok(new_world("a"))
            );
        }
    }

    #[test]
    fn arena_template_wins_over_the_game_type_template() {
        let mut own = arena("own", 2);
        own.template = Some("own_map".to_owned());
        let store = store(vec![own]);
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Ready, &[])];
        assert_eq!(
            allocate(&store, &mut worlds, 2, GAME, 2, false, None),
            Ok(Allocation::NewWorld {
                arena: "own".to_owned(),
                template: "own_map".to_owned(),
                reusable: true,
            })
        );
        let mut worlds = [world("w1", "own_map", WorldReadiness::Ready, &[])];
        assert_eq!(
            allocate(&store, &mut worlds, 1, GAME, 2, false, None),
            Ok(existing("w1", "own"))
        );
    }

    #[test]
    fn fitting_arenas_without_a_template_are_rejected_with_a_cause() {
        let mut store = store(vec![arena("a", 2)]);
        store.game_types[0].template = None;
        let error = allocate(&store, &mut no_worlds(), 1, GAME, 2, false, None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "game type duel has no template; run /arena template"
        );
    }

    #[test]
    fn the_arena_is_picked_at_random() {
        let store = store(vec![arena("a", 2), arena("b", 2)]);
        let picked: Vec<_> = (0..64)
            .map(|_| allocate(&store, &mut no_worlds(), 1, GAME, 2, false, None))
            .collect();
        assert!(picked.contains(&Ok(new_world("a"))) && picked.contains(&Ok(new_world("b"))));
    }

    #[test]
    fn fresh_world_game_type_never_reuses_a_world() {
        let mut store = store(vec![arena("a", 2), arena("b", 2)]);
        store.game_types[0].fresh_world = true;
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Ready, &["a"])];
        let Ok(Allocation::NewWorld { reusable, .. }) =
            allocate(&store, &mut worlds, 2, GAME, 2, false, None)
        else {
            panic!("expected a new world");
        };
        assert!(!reusable);
        assert_eq!(
            allocate(&store, &mut worlds, 1, GAME, 2, false, None),
            Err(Rejection::NoCapacity)
        );
    }

    #[test]
    fn world_that_is_not_reusable_is_skipped() {
        let store = store(vec![arena("a", 2)]);
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Ready, &[])];
        worlds[0].reusable = false;
        assert_eq!(
            allocate(&store, &mut worlds, 1, GAME, 2, false, None),
            Err(Rejection::NoCapacity)
        );
    }

    #[test]
    fn spawns_are_a_random_subset_in_slot_order() {
        let arena = arena("a", 6);
        let mut seen = HashSet::new();
        for _ in 0..64 {
            let slots: Vec<u32> = pick_spawns(&arena, 3).iter().map(|s| s.slot).collect();
            assert_eq!(slots.len(), 3);
            assert!(slots.windows(2).all(|pair| pair[0] < pair[1]), "{slots:?}");
            seen.extend(slots);
        }
        assert_eq!(seen.len(), 6, "every slot is eventually used");
        let all: Vec<u32> = pick_spawns(&arena, 6).iter().map(|s| s.slot).collect();
        assert_eq!(all, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn unknown_game_type_is_rejected() {
        let store = store(vec![arena("a", 2)]);
        let error = allocate(&store, &mut no_worlds(), 1, "ctf", 2, false, None).unwrap_err();
        assert_eq!(error, Rejection::UnknownGameType("ctf".to_owned()));
        assert_eq!(error.to_string(), "unknown game type ctf");
    }

    #[test]
    fn world_of_another_template_is_not_used() {
        let store = store(vec![arena("a", 2)]);
        let mut worlds = [world("w1", "other", WorldReadiness::Ready, &[])];
        assert_eq!(
            allocate(&store, &mut worlds, 2, GAME, 2, false, None),
            Ok(new_world("a"))
        );
        assert!(worlds[0].busy.is_empty());
    }

    #[test]
    fn game_types_sharing_a_template_share_a_world() {
        let mut store = store(vec![arena("a", 2)]);
        store.game_types.push(game_type("ffa", vec![arena("a", 2)]));
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Ready, &["a"])];
        // Same arena name in another game type is a different arena.
        assert_eq!(
            allocate(&store, &mut worlds, 2, "ffa", 2, false, None),
            Ok(existing("w1", "a"))
        );
        // Every duel arena is taken, so duel needs a new world while ffa already holds its own.
        assert_eq!(
            allocate(&store, &mut worlds, 2, GAME, 2, false, None),
            Ok(new_world("a"))
        );
    }

    #[test]
    fn creating_world_is_not_reused() {
        let store = store(vec![arena("a", 2)]);
        let mut worlds = [world("w1", TEMPLATE, WorldReadiness::Creating, &[])];
        assert_eq!(
            allocate(&store, &mut worlds, 2, GAME, 2, false, None),
            Ok(new_world("a"))
        );
    }

    #[test]
    fn idle_worlds_are_ready_and_empty() {
        let worlds = [
            world("idle", TEMPLATE, WorldReadiness::Ready, &[]),
            world("busy", TEMPLATE, WorldReadiness::Ready, &["a"]),
            world("creating", TEMPLATE, WorldReadiness::Creating, &[]),
        ];
        let keys: Vec<&str> = idle_worlds(&worlds)
            .map(|world| world.key.as_str())
            .collect();
        assert_eq!(keys, ["idle"]);
    }
}
