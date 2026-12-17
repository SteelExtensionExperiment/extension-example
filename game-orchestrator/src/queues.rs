//! One queue per game type, with the rule that a player is in at most one queue, and the fill
//! wait of each queue that has reached its minimum but not its maximum.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    hash::Hash,
};

/// What `join` did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Joined {
    /// Queued at the 1-based `position`; `moved_from` is the queue the player left, if any.
    Queued {
        position: usize,
        moved_from: Option<String>,
    },
    /// Already in this queue; nothing changed.
    AlreadyQueued,
}

/// Players taken from the front of one queue for one match request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Formed<P> {
    pub game_type: String,
    pub players: Vec<P>,
}

/// Match size of one game type. Exact mode is `min == max`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Size {
    pub min: usize,
    pub max: usize,
    /// Ticks between reaching `min` and the start with fewer than `max` players.
    pub wait_ticks: u64,
}

/// What one [`Queues::form`] did to one queue.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step<P> {
    Formed(Formed<P>),
    /// The queue reached its minimum; the wait runs from this tick.
    WaitStarted(String),
    /// The queue fell below its minimum during the wait.
    WaitCancelled(String),
}

/// The maps live in one struct so they cannot disagree.
#[derive(Debug)]
pub(crate) struct Queues<P> {
    /// Name order makes formation order deterministic.
    by_game_type: BTreeMap<String, VecDeque<P>>,
    of_player: HashMap<P, String>,
    /// Tick at which each running fill wait started. A wait exists only for a non-empty queue.
    wait_started: HashMap<String, u64>,
}

impl<P> Default for Queues<P> {
    fn default() -> Self {
        Self {
            by_game_type: BTreeMap::new(),
            of_player: HashMap::new(),
            wait_started: HashMap::new(),
        }
    }
}

impl<P: Copy + Eq + Hash> Queues<P> {
    pub(crate) fn join(&mut self, player: P, game_type: &str) -> Joined {
        if self
            .of_player
            .get(&player)
            .is_some_and(|current| current == game_type)
        {
            return Joined::AlreadyQueued;
        }
        let moved_from = self.leave(player);
        let queue = self.by_game_type.entry(game_type.to_owned()).or_default();
        queue.push_back(player);
        self.of_player.insert(player, game_type.to_owned());
        Joined::Queued {
            position: queue.len(),
            moved_from,
        }
    }

    /// Removes the player from their queue (leave, quit), returning its game type.
    pub(crate) fn leave(&mut self, player: P) -> Option<String> {
        let game_type = self.of_player.remove(&player)?;
        if let Some(queue) = self.by_game_type.get_mut(&game_type) {
            queue.retain(|queued| *queued != player);
            if queue.is_empty() {
                self.by_game_type.remove(&game_type);
                self.wait_started.remove(&game_type);
            }
        }
        Some(game_type)
    }

    /// Puts `players` back at the front of the queue in their original order. A player already
    /// queued elsewhere is moved, so the one-queue rule holds.
    pub(crate) fn push_front(&mut self, game_type: &str, players: &[P]) {
        for player in players {
            self.leave(*player);
        }
        let queue = self.by_game_type.entry(game_type.to_owned()).or_default();
        for player in players.iter().rev() {
            queue.push_front(*player);
            self.of_player.insert(*player, game_type.to_owned());
        }
    }

    pub(crate) fn position(&self, player: P) -> Option<(&str, usize)> {
        let game_type = self.of_player.get(&player)?;
        let index = self
            .by_game_type
            .get(game_type)?
            .iter()
            .position(|queued| *queued == player)?;
        Some((game_type, index + 1))
    }

