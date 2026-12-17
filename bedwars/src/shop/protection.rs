//! Keep match-bound equipment in the owner's inventory, including external chest menus.
use steel_extension_api::events::{ClickKind, InventoryClickEvent};

use super::catalog::BOUND;
use crate::api;

pub(crate) fn protect_click(event: &mut InventoryClickEvent<'_>) {
    // The personal inventory's result is slot 0, followed by its four crafting inputs.
    if event.container_id() == 0 && (0..=4).contains(&event.slot()) {
        event.set_cancelled(true);
        return;
    }
    let blocked = blocks_transfer(
        event.player_slot().into(),
        event.click(),
        event.button(),
        event.container_id() != 0,
        event.carried_item().data(BOUND).is_some(),
        |slot| match api(event.server().slot(event.player(), slot)) {
            Ok(item) => item.data(BOUND).is_some(),
            Err(error) => {
                eprintln!("Bed Wars inventory: {error}");
                true
            }
        },
    );
    if blocked {
        event.set_cancelled(true);
    }
}

fn blocks_transfer(
    target: Option<i32>,
    click: ClickKind,
    button: i8,
    external_menu: bool,
    bound_cursor: bool,
    bound_slot: impl FnOnce(i32) -> bool,
) -> bool {
    match target {
        Some(36..=39) => true, // armor
        Some(slot)
            if click == ClickKind::Throw || (click == ClickKind::QuickMove && external_menu) =>
        {
            bound_slot(slot)
        }
        Some(_) => click == ClickKind::QuickCraft && bound_cursor,
        // Number keys and the offhand shortcut transfer their stack without going through the cursor.
        None if click == ClickKind::Swap && matches!(button, 0..=8 | 40) => {
            bound_slot(i32::from(button))
        }
        None => bound_cursor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_tools_can_move_within_player_storage_but_cannot_be_shifted_or_swapped_into_a_chest() {
        let bound = |slot| slot == 2;
        assert!(!blocks_transfer(
            Some(2),
            ClickKind::Pickup,
            0,
            true,
            false,
            bound
        ));
        assert!(blocks_transfer(
            Some(2),
            ClickKind::QuickMove,
            0,
            true,
            false,
            bound
        ));
        assert!(blocks_transfer(
            None,
            ClickKind::Swap,
            2,
            true,
            false,
            bound
        ));
        assert!(!blocks_transfer(
            None,
            ClickKind::Swap,
            3,
            true,
            false,
            bound
        ));
        assert!(blocks_transfer(
            None,
            ClickKind::Pickup,
            0,
            true,
            true,
            bound
        ));
    }
}
