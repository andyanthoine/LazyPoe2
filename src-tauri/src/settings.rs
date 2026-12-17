//! User settings, stored as JSON in the app's config folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::log;

/// A keyboard key or mouse button, with optional modifiers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    /// W3C key code ("KeyV", "F5", "AltLeft"…) or a mouse button
    /// ("MouseLeft", "MouseRight", "MouseMiddle", "MouseBack", "MouseForward").
    pub code: String,
    /// Windows virtual-key code of `code` (mouse buttons included).
    pub vk: u32,
    /// Any of "Ctrl", "Alt", "Shift".
    #[serde(default)]
    pub modifiers: Vec<String>,
    /// Human-readable name, e.g. "Alt + V".
    pub label: String,
}

impl Binding {
    fn key(code: &str, vk: u32, modifiers: &[&str], label: &str) -> Self {
        Self {
            code: code.into(),
            vk,
            modifiers: modifiers.iter().map(|m| m.to_string()).collect(),
            label: label.into(),
        }
    }

    /// No key: the shortcut is off.
    pub fn none() -> Self {
        Self { code: String::new(), vk: 0, modifiers: Vec::new(), label: "Not set".into() }
    }

    pub fn is_set(&self) -> bool {
        !self.code.is_empty()
    }

    pub fn is_mouse(&self) -> bool {
        self.code.starts_with("Mouse")
    }

    pub fn has(&self, modifier: &str) -> bool {
        self.modifiers.iter().any(|m| m == modifier)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shortcuts {
    /// Copy the hovered item and show its possible mods.
    pub mod_check: Binding,
    /// Same, but the overlay stays open when the mouse moves away (no key to hold).
    #[serde(default = "default_mod_check_sticky")]
    pub mod_check_sticky: Binding,
    /// Held: keeps the overlay open while the mouse moves away.
    pub keep_open: Binding,
    /// Closes the overlay (only active while it is shown).
    pub close_overlay: Binding,
    /// Opens the LazyPoe2 window, from anywhere. Not set by default.
    pub show_window: Binding,
    /// Copies the hovered item and shows the price check in the overlay.
    #[serde(default = "default_trade_search")]
    pub trade_search: Binding,
    /// Copies the hovered item and opens its search on the trade site, in the browser.
    #[serde(default = "default_trade_site")]
    pub trade_site: Binding,
    /// Chat command: types /hideout in the game (only while chat commands are turned on).
    #[serde(default = "default_hideout")]
    pub hideout: Binding,
    /// Reads the modifiers on screen (OCR), for what can't be copied (the Well of Souls…).
    #[serde(default = "default_screen_read")]
    pub screen_read: Binding,
    /// Copies the hovered item and compares it with the user's saved gear. Not set by default.
    pub compare: Binding,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            mod_check: Binding::key("KeyV", 0x56, &["Alt"], "Alt + V"),
            mod_check_sticky: default_mod_check_sticky(),
            keep_open: Binding::key("AltLeft", 0x12, &[], "Alt"),
            close_overlay: Binding::key("Escape", 0x1B, &[], "Escape"),
            show_window: Binding::none(),
            trade_search: default_trade_search(),
            trade_site: default_trade_site(),
            hideout: default_hideout(),
            screen_read: default_screen_read(),
            compare: Binding::none(),
        }
    }
}

impl Shortcuts {
    /// No key at all: the alternate shortcuts' default.
    pub fn none() -> Self {
        Self {
            mod_check: Binding::none(),
            mod_check_sticky: Binding::none(),
            keep_open: Binding::none(),
            close_overlay: Binding::none(),
            show_window: Binding::none(),
            trade_search: Binding::none(),
            trade_site: Binding::none(),
            hideout: Binding::none(),
            screen_read: Binding::none(),
            compare: Binding::none(),
        }
    }
}

fn default_hideout() -> Binding {
    Binding::key("F5", 0x74, &[], "F5")
}

fn default_trade_site() -> Binding {
    Binding::key("KeyT", 0x54, &["Alt"], "Alt + T")
}

fn default_trade_search() -> Binding {
    Binding::key("KeyF", 0x46, &["Alt"], "Alt + F")
}

/// Not set: assignable in the options (Alt + B is the screen read's).
fn default_mod_check_sticky() -> Binding {
    Binding::none()
}

fn default_screen_read() -> Binding {
    Binding::key("KeyB", 0x42, &["Alt"], "Alt + B")
}

/// Overlay position, in physical pixels, relative to the game window's top-left corner.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Offset {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettings {
    /// Overlay size relative to the default, set by resizing a pinned overlay.
    pub scale: f64,
    /// Where the user last moved the overlay; None = next to the game's side panel.
    pub position: Option<Offset>,
    /// Background opacity, 0.3 to 1.
    pub opacity: f64,
    /// Parts of the item view the overlay hides: "possible", "enchants", "essences", "source".
    pub hidden_sections: Vec<String>,
    /// Too tall for the game window: prefixes and suffixes side by side (true) or one column that scrolls.
    pub two_columns: bool,
    /// The currency bar (the coin button at the top): shown until the user hides it.
    pub currency_bar: bool,
    /// A check while the overlay is pinned opens another overlay (true) or replaces the pinned one's item.
    pub pinned_stays: bool,
    /// The modifiers a currency would remove are struck through (as well as coloured).
    pub strike_removed: bool,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self { scale: 1.0, position: None, opacity: 0.95, hidden_sections: Vec::new(), two_columns: true, currency_bar: true, pinned_stays: true, strike_removed: true }
    }
}

/// Text colours of the item view (CSS colours, "#rrggbb").
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TextColors {
    /// The item's own modifiers.
    pub current_mods: String,
    /// Modifiers that can roll.
    pub possible_mods: String,
    /// Titles of the "can roll" lists.
    pub can_roll: String,
    /// Those titles when the currency removes or replaces existing modifiers.
    pub destructive: String,
    /// The price check's value sliders.
    pub price_bars: String,
}

impl Default for TextColors {
    fn default() -> Self {
        Self {
            current_mods: "#8888ff".into(),
            possible_mods: "#c9c2ad".into(),
            can_roll: "#7bc67b".into(),
            destructive: "#e05a4f".into(),
            price_bars: "#4f8f7b".into(),
        }
    }
}