    pub(crate) fn queue(&self, game_type: &str) -> impl Iterator<Item = P> + '_ {
        self.by_game_type
            .get(game_type)
            .into_iter()
            .flatten()
            .copied()
    }

    /// Tick at which the game type's fill wait started, if one runs.
    pub(crate) fn wait_started(&self, game_type: &str) -> Option<u64> {
        self.wait_started.get(game_type).copied()
    }

    /// Every running fill wait with its start tick.
    pub(crate) fn waits(&self) -> impl Iterator<Item = (&str, u64)> + '_ {
        self.wait_started
            .iter()
            .map(|(game_type, started)| (game_type.as_str(), *started))
    }

    /// Empties one queue, returning its players in order.
    pub(crate) fn clear_game_type(&mut self, game_type: &str) -> Vec<P> {
        self.wait_started.remove(game_type);
        let Some(queue) = self.by_game_type.remove(game_type) else {
            return Vec::new();
        };
        for player in &queue {
            self.of_player.remove(player);
        }
        queue.into()
    }

    /// Empties every queue, returning all players.
    pub(crate) fn clear_all(&mut self) -> Vec<P> {
        self.of_player.clear();
        self.wait_started.clear();
        std::mem::take(&mut self.by_game_type)
            .into_values()
            .flatten()
            .collect()
    }

    /// Applies the size rules at tick `now` to every queue, in game type name order:
    /// while a queue holds `max` players they form a match and its wait ends; a queue at `min`
    /// starts a wait, one below `min` cancels it, and a wait that ran `wait_ticks` forms a match
    /// with the oldest `min(len, max)` players. `size_of` gives `None` for an unknown game type,
    /// which leaves its queue alone.
    pub(crate) fn form(
        &mut self,
        now: u64,
        size_of: impl Fn(&str) -> Option<Size>,
    ) -> Vec<Step<P>> {
        let mut steps = Vec::new();
        for (game_type, queue) in &mut self.by_game_type {
            let Some(size) = size_of(game_type).filter(|size| size.max > 0) else {
                continue;
            };
            let mut take = |queue: &mut VecDeque<P>, count: usize| {
                let players: Vec<P> = queue.drain(..count).collect();
                for player in &players {
                    self.of_player.remove(player);
                }
                steps.push(Step::Formed(Formed {
                    game_type: game_type.clone(),
                    players,
                }));
            };
            while queue.len() >= size.max {
                take(queue, size.max);
                self.wait_started.remove(game_type);
            }
            let reached = !queue.is_empty() && queue.len() >= size.min;
            match self.wait_started.get(game_type).copied() {
                Some(started) if reached && now.saturating_sub(started) >= size.wait_ticks => {
                    take(queue, queue.len().min(size.max));
                    self.wait_started.remove(game_type);
                }
                Some(_) if reached => {}
                Some(_) => {
                    self.wait_started.remove(game_type);
                    steps.push(Step::WaitCancelled(game_type.clone()));
                }
                None if reached => {
                    self.wait_started.insert(game_type.clone(), now);
                    steps.push(Step::WaitStarted(game_type.clone()));
                }
                None => {}
            }
        }
        self.by_game_type.retain(|_, queue| !queue.is_empty());
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: u64 = 100;

    fn needs(n: usize) -> impl Fn(&str) -> Option<Size> {
        range(n, n)
    }

    fn range(min: usize, max: usize) -> impl Fn(&str) -> Option<Size> {
        move |_| {
            Some(Size {
                min,
                max,
                wait_ticks: WAIT,
            })
        }
    }

    fn formed(steps: Vec<Step<u8>>) -> Vec<Formed<u8>> {
        steps
            .into_iter()
            .filter_map(|step| match step {
                Step::Formed(formed) => Some(formed),
                _ => None,
            })
            .collect()
    }

    fn queued(players: impl IntoIterator<Item = u8>) -> Queues<u8> {
        let mut queues = Queues::default();
        for player in players {
            queues.join(player, "a");
        }
        queues
    }

    #[test]
    fn join_moves_between_queues_and_never_duplicates() {
        let mut queues = Queues::default();
        assert_eq!(
            queues.join(1, "a"),
            Joined::Queued {
                position: 1,
                moved_from: None
            }
        );
        assert_eq!(queues.join(1, "a"), Joined::AlreadyQueued);
        assert_eq!(
            queues.join(1, "b"),
            Joined::Queued {
                position: 1,
                moved_from: Some("a".into())
            }
        );
        assert_eq!(queues.queue("a").count(), 0);
        assert_eq!(queues.position(1), Some(("b", 1)));
    }

    #[test]
    fn formation_takes_first_n_and_keeps_the_rest_in_order() {
        let mut queues = Queues::default();
        for player in 1..=5 {
            queues.join(player, "a");
        }
        let formed = formed(queues.form(0, needs(2)));
        assert_eq!(
            formed,
            vec![
                Formed {
                    game_type: "a".into(),
                    players: vec![1, 2]
                },
                Formed {
                    game_type: "a".into(),
                    players: vec![3, 4]
                },
            ]
        );
        assert_eq!(queues.queue("a").collect::<Vec<_>>(), vec![5]);
        assert_eq!(queues.position(1), None);
    }

    #[test]
    fn two_game_types_complete_in_name_order() {
        let mut queues = Queues::default();
        queues.join(1, "b");
        queues.join(2, "a");
        queues.join(3, "b");
        queues.join(4, "a");
        let order: Vec<_> = formed(queues.form(0, needs(2)))
            .into_iter()
            .map(|formed| formed.game_type)
            .collect();
        assert_eq!(order, ["a", "b"]);
    }

    #[test]
    fn requeue_at_front_keeps_original_order() {
        let mut queues = Queues::default();
        queues.join(9, "a");
        queues.push_front("a", &[1, 2]);
        assert_eq!(queues.queue("a").collect::<Vec<_>>(), vec![1, 2, 9]);
        assert_eq!(queues.position(9), Some(("a", 3)));
    }

    #[test]
    fn changed_player_count_is_applied_on_next_formation() {
        let mut queues = Queues::default();
        for player in 1..=3 {
            queues.join(player, "a");
        }
        assert_eq!(queues.form(0, needs(4)), vec![]);
        assert_eq!(formed(queues.form(0, needs(3))).len(), 1);
    }

    #[test]
    fn quit_and_clear_remove_players() {
        let mut queues = Queues::default();
        queues.join(1, "a");
        queues.join(2, "a");
        queues.join(3, "b");
        assert_eq!(queues.leave(1), Some("a".into()));
        assert_eq!(queues.clear_game_type("a"), vec![2]);
        assert_eq!(queues.position(2), None);
        assert_eq!(queues.clear_all(), vec![3]);
    }

    #[test]
    fn exact_mode_forms_at_the_count_and_never_waits() {
        let mut queues = queued(1..=3);
        assert_eq!(queues.form(0, needs(4)), vec![]);
        assert_eq!(queues.wait_started("a"), None);
        queues.join(4, "a");
        assert_eq!(
            formed(queues.form(1, needs(4)))[0].players,
            vec![1, 2, 3, 4]
        );
    }

    #[test]
    fn reaching_min_starts_the_wait_and_its_end_forms_with_everyone_queued() {
        let mut queues = queued(1..=2);
        assert_eq!(queues.form(0, range(3, 5)), vec![]);
        queues.join(3, "a");
        assert_eq!(
            queues.form(10, range(3, 5)),
            vec![Step::WaitStarted("a".into())]
        );
        assert_eq!(queues.form(10 + WAIT - 1, range(3, 5)), vec![]);
        assert_eq!(
            formed(queues.form(10 + WAIT, range(3, 5)))[0].players,
            vec![1, 2, 3]
        );
        assert_eq!(queues.wait_started("a"), None);
    }

    #[test]
    fn reaching_max_during_the_wait_forms_at_once_and_the_rest_wait_anew() {
        let mut queues = queued(1..=3);
        queues.form(0, range(3, 4));
        for player in 4..=7 {
            queues.join(player, "a");
        }
        let steps = queues.form(1, range(3, 4));
        assert_eq!(formed(steps)[0].players, vec![1, 2, 3, 4]);
        assert_eq!(
            queues.wait_started("a"),
            Some(1),
            "5, 6, 7 reached min again"
        );
    }

    #[test]
    fn falling_below_min_cancels_the_wait() {
        let mut queues = queued(1..=3);
        queues.form(0, range(3, 5));
        queues.leave(2);
        assert_eq!(
            queues.form(WAIT, range(3, 5)),
            vec![Step::WaitCancelled("a".into())]
        );
        queues.join(2, "a");
        assert_eq!(
            queues.form(WAIT + 1, range(3, 5)),
            vec![Step::WaitStarted("a".into())],
            "reaching min again starts a fresh wait"
        );
    }

    #[test]
    fn a_late_joiner_does_not_restart_the_wait() {
        let mut queues = queued(1..=3);
        queues.form(0, range(3, 5));
        queues.join(4, "a");
        assert_eq!(queues.form(WAIT / 2, range(3, 5)), vec![]);
        assert_eq!(queues.wait_started("a"), Some(0));
        assert_eq!(
            formed(queues.form(WAIT, range(3, 5)))[0].players,
            vec![1, 2, 3, 4]
        );
    }

    #[test]
    fn emptying_a_queue_drops_its_wait() {
        let mut queues = queued(1..=3);
        queues.form(0, range(3, 5));
        assert_eq!(queues.clear_game_type("a").len(), 3);
        for player in 1..=3 {
            queues.join(player, "a");
        }
        assert_eq!(
            queues.form(WAIT, range(3, 5)),
            vec![Step::WaitStarted("a".into())],
            "the old wait does not carry over"
        );
    }
}
