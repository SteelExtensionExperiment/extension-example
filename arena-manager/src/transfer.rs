//! Tick-driven step machines that move one player into a match world and back to the lobby.
//!
//! Relocation is queued by the host, so each machine is advanced once per server tick and never
//! blocks. A call does at most one transition. The caller owns the timeout and passes it in
//! ticks (`player_ready_timeout_seconds` times the ticks per second).
use crate::{
    host::Host,
    store::{Lobby, Spawn},
};
use minigame_api::lifecycle::{Destination, Transfer, TransferProgress, domain_of};
use steel_extension_api::{
    GameMode, events::Location, inventory_snapshot::InventorySnapshot,
    stabby::string::String as ApiString,
};

/// Result of one [`Arrival::advance`] or [`LobbyReturn::advance`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Pending,
    Done,
    Failed(String),
}

/// Player name for messages, falling back to the identity when the host cannot resolve it.
fn display_name<H: Host>(host: &H, player: H::Player) -> String {
    host.player_name(player)
        .unwrap_or_else(|_| format!("{player:?}"))
}

/// Counts one tick of waiting; true once `timeout_ticks` ticks have passed.
fn timed_out(waited: &mut u32, timeout_ticks: u32) -> bool {
    *waited += 1;
    *waited >= timeout_ticks
}

fn advance_transfer<H: Host>(
    host: &H,
    player: H::Player,
    transfer: &mut Transfer,
    destination: Destination<'_>,
) -> Result<TransferProgress, String> {
    let selecting_spawn =
        matches!(destination, Destination::WorldSpawn(_)) && !transfer.requested();
    let current_world = if !selecting_spawn && host.player_ready(player) {
        Some(host.player_world(player)?)
    } else {
        None
    };
    host.transfer(player, transfer, destination, current_world.as_deref())
}

fn wait_for_player<H: Host>(
    host: &H,
    player: H::Player,
    waited: &mut u32,
    timeout_ticks: u32,
) -> Progress {
    if timed_out(waited, timeout_ticks) {
        Progress::Failed(format!(
            "{} was not ready after {timeout_ticks} ticks",
            display_name(host, player)
        ))
    } else {
        Progress::Pending
    }
}

/// Moves a player into a match world: switch domain, wait until ready, teleport, restore the kit.
#[derive(Debug)]
pub struct Arrival<P> {
    player: P,
    world_key: String,
    spawn: Spawn,
    kit: Option<InventorySnapshot>,
    transfer: Transfer,
    started: bool,
    arrived: bool,
    waited: u32,
}

impl<P: Copy> Arrival<P> {
    pub fn new(
        player: P,
        world_key: String,
        spawn: Spawn,
        kit: impl Into<Option<InventorySnapshot>>,
    ) -> Self {
        Self {
            player,
            world_key,
            spawn,
            kit: kit.into(),
            transfer: Transfer::default(),
            started: false,
            arrived: false,
            waited: 0,
        }
    }

    /// The player may already be switching into the temporary match domain.
    pub fn transfer_started(&self) -> bool {
        self.transfer.requested() || self.arrived
    }

    pub fn advance<H: Host<Player = P>>(&mut self, host: &H, timeout_ticks: u32) -> Progress {
        if !host.is_connected(self.player) {
            return Progress::Failed(format!(
                "{} left before the match started",
                display_name(host, self.player)
            ));
        }
        let progress = match advance_transfer(
            host,
            self.player,
            &mut self.transfer,
            Destination::Domain(domain_of(&self.world_key).into()),
        ) {
            Ok(progress) => progress,
            Err(error) => return Progress::Failed(error),
        };
        self.arrived = progress == TransferProgress::Arrived;
        if !self.started || progress == TransferProgress::Queued {
            self.started = true;
            self.waited = 0;
            return Progress::Pending;
        }
        if progress == TransferProgress::Pending {
            return wait_for_player(host, self.player, &mut self.waited, timeout_ticks);
        }
        let destination = Location {
            world: ApiString::from(self.world_key.as_str()),
            x: self.spawn.x,
            y: self.spawn.y,
            z: self.spawn.z,
            yaw: self.spawn.yaw,
            pitch: self.spawn.pitch,
        };
        let result = host
            .teleport_to(self.player, &destination)
            .and_then(|()| match &self.kit {
                Some(kit) => host.restore_inventory(self.player, kit),
                None => Ok(()),
            });
        match result {
            Ok(()) => Progress::Done,
            Err(error) => Progress::Failed(error),
        }
    }
}