/// Opening the main window by pushing the mouse into a screen corner.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HotCorner {
    pub enabled: bool,
    /// "topLeft" or "topRight", on any screen.
    pub corner: String,
    /// Time in the corner before the window opens, in milliseconds.
    pub delay_ms: u32,
    /// Also while the game is in front (off: the corner never pulls you out of the game).
    pub in_game: bool,
}

impl Default for HotCorner {
    fn default() -> Self {
        Self { enabled: true, corner: "topRight".into(), delay_ms: 2000, in_game: true }
    }
}

/// Currency prices from poe.ninja, shown next to a ticked currency's name.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PriceSettings {
    pub enabled: bool,
    /// poe.ninja league name; empty = the current softcore trade league.
    pub league: String,
    /// Currencies the prices are shown in: any of "exalted", "chaos", "divine".
    pub units: Vec<String>,
}

impl Default for PriceSettings {
    fn default() -> Self {
        Self { enabled: true, league: String::new(), units: vec!["exalted".into()] }
    }
}

/// Map check: a waystone's or tablet's modifiers, the ones the user marked as dangerous or wanted
/// shown in colour, by profile (one per build).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MapCheck {
    /// Off: waystones show the crafting view, as other items.
    pub enabled: bool,
    /// The profile used (index in `profiles`).
    pub active: usize,
    pub profiles: Vec<MapProfile>,
}

/// One build's marks: modifier texts with "#" for numbers ("monsters deal #% of damage as extra fire").
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MapProfile {
    pub name: String,
    /// The map can't be run with this build ("bricked").
    pub brick: Vec<String>,
    pub danger: Vec<String>,
    pub wanted: Vec<String>,
    /// Item check: the tiers wanted on each modifier family.
    pub items: ItemRules,
}

/// Item check rules: "global" (one rule per modifier), "exceptions" (global, and some by item
/// type) or "perType" (by item type only).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemRules {
    pub mode: String,
    pub rules: Vec<ItemRule>,
}

impl Default for ItemRules {
    fn default() -> Self {
        Self { mode: "global".into(), rules: Vec::new() }
    }
}

/// Tier ranges coloured green (good), orange (fair) and red (low), each optional (empty: every
/// tier), for one
/// modifier (its text) on one item type ("" = every item).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemRule {
    pub r#type: String,
    pub item_class: String,
    /// [from, to], or empty for every tier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub good: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fair: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<Vec<u32>>,
    /// Gear score: points of the best tier (T1); lower tiers get 10% of it less each.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// Points typed for some tiers (index 0 = T1), over the automatic ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scores: Option<Vec<Option<f64>>>,
}

/// Item check: modifiers coloured by the active build profile's tier rules.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemCheck {
    pub enabled: bool,
    /// The item's gear score and verdict above its modifiers (when a rule has points).
    pub show_score: bool,
    /// "Set as my gear" and "Compare" buttons on equipment.
    pub compare: bool,
    /// Verdicts, worst first: a score from `min` to `max` (either empty: no limit) gets this label.
    pub levels: Vec<ScoreLevel>,
    /// Price check listings coloured by their verdict (the worst one dimmed).
    pub trade_verdicts: bool,
    /// The overlay's title bar or border ("title", "border", "none") in the colour of the
    /// item's most frequent tier mark.
    pub grade_frame: String,
    /// Same, in the colour of the gear score's verdict.
    pub score_frame: String,
    /// Item types without a gear score (item classes as shown, "Unique" for every unique).
    pub score_skip: Vec<String>,
    /// Item types whose price check listings are neither scored nor coloured.
    pub trade_skip: Vec<String>,
    /// Weapon sets in my gear: "swap" (only the set in use counts, swapped in the options) or
    /// "both" (both sets count).
    pub weapon_sets: String,
    /// The weapon set in use (1 or 2), in "swap" mode.
    pub active_set: u8,
    /// Schema version of `levels`: 0 = pre-100-pts scale (migrated once), 1 = current scale.
    #[serde(default = "legacy_levels_version")]
    pub levels_version: u8,
}

fn legacy_levels_version() -> u8 {
    0
}

