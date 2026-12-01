use std::{collections::HashSet, sync::LazyLock};

use minigame_api::lifecycle::{Destination, Transfer, TransferProgress, domain_of};
use parking_lot::Mutex;
use steel_extension_api::{
    PlayerId, PlayerInfo, Server,
    stabby::{string::String as ApiString, vec::Vec as ApiVec},
};

use crate::lifecycle::advance_transfer;

static ADMISSIONS: LazyLock<Mutex<HashSet<PlayerId>>> = LazyLock::new(Mutex::default);

pub(super) struct Human {
    pub(super) player: PlayerId,
    pub(super) arrived: bool,
    pub(super) leaving: bool,
    pub(super) arena_transfer: Transfer,
    home: String,
    visit: Transfer,
    return_home: Transfer,
}

impl Human {
    pub(super) fn reserve(player: PlayerId, home: &str) -> Result<Self, ApiString> {
        if !ADMISSIONS.lock().insert(player) {
            return Err("You are already joining or playing in another room".into());
        }
        Ok(Self {
            player,
            arena_transfer: Transfer::default(),
            home: home.to_owned(),
            visit: Transfer::default(),
            arrived: false,
            leaving: false,
            return_home: Transfer::default(),
        })
    }
}

impl Drop for Human {
    fn drop(&mut self) {
        ADMISSIONS.lock().remove(&self.player);
    }
}

impl Human {
    pub(super) fn update(
        &mut self,
        server: &Server<'_>,
        players: &[PlayerInfo],
        room_domain: &str,
        domain_created: bool,
        arrivals: &mut ApiVec<PlayerId>,
    ) -> Result<bool, ApiString> {
        let id = self.player;
        if !server.is_connected(id) || (self.leaving && !self.arrived && !self.visit.requested()) {
            return Ok(false);
        }
        let Some(player) = players.iter().find(|player| player.id == id) else {
            return Ok(true);
        };
        if !server.player_ready(id) {
            return Ok(true);
        }
        let world = player.world.as_str();
        let in_room = domain_of(world) == room_domain;
        if !in_room && (self.arrived || self.leaving) {
            return Ok(false);
        }
        if self.leaving {
            advance_transfer(
                server,
                id,
                &mut self.return_home,
                Destination::Domain(self.home.as_str().into()),
                Some(world),
            )?;
        } else if domain_created
            && !self.arrived
            && advance_transfer(
                server,
                id,
                &mut self.visit,
                Destination::Domain(room_domain.into()),
                Some(world),
            )? == TransferProgress::Arrived
        {
            self.arrived = true;
            arrivals.push(id);
        }
        Ok(true)
    }
}