/// Moves a player to the lobby: select the lobby world, wait until ready, teleport, set the
/// game mode. The caller starts it only for players that are alive.
#[derive(Debug)]
pub struct LobbyReturn<P> {
    pub(crate) player: P,
    destination: Location,
    game_mode: GameMode,
    transfer: Transfer,
    waited: u32,
}

impl<P: Copy> LobbyReturn<P> {
    pub fn new(player: P, lobby: &Lobby) -> Self {
        Self {
            player,
            destination: Location {
                world: ApiString::from(lobby.world.as_str()),
                x: lobby.x,
                y: lobby.y,
                z: lobby.z,
                yaw: lobby.yaw,
                pitch: lobby.pitch,
            },
            game_mode: lobby.game_mode.into(),
            transfer: Transfer::default(),
            waited: 0,
        }
    }

    pub fn advance<H: Host<Player = P>>(&mut self, host: &H, timeout_ticks: u32) -> Progress {
        if !host.is_connected(self.player) {
            return Progress::Done;
        }
        match advance_transfer(
            host,
            self.player,
            &mut self.transfer,
            Destination::WorldSpawn(self.destination.world.as_str().into()),
        ) {
            Ok(TransferProgress::Arrived) => {
                let result = host
                    .teleport_to(self.player, &self.destination)
                    .and_then(|()| host.set_game_mode(self.player, self.game_mode));
                match result {
                    Ok(()) => Progress::Done,
                    Err(error) => Progress::Failed(error),
                }
            }
            Ok(TransferProgress::Queued) => {
                self.waited = 0;
                Progress::Pending
            }
            Ok(TransferProgress::Pending) => {
                wait_for_player(host, self.player, &mut self.waited, timeout_ticks)
            }
            // The player may still be mid-relocation when the first request is attempted.
            Err(_) if !self.transfer.requested() && !timed_out(&mut self.waited, timeout_ticks) => {
                Progress::Pending
            }
            Err(error) => Progress::Failed(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{host::fake::FakeHost, store::LobbyGameMode};

    const PLAYER: u8 = 1;
    const TIMEOUT: u32 = 3;
    const KIT_FORMAT: u32 = 1;

    fn arrival() -> Arrival<u8> {
        let spawn = Spawn {
            slot: 1,
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 90.0,
            pitch: 0.0,
        };
        let kit = InventorySnapshot {
            format: KIT_FORMAT,
            data: steel_extension_api::stabby::vec::Vec::default(),
        };
        Arrival::new(PLAYER, "match1:map".to_owned(), spawn, kit)
    }

    fn lobby() -> Lobby {
        Lobby {
            world: "lobby:main".to_owned(),
            x: 0.5,
            y: 70.0,
            z: 0.5,
            yaw: 0.0,
            pitch: 0.0,
            game_mode: LobbyGameMode::Adventure,
        }
    }

    #[test]
    fn arrival_in_same_domain_skips_switch() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "match1:other");
        let mut arrival = arrival();
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Done);
        assert_eq!(
            host.calls(),
            ["teleport_to(1,match1:map)", "restore_inventory(1)"]
        );
    }

