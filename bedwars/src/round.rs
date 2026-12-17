use std::collections::{BTreeMap, BTreeSet};

use arena_manager_api::{Outcome, managed::PlayerOutcome};
use steel_extension_api::players::Uuid;

use crate::config::{Arena, Marker};

pub const TICKS_PER_SECOND: u64 = 20;
const RESPAWN_DELAY: u64 = 5 * TICKS_PER_SECOND;
const EMPTY_TEAM_TIMEOUT: u64 = 300 * TICKS_PER_SECOND;
const RESPAWN_PROTECTION: u64 = 4 * TICKS_PER_SECOND;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Playing,
    Respawning {
        ready_at: u64,
    },
    Disconnected,
    Eliminated,
    /// A connected player selected another world and released their match seat.
    Left,
}

impl Life {
    pub fn survives(self) -> bool {
        !matches!(self, Self::Eliminated | Self::Left)
    }
}

#[derive(Default)]
pub struct Score {
    pub kills: u32,
    pub finals: u32,
    pub beds: u32,
}

pub struct Member {
    pub team: usize,
    pub life: Life,
    pub protected_until: u64,
    pub score: Score,
}

pub struct Team {
    pub has_bed: bool,
    vacant_until: Option<u64>,
}

pub struct Round {
    pub players: BTreeMap<Uuid, Member>,
    pub teams: Vec<Team>,
    pub placed: BTreeSet<Marker>,
    previous_contenders: BTreeSet<usize>,
}

impl Round {
    pub fn new(roster: &[Uuid], team_count: usize, team_size: usize) -> Result<Self, String> {
        if team_count < 2
            || team_size == 0
            || team_count.checked_mul(team_size) != Some(roster.len())
        {
            return Err("The player count does not match the arena capacity.".into());
        }

        let mut players = BTreeMap::new();
        for (slot, &id) in roster.iter().enumerate() {
            let member = Member {
                team: slot / team_size,
                life: Life::Playing,
                protected_until: 0,
                score: Score::default(),
            };
            if players.insert(id, member).is_some() {
                return Err("A player appears more than once on the match roster.".into());
            }
        }

        Ok(Self {
            players,
            teams: (0..team_count)
                .map(|_| Team {
                    has_bed: true,
                    vacant_until: None,
                })
                .collect(),
            placed: BTreeSet::new(),
            previous_contenders: (0..team_count).collect(),
        })
    }

    pub fn remove_bed(&mut self, team: usize) -> bool {
        if !std::mem::take(&mut self.teams[team].has_bed) {
            return false;
        }
        self.teams[team].vacant_until = None;
        for player in self.players.values_mut() {
            if player.team == team && player.life == Life::Disconnected {
                player.life = Life::Eliminated;
            }
        }
        true
    }

    pub fn break_bed(&mut self, attacker: Uuid, team: usize) -> bool {
        let Some(member) = self.players.get(&attacker) else {
            return false;
        };
        if member.life != Life::Playing || member.team == team || !self.remove_bed(team) {
            return false;
        }
        if let Some(member) = self.players.get_mut(&attacker) {
            member.score.beds += 1;
        }
        true
    }

    pub fn death(&mut self, victim: Uuid, killer: Option<Uuid>, tick: u64) {
        let Some(member) = self.players.get_mut(&victim) else {
            return;
        };
        if member.life != Life::Playing {
            return;
        }

        let team = member.team;
        let final_kill = !self.teams[team].has_bed;
        member.life = if final_kill {
            Life::Eliminated
        } else {
            Life::Respawning {
                ready_at: tick + RESPAWN_DELAY,
            }
        };

        if let Some(attacker) = killer.and_then(|id| self.players.get_mut(&id))
            && attacker.team != team
        {
            if final_kill {
                attacker.score.finals += 1;
            } else {
                attacker.score.kills += 1;
            }
        }
    }

    pub fn disconnect(&mut self, id: Uuid, tick: u64) {
        let Some(member) = self.players.get_mut(&id) else {
            return;
        };
        if !matches!(member.life, Life::Playing | Life::Respawning { .. }) {
            return;
        }
        let team = member.team;
        if !self.teams[team].has_bed {
            member.life = Life::Eliminated;
            return;
        }

        member.life = Life::Disconnected;
        if self.players.values().all(|other| {
            other.team != team || other.life == Life::Disconnected || !other.life.survives()
        }) {
            self.teams[team].vacant_until = Some(tick + EMPTY_TEAM_TIMEOUT);
        }
    }

    pub fn leave_world(&mut self, id: Uuid, tick: u64) {
        let Some(member) = self.players.get_mut(&id) else {
            return;
        };
        let team = member.team;
        member.life = Life::Left;
        let mut teammates = self
            .players
            .values()
            .filter(|other| other.team == team && other.life.survives())
            .peekable();
        if teammates.peek().is_none() {
            self.teams[team].vacant_until = Some(tick);
        } else if teammates.all(|member| member.life == Life::Disconnected) {
            self.teams[team]
                .vacant_until
                .get_or_insert(tick + EMPTY_TEAM_TIMEOUT);
        }
    }

    pub fn rejoin(&mut self, id: Uuid, tick: u64) -> bool {
        let Some(member) = self.players.get_mut(&id) else {
            return false;
        };
        if member.life != Life::Disconnected || !self.teams[member.team].has_bed {
            return false;
        }

        self.teams[member.team].vacant_until = None;
        member.life = Life::Respawning {
            ready_at: tick + RESPAWN_DELAY,
        };
        true
    }