/// Item types left out of the gear score and of the price check's colours by default: uniques
/// (hard to scale), charms, flasks and coins (they would always look bad).
fn default_skip() -> Vec<String> {
    ["Unique", "Charms", "Life Flasks", "Mana Flasks", "Coins"].map(String::from).to_vec()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScoreLevel {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub label: String,
    /// "#rrggbb"; empty: red, orange or green by its place.
    pub color: String,
    /// Its price check listings: "highlight", "normal" or "dim" (empty: the best verdict
    /// highlighted, the worst dimmed).
    pub listing: String,
}

impl ItemCheck {
    pub const LEVELS_VERSION: u8 = 1;

    /// Verdicts left on the old default scale (before every tier had 100 points by default):
    /// migrated once from schema version 0 to the current defaults. Custom verdicts are
    /// preserved even when unversioned or <= 60.
    pub(crate) fn migrate(&mut self) {
        if self.levels_version >= Self::LEVELS_VERSION {
            return;
        }
        if is_legacy_default_levels(&self.levels) {
            let defaults = ItemCheck::default().levels;
            for (level, def) in self.levels.iter_mut().zip(defaults) {
                level.min = def.min;
                level.max = def.max;
                if level.color.is_empty() {
                    level.color = def.color;
                }
                if level.listing.is_empty() {
                    level.listing = def.listing;
                }
            }
        }
        self.levels_version = Self::LEVELS_VERSION;
    }
}

fn is_legacy_default_levels(levels: &[ScoreLevel]) -> bool {
    let [a, b, c] = levels else { return false };
    if a.label != "Bad gear" || b.label != "Good gear" || c.label != "Awesome gear" {
        return false;
    }
    let bounds = ((a.min, a.max), (b.min, b.max), (c.min, c.max));
    const LEGACY_DEFAULTS: [((Option<f64>, Option<f64>), (Option<f64>, Option<f64>), (Option<f64>, Option<f64>)); 3] = [
        // 8e16622: None..20, 20..40, 40..None
        ((None, Some(20.0)), (Some(20.0), Some(40.0)), (Some(40.0), None)),
        // 2b5646c: min-only 0, 20, 40
        ((Some(0.0), None), (Some(20.0), None), (Some(40.0), None)),
        // 30001c6 test fixture: 0..19, 20..39, 40..None
        ((Some(0.0), Some(19.0)), (Some(20.0), Some(39.0)), (Some(40.0), None)),
    ];
    LEGACY_DEFAULTS.iter().any(|&legacy| bounds == legacy)
}

impl Default for ItemCheck {
    fn default() -> Self {
        let level = |min: Option<f64>, max: Option<f64>, label: &str, color: &str, listing: &str| ScoreLevel {
            min,
            max,
            label: label.into(),
            color: color.into(),
            listing: listing.into(),
        };
        Self {
            enabled: true,
            show_score: true,
            compare: true,
            levels: vec![
                level(None, Some(300.0), "Bad gear", "#ff8a8a", "dim"),
                level(Some(300.0), Some(420.0), "Good gear", "#f0a65a", "normal"),
                level(Some(420.0), None, "Awesome gear", "#8fd6a8", "highlight"),
            ],
            trade_verdicts: true,
            grade_frame: "none".into(),
            score_frame: "none".into(),
            score_skip: default_skip(),
            trade_skip: default_skip(),
            weapon_sets: "swap".into(),
            active_set: 1,
            levels_version: Self::LEVELS_VERSION,
        }
    }
}

impl Default for MapProfile {
    fn default() -> Self {
        Self { name: "Default".into(), brick: Vec::new(), danger: Vec::new(), wanted: Vec::new(), items: ItemRules::default() }
    }
}

impl Default for MapCheck {
    fn default() -> Self {
        Self { enabled: true, active: 0, profiles: vec![MapProfile::default()] }
    }
}

/// "Search on the trade site" (Alt + F, the magnifier in the overlay).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TradeSettings {
    /// Only the item's base (true) or any item of its kind ("Body Armour"…).
    pub same_base: bool,
    /// Each modifier is searched from this share of the item's value, in percent (50 to 100).
    pub min_percent: u32,
    /// Which listings: the trade site's "status" ("securable" = Instant Buyout, "available" =
    /// Instant Buyout and In Person, "onlineleague", "online" = In Person (Online), "any").
    pub sale_type: String,
    /// Pre-ticked: the modifiers from this tier…
    pub tick_tier_min: u32,
    /// …to this one (T1–T2 by default)…
    pub tick_tier: u32,
    /// …or, when the item has none, the modifiers in its N best tiers.
    pub best_tiers: u32,
    /// Listings shown in the overlay's price check: 10 (one request) or 20 (two).
    pub listings: u32,
    /// Life, mana, resistances, attributes ticked as "total" (the trade site's sums), "mods" or "both".
    pub totals: String,
    /// A unique's lines ticked at first: "rolled", "all" or "none".
    pub unique_ticks: String,
    /// Rows ticked whatever their modifiers' tiers: "defences", "resistances", "life", "attributes", "dps", "pdps", "edps".
    pub always_tick: Vec<String>,
    /// Rows ticked at first: "settings" (as the options say), "all" or "none" (overriding them).
    pub start_ticks: String,
    /// The user's account ("Name#1234"): their own listings are left out of the prices.
    pub account: String,
}

impl Default for TradeSettings {
    fn default() -> Self {
        Self { same_base: false, min_percent: 100, sale_type: "securable".into(), tick_tier_min: 1, tick_tier: 2, best_tiers: 2, listings: 10, totals: "both".into(), unique_ticks: "rolled".into(), always_tick: Vec::new(), start_ticks: "settings".into(), account: String::new() }
    }
}

/// Currencies ticked by default on each new item: the basic crafting orbs that only add (no Chaos Orb).
pub const BASIC_CURRENCIES: [&str; 5] = ["transmute", "aug", "regal", "alch", "exalted"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub shortcuts: Shortcuts,
    /// A second key for each shortcut (Options → Shortcuts, "Alternate"); none by default.
    #[serde(default = "Shortcuts::none")]
    pub alt_shortcuts: Shortcuts,
    pub overlay: OverlaySettings,
    pub hot_corner: HotCorner,
    /// Interface language: "auto" (Windows language), "en" or "fr".
    pub language: String,
    /// Experimental: chance of each possible mod, from poe2db's weights. On by default.
    pub show_chances: bool,
    /// Experimental: the screen read shortcut (OCR). Off: its key isn't taken from the game.
    pub screen_read: bool,
    /// Experimental: the screen read again by itself when the page under the price labels
    /// changes (a stash tab's page…), only that list's part of the screen; stops with the labels.
    pub screen_read_follow: bool,
    /// Seconds between two reads of that list while its labels are shown.
    pub screen_read_interval: f64,
    pub text_colors: TextColors,
    /// Currency ids ticked in the overlay's currency bar when an item is shown (if usable on it).
    pub default_currencies: Vec<String>,
    /// Several currencies ticked at once in the bar; off: clicking one unticks the others.
    pub currency_multi: bool,
    pub prices: PriceSettings,
    pub trade: TradeSettings,
    /// Also holds the build profiles (used by the map check and the item check).
    pub map_check: MapCheck,
    pub item_check: ItemCheck,
    /// The user's own gear, saved by hand from a copy in game (slot → item text), to compare with.
    pub my_gear: std::collections::HashMap<String, String>,
    /// Chat commands (F5 = /hideout): against GGG's one-action-per-key-press rule, so off until
    /// the user turns them on, at their own risk.
    pub chat_commands: bool,
    /// Order of the option sections (ids), as the user arranged them; missing ones go last.
    pub options_order: Vec<String>,
    /// Option sections the user collapsed.
    pub options_collapsed: Vec<String>,
    /// Looks for a new version on GitHub once a day.
    pub check_updates: bool,
    /// Last update check, in seconds since 1970.
    pub last_update_check: u64,
    /// Name or e-mail used for a donation, and the code received for it (hides the donate button).
    pub supporter: Option<SupporterCode>,
    /// The version whose "What's new" the user has seen. Empty in settings from before it existed
    /// (so an update shows it); a new install starts at its own version (nothing to show).
    pub last_seen_version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SupporterCode {
    pub name: String,
    pub code: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcuts: Shortcuts::default(),
            alt_shortcuts: Shortcuts::none(),
            overlay: OverlaySettings::default(),
            hot_corner: HotCorner::default(),
            language: "auto".into(),
            show_chances: true,
            screen_read: true,
            screen_read_follow: true,
            screen_read_interval: 2.0,
            text_colors: TextColors::default(),
            default_currencies: BASIC_CURRENCIES.iter().map(|c| c.to_string()).collect(),
            currency_multi: false,
            prices: PriceSettings::default(),
            trade: TradeSettings::default(),
            map_check: MapCheck::default(),
            item_check: ItemCheck::default(),
            my_gear: Default::default(),
            chat_commands: false,
            options_order: Vec::new(),
            options_collapsed: Vec::new(),
            check_updates: true,
            last_update_check: 0,
            supporter: None,
            last_seen_version: String::new(),
        }
    }
}

