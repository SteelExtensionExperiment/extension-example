//! What happens how long after a hunger games match started: the PvP grace period and the
//! shrinking world border.
//!
//! arena-manager reports its start countdown as `Starting`, so a match seen `Running` for the first
//! time has just started. Matches are polled once per server tick.
use std::collections::HashMap;

use steel_extension_api::players::Uuid;

/// Match identifier of arena-manager.
pub type MatchId = u64;

/// One running match as the tick sees it.
pub struct RunningMatch {
    pub id: MatchId,
    /// World key of the arena clone.
    pub world: String,
    /// Participants still in the match.
    pub alive: Vec<Uuid>,
}

/// Timings in server ticks. A zero `grace` or `shrink_blocks` disables that part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub grace: u64,
    /// From the match start to the first border move.
    pub first_shrink: u64,
    /// From one border move start to the next. Above zero when the border shrinks.
    pub shrink_interval: u64,
    /// The warning comes this long before each move. At most `first_shrink`, below the interval.
    pub warning: u64,
    /// How long one move takes.
    pub shrink_duration: u64,
    /// Blocks the border side length loses per move.
    pub shrink_blocks: u32,
}

/// Something the caller carries out for one match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    PvpOff,
    PvpOn,
    /// The border starts moving in [`Schedule::warning`] ticks.
    BorderWarning,
    /// Start moving the border inwards now.
    ShrinkBorder,
}

/// Per match: when it started and which of its players the grace period protects.
#[derive(Debug, Default)]
pub struct MatchTimeline {
    matches: HashMap<MatchId, Tracked>,
}

#[derive(Debug)]
struct Tracked {
    started_at: u64,
    /// Alive participants while the grace period lasts; empty afterwards.
    protected: Vec<Uuid>,
}

impl MatchTimeline {
    /// Updates from the `Running` matches of this tick and returns the steps due now, per match.
    pub fn update<'a>(
        &mut self,
        tick: u64,
        schedule: &Schedule,
        running: &'a [RunningMatch],
    ) -> Vec<(&'a RunningMatch, Step)> {
        self.matches
            .retain(|id, _| running.iter().any(|running| running.id == *id));
        let mut steps = Vec::new();
        for running in running {
            let tracked = self.matches.entry(running.id).or_insert(Tracked {
                started_at: tick,
                protected: Vec::new(),
            });
            let elapsed = tick - tracked.started_at;
            if elapsed < schedule.grace {
                tracked.protected.clone_from(&running.alive);
            } else {
                tracked.protected.clear();
            }
            steps.extend(
                schedule
                    .steps_at(elapsed)
                    .into_iter()
                    .map(|step| (running, step)),
            );
        }
        steps
    }

    /// Whether `player` is in a match whose grace period has not ended.
    pub fn protects(&self, player: Uuid) -> bool {
        self.matches
            .values()
            .any(|tracked| tracked.protected.contains(&player))
    }
}

impl Schedule {
    /// The steps due exactly `elapsed` ticks after the match started.
    fn steps_at(&self, elapsed: u64) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.grace > 0 {
            if elapsed == 0 {
                steps.push(Step::PvpOff);
            } else if elapsed == self.grace {
                steps.push(Step::PvpOn);
            }
        }
        if self.shrink_blocks > 0 {
            if self.is_shrink_start(elapsed) {
                steps.push(Step::ShrinkBorder);
            } else if self.is_shrink_start(elapsed + self.warning) {
                steps.push(Step::BorderWarning);
            }
        }
        steps
    }

    fn is_shrink_start(&self, elapsed: u64) -> bool {
        elapsed
            .checked_sub(self.first_shrink)
            .is_some_and(|since_first| since_first.is_multiple_of(self.shrink_interval))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEDULE: Schedule = Schedule {
        grace: 3,
        first_shrink: 10,
        shrink_interval: 6,
        warning: 2,
        shrink_duration: 4,
        shrink_blocks: 10,
    };

    const fn uuid(byte: u8) -> Uuid {
        Uuid { bytes: [byte; 16] }
    }

    fn running(id: MatchId, alive: &[u8]) -> RunningMatch {
        RunningMatch {
            id,
            world: format!("arena{id}"),
            alive: alive.iter().copied().map(uuid).collect(),
        }
    }

    /// `(tick, match id, step)` for every tick from `from` to `to` exclusive.
    fn run(
        timeline: &mut MatchTimeline,
        ticks: std::ops::Range<u64>,
        running: &[RunningMatch],
    ) -> Vec<(u64, MatchId, Step)> {
        ticks
            .flat_map(|tick| {
                timeline
                    .update(tick, &SCHEDULE, running)
                    .into_iter()
                    .map(move |(running, step)| (tick, running.id, step))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn grace_then_border_warning_and_shrink_repeat_on_the_interval() {
        let mut timeline = MatchTimeline::default();
        let steps = run(&mut timeline, 100..123, &[running(1, &[1])]);
        assert_eq!(
            steps,
            [
                (100, 1, Step::PvpOff),
                (103, 1, Step::PvpOn),
                (108, 1, Step::BorderWarning),
                (110, 1, Step::ShrinkBorder),
                (114, 1, Step::BorderWarning),
                (116, 1, Step::ShrinkBorder),
                (120, 1, Step::BorderWarning),
                (122, 1, Step::ShrinkBorder),
            ]
        );
    }

    #[test]
    fn grace_protects_alive_players_once_per_match() {
        let mut timeline = MatchTimeline::default();
        run(&mut timeline, 10..11, &[running(1, &[1, 2])]);
        assert!(timeline.protects(uuid(1)));
        assert!(!timeline.protects(uuid(3)));

        // Player 2 died: only alive players stay protected.
        run(&mut timeline, 11..12, &[running(1, &[1])]);
        assert!(!timeline.protects(uuid(2)));
        run(&mut timeline, 12..14, &[running(1, &[1])]);
        assert!(!timeline.protects(uuid(1)));

        // A match that is gone is forgotten; a new one starts its own timeline.
        run(&mut timeline, 14..15, &[]);
        assert_eq!(
            run(&mut timeline, 15..16, &[running(2, &[1])]),
            [(15, 2, Step::PvpOff)]
        );
        assert!(timeline.protects(uuid(1)));
    }
}