    #[test]
    fn arrival_switches_waits_then_teleports_and_restores() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "lobby:main");
        let mut arrival = arrival();
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(host.calls(), ["switch_domain(1,match1)"]);
        host.state.borrow_mut().ready.insert(PLAYER);
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Done);
        assert_eq!(
            host.calls(),
            [
                "switch_domain(1,match1)",
                "teleport_to(1,match1:map)",
                "restore_inventory(1)"
            ]
        );
    }

    #[test]
    fn arrival_times_out_naming_the_player() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "lobby:main");
        let mut arrival = arrival();
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(arrival.advance(&host, TIMEOUT), Progress::Pending);
        let Progress::Failed(message) = arrival.advance(&host, TIMEOUT) else {
            panic!("expected a timeout");
        };
        assert!(message.contains("player1"), "{message}");
    }

    #[test]
    fn arrival_fails_when_player_disconnects_while_waiting() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "lobby:main");
        let mut arrival = arrival();
        arrival.advance(&host, TIMEOUT);
        host.state.borrow_mut().online.remove(&PLAYER);
        assert_eq!(
            arrival.advance(&host, TIMEOUT),
            Progress::Failed("player1 left before the match started".to_owned())
        );
    }

    #[test]
    fn arrival_fails_on_teleport_error_without_restoring() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "match1:other");
        host.fail("teleport_to", "chunk not loaded");
        let mut arrival = arrival();
        arrival.advance(&host, TIMEOUT);
        assert_eq!(
            arrival.advance(&host, TIMEOUT),
            Progress::Failed("chunk not loaded".to_owned())
        );
        assert_eq!(host.calls(), ["teleport_to(1,match1:map)"]);
    }

    #[test]
    fn lobby_return_retries_select_world_after_error() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "match1:map");
        host.fail("select_world", "still relocating");
        let mut back = LobbyReturn::new(PLAYER, &lobby());
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Pending);
        host.state.borrow_mut().failing.clear();
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Pending);
        host.state.borrow_mut().ready.insert(PLAYER);
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Done);
        assert_eq!(
            host.calls(),
            [
                "select_world(1,lobby:main)",
                "select_world(1,lobby:main)",
                "teleport_to(1,lobby:main)",
                "set_game_mode(1,Adventure)"
            ]
        );
    }

    #[test]
    fn lobby_return_gives_up_with_last_error() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "match1:map");
        host.fail("select_world", "still relocating");
        let mut back = LobbyReturn::new(PLAYER, &lobby());
        assert_eq!(back.advance(&host, 2), Progress::Pending);
        assert_eq!(
            back.advance(&host, 2),
            Progress::Failed("still relocating".to_owned())
        );
    }

    #[test]
    fn lobby_return_of_offline_player_is_done_without_calls() {
        let host = FakeHost::default();
        let mut back = LobbyReturn::new(PLAYER, &lobby());
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Done);
        assert_eq!(host.calls().len(), 0);
    }

    #[test]
    fn lobby_return_waits_for_ready_before_teleport() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "match1:map");
        let mut back = LobbyReturn::new(PLAYER, &lobby());
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(host.calls(), ["select_world(1,lobby:main)"]);
        host.state.borrow_mut().ready.insert(PLAYER);
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Done);
        assert_eq!(
            host.calls(),
            [
                "select_world(1,lobby:main)",
                "teleport_to(1,lobby:main)",
                "set_game_mode(1,Adventure)"
            ]
        );
    }

    #[test]
    fn ready_player_in_another_world_has_not_arrived_at_the_lobby() {
        let host = FakeHost::default();
        host.add_player(PLAYER, "match1:map");
        let mut back = LobbyReturn::new(PLAYER, &lobby());
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Pending);
        host.add_player(PLAYER, "lobby:other");
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Pending);
        assert_eq!(host.calls(), ["select_world(1,lobby:main)"]);

        host.add_player(PLAYER, "lobby:main");
        assert_eq!(back.advance(&host, TIMEOUT), Progress::Done);
    }
}