/// Permitted overlay fields for partial updates (never touches position or unrelated settings).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettingsPatch {
    pub scale: Option<f64>,
    pub opacity: Option<f64>,
    pub hidden_sections: Option<Vec<String>>,
    pub two_columns: Option<bool>,
    pub currency_bar: Option<bool>,
    pub pinned_stays: Option<bool>,
    pub strike_removed: Option<bool>,
}

/// Permitted text colour fields for partial updates.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TextColorsPatch {
    pub current_mods: Option<String>,
    pub possible_mods: Option<String>,
    pub can_roll: Option<String>,
    pub destructive: Option<String>,
    pub price_bars: Option<String>,
}

/// Partial update sent by debounced overlay/colour controls, merged atomically into latest settings.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlayPatch {
    pub overlay: Option<OverlaySettingsPatch>,
    pub text_colors: Option<TextColorsPatch>,
}

impl OverlayPatch {
    pub fn apply(&self, settings: &mut Settings) {
        if let Some(overlay) = &self.overlay {
            if let Some(v) = overlay.scale {
                settings.overlay.scale = v;
            }
            if let Some(v) = overlay.opacity {
                settings.overlay.opacity = v;
            }
            if let Some(v) = &overlay.hidden_sections {
                settings.overlay.hidden_sections = v.clone();
            }
            if let Some(v) = overlay.two_columns {
                settings.overlay.two_columns = v;
            }
            if let Some(v) = overlay.currency_bar {
                settings.overlay.currency_bar = v;
            }
            if let Some(v) = overlay.pinned_stays {
                settings.overlay.pinned_stays = v;
            }
            if let Some(v) = overlay.strike_removed {
                settings.overlay.strike_removed = v;
            }
        }
        if let Some(colors) = &self.text_colors {
            if let Some(v) = &colors.current_mods {
                settings.text_colors.current_mods = v.clone();
            }
            if let Some(v) = &colors.possible_mods {
                settings.text_colors.possible_mods = v.clone();
            }
            if let Some(v) = &colors.can_roll {
                settings.text_colors.can_roll = v.clone();
            }
            if let Some(v) = &colors.destructive {
                settings.text_colors.destructive = v.clone();
            }
            if let Some(v) = &colors.price_bars {
                settings.text_colors.price_bars = v.clone();
            }
        }
    }
}

impl Settings {
    /// Applies one-time migrations for loaded or imported settings.
    pub(crate) fn migrate(&mut self) {
        self.item_check.migrate();
        migrate_gear(&mut self.my_gear);
    }
}

#[derive(Default)]
/// The settings in memory: None until first read. The windows are created (and can ask for the
/// settings) before the app's setup runs, so whoever reads them first loads them from the file:
/// never the defaults, which a save would then write over the user's settings.
pub struct SettingsState(pub Mutex<Option<Settings>>);

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join("settings.json"))
}

/// Settings file of the app's former name (OverlayPoe2), copied over on first run.
fn legacy_settings_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    Some(dir.parent()?.join("com.overlaypoe2.app").join("settings.json"))
}

/// Reads and parses a settings file. A read that fails (file briefly locked, by an antivirus or
/// the installer) is tried again a few times.
/// The weapon set slots ("Weapon 1", "Offhand 1", "Weapon 2", "Offhand 2") an item type can take.
/// Same lists as src/item/gear-slots.ts.
fn weapon_slots(class: &str) -> Option<&'static [&'static str]> {
    const TWO_HANDED: [&str; 8] = ["Two Hand Swords", "Two Hand Axes", "Two Hand Maces", "Quarterstaves", "Staves", "Bows", "Crossbows", "Talismans"];
    const ONE_HANDED: [&str; 10] = ["One Hand Swords", "One Hand Axes", "One Hand Maces", "Spears", "Claws", "Daggers", "Flails", "Wands", "Sceptres", "Traps"];
    const OFF_HAND: [&str; 4] = ["Shields", "Bucklers", "Foci", "Quivers"];
    if TWO_HANDED.contains(&class) {
        Some(&["Weapon 1", "Weapon 2"])
    } else if ONE_HANDED.contains(&class) {
        Some(&["Weapon 1", "Offhand 1", "Weapon 2", "Offhand 2"])
    } else if OFF_HAND.contains(&class) {
        Some(&["Offhand 1", "Offhand 2"])
    } else {
        None
    }
}

/// Weapons saved by 0.3.19 and 0.3.20 under their own type ("Daggers", "Daggers #2") move to the
/// weapon set slots, each to the first free one it can take. If no legal slot is free, the item
/// stays under its original key instead of being dropped.
fn migrate_gear(gear: &mut std::collections::HashMap<String, String>) {
    let mut old: Vec<String> = gear.keys().filter(|k| weapon_slots(k.trim_end_matches(" #2")).is_some()).cloned().collect();
    old.sort();
    for key in old {
        let slots = weapon_slots(key.trim_end_matches(" #2")).unwrap_or(&[]);
        let free = slots.iter().find(|s| !gear.contains_key(**s)).copied();
        if let Some(free) = free
            && let Some(text) = gear.remove(&key)
        {
            gear.insert(free.to_string(), text);
        }
    }
}

