use std::{collections::BTreeMap, path::Path};

use steel_extension_api::{
    PlayerId, Server,
    items::ItemSpec,
    menus::{self, MenuClick, MenuHandler, MenuItemUpdate},
};

use super::{
    catalog::{CATEGORIES, Product, item},
    preferences::Preferences,
    price_text,
    upgrades::{Gear, ShopState, Team, UPGRADES, Upgrade},
};
use crate::{Mutex, api, lock};

const ROWS: i32 = 6;
const MENU_SLOTS: usize = 54;
const FIRST_PRODUCT: usize = 19;
const PRODUCTS_PER_ROW: usize = 7;

#[derive(Clone, Copy)]
pub(super) enum Page {
    Quick,
    Category(usize),
    Upgrades,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Page(Page),
    Buy(Product),
    Upgrade(Upgrade),
}

struct View {
    menu_id: u64,
    owner: PlayerId,
    page: Page,
    actions: Vec<Option<Action>>,
}

struct Layout {
    icons: Vec<ItemSpec>,
    actions: Vec<Option<Action>>,
}

impl Layout {
    fn empty() -> Self {
        Self {
            icons: vec![ItemSpec::empty(); MENU_SLOTS],
            actions: vec![None; MENU_SLOTS],
        }
    }

    fn button(&mut self, slot: usize, icon: ItemSpec, action: Action) {
        self.icons[slot] = icon;
        self.actions[slot] = Some(action);
    }

    fn upgrades(team: &Team) -> Self {
        let mut layout = Self::empty();
        for (index, &upgrade) in UPGRADES.iter().enumerate() {
            let (name, icon) = upgrade.display();
            let price = upgrade.price(team).map_or_else(
                || "Sold out".to_owned(),
                |diamonds| price_text("minecraft:diamond", diamonds),
            );
            layout.button(
                9 + index,
                item(icon).name(name).lore([price.as_str()]),
                Action::Upgrade(upgrade),
            );
        }
        layout
    }

    fn catalog(products: &[Product], gear: &Gear, team: &Team, color: &str) -> Self {
        let mut layout = Self::empty();
        layout.button(
            0,
            item("nether_star").name("Quick Buy"),
            Action::Page(Page::Quick),
        );
        for (index, (name, icon, _)) in CATEGORIES.iter().enumerate() {
            layout.button(
                index + 1,
                item(icon).name(name),
                Action::Page(Page::Category(index)),
            );
        }
        for (index, &product) in products.iter().enumerate() {
            let offer = product.offer(gear, team, color);
            let price = if offer.available {
                price_text(offer.cost.item.as_str(), offer.cost.count)
            } else {
                "Already purchased".into()
            };
            let icon = offer.item.name(offer.name).lore([
                price.as_str(),
                "Shift-click to add or remove from Quick Buy",
            ]);
            let slot = FIRST_PRODUCT + index / PRODUCTS_PER_ROW * 9 + index % PRODUCTS_PER_ROW;
            layout.button(slot, icon, Action::Buy(product));
        }
        layout
    }
}

pub(crate) struct Shop {
    handler: MenuHandler,
    views: Mutex<BTreeMap<steel_extension_api::players::Uuid, View>>,
    pub(super) preferences: Preferences,
}

impl Shop {
    pub fn new(path: &Path) -> Result<Self, String> {
        let preferences = Preferences::load(path)?;
        Ok(Self {
            handler: menus::handler(crate::purchase),
            views: Mutex::default(),
            preferences,
        })
    }

    pub fn shutdown(&self) -> Result<(), String> {
        self.preferences.shutdown()
    }

    pub fn forget(&self, player: PlayerId) {
        let mut views = lock(&self.views);
        if views
            .get(&player.uuid())
            .is_some_and(|view| view.owner == player)
        {
            views.remove(&player.uuid());
        }
    }

    pub fn open(
        &self,
        server: &Server<'_>,
        player: PlayerId,
        upgrades: bool,
        state: &ShopState,
        team: usize,
        color: &str,
    ) -> Result<(), String> {
        let (page, title) = if upgrades {
            (Page::Upgrades, "Team Upgrades")
        } else {
            (Page::Quick, "Item Shop")
        };
        let layout = self.layout(player, page, state, team, color);
        let menu_id = server.open_menu_with(player, title, ROWS, layout.icons, self.handler)?;
        lock(&self.views).insert(
            player.uuid(),
            View {
                owner: player,
                menu_id,
                page,
                actions: layout.actions,
            },
        );
        Ok(())
    }

    fn layout(
        &self,
        player: PlayerId,
        page: Page,
        state: &ShopState,
        team: usize,
        color: &str,
    ) -> Layout {
        let default_team = Team::default();
        let team = state.teams.get(&team).unwrap_or(&default_team);
        let gear = state.gear.get(&player.uuid()).copied().unwrap_or_default();
        match page {
            Page::Quick => {
                Layout::catalog(&self.preferences.get(player.uuid()), &gear, team, color)
            }
            Page::Category(index) => Layout::catalog(CATEGORIES[index].2, &gear, team, color),
            Page::Upgrades => Layout::upgrades(team),
        }
    }

    pub(super) fn action(&self, click: MenuClick) -> Option<(Action, Page)> {
        let views = lock(&self.views);
        let view = views.get(&click.player.uuid())?;
        if view.menu_id != click.menu {
            return None;
        }
        let slot = usize::try_from(click.slot).ok()?;
        Some(((*view.actions.get(slot)?)?, view.page))
    }

    pub(super) fn refresh(
        &self,
        server: &Server<'_>,
        click: MenuClick,
        page: Page,
        state: &ShopState,
        team: usize,
        color: &str,
    ) -> Result<(), String> {
        let layout = self.layout(click.player, page, state, team, color);
        let updates = layout
            .icons
            .into_iter()
            .zip(0..)
            .map(|(item, slot)| MenuItemUpdate { slot, item })
            .collect();
        if api(server.update_menu(click.player, click.menu, updates))? {
            let mut views = lock(&self.views);
            if let Some(view) = views.get_mut(&click.player.uuid())
                && view.menu_id == click.menu
            {
                view.page = page;
                view.actions = layout.actions;
            }
        }
        Ok(())
    }
}
