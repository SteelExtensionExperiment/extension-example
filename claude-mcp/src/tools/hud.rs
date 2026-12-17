//! Sidebar, tab list, boss bars and read-only chest menus.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::hud::{BarColor, BossBar};
use steel_extension_api::items::ItemSpec;
use steel_extension_api::menus::{self, MenuHandler};
use steel_extension_api::players::Uuid;
use steel_extension_api::{ApiResultExt, PlayerId, Server};

use super::{Outcome, Spec, spec, target};

#[derive(Deserialize, JsonSchema)]
struct SidebarInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    title: String,
    lines: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PlayerInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TabInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    header: String,
    footer: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Color {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

#[derive(Deserialize, JsonSchema)]
struct BossBarInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Your name for this bar, to update or remove it later.
    bar: String,
    title: String,
    /// 0.0 to 1.0.
    progress: f32,
    color: Color,
}

#[derive(Deserialize, JsonSchema)]
struct BossBarRef {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    bar: String,
}

#[derive(Deserialize, JsonSchema)]
struct MenuItem {
    /// Item key such as `minecraft:diamond`; `minecraft:air` for an empty slot.
    item: String,
    #[serde(default = "one")]
    count: i32,
    /// Display name.
    name: Option<String>,
    #[serde(default)]
    lore: Vec<String>,
}

const fn one() -> i32 {
    1
}

#[derive(Deserialize, JsonSchema)]
struct MenuInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    title: String,
    /// 1 to 6 rows of 9 slots.
    rows: i32,
    /// Items in slot order from the top left.
    items: Vec<MenuItem>,
}

/// Boss bar ids by the name Claude gave them.
static BOSS_BARS: Mutex<Option<HashMap<String, Uuid>>> = Mutex::new(None);

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "set_sidebar",
            "Show a sidebar with a title and lines.",
            set_sidebar,
        ),
        spec(
            "clear_sidebar",
            "Remove the sidebar shown by Claude.",
            clear_sidebar,
        ),
        spec(
            "set_tab_list",
            "Set the tab list header and footer.",
            set_tab_list,
        ),
        spec(
            "clear_tab_list",
            "Remove the tab list text set by Claude.",
            clear_tab_list,
        ),
        spec(
            "set_boss_bar",
            "Show or update a named boss bar.",
            set_boss_bar,
        ),
        spec(
            "remove_boss_bar",
            "Remove a named boss bar.",
            remove_boss_bar,
        ),
        spec(
            "show_menu",
            "Open a read-only chest window showing items (clicks do nothing).",
            show_menu,
        ),
        spec("close_menu", "Close a menu opened by Claude.", close_menu),
    ]
}

fn set_sidebar(
    server: &Server<'_>,
    caller: PlayerId,
    input: SidebarInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let lines = input
        .lines
        .iter()
        .map(|line| line.as_str().into())
        .collect();
    server
        .set_sidebar(player, input.title.as_str().into(), lines)
        .into_result()?;
    Ok(Outcome::Done("sidebar shown".to_owned()))
}

fn clear_sidebar(
    server: &Server<'_>,
    caller: PlayerId,
    input: PlayerInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.clear_sidebar(player).into_result()?;
    Ok(Outcome::Done("sidebar removed".to_owned()))
}

fn set_tab_list(server: &Server<'_>, caller: PlayerId, input: TabInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .set_tab_list(
            player,
            input.header.as_str().into(),
            input.footer.as_str().into(),
        )
        .into_result()?;
    Ok(Outcome::Done("tab list set".to_owned()))
}

fn clear_tab_list(
    server: &Server<'_>,
    caller: PlayerId,
    input: PlayerInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.clear_tab_list(player).into_result()?;
    Ok(Outcome::Done("tab list cleared".to_owned()))
}

/// A stable id per bar name; distinct names get distinct ids.
fn bar_id(name: &str) -> Uuid {
    let mut bars = BOSS_BARS.lock().unwrap_or_else(PoisonError::into_inner);
    let bars = bars.get_or_insert_default();
    let next = u128::try_from(bars.len()).unwrap_or(u128::MAX);
    *bars.entry(name.to_owned()).or_insert(Uuid {
        bytes: next.to_be_bytes(),
    })
}

fn set_boss_bar(
    server: &Server<'_>,
    caller: PlayerId,
    input: BossBarInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let color = match input.color {
        Color::Pink => BarColor::Pink,
        Color::Blue => BarColor::Blue,
        Color::Red => BarColor::Red,
        Color::Green => BarColor::Green,
        Color::Yellow => BarColor::Yellow,
        Color::Purple => BarColor::Purple,
        Color::White => BarColor::White,
    };
    let bar = BossBar::new(&input.title, input.progress, color);
    server
        .set_boss_bar(player, bar_id(&input.bar), bar)
        .into_result()?;
    Ok(Outcome::Done(format!("boss bar {} shown", input.bar)))
}

fn remove_boss_bar(
    server: &Server<'_>,
    caller: PlayerId,
    input: BossBarRef,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .remove_boss_bar(player, bar_id(&input.bar))
        .into_result()?;
    Ok(Outcome::Done(format!("boss bar {} removed", input.bar)))
}

fn show_menu(server: &Server<'_>, caller: PlayerId, input: MenuInput) -> Result<Outcome, String> {
    static IGNORE_CLICKS: OnceLock<MenuHandler> = OnceLock::new();
    let player = target(server, caller, input.player.as_deref())?;
    let items = input.items.iter().map(|entry| {
        let mut item = ItemSpec::new(&entry.item)
            .count(entry.count)
            .lore(entry.lore.iter().map(String::as_str));
        if let Some(name) = &entry.name {
            item = item.name(name);
        }
        item
    });
    let handler = *IGNORE_CLICKS.get_or_init(|| menus::handler(|_, _| {}));
    server.open_menu_with(player, &input.title, input.rows, items, handler)?;
    Ok(Outcome::Done("menu opened".to_owned()))
}

fn close_menu(
    server: &Server<'_>,
    caller: PlayerId,
    input: PlayerInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.close_menu(player).into_result()?;
    Ok(Outcome::Done("menu closed".to_owned()))
}