fn read_settings(path: &Path) -> Result<Settings, String> {
    let mut last = String::new();
    for attempt in 0..5 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        match fs::read_to_string(path) {
            Ok(text) => {
                let mut settings: Settings = serde_json::from_str(&text).map_err(|e| format!("unreadable ({e})"))?;
                settings.migrate();
                return Ok(settings);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("missing".into()),
            Err(e) => last = format!("can't be read ({e})"),
        }
    }
    Err(last)
}

/// Loads the settings. They are never lost silently: a settings.json that can't be used is kept
/// as settings.broken.json, and the copy of the last good one (settings.backup.json, made at
/// each start) is used instead. Every step goes to the log.
pub fn load(app: &AppHandle) -> Settings {
    // Can run before the app's setup (a window asked first): the log must be ready.
    log::init(app);
    if let (Some(path), Some(legacy)) = (settings_path(app), legacy_settings_path(app))
        && !path.exists()
        && legacy.exists()
    {
        let _ = path.parent().map(fs::create_dir_all);
        let _ = fs::copy(&legacy, &path);
    }
    let Some(path) = settings_path(app) else {
        log::line("Settings: no config folder, defaults used.");
        return Settings::default();
    };
    let new_install = !path.exists();
    let backup = path.with_file_name("settings.backup.json");
    match read_settings(&path) {
        Ok(settings) => {
            let _ = fs::copy(&path, &backup);
            log::line("Settings loaded.");
            return settings;
        }
        Err(e) => {
            log::line(format!("Settings: settings.json {e}."));
            if path.exists() {
                let _ = fs::copy(&path, path.with_file_name("settings.broken.json"));
                log::line("Settings: settings.json kept as settings.broken.json.");
            }
        }
    }
    // An interrupted save leaves its temporary file; then the last good copy.
    for (name, file) in [("settings.json.tmp", path.with_extension("json.tmp")), ("settings.backup.json", backup)] {
        if let Ok(settings) = read_settings(&file) {
            log::line(format!("Settings restored from {name}."));
            return settings;
        }
    }
    log::line("Settings: defaults used.");
    let mut settings = Settings::default();
    if new_install {
        settings.last_seen_version = app.package_info().version.to_string();
    }
    settings
}

/// Reads a targeted slice of the current settings without cloning the entire struct.
pub fn with_current<R>(app: &AppHandle, f: impl FnOnce(&Settings) -> R) -> R {
    let state = app.state::<SettingsState>();
    let mut settings = state.0.lock().unwrap_or_else(|e| e.into_inner());
    f(settings.get_or_insert_with(|| load(app)))
}

pub fn current(app: &AppHandle) -> Settings {
    with_current(app, Clone::clone)
}

pub fn screen_read_enabled(app: &AppHandle) -> bool {
    with_current(app, |s| s.screen_read)
}

pub fn screen_read_flags(app: &AppHandle) -> (bool, bool) {
    with_current(app, |s| (s.screen_read, s.screen_read_follow))
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> Settings {
    current(&app)
}

/// Saves what a window changed: from `base` (the settings it read) to `settings`, over the settings
/// as they are now under WRITE_LOCK, so what another window saved meanwhile is kept. Returns the
/// settings as saved.
#[tauri::command]
pub async fn save_settings(app: AppHandle, settings: Settings, base: Settings) -> Result<Settings, String> {
    tauri::async_runtime::spawn_blocking(move || save_changes(&app, &base, &settings))
        .await
        .map_err(|e| e.to_string())?
}

/// Merges permitted overlay/text-colour fields into the latest settings under WRITE_LOCK,
/// persists them off the UI thread, updates in-memory state, and emits `settings-changed`.
#[tauri::command]
pub async fn patch_overlay_settings(app: AppHandle, patch: OverlayPatch) -> Result<Settings, String> {
    tauri::async_runtime::spawn_blocking(move || update(&app, |next| patch.apply(next)))
        .await
        .map_err(|e| e.to_string())?
}

fn save_changes(app: &AppHandle, base: &Settings, next: &Settings) -> Result<Settings, String> {
    let base = serde_json::to_value(base).map_err(|e| e.to_string())?;
    let next = serde_json::to_value(next).map_err(|e| e.to_string())?;
    try_update(app, |current| {
        *current = with_changes(current, &base, &next)?;
        Ok(())
    })
}

/// `current` with the changes from `base` to `next` (both as JSON).
fn with_changes(current: &Settings, base: &serde_json::Value, next: &serde_json::Value) -> Result<Settings, String> {
    let mut merged = serde_json::to_value(current).map_err(|e| e.to_string())?;
    merge_changes(&mut merged, base, next);
    serde_json::from_value(merged).map_err(|e| e.to_string())
}

/// Applies to `current` what changed from `base` to `next`: objects key by key (a key gone from
/// `next` is removed), lists of objects (build profiles, verdicts) item by item while none was added
/// or removed, anything else whole. What only `current` changed (another window's save) is kept.
fn merge_changes(current: &mut serde_json::Value, base: &serde_json::Value, next: &serde_json::Value) {
    use serde_json::Value;
    match (current, base, next) {
        (Value::Object(current), Value::Object(base), Value::Object(next)) => {
            for (key, value) in next {
                match base.get(key) {
                    Some(old) if old == value => {}
                    Some(old) if current.contains_key(key) => merge_changes(&mut current[key], old, value),
                    _ => {
                        current.insert(key.clone(), value.clone());
                    }
                }
            }
            for key in base.keys() {
                if !next.contains_key(key) {
                    current.remove(key);
                }
            }
        }
        (Value::Array(current), Value::Array(base), Value::Array(next))
            if current.len() == base.len() && base.len() == next.len() && base.iter().all(Value::is_object) =>
        {
            for ((current, old), value) in current.iter_mut().zip(base).zip(next) {
                if old != value {
                    merge_changes(current, old, value);
                }
            }
        }
        (current, _, next) => *current = next.clone(),
    }
}

/// Atomically updates the latest settings under WRITE_LOCK, persists to disk, updates memory, and emits.
pub fn update(app: &AppHandle, apply: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
    try_update(app, |next| {
        apply(next);
        Ok(())
    })
}

/// Like `update`, but lets `apply` fail before anything is written to disk or emitted.
pub fn try_update(app: &AppHandle, apply: impl FnOnce(&mut Settings) -> Result<(), String>) -> Result<Settings, String> {
    let result = (|| -> Result<Settings, String> {
        let (next, hide_labels) = {
            let _write_guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut next = current(app);
            apply(&mut next)?;
            next.item_check.levels_version = ItemCheck::LEVELS_VERSION;
            let hide_labels = write_settings_locked(app, &next)?;
            (next, hide_labels)
        };
        if hide_labels {
            crate::labels::hide_labels(app.clone());
        }
        Ok(next)
    })();
    log_save_result(&result);
    result
}

fn log_save_result<T>(result: &Result<T, String>) {
    match result {
        Ok(_) if !SAVED_ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) => log::line("Settings saved."),
        Ok(_) => {}
        Err(e) => log::line(format!("Settings NOT saved: {e}")),
    }
    if crate::debug::on() {
        match result {
            Ok(_) => crate::debug::line("[settings] saved"),
            Err(e) => crate::debug::line(format!("[settings] NOT saved: {e}")),
        }
    }
}