    pub fn respawn(&mut self, id: Uuid, tick: u64) -> bool {
        let Some(member) = self.players.get_mut(&id) else {
            return false;
        };
        if !matches!(member.life, Life::Respawning { ready_at } if tick >= ready_at) {
            return false;
        }
        member.life = Life::Playing;
        member.protected_until = tick + RESPAWN_PROTECTION;
        true
    }

    pub fn expired_beds(&self, tick: u64) -> Vec<usize> {
        self.teams
            .iter()
            .enumerate()
            .filter(|(_, team)| team.vacant_until.is_some_and(|deadline| tick >= deadline))
            .map(|(index, _)| index)
            .collect()
    }

    pub fn results(&mut self, time_up: bool) -> Option<Vec<PlayerOutcome>> {
        let survivors: BTreeSet<_> = self
            .players
            .values()
            .filter(|p| p.life.survives())
            .map(|p| p.team)
            .collect();
        if survivors.len() > 1 && !time_up {
            self.previous_contenders = survivors;
            return None;
        }
        // If the last teams fall in one tick, only the teams competing at its start tie.
        let eligible = if survivors.is_empty() {
            &self.previous_contenders
        } else {
            &survivors
        };

        Some(
            self.players
                .iter()
                .map(|(&uuid, member)| {
                    let outcome = if member.life == Life::Left || !eligible.contains(&member.team) {
                        Outcome::Lost
                    } else if survivors.len() == 1 {
                        Outcome::Won
                    } else {
                        Outcome::Draw
                    };
                    PlayerOutcome { uuid, outcome }
                })
                .collect(),
        )
    }

    pub fn bed_at(arena: &Arena, position: Marker) -> Option<usize> {
        arena
            .teams
            .iter()
            .position(|base| base.bed.contains(&position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn players() -> [Uuid; 4] {
        [1, 2, 3, 4].map(|n| Uuid { bytes: [n; 16] })
    }

    #[test]
    fn breaking_a_bed_preserves_an_already_earned_respawn() {
        let ids = players();
        let mut round = Round::new(&ids, 2, 2).unwrap();
        let (victim, attacker) = (ids[0], ids[2]);

        round.death(victim, Some(attacker), 0);
        assert!(round.break_bed(attacker, 0));
        assert!(!round.break_bed(attacker, 0));
        assert!(round.respawn(victim, RESPAWN_DELAY));

        round.death(victim, Some(attacker), RESPAWN_DELAY + RESPAWN_PROTECTION);
        assert_eq!(round.players[&attacker].score.finals, 1);
        assert!(!round.respawn(victim, u64::MAX));
        assert!(round.results(false).is_none());
    }

    #[test]
    fn an_absent_players_seat_expires_only_when_the_last_teammate_has_left() {
        let ids = players();
        let mut round = Round::new(&ids, 2, 2).unwrap();
        round.disconnect(ids[0], 0);
        assert!(round.expired_beds(EMPTY_TEAM_TIMEOUT).is_empty());

        round.disconnect(ids[1], 100);
        assert!(round.expired_beds(EMPTY_TEAM_TIMEOUT).is_empty());
        assert_eq!(round.expired_beds(EMPTY_TEAM_TIMEOUT + 100), [0]);
        assert!(round.rejoin(ids[0], 150));
        assert!(round.expired_beds(EMPTY_TEAM_TIMEOUT + 100).is_empty());

        round.break_bed(ids[2], 0);
        assert!(!round.rejoin(ids[1], 200));
        assert!(round.respawn(ids[0], 150 + RESPAWN_DELAY));
    }

    #[test]
    fn a_world_departure_forfeits_and_draws_only_include_surviving_teams() {
        let ids = players();
        let mut round = Round::new(&ids, 4, 1).unwrap();
        round.leave_world(ids[0], 100);
        round.disconnect(ids[1], 100);
        assert!(!round.rejoin(ids[0], 101));
        assert!(round.rejoin(ids[1], 101));
        round.remove_bed(2);
        round.death(ids[2], None, 102);
        let results = round.results(true).unwrap();
        let score = |id| results.iter().find(|p| p.uuid == id).unwrap().outcome;
        assert_eq!(
            (score(ids[0]), score(ids[1]), score(ids[2]), score(ids[3])),
            (Outcome::Lost, Outcome::Draw, Outcome::Lost, Outcome::Draw)
        );
    }

    #[test]
    fn a_simultaneous_last_elimination_does_not_restore_a_previously_lost_team() {
        let ids = players();
        let mut round = Round::new(&ids, 4, 1).unwrap();
        for team in 0..4 {
            round.remove_bed(team);
        }
        round.death(ids[0], None, 1);
        assert!(round.results(false).is_none());
        for &player in &ids[1..] {
            round.death(player, None, 2);
        }
        let scores = round.results(false).unwrap();
        assert_eq!(
            scores.iter().find(|p| p.uuid == ids[0]).unwrap().outcome,
            Outcome::Lost
        );
        assert_eq!(
            scores.iter().filter(|p| p.outcome == Outcome::Draw).count(),
            3
        );
    }

    #[test]
    fn a_finally_eliminated_teammate_shares_the_team_victory() {
        let ids = players();
        let mut round = Round::new(&ids, 2, 2).unwrap();
        round.remove_bed(0);
        round.remove_bed(1);
        for id in [ids[0], ids[2], ids[3]] {
            round.death(id, None, 1);
        }
        let scores = round.results(false).unwrap();
        assert_eq!(
            scores.iter().filter(|p| p.outcome == Outcome::Won).count(),
            2
        );
        assert_eq!(
            scores.iter().find(|p| p.uuid == ids[0]).unwrap().outcome,
            Outcome::Won
        );
        round.death(ids[1], None, 1);
        assert!(
            round
                .results(false)
                .unwrap()
                .iter()
                .all(|p| p.outcome == Outcome::Draw)
        );
    }
}
