//! `here` selections: a command arms an action, the player's next right-click on a loot container
//! picks the position. No look-at API exists, so the click chooses the block.
//!
//! Not wired yet: the actions that use it (`/hg chests set|clear ... here`) need host spec 008.
#![expect(
    dead_code,
    reason = "wired to `/hg chests set|clear` once host spec 008 adds container loot bindings"
)]

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use steel_extension_api::{
    ApiResultExt as _, BlockPos, block_key,
    events::{InteractAction, InteractEvent},
    players::Uuid,
};

use crate::scan::CONTAINER_BLOCKS;

/// How long an armed selection waits for the click.
pub const SELECTION_TIMEOUT: Duration = Duration::from_secs(30);

/// Armed selections per player; a new one replaces the old.
#[derive(Debug)]
pub struct Selections<A> {
    armed: HashMap<Uuid, (A, Instant)>,
}

impl<A> Default for Selections<A> {
    fn default() -> Self {
        Self {
            armed: HashMap::new(),
        }
    }
}

impl<A> Selections<A> {
    pub fn arm(&mut self, player: Uuid, action: A, now: Instant) {
        self.armed.insert(player, (action, now));
    }

    /// Whether `player` has a selection that has not expired. Drops it once expired.
    pub fn is_armed(&mut self, player: Uuid, now: Instant) -> bool {
        let Some((_, armed_at)) = self.armed.get(&player) else {
            return false;
        };
        if now.duration_since(*armed_at) < SELECTION_TIMEOUT {
            return true;
        }
        self.armed.remove(&player);
        false
    }

    /// Removes and returns the action if it has not expired.
    pub fn take(&mut self, player: Uuid, now: Instant) -> Option<A> {
        if !self.is_armed(player, now) {
            return None;
        }
        self.armed.remove(&player).map(|(action, _)| action)
    }
}

/// Handles a click for an armed player: a right-click on a loot container cancels the click and
/// returns the action with the position. Other clicks pass through and keep the selection.
pub fn take_container_click<A>(
    selections: &mut Selections<A>,
    event: &mut InteractEvent<'_>,
    now: Instant,
) -> Option<(A, BlockPos)> {
    if event.action() != InteractAction::RightClickBlock {
        return None;
    }
    let pos = Option::<BlockPos>::from(event.pos())?;
    let player = event.player().uuid();
    if !selections.is_armed(player, now) {
        return None;
    }
    let state = event.world().block(pos).into_result().ok()?;
    let key = block_key(state);
    if !CONTAINER_BLOCKS.contains(&key.as_str()) {
        return None;
    }
    event.set_cancelled(true);
    selections.take(player, now).map(|action| (action, pos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_expires_after_timeout_and_is_taken_once() {
        let player = Uuid::default();
        let start = Instant::now();
        let mut selections = Selections::default();

        selections.arm(player, "a", start);
        assert_eq!(selections.take(player, start + SELECTION_TIMEOUT), None);

        selections.arm(player, "b", start);
        let just_before = start + SELECTION_TIMEOUT.saturating_sub(Duration::from_millis(1));
        assert_eq!(selections.take(player, just_before), Some("b"));
        assert_eq!(selections.take(player, just_before), None);
    }
}