/// First save of this run already logged (the next ones aren't, only failures).
static SAVED_ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Serialises disk writes so concurrent saves never race on settings.json.tmp or emit out of order.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

fn write_settings_file(path: &Path, json: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // Write then rename, so a crash mid-write never leaves a truncated settings file.
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    // An antivirus scanning the new file can hold it a moment: try the rename again.
    let mut renamed = fs::rename(&tmp, path);
    for _ in 0..10 {
        if renamed.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        renamed = fs::rename(&tmp, path);
    }
    renamed.map_err(|e| e.to_string())
}

/// Writes, updates SettingsState, and emits while the caller holds WRITE_LOCK.
/// Never acquires WRITE_LOCK itself and keeps SettingsState locked only for the in-memory swap.
fn write_settings_locked(app: &AppHandle, settings: &Settings) -> Result<bool, String> {
    let path = settings_path(app).ok_or("no config folder")?;
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    write_settings_file(&path, &json)?;
    let hide_labels = {
        let state = app.state::<SettingsState>();
        let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let was_screen_read = guard.as_ref().map_or(true, |s| s.screen_read);
        *guard = Some(settings.clone());
        was_screen_read && !settings.screen_read
    };
    let _ = app.emit("settings-changed", settings);
    Ok(hide_labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DPS and the possible mods are what the overlay is for: shown unless the user hides them.
    #[test]
    fn overlay_shows_every_section_by_default() {
        assert!(Settings::default().overlay.hidden_sections.is_empty());
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.overlay.hidden_sections.is_empty());
    }

    #[test]
    fn weapons_move_to_weapon_sets() {
        let mut gear: std::collections::HashMap<String, String> =
            [("Daggers", "a"), ("Daggers #2", "b"), ("Gloves", "g"), ("Bows", "c")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        migrate_gear(&mut gear);
        assert_eq!(gear.get("Weapon 1").map(String::as_str), Some("c"));
        assert_eq!(gear.get("Offhand 1").map(String::as_str), Some("a"));
        assert_eq!(gear.get("Weapon 2").map(String::as_str), Some("b"));
        assert_eq!(gear.get("Gloves").map(String::as_str), Some("g"));
        assert_eq!(gear.len(), 4);
    }

    #[test]
    fn migrate_gear_retains_weapons_when_no_legal_slot_is_free() {
        let mut gear: std::collections::HashMap<String, String> = [
            ("Bows", "bow"),
            ("Crossbows", "xbow"),
            ("Quarterstaves", "staff"),
            ("Shields", "s1"),
            ("Quivers", "q1"),
            ("Foci", "f1"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .into();
        migrate_gear(&mut gear);
        assert_eq!(gear.get("Weapon 1").map(String::as_str), Some("bow"));
        assert_eq!(gear.get("Weapon 2").map(String::as_str), Some("xbow"));
        assert_eq!(gear.get("Quarterstaves").map(String::as_str), Some("staff"));
        assert_eq!(gear.get("Offhand 1").map(String::as_str), Some("f1"));
        assert_eq!(gear.get("Offhand 2").map(String::as_str), Some("q1"));
        assert_eq!(gear.get("Shields").map(String::as_str), Some("s1"));
        assert_eq!(gear.len(), 6);
    }

    /// A settings file written by 0.1.0 (fewer fields) keeps every value after an update.
    #[test]
    fn old_settings_file_loads() {
        let v010 = r##"{
          "shortcuts": {
            "modCheck": { "code": "KeyD", "vk": 68, "modifiers": ["Alt"], "label": "Alt + D" },
            "keepOpen": { "code": "ShiftLeft", "vk": 160, "modifiers": [], "label": "Shift" },
            "closeOverlay": { "code": "Escape", "vk": 27, "modifiers": [], "label": "Escape" },
            "showWindow": { "code": "F6", "vk": 117, "modifiers": [], "label": "F6" }
          },
          "overlay": { "scale": 1.3, "position": { "x": 40, "y": 80 }, "opacity": 0.8 },
          "language": "fr",
          "showChances": false,
          "unknownFutureField": 1
        }"##;
        let s: Settings = serde_json::from_str(v010).expect("0.1.0 settings must load");
        assert_eq!(s.shortcuts.mod_check.label, "Alt + D");
        assert_eq!(s.shortcuts.show_window.code, "F6");
        assert_eq!(s.overlay.scale, 1.3);
        assert_eq!(s.overlay.position.map(|p| (p.x, p.y)), Some((40, 80)));
        assert_eq!(s.overlay.opacity, 0.8);
        assert_eq!(s.language, "fr");
        assert!(!s.show_chances);
        // Fields added later take their defaults.
        assert!(s.check_updates);
        assert!(s.overlay.two_columns);
        assert_eq!(s.text_colors.can_roll, TextColors::default().can_roll);
    }

    #[test]
    fn read_settings_cases() {
        let dir = std::env::temp_dir().join(format!("lazypoe2-settings-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        assert_eq!(read_settings(&file).unwrap_err(), "missing");
        fs::write(&file, "").unwrap();
        assert!(read_settings(&file).unwrap_err().starts_with("unreadable"));
        fs::write(&file, r#"{"language":"fr","overlay":{"scale":1.2}}"#).unwrap();
        let s = read_settings(&file).unwrap();
        assert_eq!(s.language, "fr");
        // Historical defaults (version 0, before 100 points per T1): migrated once to 300/420.
        // 1) 30001c6 fixture (0-19 / 20-39 / 40+)
        fs::write(&file, r#"{"itemCheck":{"levels":[{"min":0,"max":19,"label":"Bad gear"},{"min":20,"max":39,"label":"Good gear"},{"min":40,"label":"Awesome gear"}]}}"#).unwrap();
        let migrated = read_settings(&file).unwrap();
        assert_eq!(migrated.item_check.levels[1].min, Some(300.0));
        assert_eq!(migrated.item_check.levels_version, ItemCheck::LEVELS_VERSION);
        // 2) 8e16622 defaults (None..20 / 20..40 / 40..None)
        fs::write(&file, r##"{"itemCheck":{"levels":[{"min":null,"max":20,"label":"Bad gear","color":"#ff8a8a"},{"min":20,"max":40,"label":"Good gear","color":"#f0a65a"},{"min":40,"max":null,"label":"Awesome gear","color":"#8fd6a8"}]}}"##).unwrap();
        assert_eq!(read_settings(&file).unwrap().item_check.levels[1].min, Some(300.0));
        // 3) 2b5646c defaults (min-only 0 / 20 / 40)
        fs::write(&file, r#"{"itemCheck":{"levels":[{"min":0,"label":"Bad gear"},{"min":20,"label":"Good gear"},{"min":40,"label":"Awesome gear"}]}}"#).unwrap();
        assert_eq!(read_settings(&file).unwrap().item_check.levels[1].min, Some(300.0));
        // Unversioned custom bounds <= 60 must be preserved on upgrade (never wiped).
        fs::write(&file, r#"{"itemCheck":{"levels":[{"min":0,"max":15,"label":"Low"},{"min":15,"max":35,"label":"Mid"},{"min":35,"label":"Top"}]}}"#).unwrap();
        let unversioned_custom = read_settings(&file).unwrap();
        assert_eq!(unversioned_custom.item_check.levels[0].label, "Low");
        assert_eq!(unversioned_custom.item_check.levels[0].max, Some(15.0));
        assert_eq!(unversioned_custom.item_check.levels[1].max, Some(35.0));
        assert_eq!(unversioned_custom.item_check.levels[2].min, Some(35.0));
        assert_eq!(unversioned_custom.item_check.levels_version, ItemCheck::LEVELS_VERSION);
        // Version 1+ keeps even legacy-looking values if explicitly chosen after migration.
        fs::write(&file, r#"{"itemCheck":{"levelsVersion":1,"levels":[{"min":null,"max":20,"label":"Bad gear"},{"min":20,"max":40,"label":"Good gear"},{"min":40,"max":null,"label":"Awesome gear"}]}}"#).unwrap();
        let v1_kept = read_settings(&file).unwrap();
        assert_eq!(v1_kept.item_check.levels[1].min, Some(20.0));
        fs::write(&file, r#"{"itemCheck":{"levels":[{"min":0,"max":500,"label":"Bad gear"}]}}"#).unwrap();
        assert_eq!(read_settings(&file).unwrap().item_check.levels[0].max, Some(500.0));
        fs::write(&file, r#"{"language":"fr","overlay":{"scale":1.2}}"#).unwrap();
        let s = read_settings(&file).unwrap();
        assert_eq!(s.overlay.scale, 1.2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_gear_score_migration_preserves_custom_colors_and_listing() {
        let mut settings: Settings = serde_json::from_str(
            r##"{
              "itemCheck": {
                "levels": [
                  { "min": null, "max": 20, "label": "Bad gear", "color": "#112233", "listing": "normal" },
                  { "min": 20, "max": 40, "label": "Good gear", "color": "#445566", "listing": "highlight" },
                  { "min": 40, "max": null, "label": "Awesome gear", "color": "", "listing": "" }
                ]
              }
            }"##,
        )
        .unwrap();
        settings.migrate();

        let defaults = ItemCheck::default().levels;
        assert_eq!(settings.item_check.levels_version, ItemCheck::LEVELS_VERSION);
        // Bounds migrated to the 100-pts scale.
        assert_eq!(settings.item_check.levels[0].min, None);
        assert_eq!(settings.item_check.levels[0].max, Some(300.0));
        assert_eq!(settings.item_check.levels[1].min, Some(300.0));
        assert_eq!(settings.item_check.levels[1].max, Some(420.0));
        assert_eq!(settings.item_check.levels[2].min, Some(420.0));
        assert_eq!(settings.item_check.levels[2].max, None);
        // Custom colors and listing looks are preserved; empty ones receive defaults.
        assert_eq!(settings.item_check.levels[0].color, "#112233");
        assert_eq!(settings.item_check.levels[0].listing, "normal");
        assert_eq!(settings.item_check.levels[1].color, "#445566");
        assert_eq!(settings.item_check.levels[1].listing, "highlight");
        assert_eq!(settings.item_check.levels[2].color, defaults[2].color);
        assert_eq!(settings.item_check.levels[2].listing, defaults[2].listing);
    }

    #[test]
    fn overlay_patch_merges_all_permitted_fields_and_preserves_position_and_unrelated_settings() {
        let mut current = Settings::default();
        current.language = "fr".into();
        current.screen_read = true;
        current.overlay.position = Some(Offset { x: 120, y: 240 });

        // Every permitted overlay and textColors field changed from its default, plus forbidden/unrelated fields.
        let patch: OverlayPatch = serde_json::from_str(
            r##"{
              "language": "en",
              "screenRead": false,
              "unknownFutureField": 42,
              "overlay": {
                "scale": 1.4,
                "position": null,
                "opacity": 0.65,
                "hiddenSections": ["dps", "source"],
                "twoColumns": false,
                "currencyBar": false,
                "pinnedStays": false,
                "strikeRemoved": false,
                "unknownOverlayField": true
              },
              "textColors": {
                "currentMods": "#111111",
                "possibleMods": "#222222",
                "canRoll": "#333333",
                "destructive": "#444444",
                "priceBars": "#555555",
                "unknownColorField": "#666666"
              }
            }"##,
        )
        .unwrap();
        patch.apply(&mut current);

        // Exhaustive destructuring ensures any new field added to OverlaySettings or TextColors
        // must be explicitly handled and verified here.
        let OverlaySettings {
            scale,
            position,
            opacity,
            hidden_sections,
            two_columns,
            currency_bar,
            pinned_stays,
            strike_removed,
        } = &current.overlay;
        assert_eq!(*scale, 1.4);
        assert_eq!(position.map(|p| (p.x, p.y)), Some((120, 240)));
        assert_eq!(*opacity, 0.65);
        assert_eq!(hidden_sections.as_slice(), ["dps", "source"]);
        assert!(!*two_columns);
        assert!(!*currency_bar);
        assert!(!*pinned_stays);
        assert!(!*strike_removed);

        let TextColors {
            current_mods,
            possible_mods,
            can_roll,
            destructive,
            price_bars,
        } = &current.text_colors;
        assert_eq!(current_mods, "#111111");
        assert_eq!(possible_mods, "#222222");
        assert_eq!(can_roll, "#333333");
        assert_eq!(destructive, "#444444");
        assert_eq!(price_bars, "#555555");

        // Unrelated top-level fields remain untouched.
        assert_eq!(current.language, "fr");
        assert!(current.screen_read);
    }

    #[test]
    fn serialized_settings_writes_never_corrupt_under_concurrency() {
        let dir = std::env::temp_dir().join(format!("lazypoe2-settings-conc-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");

        let mut handles = Vec::new();
        for t in 0..4 {
            let file = file.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..10 {
                    let mut s = Settings::default();
                    s.overlay.scale = 1.0 + (t * 10 + i) as f64 / 100.0;
                    let json = serde_json::to_string_pretty(&s).unwrap();
                    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    write_settings_file(&file, &json).expect("serialized write");
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let final_settings = read_settings(&file).expect("valid final settings");
        assert!(final_settings.overlay.scale >= 1.0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// `current` once a window saves `next`, made on its copy `base`.
    fn saved_over(current: &Settings, base: &Settings, next: &Settings) -> Settings {
        with_changes(current, &serde_json::to_value(base).unwrap(), &serde_json::to_value(next).unwrap()).unwrap()
    }

    /// Two windows read the same settings; the overlay's save (and the backend's own) came first.
    #[test]
    fn a_save_keeps_what_another_window_saved_meanwhile() {
        let mut base = Settings::default();
        base.my_gear.insert("Boots".into(), "synthetic boots".into());
        base.overlay.position = Some(Offset { x: 10, y: 20 });
        // Saved since: no currency bar, the overlay moved, the item check off, a verdict renamed, a supporter code.
        let mut current = base.clone();
        current.overlay.currency_bar = false;
        current.overlay.position = Some(Offset { x: 300, y: 40 });
        current.item_check.enabled = false;
        current.item_check.levels[0].label = "Poor".into();
        current.supporter = Some(SupporterCode { name: "synthetic".into(), code: "synthetic".into() });
        // The main window's changes on its copy: gear score off, a verdict's bound, the boots removed, the opacity.
        let mut next = base.clone();
        next.item_check.show_score = false;
        next.item_check.levels[1].max = Some(450.0);
        next.my_gear.remove("Boots");
        next.overlay.opacity = 0.7;

        let saved = saved_over(&current, &base, &next);
        assert!(!saved.overlay.currency_bar);
        assert_eq!(saved.overlay.position.map(|p| (p.x, p.y)), Some((300, 40)));
        assert_eq!(saved.overlay.opacity, 0.7);
        assert!(!saved.item_check.enabled);
        assert!(!saved.item_check.show_score);
        assert_eq!(saved.item_check.levels[0].label, "Poor");
        assert_eq!(saved.item_check.levels[1].max, Some(450.0));
        assert_eq!(saved.item_check.levels[1].label, "Good gear");
        assert!(saved.my_gear.is_empty());
        assert_eq!(saved.supporter.as_ref().map(|s| s.name.as_str()), Some("synthetic"));
    }

    /// A save on an old copy of every setting (an options section) changes only what it changed.
    #[test]
    fn an_old_full_copy_never_resets_newer_settings() {
        let base = Settings::default();
        let mut current = base.clone();
        current.last_seen_version = "0.3.23".into();
        current.trade.account = "Synthetic#0001".into();
        current.map_check.profiles[0].danger = vec!["synthetic danger".into()];
        let mut next = base.clone();
        next.language = "fr".into();
        next.map_check.profiles[0].wanted = vec!["synthetic wanted".into()];

        let saved = saved_over(&current, &base, &next);
        assert_eq!(saved.language, "fr");
        assert_eq!(saved.last_seen_version, "0.3.23");
        assert_eq!(saved.trade.account, "Synthetic#0001");
        assert_eq!(saved.map_check.profiles[0].danger, ["synthetic danger"]);
        assert_eq!(saved.map_check.profiles[0].wanted, ["synthetic wanted"]);
    }

    /// Clearing a value, adding a profile or changing a list still works over other windows' changes.
    #[test]
    fn a_save_still_clears_values_and_replaces_lists() {
        let mut base = Settings::default();
        base.overlay.position = Some(Offset { x: 1, y: 2 });
        base.supporter = Some(SupporterCode { name: "synthetic".into(), code: "synthetic".into() });
        let mut current = base.clone();
        current.default_currencies = vec!["chaos".into()];
        current.overlay.position = Some(Offset { x: 5, y: 6 });
        let mut next = base.clone();
        next.overlay.position = None;
        next.supporter = None;
        next.map_check.profiles.push(MapProfile { name: "Second".into(), ..Default::default() });
        next.item_check.score_skip = vec!["Rings".into()];

        let saved = saved_over(&current, &base, &next);
        assert!(saved.overlay.position.is_none());
        assert!(saved.supporter.is_none());
        assert_eq!(saved.default_currencies, ["chaos"]);
        assert_eq!(saved.map_check.profiles.len(), 2);
        assert_eq!(saved.item_check.score_skip, ["Rings"]);
    }
}
