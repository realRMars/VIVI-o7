//! The settings menu's new look, as Darner's F1 menu draws it: the whole
//! picture in a charcoal gradient, the tabs along the top, the rows of the tab
//! on the left and what the row picked does on the right. The rows, their
//! values and what changing them does are the menu's (`super::menu`); this
//! file says which tab and section a row is in and how it all looks.
//!
//! Painted on the processor with GDI (Bahnschrift and Segoe UI) into a
//! picture the size of the output only when something changes, and blended
//! over the game by each pixel's alpha (`larp_gpu::overlay`): the
//! background 20% see-through, the text and the controls solid. The layout
//! is that of a 1920 x 1080 reference, scaled and kept in a 16:9 area in
//! the middle. M switches to the classic panel; if the picture cannot be
//! painted the classic panel is shown instead.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

use larp_game::settings::{Page, When};

use crate::modules::gameinput::mouse;

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, UP};

/// Where the cursor is in the new look.
#[derive(Default)]
pub(super) struct Place {
    pub(super) next_meter: Option<Instant>,
    meter_load: Load,
    draft: std::collections::BTreeMap<Item, usize>,
    pub(super) committing: bool,
    exit_prompt: bool,
    tab: usize,
    /// Per tab: the row picked (an index into the tab's rows).
    row: Vec<usize>,
    /// Per tab, the list's vertical offset in the 1920 × 1080 reference layout.
    scroll: Vec<f32>,
    /// Asking whether to reset the tab's options to their defaults.
    ask_reset: bool,
    /// Choosing a value of the row from its list (Enter opened it): the
    /// value the cursor is on.
    pub(super) choosing: Option<usize>,
    /// The last input came from a pad: its buttons are shown at the foot.
    pub(super) pad: bool,
}

/// A row of a tab: an option (an index into the state's) or the menu's style.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Item {
    Opt(usize),
    Style,
    Console,
    See,
    /// The size of the new look's text.
    Text,
    /// NVIDIA's shader heap.
    Heap,
    /// One of `super::extra::STARTS`.
    Start(usize),
    /// Writes every F10 setting to a shareable `.ini` (`super::share`).
    Export,
    /// Reads such a file, chosen in a dialog, and applies it.
    Import,
    /// The recommended settings for this PC, reviewed before anything changes
    /// (`super::recommend`).
    Recommend,
    /// Starts the game again (two presses).
    Restart,
    /// Keyboard driving.
    KeyboardDriving,
}

struct Section {
    title: &'static str,
    items: Vec<Item>,
}

struct Tab {
    name: &'static str,
    sections: Vec<Section>,
}

/// The tested options' places: tab, then its sections and their keys. A
/// key that is not an option is passed over; `*style` is the menu's style.
const LAYOUT: &[(&str, &[(&str, &[&str])])] = &[
    (
        "look.tab.display",
        &[
            ("look.section.output", &["*console", "+display_mode", "resolution", "frame_rate", "sync_interval"]),
            ("look.section.image", &["gamma", "exposure"]),
            ("look.section.hdr", &["hdr", "hdr_paper_white", "hdr_peak_nits"]),
            ("look.section.effects", &["vignette", "film_grain", "lens_flares"]),
            ("look.section.fov", &["fov_third_on_foot", "fov_third_vehicle", "fov_first_on_foot", "fov_first_vehicle"]),
            ("look.section.language", &["language"]),
            ("look.section.weather", &["weather_fix"]),
            ("look.section.output", &["+stretch"]),
            ("look.section.menu", &["*style", "*see", "*text", "*export", "*import", "*recommend", "*restart"]),
        ],
    ),
    (
        "look.tab.controls",
        &[
            ("look.section.mouse", &["+sensitivity", "+invert_y", "+wheel_invert"]),
            ("look.section.camera", &["first_person", "+vehicle_auto_center"]),
            ("look.section.vehicle", &["*keyboard_driving"]),
            ("look.section.pad", &["+controls", "+prompts", "+ds_triggers", "+ds_trigger_strength", "+ds_lightbar", "+ds_haptics", "+haptics_gain"]),
        ],
    ),
    (
        "look.tab.audio",
        &[("look.section.audio", &["+dry_gain", "+dry_peaks", "+dry_mute"])],
    ),
    (
        "look.tab.hud",
        &[
            ("look.section.indicators", &["+advisor"]),
            (
                "look.section.panels",
                &["+panel_shown", "+perf_overlay", "+panel_corner", "+panel_scale", "+panel_opacity", "+panel_color"],
            ),
            ("look.section.panel_small", &["+panel_small_detail"]),
        ],
    ),
    (
        "look.tab.memory",
        &[("look.section.memory", &["+stream_budget", "+card_budget", "*heap", "nvapi_cvv"])],
    ),
    (
        "look.tab.upscaling",
        &[
            ("look.section.upscaler", &["upscaler", "scaling_mode", "upscaler_mode", "upscaler_sharpening"]),
            ("look.section.detail", &["taa", "texture_detail", "+graphics_preset"]),
        ],
    ),
    (
        "look.tab.frames",
        &[
            ("look.section.generation", &["frame_generation", "frame_generator", "+fg_backend"]),
            ("look.section.compat", &["+mfg_unlocker"]),
            ("look.section.latency", &["reflex"]),
            ("look.section.blur", &["motion_blur", "motion_blur_limit", "motion_blur_scale"]),
        ],
    ),
];

/// The untested options' tabs, by their keys.
const UNTESTED_TABS: [&str; 4] = ["look.tab.quality", "look.tab.shadows", "look.tab.textures", "look.tab.water"];

fn untested_tab(key: &str) -> usize {
    if key.contains("shadow") || key.starts_with("rt_") {
        1
    } else if key.starts_with("water") || key.starts_with("volumetrics") {
        3
    } else if key.starts_with("tex_")
        || key.contains("lod")
        || key.contains("texture")
        || key.contains("mip")
        || key.contains("cull")
        || key.contains("decoration")
        || key == "object_detail_distance"
    {
        2
    } else {
        0
    }
}

fn allow_restart() -> bool {
    static ALLOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALLOW.get_or_init(|| std::env::var_os("SCARLETT_INPUT_BINDING").is_none())
}

/// The tabs with the options there are, every option in one of them.
fn tabs(s: &State) -> Vec<Tab> {
    let find = |key: &str| s.opts.iter().position(|o| o.def.key == key);
    let mut placed = vec![false; s.opts.len()];
    let mut tabs: Vec<Tab> = LAYOUT
        .iter()
        .map(|(name, sections)| Tab {
            name,
            sections: sections
                .iter()
                .map(|(title, keys)| Section {
                    title,
                    items: keys
                        .iter()
                        .filter_map(|&k| {
                            if k == "*style" {
                                return Some(Item::Style);
                            }
                            if k == "*see" {
                                return Some(Item::See);
                            }
                            if k == "*text" {
                                return Some(Item::Text);
                            }
                            if k == "*heap" {
                                return Some(Item::Heap);
                            }
                            if k == "*recommend" {
                                return Some(Item::Recommend);
                            }
                            if k == "*restart" {
                                // The launcher owns this run's process tree and save.
                                // A self-restart would inherit its old inputs and lose the
                                // supervisor when the original process exits.
                                return allow_restart().then_some(Item::Restart);
                            }
                            if k == "*export" {
                                return Some(Item::Export);
                            }
                            if k == "*import" {
                                return Some(Item::Import);
                            }
                            if k == "*keyboard_driving" {
                                return Some(Item::KeyboardDriving);
                            }
                            if let Some(key) = k.strip_prefix('+') {
                                return super::extra::start(key).map(Item::Start);
                            }
                            if k == "*console" {
                                return Some(Item::Console);
                            }
                            let o = find(k).filter(|&o| s.opts[o].def.page == Page::Picture)?;
                            placed[o] = true;
                            Some(Item::Opt(o))
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    // Tested options this layout does not name: under "Other" in the first tab.
    let other: Vec<Item> = (0..s.opts.len())
        .filter(|&o| !placed[o] && s.opts[o].def.page == Page::Picture)
        .map(Item::Opt)
        .collect();
    tabs[0].sections.push(Section { title: "look.section.other", items: other });
    let mut untested: Vec<Vec<Item>> = vec![Vec::new(); UNTESTED_TABS.len()];
    for (o, opt) in s.opts.iter().enumerate() {
        if opt.def.page == Page::Untested {
            untested[untested_tab(opt.def.key)].push(Item::Opt(o));
        }
    }
    for (name, items) in UNTESTED_TABS.iter().zip(untested) {
        tabs.push(Tab { name, sections: vec![Section { title: "look.section.untested", items }] });
    }
    for t in &mut tabs {
        t.sections.retain(|s| !s.items.is_empty());
    }
    tabs.retain(|t| !t.sections.is_empty());
    tabs
}

fn rows(tab: &Tab) -> Vec<Item> {
    tab.sections.iter().flat_map(|s| s.items.iter().copied()).collect()
}

fn t(key: &str) -> &str {
    larp_core::i18n::text(key)
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
/// How many values a row has and the index of the one it has, in the order
/// the help lists them; none for a row whose value is not chosen here.
fn applied_values(s: &State, item: &Item) -> Option<(usize, usize)> {
    match *item {
        Item::Opt(o) if s.opts[o].env.is_none() => Some((s.opts[o].def.choices.len() + 1, menu::index(s.opts[o].wanted))),
        Item::Style => Some((2, usize::from(menu::classic(s)))),
        Item::Text => Some((TEXTS.len(), TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0))),
        Item::Heap => {
            let now = super::extra::asked().or(super::extra::heap().flatten());
            Some((super::extra::HEAPS.len(), super::extra::HEAPS.iter().position(|&mb| Some(mb) == now).unwrap_or(0)))
        }
        Item::Start(i) if !super::extra::fixed(i) => Some((super::extra::STARTS[i].values.len(), super::extra::current(s, i))),
        Item::See => Some((menu::SEES.len(), menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(0))),
        Item::Console if !menu::console_fixed() => Some((2, usize::from(menu::series_s(s)))),
        Item::KeyboardDriving => Some((2, usize::from(mouse::keyboard_driving_wanted()))),
        _ => None,
    }
}

/// A pending choice belongs to the overlay. No writes, resets, or graphics
/// calls are made while scrolling, choosing a value or holding preview.
fn values_of(s: &State, item: &Item) -> Option<(usize, usize)> {
    let (count, current) = applied_values(s, item)?;
    let raw = s.menu.look.draft.get(item).copied().unwrap_or(current);
    if let Item::Opt(i) = *item {
        let effective = menu::pick(raw).or_else(|| menu::inherited(&s.opts[i]));
        return Some((count - 1, menu::index(effective)));
    }
    Some((count, raw))
}

fn stage_choice(s: &mut State, item: Item, to: usize) {
    // Returning to the inherited value cancels an edit. Explicit overrides
    // remain explicit until Reset, even when the current default matches.
    let to = match item {
        Item::Opt(i) if s.opts[i].wanted.is_none()
            && menu::pick(to) == menu::inherited(&s.opts[i]) => 0,
        _ => to,
    };
    stage(s, item, to);
}

fn stage(s: &mut State, item: Item, to: usize) {
    let Some((count, current)) = applied_values(s, &item) else { return };
    if to >= count { return; }
    if current == to {
        s.menu.look.draft.remove(&item);
    } else {
        s.menu.look.draft.insert(item, to);
    }
}

pub(super) fn draft_first_person(s: &mut State, i: usize) {
    let index = s.menu.look.draft.get(&Item::Opt(i)).copied()
        .unwrap_or_else(|| 1 + usize::from(crate::firstperson::on()));
    stage(s, Item::Opt(i), if index == 2 {1} else {2});
}

fn apply_draft(s: &mut State) -> bool {
    apply_with_capacity(s, Capacity::snapshot())
}

fn apply_with_capacity(s: &mut State, cap: Capacity) -> bool {
    if s.menu.look.draft.is_empty() { return true; }
    if let Some(note) = generator_warning(s) {
        s.menu.note = Some(note);
        return false;
    }
    if let Some((&Item::Start(i), _)) = s.menu.look.draft.iter().find(|(item, _)| {
        matches!(item, Item::Start(j) if super::extra::STARTS[*j].key == "graphics_preset")
    }) {
        if s.menu.look.draft.len() != 1 {
            s.menu.note = Some("Apply the graphics preset separately from other edits.".into());
            return false;
        }
        s.menu.look.draft.remove(&Item::Start(i));
        super::extra::toggle_performance_preset(s);
        return true;
    }
    let mut file = s.file.clone();
    let mut save_file = false;
    let count = s.menu.look.draft.len();
    // Validate the whole batch before writing. Memory is advisory: a snapshot
    // cannot price a future allocation, even for a reduction in quality.
    for (&item, &n) in &s.menu.look.draft {
        if !applied_values(s, &item).is_some_and(|(len, _)| n < len) {
            s.menu.note = Some("Not applied. A control became unavailable.".into());
            return false;
        }
        if let Item::Opt(i) = item {
            let opt = &s.opts[i];
            let pick = menu::pick(n);
            let def = opt.def;
            file.set(def.key, pick.map_or("default", |p| def.choices[p].text), def.page);
            save_file = true;
        }
    }
    if save_file && super::save(&s.path, &file.text()).is_err() {
        s.menu.note = Some("Could not save settings. Your edits are still here.".into());
        return false;
    }
    // menu::change runs with the state lock held. Publish the preflighted
    // file once. The manager receives the requested fields as a single batch.
    if save_file { s.file = file; }
    s.menu.look.committing = true;
    s.menu.note = None;
    if let Some((used, budget)) = cap.vram {
        println!("settings       memory used_mib={} budget_mib={}", used / MIB, budget / MIB);
    }
    println!("settings       apply begin count={count}");
    for (item, to) in std::mem::take(&mut s.menu.look.draft) {
        set_to(s, item, to);
    }
    s.menu.look.committing = false;
    println!("settings       apply end");
    if s.menu.note.is_none() { s.menu.note = Some(format!("Applied {count}  /  Hold preview to compare")); }
    true
}

/// Apply and discard are separate from a choice's Enter/A confirmation.
/// While the close sheet is up, no navigation or preview reaches the game.
pub(super) fn draft_input(s: &mut State, pressed: u32) -> bool {
    use menu::{APPLY, DISCARD, TOGGLE};
    let exiting = s.menu.look.exit_prompt;
    if exiting {
        if pressed & (BACK | TOGGLE) != 0 {
            s.menu.look.exit_prompt = false;
        } else if pressed & (DISCARD | RESET) != 0 {
            s.menu.look.draft.clear();
            s.menu.look.exit_prompt = false;
            menu::close(s);
        } else if pressed & APPLY != 0 && pressed & RESET_ALL == 0 {
            s.menu.look.exit_prompt = false;
            if apply_draft(s) { menu::close(s); }
        }
        return true;
    }
    if pressed & DISCARD != 0 {
        s.menu.look.draft.clear();
        s.menu.look.choosing = None;
        s.menu.look.ask_reset = false;
        s.menu.note = Some("Edits discarded".into());
        return true;
    }
    if pressed & APPLY != 0 && pressed & RESET_ALL == 0 {
        if !s.menu.look.ask_reset {
            if let Some(n) = s.menu.look.choosing.take() {
                let all = tabs(s);
                let tab = s.menu.look.tab;
                if let Some(section) = all.get(tab) {
                    let at = s.menu.look.row.get(tab).copied().unwrap_or(0);
                    if let Some(item) = rows(section).get(at) { stage_choice(s, *item, n); }
                }
            }
            apply_draft(s);
        }
        return true;
    }
    if !s.menu.look.draft.is_empty() && (pressed & TOGGLE != 0 ||
        (pressed & BACK != 0 && !s.menu.look.ask_reset && s.menu.look.choosing.is_none())) {
        s.menu.look.exit_prompt = true;
        s.menu.look.choosing = None;
        s.menu.look.ask_reset = false;

        return true;
    }
    false
}

/// The row given its value `to`, an index as [`values_of`] counts.
fn set_to(s: &mut State, item: Item, to: usize) {
    match item {
        Item::Opt(o) => {
            if menu::index(s.opts[o].wanted) != to {
                menu::change(s, o, menu::pick(to));
            }
        }
        Item::Style => {
            if (to == 1) != menu::classic(s) {
                menu::switch_style(s);
            }
        }
        Item::Text => menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0)),
        Item::Heap => {
            let mb = super::extra::HEAPS[to];
            let now = super::extra::asked().or(super::extra::heap().flatten());
            if Some(mb) != now && !super::extra::set_heap(mb) {
                s.menu.note = Some(t("look.heap.refused").to_owned());
            }
        }
        Item::Start(i) => {
            if super::extra::current(s, i) != to {
                super::extra::set(s, i, to);
            }
        }
        Item::See => menu::set_see(s, menu::SEES[to]),
        Item::Console => {
            if (to == 1) != menu::series_s(s) {
                menu::switch_console(s);
            }
        }
        Item::KeyboardDriving => menu::set_keyboard_driving(s, to != 0),
        Item::Restart | Item::Export | Item::Import | Item::Recommend => {}
    }
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
pub(super) fn act_on(s: &mut State, act: u32) {
    let tabs = tabs(s);
    let n = tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = s.menu.look.tab.min(n - 1);
    let tab = s.menu.look.tab;
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row[tab].min(list.len().saturating_sub(1));
    let armed = s.menu.note.as_deref() == Some(t("look.restart.again"));
    s.menu.note = None;
    // Reset the tab? Yes or no, nothing else.
    if s.menu.look.ask_reset {
        if act & CONFIRM != 0 {
            for item in &list {
                if let Item::Opt(o) = *item
                    && s.opts[o].env.is_none()
                {
                    stage(s, Item::Opt(o), 0);
                }
            }
            s.menu.look.ask_reset = false;
        } else if act & BACK != 0 {
            s.menu.look.ask_reset = false;
        }
        return;
    }
    // Choosing from the row's list: up and down move, Enter takes, back leaves.
    if let Some(k) = s.menu.look.choosing {
        let Some((n, _)) = list.get(at).and_then(|i| values_of(s, i)) else {
            s.menu.look.choosing = None;
            return;
        };
        if act & RESET != 0 && matches!(list[at], Item::Opt(_)) {
            s.menu.look.choosing = None;
            stage(s, list[at], 0);
        } else if act & (UP | DOWN) != 0 {
            let back = act & UP != 0;
            s.menu.look.choosing = Some(if matches!(list[at], Item::Opt(_)) {
                menu::step_value(n, k, back)
            } else if back { (k + n - 1) % n } else { (k + 1) % n });
        } else if act & CONFIRM != 0 {
            s.menu.look.choosing = None;
            stage_choice(s, list[at], k);
        } else if act & BACK != 0 {
            s.menu.look.choosing = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.look.row[tab] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.look.row[tab] = (at + 1) % list.len();
    } else if act & PREV_PAGE != 0 {
        s.menu.look.tab = (tab + n - 1) % n;
    } else if act & NEXT_PAGE != 0 {
        s.menu.look.tab = (tab + 1) % n;
    } else if act & RESET_ALL != 0 {
        s.menu.look.ask_reset = true;
    } else if act & CONFIRM != 0
        && let Some((n, now)) = list.get(at).and_then(|i| values_of(s, i))
        && n > 2
    {
        s.menu.look.choosing = Some(if matches!(list[at], Item::Opt(_)) { now.max(1) } else { now });
    } else if act & (LEFT | RIGHT | CONFIRM | RESET) != 0 {
        let Some(&item) = list.get(at) else {return};
        if let Some((count, now)) = values_of(s, &item) {
            let to = if act & RESET != 0 {
                match item {
                    Item::Start(i) => super::extra::default_of(&super::extra::STARTS[i]),
                    Item::See => menu::SEES.iter().position(|&v| v == menu::SEE_DEFAULT).unwrap_or(2),
                    Item::Heap => return,
                    _ => 0,
                }
            } else if matches!(item, Item::Opt(_)) {
                menu::step_value(count, now, act & LEFT != 0)
            } else if act & LEFT != 0 {
                (now + count - 1) % count
            } else { (now + 1) % count };
            stage_choice(s, item, to);
        } else if act & CONFIRM != 0 {
            if !s.menu.look.draft.is_empty() {
                s.menu.note = Some("Apply or discard your edits first.".into());
                return;
            }
            match item {
                Item::Export => s.menu.note = Some(super::share::export(s)),
                Item::Import => s.menu.note = Some(super::share::start_import(s)),
                Item::Recommend => { super::recommend::open(s, false); }
                Item::Restart if !armed => s.menu.note = Some(t("look.restart.again").to_owned()),
                Item::Restart => {
                    if !super::extra::restart() {s.menu.note = Some(t("look.restart.failed").to_owned());}
                }
                Item::Console => s.menu.note = Some(t("look.console.cli").to_owned()),
                Item::Start(_) => s.menu.note = Some(t("look.start.fixed").to_owned()),
                Item::Opt(o) => {
                    if let Some(var) = s.opts[o].def.env {
                        s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var]));
                    }
                }
                _ => {}
            }
        }

    } else if act & BACK != 0 {
        menu::close(s);
    }
}

/// A row's control at the right of the list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    /// Off or on, as a switch.
    Switch(bool),
    /// One of a list: the value, its place ("2 / 5") and both arrows.
    Choice,
}

/// A line of the list as it is laid out.
#[derive(Clone)]
enum Line {
    Heading(String),
    Row { label: String, value: String, values: Vec<String>, control: Control, dim: bool, pending: bool },
}

const LIST_TOP: f32 = 171.0;
const LIST_BOTTOM: f32 = 850.0;

#[derive(Clone)]
struct ListLayout {
    bounds: Vec<(f32, f32)>,
    scroll: f32,
}

impl ListLayout {
    fn new(lines: &[Line], picked: usize, previous: f32) -> Self {
        let mut y = LIST_TOP;
        let mut bounds = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            if i > 0 && matches!(line, Line::Heading(_)) {
                y += 30.0;
            }
            bounds.push((y, y + 68.0));
            y += 68.0;
        }
        let mut scroll = previous.clamp(0.0, (y - LIST_BOTTOM).max(0.0));
        if let Some(&(start, end)) = bounds.get(picked) {
            // Keep a section heading with its first row when scrolling back up.
            let start = if picked > 0 && matches!(lines[picked - 1], Line::Heading(_)) {
                bounds[picked - 1].0
            } else {
                start
            };
            scroll = scroll.clamp(end - LIST_BOTTOM, start - LIST_TOP);
        }
        Self { bounds, scroll }
    }
}

/// What the picture shows, read from the state under its lock, so that the
/// painting (at the present) needs nothing of it.
#[derive(Clone)]
struct View {
    load: Load,
    edits: usize,
    exit_prompt: bool,
    chinese: bool,
    title: String,
    tabs: Vec<String>,
    tab: usize,
    lines: Vec<Line>,
    layout: ListLayout,
    picked: usize,
    help_title: String,
    help_text: String,
    default_label: Option<String>,
    options: Vec<(String, bool)>,
    /// The option the cursor is on while a value is chosen from the list.
    pub(super) choosing: Option<usize>,
    notes: Vec<String>,
    foot_note: Option<String>,
    pad: bool,
    ask_reset: bool,
    see: u8,
    /// The text's own scale (letters and button prompts, not the layout).
    text: f32,
    words: Words,
}

/// The look's own words in the language shown.
#[derive(Clone)]
struct Words {
    options: String,
    buttons: [(String, char); 5],
    reset_title: String,
    reset_text: String,
    yes: String,
    no: String,
}

fn upper(text: &str, chinese: bool) -> String {
    if chinese { text.to_owned() } else { text.to_uppercase() }
}

/// The sizes of the new look's text: kept value, message key, scale (as Darner's).
const TEXTS: [(&str, &str, f32); 4] =
    [("small", "look.text.small", 1.0), ("medium", "look.text.medium", 1.12), ("large", "look.text.large", 1.25), ("xlarge", "look.text.xlarge", 1.4)];

fn text_size(s: &State) -> (&'static str, &'static str, f32) {
    let kept = menu::value(s, "text");
    TEXTS.iter().copied().find(|t| Some(t.0) == kept.as_deref()).unwrap_or(TEXTS[0])
}

/// The text size kept in the menu's file, by its name (`small` when none).
pub(super) fn text_name(s: &State) -> &'static str {
    text_size(s).0
}

/// The names of the text sizes, the default first.
pub(super) fn text_names() -> Vec<&'static str> {
    TEXTS.iter().map(|t| t.0).collect()
}

fn heap_name(mb: Option<u32>) -> String {
    match mb {
        Some(mb) => format!("{mb} MiB"),
        None => format!("512 MiB ({})", t("look.heap.driver_default")),
    }
}

fn console_name(series_s: bool) -> &'static str {
    if series_s { "Xbox Series S" } else { "Xbox Series X" }
}

// A launch override can be fractional. Show the same bounded value as
// the DSP even if there is a different preference in the menu file.
fn gain_override(o: &super::extra::Start, fixed: bool) -> Option<String> {
    (o.key == "dry_gain" && fixed).then(|| {
        let value = std::env::var("LARP_DSP_DRY_GAIN_DB").ok();
        let db = crate::modules::dsp::dry_gain_db(value.as_deref());
        if db == 0.0 { "0 dB".to_owned() } else { format!("{db:+} dB") }
    })
}

fn view(s: &mut State) -> View {
    let chinese = larp_core::i18n::language().starts_with("zh");
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    let style_words = [t("look.menu_style.new").to_owned(), t("look.menu_style.classic").to_owned()];
    let console_words = [console_name(false).to_owned(), console_name(true).to_owned()];
    let mut lines = Vec::new();
    let mut picked = 0;
    let mut n = 0;
    let mut pending_any = false;
    for section in &tabs[tab].sections {
        lines.push(Line::Heading(upper(t(section.title), chinese)));
        for item in &section.items {
            if n == at {
                picked = lines.len();
            }
            n += 1;
            lines.push(match *item {
                Item::Style => Line::Row {
                    label: t("look.menu_style.label").to_owned(),
                    value: style_words[usize::from(menu::classic(s))].clone(),
                    values: style_words.to_vec(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Export => Line::Row {
                    label: t("look.share.export.label").to_owned(),
                    value: t("look.share.export.value").to_owned(),
                    values: vec![t("look.share.export.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Import => Line::Row {
                    label: t("look.share.import.label").to_owned(),
                    value: t("look.share.import.value").to_owned(),
                    values: vec![t("look.share.import.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Recommend => Line::Row {
                    label: t("recommend.row.label").to_owned(),
                    value: t("recommend.row.value").to_owned(),
                    values: vec![t("recommend.row.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Restart => Line::Row {
                    label: t("look.restart.label").to_owned(),
                    value: t("look.restart.value").to_owned(),
                    values: vec![t("look.restart.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::KeyboardDriving => {
                    let on = mouse::keyboard_driving_wanted();
                    // (Never pending a restart: it applies at once, or this build does not have it.)
                    Line::Row {
                        label: t("controls.keyboard_driving.label").to_owned(),
                        value: t(if on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                        values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                        control: Control::Switch(on),
                        dim: false,
                        pending: false,
                    }
                }
                Item::Text => Line::Row {
                    label: t("look.text.label").to_owned(),
                    value: t(text_size(s).1).to_owned(),
                    values: TEXTS.iter().map(|x| t(x.1).to_owned()).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Heap => {
                    let read = super::extra::heap();
                    let pending = super::extra::asked().is_some_and(|a| Some(Some(a)) != read);
                    pending_any |= pending;
                    let shown = super::extra::asked().map(Some).or(read);
                    Line::Row {
                        label: t("look.heap.label").to_owned(),
                        value: shown.map_or_else(|| t("look.heap.unknown").to_owned(), heap_name),
                        values: super::extra::HEAPS.iter().map(|&mb| heap_name(Some(mb))).collect(),
                        control: Control::Choice,
                        dim: read.is_none(),
                        pending,
                    }
                }
                Item::Start(i) => {
                    let o = &super::extra::STARTS[i];
                    let at = super::extra::current(s, i);
                    let fixed = super::extra::fixed(i);
                    let values: Vec<String> = o.values.iter().map(|v| super::extra::name(v.1).to_owned()).collect();
                    let off_on = o.values.len() == 2 && o.values.iter().all(|v| v.1.starts_with("menu.choice.o"));
                    Line::Row {
                        label: t(&format!("look.start.{}.label", o.key)).to_owned(),
                        value: gain_override(o, fixed).unwrap_or_else(|| values[at].clone()),
                        control: if off_on { Control::Switch(matches!(o.values[at].0, "1" | "on")) } else { Control::Choice },
                        values,
                        dim: fixed,
                        pending: false,
                    }
                }
                Item::See => Line::Row {
                    label: t("look.see.label").to_owned(),
                    value: format!("{} %", menu::see(s)),
                    values: menu::SEES.iter().map(|v| format!("{v} %")).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Console => {
                    let chosen = menu::series_s(s);
                    let running = crate::console::current() == crate::console::Console::SeriesS;
                    let pending = !menu::console_fixed() && chosen != running;
                    pending_any |= pending;
                    Line::Row {
                        label: t("look.console.label").to_owned(),
                        value: console_words[usize::from(chosen)].clone(),
                        values: console_words.to_vec(),
                        control: Control::Choice,
                        dim: menu::console_fixed(),
                        pending,
                    }
                }
                Item::Opt(o) => {
                    let opt = &s.opts[o];
                    let label = menu::setting_label(opt.def).to_owned();
                    match &opt.env {
                        Some((text, _)) => Line::Row {
                            label,
                            value: text.clone(),
                            values: vec![text.clone()],
                            control: Control::Choice,
                            dim: true,
                            pending: false,
                        },
                        None => {
                            let selected = s.menu.look.draft.get(&Item::Opt(o)).map_or(opt.wanted, |&n| menu::pick(n));
                            let resolved = selected.or_else(|| menu::inherited(opt));
                            let control = match resolved {
                                Some(i) if opt.def.choices.iter().map(|c| c.text).eq(["off", "on"]) => Control::Switch(i == 1),
                                _ => Control::Choice,
                            };
                            let pending = opt.wanted != opt.running && matches!(opt.when(s.live), When::Start(_));
                            pending_any |= pending;
                            let values = (0..opt.def.choices.len())
                                .map(|i| with_size(s, opt, Some(i), opt.display_text(Some(i)))).collect();
                            let value = with_size(s, opt, resolved, menu::value_label(opt, selected));
                            Line::Row { label, value, values, control, dim: unused(s, opt), pending }
                        }
                    }
                }
            });
        }
    }
    for (item, line) in list.iter().zip(lines.iter_mut().filter(|l| matches!(l, Line::Row{..}))) {
        if let Some(&n) = s.menu.look.draft.get(item)
            && let Line::Row { label, value, values, control, .. } = line {
            label.insert_str(0, "* ");
            if !matches!(item, Item::Opt(_)) && let Some(choice) = values.get(n) {
                *value = choice.clone();
                if let Control::Switch(on) = control {
                    *on = match *item {
                        Item::Start(i) => matches!(super::extra::STARTS[i].values[n].0, "1" | "on"),
                        _ => n != 0,
                    };
                }
            }
        }
    }
    let default_label = match list.get(at) {
        Some(&Item::Opt(i)) => Some(menu::default_caption(&s.opts[i])),
        Some(&Item::Start(i)) => {
            let o = &super::extra::STARTS[i];
            let v = super::extra::default_of(o);
            o.values.get(v).map(|entry| format!("{} · {}", t("look.default.layer_name"), super::extra::name(entry.1)))
        }
        _ => None,
    };
    let (help_title, help_text, mut options, mut notes) = match list.get(at) {
        Some(Item::Style) => (
            t("look.menu_style.label").to_owned(),
            t("look.menu_style.about").to_owned(),
            vec![(style_words[0].clone(), !menu::classic(s)), (style_words[1].clone(), menu::classic(s))],
            Vec::new(),
        ),
        Some(Item::Export) => (
            t("look.share.export.label").to_owned(),
            larp_core::i18n::format("look.share.export.about", &[&super::share::FILE_NAME]),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Import) => (
            t("look.share.import.label").to_owned(),
            t("look.share.import.about").to_owned(),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Recommend) => (
            t("recommend.row.label").to_owned(),
            t("recommend.row.about").to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(Item::Restart) => (
            t("look.restart.label").to_owned(),
            t("look.restart.about").to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(Item::KeyboardDriving) => (
            t("controls.keyboard_driving.label").to_owned(),
            t("controls.about.keyboard_driving").to_owned(),
            vec![
                (t("menu.choice.off").to_owned(), !mouse::keyboard_driving_wanted()),
                (t("menu.choice.on").to_owned(), mouse::keyboard_driving_wanted()),
            ],
            Vec::new(),
        ),
        Some(Item::Text) => (
            t("look.text.label").to_owned(),
            t("look.text.about").to_owned(),
            TEXTS.iter().map(|x| (t(x.1).to_owned(), x.0 == text_size(s).0)).collect(),
            Vec::new(),
        ),
        Some(Item::Heap) => {
            let read = super::extra::heap();
            let mut notes = vec![t("look.heap.admin").to_owned()];
            if read.is_none() {
                notes.push(t("look.heap.unknown").to_owned());
            }
            if let Some(a) = super::extra::asked() {
                notes.push(format!("\t{}", larp_core::i18n::format("look.heap.asked", &[&heap_name(Some(a))])));
            }
            (
                t("look.heap.label").to_owned(),
                t("look.heap.about").to_owned(),
                super::extra::HEAPS.iter().map(|&mb| (heap_name(Some(mb)), read == Some(Some(mb)))).collect(),
                notes,
            )
        }
        Some(&Item::Start(i)) => {
            let o = &super::extra::STARTS[i];
            let at = super::extra::current(s, i);
            let fixed = super::extra::fixed(i);
            let mut notes = if matches!(o.key, "dry_gain" | "dry_peaks" | "dry_mute") {
                if fixed { Vec::new() } else { vec![t("menu.effect.now").to_owned()] }
            } else if matches!(
                o.key,
                "display_mode"
                    | "graphics_preset"
                    | "ds_trigger_strength"
                    | "ds_lightbar"
                    | "haptics_gain"
                    | "sensitivity"
                    | "invert_y"
                    | "wheel_invert"
            ) || o.key.starts_with("panel_")
                || (o.key == "ds_haptics" && crate::modules::gameinput::dualsense_haptics_live())
                || (o.key == "vehicle_auto_center" && crate::vehicle::auto_center_hook_active())
            {
                Vec::new()
            } else {
                vec![t("look.console.next").to_owned()]
            };
            if fixed {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&o.first.unwrap_or("")]));
            }
            let options = match gain_override(o, fixed) {
                Some(value) => vec![(value, true)],
                None => o.values.iter().enumerate().map(|(j, v)| (super::extra::name(v.1).to_owned(), j == at)).collect(),
            };
            (
                t(&format!("look.start.{}.label", o.key)).to_owned(),
                t(&format!("look.start.{}.about", o.key)).to_owned(),
                options,
                notes,
            )
        }
        Some(Item::See) => (
            t("look.see.label").to_owned(),
            t("look.see.about").to_owned(),
            menu::SEES.iter().map(|&v| (format!("{v} %"), v == menu::see(s))).collect(),
            Vec::new(),
        ),
        Some(Item::Console) => {
            let chosen = menu::series_s(s);
            let running = crate::console::current() == crate::console::Console::SeriesS;
            let mut notes = vec![t("look.console.next").to_owned()];
            if menu::console_fixed() {
                notes.push(t("look.console.cli").to_owned());
            }
            notes.push(format!("\t{}", larp_core::i18n::format("menu.status.this_run", &[&console_name(running)])));
            (
                t("look.console.label").to_owned(),
                t("look.console.about").to_owned(),
                vec![(console_words[0].clone(), !chosen), (console_words[1].clone(), chosen)],
                notes,
            )
        }
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            let active = opt.wanted.or_else(|| menu::inherited(opt));
            let options = (0..opt.def.choices.len()).map(|i|
                (with_size(s, opt, Some(i), opt.display_text(Some(i))), active == Some(i))
            ).collect::<Vec<_>>();
            let mut notes = Vec::new();
            if matches!(opt.def.key, "frame_generator" | "frame_generation") {
                notes.push("Choose a generator and a multiplier, then Apply. Off keeps real frames only.".to_owned());
            }
            if matches!(opt.def.key, "scaling_mode" | "upscaler_mode") {
                let (w, h) = output_size(s);
                notes.push(larp_core::i18n::format("look.res.output", &[&format!("{w} × {h}")]));
                if unused(s, opt) {
                    notes.push(t(if opt.def.key == "scaling_mode" { "look.res.unused_upscaler" } else { "look.res.needs_upscaler" }).to_owned());
                }
            }
            match (&opt.env, opt.def.env) {
                (Some((text, _)), Some(var)) => notes.push(larp_core::i18n::format("menu.effect.env", &[&var, text])),
                _ => {
                    let when = opt.when(s.live);
                    let soon = matches!(when, When::Now | When::Reset);
                    let running = if opt.wanted != opt.running && !soon {
                        larp_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    // A line after a tab: plain help under the highlighted note, in white.
                    notes.push(format!("{}\t{running}", super::file::when_localized(when)));
                }
            }
            // The default has its own caption above the options.
            if s.manager.is_none() && opt.def.target.in_block() {
                notes.push(t("menu.status.no_hooks").to_owned());
            }
            (menu::setting_label(opt.def).to_owned(), menu::setting_about(opt.def).to_owned(), options, notes)
        }
        None => (String::new(), String::new(), Vec::new(), Vec::new()),
    };
    if tabs[tab].sections.iter().any(|s| s.title == "look.section.untested") {
        notes.push(format!("\t{}", t("menu.page_about.untested")));
    }
    if let Some(item) = list.get(at) && let Some(&pending) = s.menu.look.draft.get(item) {
        let active = match *item {
            Item::Opt(o) => menu::pick(pending).or_else(|| menu::inherited(&s.opts[o])),
            _ => Some(pending),
        };
        for (i, (_, selected)) in options.iter_mut().enumerate() { *selected = Some(i) == active; }
        notes.insert(0, "Pending. Press Apply to use this change.".to_owned());
    }
    let foot_note = match &s.menu.note {
        Some(note) => Some(note.clone()),
        None if pending_any => Some(t("look.pending_restart").to_owned()),
        None => None,
    };
    s.menu.look.scroll.resize(tabs.len(), 0.0);
    let layout = ListLayout::new(&lines, picked, s.menu.look.scroll[tab]);
    s.menu.look.scroll[tab] = layout.scroll;
    View {
        chinese,
        load: proposed_load(s, list.get(at)),
        edits: s.menu.look.draft.len(),
        exit_prompt: s.menu.look.exit_prompt,
        title: t("look.title").to_owned(),
        tabs: tabs.iter().map(|t_| upper(t(t_.name), chinese)).collect(),
        tab,
        lines,
        layout,
        picked,
        help_title: upper(&help_title, chinese),
        help_text,
        default_label,
        options,
        choosing: s.menu.look.choosing.and_then(|n| {
            if matches!(list.get(at), Some(Item::Opt(_))) { menu::pick(n) } else { Some(n) }
        }),
        notes,
        foot_note,
        pad: s.menu.look.pad,
        ask_reset: s.menu.look.ask_reset,
        see: menu::see(s),
        text: text_size(s).2,
        words: Words {
            options: t("look.options").to_owned(),
            buttons: [
                (upper(t("look.foot.reset_all"), chinese), 'Y'),
                (upper(t("look.foot.reset_default"), chinese), 'X'),
                (upper(t("look.foot.switch_tab"), chinese), 'T'),
                (upper(t("look.foot.select"), chinese), 'A'),
                (upper(t("look.foot.back"), chinese), 'B'),
            ],
            reset_title: upper(t("look.reset.title"), chinese),
            reset_text: t("look.reset.text").to_owned(),
            yes: upper(t("look.reset.yes"), chinese),
            no: upper(t("look.reset.no"), chinese),
        },
    }
}

fn opt_of<'a>(s: &'a State, key: &str) -> Option<&'a super::Opt> {
    s.opts.iter().find(|o| o.def.key == key)
}

/// The value an option has in the file (the environment's first), if any.
fn value_of(opt: &super::Opt) -> Option<f64> {
    match &opt.env {
        Some((_, v)) => Some(*v),
        None => opt.wanted.map(|i| opt.def.choices[i].value),
    }
}

/// The output size chosen (at the next start), else the console's default.
fn output_size(s: &State) -> (u32, u32) {
    match opt_of(s, "resolution").and_then(value_of) {
        Some(v) => larp_game::settings::size_of(v),
        None if crate::console::current() == crate::console::Console::SeriesS => (1920, 1080),
        None => (3840, 2160),
    }
}

/// Whether DLSS or FSR upscales (the default is the layer's DLSS or FSR).
fn upscaler_on(s: &State) -> bool {
    opt_of(s, "upscaler").and_then(value_of).is_none_or(|v| v != 0.0)
}

/// Whether the option does nothing as the others stand.
fn unused(s: &State, opt: &super::Opt) -> bool {
    match opt.def.key {
        "scaling_mode" => upscaler_on(s),
        "upscaler_mode" => !upscaler_on(s),
        _ => false,
    }
}

// Match the renderer even for native 1080p. Rounding up to 1088
// would report a size the output cannot hold.
fn preview_side(x: u32, ratio: f64) -> u32 {
    ((x as f64 * f64::from(ratio as f32) / 16.0).round() as u32).min(x / 16).max(1) * 16
}

/// The render size of a value of the render scale or of the upscaler's mode,
/// after its name: "2/3 · 1280 × 720".
fn with_size(s: &State, opt: &super::Opt, pick: Option<usize>, text: String) -> String {
    let (w, h) = output_size(s);
    let size = match opt.def.key {
        "scaling_mode" => {
            let i = match pick {
                Some(i) => Some(i),
                None => opt.title.map(|v| v as usize),
            };
            i.and_then(|i| opt.def.choices.get(i)).and_then(|c| {
                let (a, b) = c.text.split_once('/')?;
                let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
                Some(((w as f64 * a / b).round() as u32, (h as f64 * a / b).round() as u32))
            })
        }
        "upscaler_mode" => {
            let r = match &opt.env {
                Some((_, v)) => *v,
                None => pick.map_or(0.5, |i| opt.def.choices[i].value),
            };
            let side = |x| preview_side(x, r);
            Some((side(w), side(h)))
        }
        _ => None,
    };
    match size {
        Some((a, b)) => format!("{text} · {a} × {b}"),
        None => text,
    }
}

/// Shows the menu as it stands in the new look, from the next present on.
/// False if it cannot be (the caller shows the classic panel).
pub(super) fn show(s: &mut State) -> bool {
    if s.opts.is_empty() {
        return false;
    }
    let v = view(s);
    // A first painting here, small, tells whether GDI paints at all.
    if paint(&v, 320, 180).is_none() {
        return false;
    }
    s.menu.look.meter_load = v.load;
    larp_gpu::overlay::show_painted(Arc::new(move |w, h| paint(&v, w, h)));
    s.menu.look.next_meter = Some(Instant::now());
    refresh_meters(s, Instant::now());
    true
}

/// Called from normal input polling only while visible. No worker, timer or
/// full-menu repaint. Apply always makes a new query regardless of this sample.
pub(super) fn refresh_meters(s: &mut State, now: Instant) {
    if !s.menu.look.next_meter.is_some_and(|due| now >= due) { return; }
    s.menu.look.next_meter = Some(now + Duration::from_secs(1));
    let cap = Capacity::snapshot();
    let load = s.menu.look.meter_load;
    larp_gpu::overlay::show_meters(Arc::new(move |w, h| paint_meters(cap, load, w, h)));
}

// ---------------------------------------------------------------- painting

type Rgb = (u8, u8, u8);

const BASE_TL: Rgb = (0x14, 0x19, 0x1F);
const BASE_BL: Rgb = (0x07, 0x0A, 0x0E);
const BASE_TR: Rgb = (0x22, 0x30, 0x2C);
const BASE_BR: Rgb = (0x0B, 0x12, 0x18);
const WHITE: Rgb = (0xFF, 0xFF, 0xFF);
const IVORY: Rgb = (0xF6, 0xFA, 0xF0);
const SELECT_END: Rgb = (0xCC, 0xFF, 0x28);
const INK: Rgb = (0x0D, 0x13, 0x10);
const ACCENT: Rgb = (0xC9, 0xFF, 0x00);
const DIM: Rgb = (0xAE, 0xB9, 0xC5);

const TITLE_FACE: &str = "Bahnschrift SemiBold";
const HEAD_FACE: &str = "Bahnschrift SemiBold Condensed";
const BODY_FACE: &str = "Segoe UI";
const CHINESE_FACE: &str = "Microsoft YaHei UI";

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct GdiSize {
    cx: i32,
    cy: i32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateDIBSection(
        hdc: *mut c_void,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
    fn GdiFlush() -> i32;
}

const TRANSPARENT: i32 = 1;
const ANTIALIASED_QUALITY: u32 = 4;
const DEFAULT_CHARSET: u32 = 1;

type Font = (&'static str, u32, i32);

/// A DIB section to paint on: shapes into its pixels, text with GDI as it
/// comes (GDI leaves the alpha byte of the pixels it touched at 0, which
/// [`Canvas::finish`] makes solid).
struct Canvas {
    dc: *mut c_void,
    bitmap: *mut c_void,
    old: *mut c_void,
    bits: *mut u8,
    w: i32,
    h: i32,
    fonts: HashMap<Font, *mut c_void>,
    chinese: bool,
}

impl Canvas {
    fn new(w: u32, h: u32, chinese: bool) -> Option<Canvas> {
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: size_of::<BitmapInfoHeader>() as u32,
                width: w as i32,
                height: -(h as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        // SAFETY: a DC and a DIB section of our own, released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT);
            Some(Canvas { dc, bitmap, old, bits: bits.cast(), w: w as i32, h: h as i32, fonts: HashMap::new(), chinese })
        }
    }

    fn px(&mut self) -> &mut [u8] {
        // SAFETY: the DIB section's pixels, 4 bytes each, ours while the canvas lives; GDI's
        // drawing so far is finished first.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }

    fn font(&mut self, (face, px, weight): Font) -> *mut c_void {
        let face = if self.chinese { CHINESE_FACE } else { face };
        *self.fonts.entry((face, px, weight)).or_insert_with(|| {
            let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
            // SAFETY: a font of our own, deleted in `drop`.
            unsafe { CreateFontW(-(px as i32), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, name.as_ptr()) }
        })
    }

    fn width(&mut self, text: &str, font: Font) -> f32 {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut size = GdiSize { cx: 0, cy: 0 };
        // SAFETY: our DC and font; the text and size are ours.
        unsafe {
            SelectObject(self.dc, f);
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
        }
        size.cx as f32
    }

    /// Text at `x` with its middle at `mid`.
    fn text(&mut self, x: f32, mid: f32, text: &str, font: Font, (r, g, b): Rgb) {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let top = mid - font.1 as f32 * if font.0 == BODY_FACE { 0.70 } else { 0.62 };
        // SAFETY: our DC and font; the text is ours.
        unsafe {
            SelectObject(self.dc, f);
            SetTextColor(self.dc, u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
            TextOutW(self.dc, x.round() as i32, top.round() as i32, wide.as_ptr(), wide.len() as i32);
        }
    }

    fn text_right(&mut self, right: f32, mid: f32, text: &str, font: Font, rgb: Rgb) {
        let w = self.width(text, font);
        self.text(right - w, mid, text, font, rgb);
    }

    /// `text` cut with "…" to fit `room`.
    fn fitted(&mut self, text: &str, font: Font, room: f32) -> String {
        if self.width(text, font) <= room {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        for n in (0..chars.len()).rev() {
            let cut = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
            if self.width(&cut, font) <= room {
                return cut;
            }
        }
        String::new()
    }

    /// `text` broken into lines no wider than `room`.
    fn wrap(&mut self, text: &str, font: Font, room: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        let cjk = text.chars().any(|c| larp_core::i18n::char_width(c) > 1);
        let pieces: Vec<String> =
            if cjk { text.chars().map(String::from).collect() } else { text.split_whitespace().map(|w| format!("{w} ")).collect() };
        for p in pieces {
            let next = format!("{line}{p}");
            if !line.is_empty() && self.width(next.trim_end(), font) > room {
                lines.push(line.trim_end().to_owned());
                line = p;
            } else {
                line = next;
            }
        }
        if !line.trim().is_empty() {
            lines.push(line.trim_end().to_owned());
        }
        lines
    }

    /// `rgb` over pixel `(x, y)` by `a`; `solid`: the pixel becomes as solid as that much of it.
    fn put(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, (r, g, b): Rgb, a: f32, solid: bool) {
        if x < 0 || y < 0 || x >= w || y >= h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = (y * w + x) as usize * 4;
        let p = &mut px[i..i + 4];
        p[0] = mix(p[0], b, a);
        p[1] = mix(p[1], g, a);
        p[2] = mix(p[2], r, a);
        if solid {
            let old = if p[3] == 0 { 255.0 } else { f32::from(p[3]) };
            p[3] = (old + (255.0 - old) * a).round().clamp(1.0, 255.0) as u8;
        }
    }

    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgb: Rgb, a: f32, solid: bool) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
            let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
            for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
                let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, rgb, a * cx * cy, solid);
            }
        }
    }

    fn gradient(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, left: Rgb, right: Rgb) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        let span = (x1 - x0).max(1.0);
        for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
            let t = ((x as f32 + 0.5 - x0) / span).clamp(0.0, 1.0);
            let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
            let c = mix_rgb(left, right, t);
            for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
                let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, c, cx * cy, true);
            }
        }
    }

    fn outline(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, rgb: Rgb, a: f32) {
        self.rect(x0, y0, x1, y0 + t, rgb, a, true);
        self.rect(x0, y1 - t, x1, y1, rgb, a, true);
        self.rect(x0, y0 + t, x0 + t, y1 - t, rgb, a, true);
        self.rect(x1 - t, y0 + t, x1, y1 - t, rgb, a, true);
    }

    /// A shape by its signed distance (negative inside) over its box, smoothed at the edge.
    fn shape(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), rgb: Rgb, a: f32, solid: bool, d: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32 - 1).max(0)..(y1.ceil() as i32 + 1).min(h) {
            for x in (x0.floor() as i32 - 1).max(0)..(x1.ceil() as i32 + 1).min(w) {
                let cover = (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    Self::put(px, w, h, x, y, rgb, a * cover, solid);
                }
            }
        }
    }

    fn capsule(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        let r = h / 2.0;
        let (ax, bx, cy) = (x + r, x + w - r, y + r);
        self.shape((x, y, x + w, y + h), rgb, 1.0, true, |px, py| {
            let qx = px.clamp(ax, bx);
            ((px - qx).powi(2) + (py - cy).powi(2)).sqrt() - r
        });
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, rgb: Rgb) {
        self.shape((cx - r, cy - r, cx + r, cy + r), rgb, 1.0, true, |px, py| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r);
    }

    fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, rgb: Rgb) {
        self.shape((cx - r - t, cy - r - t, cx + r + t, cy + r + t), rgb, 1.0, true, |px, py| {
            (((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r).abs() - t / 2.0
        });
    }

    fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), t: f32, rgb: Rgb) {
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let r = t / 2.0;
        let b = (ax.min(bx) - r, ay.min(by) - r, ax.max(bx) + r, ay.max(by) + r);
        self.shape(b, rgb, 1.0, true, |px, py| {
            let s = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            ((px - ax - s * dx).powi(2) + (py - ay - s * dy).powi(2)).sqrt() - r
        });
    }

    /// A chevron pointing left or right, its middle at `(x, y)`, `h` high.
    fn chevron(&mut self, x: f32, y: f32, h: f32, right: bool, rgb: Rgb) {
        let w = h * 0.45 * if right { 1.0 } else { -1.0 };
        let t = (h * 0.13).max(1.4);
        self.line((x - w / 2.0, y - h / 2.0), (x + w / 2.0, y), t, rgb);
        self.line((x + w / 2.0, y), (x - w / 2.0, y + h / 2.0), t, rgb);
    }

    /// The picture as RGBA: GDI's letters (alpha left at 0) made solid.
    fn finish(mut self) -> Vec<[u8; 4]> {
        self.px().chunks_exact(4).map(|p| [p[2], p[1], p[0], if p[3] == 0 { 255 } else { p[3] }]).collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: objects created by `new` and `font`, deselected before deletion.
        unsafe {
            SelectObject(self.dc, self.old);
            for &f in self.fonts.values() {
                DeleteObject(f);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (mix(a.0, b.0, t), mix(a.1, b.1, t), mix(a.2, b.2, t))
}

/// The reference's measures scaled into the picture: `k` reference pixels to one, and the
/// 16:9 area's corner.
#[derive(Clone, Copy)]
struct Geo {
    k: f32,
    ox: f32,
    oy: f32,
    /// The text's own scale ([`TEXTS`]).
    text: f32,
}

impl Geo {
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.k
    }
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.k
    }
    fn s(&self, v: f32) -> f32 {
        v * self.k
    }
    fn px(&self, v: f32) -> u32 {
        (v * self.k * self.text).round().max(8.0) as u32
    }
}

/// A row's control at the right of the list, its middle at `mid`.
#[allow(clippy::too_many_arguments)]
fn draw_control(
    c: &mut Canvas,
    geo: Geo,
    control: Control,
    value: &str,
    values: &[String],
    mid: f32,
    arrow_right: f32,
    picked: bool,
    dim: bool,
    font: Font,
    label_end: f32,
    yes_no: (&str, &str),
) {
    let ink = if picked { INK } else if dim { DIM } else { WHITE };
    let chevron_h = geo.s(17.0);
    match control {
        Control::Switch(on) => {
            // The word, then the switch at the right.
            let (x, wd, ht) = (geo.x(875.0), geo.s(61.0), geo.s(28.0));
            let track = if on { if picked { INK } else { ACCENT } } else { (0x63, 0x6C, 0x73) };
            c.capsule(x, mid - ht / 2.0, wd, ht, track);
            let r = ht / 2.0 - geo.s(3.0);
            let cx = if on { x + wd - ht / 2.0 } else { x + ht / 2.0 };
            c.disc(cx, mid, r, if on && !picked { INK } else { IVORY });
            c.text_right(geo.x(855.0), mid, if on { yes_no.0 } else { yes_no.1 }, font, ink);
        }
        Control::Choice => {
            // As Darner's: the value, its place in the list ("1 / 4"), then both arrows at the right.
            let left = geo.x(arrow_right - 36.0);
            let right = geo.x(arrow_right);
            let at = values.iter().position(|v| v == value);
            let mut end = geo.x(855.0);
            if let (Some(i), true) = (at, values.len() > 1) {
                let count = format!("{}  /  {}", i + 1, values.len());
                c.text_right(end, mid, &count, font, ink);
                end -= c.width(&count, font) + geo.s(26.0);
            }
            let room = (end - label_end - geo.s(40.0)).max(geo.s(200.0));
            let shown = c.fitted(value, font, room);
            c.text_right(end, mid, &shown, font, ink);
            if values.len() > 1 {
                c.chevron(left, mid, chevron_h, false, ink);
                c.chevron(right, mid, chevron_h, true, ink);
            }
        }
    }
}

/// A button's word and its key at the foot, ending at `right`. Where it begins.
#[allow(clippy::too_many_arguments)]
fn foot_button(c: &mut Canvas, geo: Geo, right: f32, mid: f32, word: &str, key: char, pad: bool, px: u32) -> f32 {
    let r = geo.s(17.0) * geo.text;
    let gap = geo.s(14.0) * geo.text;
    let key_font = (HEAD_FACE, geo.px(19.0), 400);
    let boxed = |c: &mut Canvas, k: &str| {
        let kw = c.width(k, key_font);
        let key_w = kw + geo.s(22.0);
        c.outline(right - key_w, mid - r, right, mid + r, geo.s(2.0).max(1.0), WHITE, 1.0);
        c.text(right - key_w + geo.s(11.0), mid, k, key_font, WHITE);
        key_w
    };
    let key_w = if key == 'T' {
        boxed(c, if pad { "LB / RB" } else { "Q / E" })
    } else if pad {
        let cx = right - r;
        c.ring(cx, mid, r - geo.s(1.0), geo.s(2.2), WHITE);
        let k = key.to_string();
        let kf = (HEAD_FACE, geo.px(22.0), 400);
        let kw = c.width(&k, kf);
        c.text(cx - kw / 2.0, mid, &k, kf, WHITE);
        2.0 * r
    } else {
        boxed(
            c,
            match key {
                'A' => "ENTER",
                'X' => "SPACE",
                'Y' => "F",
                _ => "ESC",
            },
        )
    };
    let font = (HEAD_FACE, px, 400);
    let ww = c.width(word, font);
    let x = right - key_w - gap - ww;
    c.text(x, mid, word, font, WHITE);
    x
}

/// A snapshot at a menu interaction, never a polling loop in the render path.
/// Bars represent pressure now. Unloaded assets have no reliable byte quote.
#[derive(Clone, Copy, Default)]
struct Capacity {
    vram: Option<(u64, u64)>,
    // (available bytes, total bytes). A missing reading is never a zero.
    free: [Option<(u64, u64)>; 3],
}

const MIB: u64 = 1 << 20;
const METERS: [&str; 3] = ["VRAM", "RAM", "COMMIT"];

impl Capacity {
    fn snapshot() -> Self {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut mem = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let mut free = [None; 3];
        let vram = larp_gpu::cardmem::menu_capacity();
        free[0] = vram.map(|(used, budget)| (budget.saturating_sub(used), budget));
        // SAFETY: the length is set, and the API fills this local structure.
        if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
            free[1] = (mem.ullTotalPhys > 0).then_some((mem.ullAvailPhys, mem.ullTotalPhys));
            free[2] = (mem.ullTotalPageFile > 0).then_some((mem.ullAvailPageFile, mem.ullTotalPageFile));
        }
        Self { free, vram }
    }

    // The last tenth of a budget is amber. A full bar is red. Neither
    // colour changes what the user can apply, including when over budget.
    fn low(self, i: usize) -> bool {
        self.free[i].is_some_and(|(room, total)| room <= total / 10)
    }
}

// A hint for settings with a known direction of change, never a byte estimate.
fn heavier(key: &str, old: Option<f64>, new: f64) -> bool {
    let Some(v) = old else { return false };
    match key {
        "texture_detail" | "texture_level_bias" => new < v,
        "upscaler_mode" | "frame_generation" | "object_detail_distance" |
        "vehicle_hd_count" | "grass_lod" | "map_msaa" | "water_reflection_res_x" |
        "water_reflection_res_y" | "rt_dynamic_shadows" | "rt_directional_shadows" |
        "rt_lod_light_shadows" | "graphics_quality_preset" |
        "tree_tessellation_enabled" => new > v,
        k if k.ends_with("_quality") || k.starts_with("texture_distance_") => new > v,
        _ => false,
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Load {
    #[default]
    Normal,
    Increase,
    Rebuild,
}

fn load_of(opt: &super::Opt, pick: super::Pick, live: bool) -> Load {
    use larp_game::settings::Target;
    let when = opt.when(live);
    if opt.env.is_some() || opt.wanted == pick || matches!(when, When::Start(_)) {
        return Load::Normal;
    }
    let default = match opt.def.target {
        Target::UpscalerScale => Some(0.5),
        Target::HudScale => Some(1.0),
        Target::HudPlacement | Target::FrameGeneration | Target::TextureDetail => Some(0.0),
        _ => opt.title,
    };
    let old = opt.written().or(default);
    let new = pick.map(|i| opt.def.choices[i].value).or(default);
    if old.is_some() && old == new { return Load::Normal; }
    if when == When::Reset { return Load::Rebuild; }
    if new.is_some_and(|v| heavier(opt.def.key, old, v)) { Load::Increase } else { Load::Normal }
}

fn proposed_load(s: &State, row: Option<&Item>) -> Load {
    let draft = &s.menu.look.draft;
    let selecting = row.zip(s.menu.look.choosing);
    let staged = draft.iter().map(|(item, &n)| (item, n))
        .filter(|(item, _)| Some(*item) != selecting.map(|(key, _)| key));
    staged.chain(selecting).filter_map(|(item, n)| match *item {
        Item::Opt(i) => Some(load_of(&s.opts[i], menu::pick(n), s.live)),
        Item::Start(i) if super::extra::STARTS[i].key == "graphics_preset" => Some(Load::Rebuild),
        _ => None,
    }).max().unwrap_or_default()
}

// Provider and multiplier can be staged in either order. Inspect the pair
// before either the INI or the live runtime sees a change.
fn generator_warning(s: &State) -> Option<String> {
    let draft = &s.menu.look.draft;
    if !draft.keys().any(|item| matches!(*item, Item::Opt(i)
        if matches!(s.opts[i].def.key, "frame_generation" | "frame_generator"))) {
        return None;
    }
    let number = |key: &str| {
        let (i, opt) = s.opts.iter().enumerate().find(|(_, o)| o.def.key == key)?;
        let v = match draft.get(&Item::Opt(i)) {
            Some(&n) => menu::pick(n).map(|j| opt.def.choices[j].value),
            None => value_of(opt),
        };
        Some(v.unwrap_or(0.0) as u32)
    };
    let (provider, count) = (number("frame_generator")?, number("frame_generation")?);
    if !larp_gpu::dlssfg::menu_supports(provider, count) {
        return Some("Not applied. This generator or multiplier is unavailable on this system.".into());
    }
    None
}

fn room_text(cap: Capacity, i: usize) -> String {
    if i == 0 && let Some((used, budget)) = cap.vram && used > budget {
        return format!("{} MiB over", (used - budget).div_ceil(MIB));
    }
    match cap.free[i] {
        None => "Unavailable".into(),
        Some((0, _)) => "0 MiB free".into(),
        Some((room, _)) if room < MIB => "<1 MiB free".into(),
        Some((room, _)) => format!("{} MiB free", room / MIB),
    }
}

fn memory_hint(cap: Capacity, load: Load) -> (String, bool) {
    let warning = if let Some((used, budget)) = cap.vram && used >= budget {
        if used > budget { "Over budget. Stutter or a crash is possible" }
        else { "VRAM full. More use risks stutter or a crash" }
    } else if cap.low(0) {
        "Low VRAM. Going over risks stutter or a crash"
    } else if let Some(i) = (1..3).find(|&i| cap.low(i)) {
        return (format!("Low {}. More use risks stutter or a crash", METERS[i]), true);
    } else if load == Load::Rebuild {
        "Rebuilding graphics can briefly raise VRAM use"
    } else if load == Load::Increase {
        "Exceeding VRAM can cause stutter or a crash"
    } else {
        return ("Live usage before pending changes".into(), false);
    };
    (warning.into(), true)
}

fn paint_meters(cap: Capacity, load: Load, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 36 { return None; }
    let k = (w as f32 / 1920.0).min(h as f32 / 1080.0);
    let (width, height) = ((788.0 * k).round() as u32, (154.0 * k).round() as u32);
    let mut c = Canvas::new(width, height, false)?;
    for p in c.px().chunks_exact_mut(4) { p.copy_from_slice(&[33, 31, 22, 255]); }
    let geo = Geo { k, ox: 0.0, oy: 0.0, text: 1.0 };
    let label = (TITLE_FACE, geo.px(20.0), 600);
    let body = (BODY_FACE, geo.px(20.0), 400);
    let caution = (255, 186, 85);
    let names = ["VRAM BUDGET", "RAM", "COMMIT"];
    for (i, slot) in cap.free.iter().enumerate() {
        let y = geo.y(25.0 + i as f32 * 34.0);
        let (x, x1) = (geo.x(186.0), geo.x(526.0));
        c.text(geo.x(23.0), y, names[i], label, IVORY);
        c.rect(x, y - geo.s(4.0), x1, y + geo.s(4.0), WHITE, 0.14, true);
        let mut colour = DIM;
        if let Some((free, total)) = *slot {
            let pressure = total.saturating_sub(free) as f32 / total.max(1) as f32;
            colour = if free == 0 { (255, 124, 110) }
                else if cap.low(i) { caution } else { ACCENT };
            if pressure > 0.0 {
                c.rect(x, y - geo.s(4.0), x + pressure * (x1 - x), y + geo.s(4.0), colour, 1.0, true);
            }
        }
        c.text_right(geo.x(750.0), y, &room_text(cap, i), body, colour);
    }
    let usage = cap.vram.map_or_else(|| "VRAM unavailable".to_string(),
        |(used, budget)| format!("VIVI  {} / {} MiB", used / MIB, budget / MIB));
    let (hint, warn) = memory_hint(cap, load);
    let line = format!("{usage}    •    {hint}");
    // Preserve the full warning on small windows and very large adapters.
    let line = if c.width(&line, body) <= geo.s(742.0) { line } else { hint };
    c.text(geo.x(23.0), geo.y(130.0), &line, body, if warn { caution } else { DIM });
    Some((width, height, c.finish()))
}

#[cfg(test)]
mod vivi_capacity {
    use super::*;

    #[test]
    fn budget_pressure_keeps_the_overage_and_paints_only_the_strip() {
        let mut cap = Capacity::default();
        assert_eq!(room_text(cap, 0), "Unavailable");
        for (used, expected) in [(6570, "587 MiB free"), (7157, "0 MiB free"), (7691, "534 MiB over"), (8673, "1516 MiB over")] {
            cap.vram = Some((used * MIB, 7157 * MIB));
            cap.free[0] = Some(((7157u64.saturating_sub(used)) * MIB, 7157 * MIB));
            assert_eq!(room_text(cap, 0), expected);
            let (w, h, pixels) = paint_meters(cap, Load::Rebuild, 1920, 1080).unwrap();
            assert_eq!((w, h), (788, 154));
            assert!(pixels.len() < 1920 * 1080 / 16);
            assert!(pixels.iter().any(|p| p[0] > 190));
        }
    }
    #[test]
    fn warnings_follow_budget_and_preserve_sub_mib_readings() {
        let mut cap = Capacity::default();
        assert!(!memory_hint(cap, Load::Normal).1);
        assert!(memory_hint(cap, Load::Rebuild).0.contains("briefly"));
        for i in 0..3 {
            cap.free[i] = Some((MIB + 1, 10 * MIB));
            assert!(!cap.low(i));
            cap.free[i] = Some((MIB, 10 * MIB));
            assert!(cap.low(i));
            assert!(memory_hint(cap, Load::Normal).0.contains("crash"));
            cap.free[i] = Some((1, 10 * MIB));
            assert_eq!(room_text(cap, i), "<1 MiB free");
            cap.free[i] = None;
        }
        for (used, message) in [(6755, "Low VRAM"), (7157, "VRAM full"), (7158, "Over budget")] {
            cap.vram = Some((used * MIB, 7157 * MIB));
            cap.free[0] = Some((7157u64.saturating_sub(used) * MIB, 7157 * MIB));
            for load in [Load::Normal, Load::Increase, Load::Rebuild] {
                let (hint, warn) = memory_hint(cap, load);
                assert!(warn && hint.starts_with(message) && hint.contains("crash"));
            }
        }
    }
    #[test]
    fn known_increases_can_warn_before_apply() {
        assert!(heavier("water_quality", Some(1.0), 2.0));
        assert!(heavier("texture_detail", Some(2.0), 1.0));
        assert!(heavier("texture_level_bias", Some(0.0), -1.0));
        assert!(heavier("upscaler_mode", Some(0.5), 0.67));
        assert!(!heavier("upscaler_mode", Some(0.67), 0.5));
        assert!(!heavier("texture_detail", Some(0.0), 1.0));
        assert!(!heavier("lighting_quality", None, 1.0));
        assert!(!heavier("gamma", Some(0.0), 1.0));
        assert!(!heavier("desired_fps", Some(0.0), 1.0));
    }
}

// Keep the selected value visible on long lists such as audio gain and
// FOV. The old list ended at the footer even as the cursor kept moving.
fn choice_window(count: usize, focus: usize, room: usize) -> std::ops::Range<usize> {
    let visible = room.min(count);
    let start = focus.saturating_sub(visible / 2).min(count - visible);
    start..start + visible
}

/// The picture of `v` for an output `w` x `h`.
fn paint(v: &View, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 36 {
        return None;
    }
    let mut c = Canvas::new(w, h, v.chinese)?;
    let k = (w as f32 / 1920.0).min(h as f32 / 1080.0);
    let geo = Geo { k, ox: (w as f32 - 1920.0 * k) / 2.0, oy: (h as f32 - 1080.0 * k) / 2.0, text: v.text };
    // The background: the charcoal gradient (darkest bottom left, lightest top right), see-through.
    {
        let alpha = (255.0 * (1.0 - f32::from(v.see) / 100.0)).round() as u8;
        let (fw, fh) = ((w.max(2) - 1) as f32, (h.max(2) - 1) as f32);
        let px = c.px();
        for y in 0..h as usize {
            let t = y as f32 / fh;
            let (l, r) = (mix_rgb(BASE_TL, BASE_BL, t), mix_rgb(BASE_TR, BASE_BR, t));
            for x in 0..w as usize {
                let col = mix_rgb(l, r, x as f32 / fw);
                let i = (y * w as usize + x) * 4;
                px[i..i + 4].copy_from_slice(&[col.2, col.1, col.0, alpha]);
            }
        }
    }
    let line_t = geo.s(1.5).max(1.0);
    let tab_font = (TITLE_FACE, geo.px(27.0), 400);
    let heading_font = (HEAD_FACE, geo.px(35.0), 400);
    let label_font = (BODY_FACE, geo.px(24.0), 400);
    let help_font = (BODY_FACE, geo.px(25.0), 400);
    let help_strong = (BODY_FACE, geo.px(25.0), 600);

    // The title and the tabs.
    c.text(geo.x(33.0), geo.y(45.0), &v.title, (TITLE_FACE, geo.px(37.0), 600), ACCENT);
    // Keep the shortcut beside the heading, clear of translated footer
    // commands, the option list and any restart notice. Both devices work.
    let hint = upper(t("look.preview.hold"), v.chinese);
    let hint_font = (HEAD_FACE, geo.px(23.0), 600);
    let key_font = (TITLE_FACE, geo.px(21.0), 600);
    let key = if v.pad { "R3" } else { "V" };
    let right = geo.x(982.0);
    let left = right - c.width(key, key_font) - geo.s(26.0);
    let tip = c.fitted(&hint, hint_font, geo.s(360.0));
    c.text_right(left - geo.s(14.0), geo.y(44.0), &tip, hint_font, ACCENT);
    c.outline(left, geo.y(27.0), right, geo.y(60.0), geo.s(1.8).max(1.0), ACCENT, 1.0);
    c.text(left + geo.s(13.0), geo.y(44.0), key, key_font, ACCENT);
    // As Darner's tab bar: a narrow strip over the list's width, each tab a light see-through
    // block as wide as its name, slanted at both sides, the tab shown lime with dark letters.
    // What does not fit is hidden, faded out where it begins; the strip slides so the tab shown
    // is in sight. The keys that turn the tabs at both ends.
    let (ty0, ty1) = (geo.y(77.0), geo.y(112.0));
    let tmid = (ty0 + ty1) / 2.0;
    let (key_l, key_r) = if v.pad { ("LB", "RB") } else { ("Q", "E") };
    let (room0, room1) = (geo.x(76.0), geo.x(985.0));
    let (pad_x, gap, slant, fade) = (geo.s(15.0), geo.s(6.0), geo.s(6.0), geo.s(56.0));
    let widths: Vec<f32> = v.tabs.iter().map(|n| c.width(n, tab_font) + 2.0 * pad_x).collect();
    let mut starts = Vec::with_capacity(widths.len());
    let mut x = 0.0;
    for wd in &widths {
        starts.push(x);
        x += wd + gap;
    }
    let row_len = x - gap;
    let room = room1 - room0;
    let shown_end = starts[v.tab] + widths[v.tab] + if v.tab + 1 < widths.len() { fade } else { 0.0 };
    let shift = (shown_end - room).max(0.0).min((row_len - room).max(0.0));
    // The strip's ground before the tabs: what hidden parts and the fade go back to.
    let (sx0, sx1) = (0u32, ((room1 + slant * 2.0 + geo.s(400.0)) as u32).min(w));
    let (sy0, sy1) = ((ty0.floor() as u32).saturating_sub(1), (ty1.ceil() as u32 + 1).min(h));
    let ground: Vec<[u8; 4]> = {
        let bits = c.px();
        (sy0..sy1)
            .flat_map(|y| (sx0..sx1).map(move |x| (x, y)))
            .map(|(x, y)| {
                let i = ((y * w + x) * 4) as usize;
                [bits[i], bits[i + 1], bits[i + 2], bits[i + 3]]
            })
            .collect()
    };
    for (i, name) in v.tabs.iter().enumerate() {
        let x0 = room0 + starts[i] - shift;
        let x1 = x0 + widths[i];
        if x1 <= room0 - slant || x0 >= room1 + slant {
            continue;
        }
        let active = i == v.tab;
        let (hh, s) = (ty1 - ty0, slant);
        // Both sides lean as "/": the bottom further left than the top.
        c.shape((x0 - s, ty0, x1 + s, ty1), if active { ACCENT } else { WHITE }, if active { 1.0 } else { 0.12 }, true, |px, py| {
            let off = s * ((py - ty0) / hh - 0.5);
            (x0 - off - px).max(px - (x1 - off)).max(ty0 - py).max(py - ty1)
        });
        let tw = c.width(name, tab_font);
        c.text(x0 + (widths[i] - tw) / 2.0, tmid, name, tab_font, if active { INK } else { WHITE });
    }
    // Past the ends: the ground again; just inside an end with more hidden past it, a fade to it.
    let (hidden_l, hidden_r) = (shift > 0.5, row_len - shift > room + 0.5);
    {
        let out = c.px();
        for y in sy0..sy1 {
            for x in sx0..sx1 {
                let fx = x as f32 + 0.5;
                let back = if fx < room0 || fx > room1 {
                    1.0
                } else if hidden_r && fx > room1 - fade {
                    (fx - (room1 - fade)) / fade
                } else if hidden_l && fx < room0 + fade {
                    ((room0 + fade) - fx) / fade
                } else {
                    0.0
                };
                if back > 0.0 {
                    let g = ground[((y - sy0) * (sx1 - sx0) + (x - sx0)) as usize];
                    let (i, k) = (((y * w + x) * 4) as usize, back.min(1.0));
                    for b in 0..3 {
                        out[i + b] = (f32::from(out[i + b]) * (1.0 - k) + f32::from(g[b]) * k).round() as u8;
                    }
                    // GDI's letters leave the alpha at 0: the ground's is kept.
                    out[i + 3] = g[3].max(out[i + 3]);
                }
            }
        }
    }
    let right_key = (room0 + row_len.min(room) + geo.s(35.0)).min(room1 + geo.s(35.0));
    for (kname, kx) in [(key_l, geo.x(48.0)), (key_r, right_key)] {
        let kf = (HEAD_FACE, geo.px(19.0), 700);
        let kw = c.width(kname, kf);
        let (bw, bh) = ((kw + geo.s(12.0)).max(geo.s(30.0)), geo.s(22.0));
        c.rect(kx - bw / 2.0, tmid - bh / 2.0, kx + bw / 2.0, tmid + bh / 2.0, WHITE, 1.0, true);
        c.text(kx - kw / 2.0, tmid, kname, kf, INK);
    }

    let (top, bottom) = (LIST_TOP, LIST_BOTTOM);
    let ys = &v.layout.bounds;
    let scroll = v.layout.scroll;
    let content_end = ys.last().map_or(top, |&(_, end)| end);
    let (lx0, lx1): (f32, f32) = (33.0, 970.0);
    let arrow_right = 925.0;
    let yes_no = (t("menu.choice.on"), t("menu.choice.off"));
    let mut counter = (0, 0);
    for (i, (l, &(y0, y1))) in v.lines.iter().zip(ys).enumerate() {
        if matches!(l, Line::Row { .. }) {
            counter.1 += 1;
            if i == v.picked {
                counter.0 = counter.1;
            }
        }
        let (y0, y1) = (y0 - scroll, y1 - scroll);
        if y0 < top - 0.5 || y1 > bottom + 0.5 {
            continue;
        }
        // A heading is not left at the foot without its first row.
        if matches!(l, Line::Heading(_)) && ys.get(i + 1).is_some_and(|&(_, next)| next - scroll > bottom + 0.5) {
            continue;
        }
        let mid = geo.y((y0 + y1) / 2.0);
        match l {
            Line::Heading(title) => c.text(geo.x(lx0), geo.y(y0 + 35.0), title, heading_font, WHITE),
            Line::Row { label, value, values, control, dim, pending } => {
                let picked = i == v.picked;
                let ink = if picked { INK } else if *dim { DIM } else { WHITE };
                if picked {
                    c.gradient(geo.x(lx0), geo.y(y0 + 2.0), geo.x(lx1), geo.y(y1 - 2.0), IVORY, SELECT_END);
                } else {
                    c.rect(geo.x(lx0), geo.y(y1) - line_t, geo.x(950.0), geo.y(y1), WHITE, 0.18, false);
                }
                if *pending {
                    c.disc(geo.x(lx0 + 7.0), mid, geo.s(3.5), ACCENT);
                }
                let label = c.fitted(label, label_font, geo.s(520.0));
                c.text(geo.x(lx0 + 16.0), mid, &label, label_font, ink);
                let label_end = geo.x(lx0 + 16.0) + c.width(&label, label_font);
                draw_control(&mut c, geo, *control, value, values, mid, arrow_right, picked, *dim, label_font, label_end, yes_no);
            }
        }
    }
    // Where the row picked is in the list, under it at the left: "17 / 24".
    if counter.0 > 0 {
        let (cf, cy) = ((BODY_FACE, geo.px(23.0), 400), geo.y(879.0));
        let here = counter.0.to_string();
        let rest = format!("  /  {}", counter.1);
        c.text(geo.x(lx0), cy, &here, cf, WHITE);
        let hw = c.width(&here, cf);
        c.text(geo.x(lx0) + hw, cy, &rest, cf, DIM);
    }
    // More above or below: a thin light bar at the list's right, as long as the part shown.
    let total = content_end - top;
    if total > bottom - top + 0.5 {
        let (bx0, bx1) = (geo.x(978.0), geo.x(985.0));
        let shown = (bottom - top) / total;
        let t0 = top + (bottom - top) * (scroll / total);
        let t1 = (t0 + (bottom - top) * shown).min(bottom);
        c.rect(bx0, geo.y(t0), bx1, geo.y(t1), WHITE, 0.3, true);
    }

    // The help on the right: the title level with the first heading, a lime line under it,
    // then the text 39 a line.
    let (hx0, hx1): (f32, f32) = (1182.0, 1869.0);
    let mut hy = top;
    c.text(geo.x(hx0), geo.y(hy + 35.0), &v.help_title, heading_font, WHITE);
    c.rect(geo.x(hx0), geo.y(hy + 63.0), geo.x(hx1), geo.y(hy + 63.0) + line_t, ACCENT, 0.9, true);
    hy += 109.0;
    let step = 39.0;
    for l in c.wrap(&v.help_text, help_font, geo.s(hx1 - hx0)) {
        c.text(geo.x(hx0), geo.y(hy), &l, help_font, WHITE);
        hy += step;
    }
    if let Some(label) = &v.default_label {
        hy += 12.0;
        for line in c.wrap(label, help_font, geo.s(hx1 - hx0)) {
            c.text(geo.x(hx0), geo.y(hy), &line, help_font, ACCENT);
            hy += step;
        }
    }
    if v.options.len() > 1 {
        hy += 18.0;
        let current = v.options.iter().position(|(_, active)| *active).unwrap_or(0);
        let focus = v.choosing.unwrap_or(current);
        let reserve = if v.notes.is_empty() { 0.0 } else { 90.0 };
        let room = ((960.0 - reserve - hy - 40.0) / 38.0).floor().max(0.0) as usize + 1;
        let range = choice_window(v.options.len(), focus, room);
        c.text(geo.x(hx0), geo.y(hy), &v.words.options, help_strong, WHITE);
        if range.len() < v.options.len() {
            let position = format!("{} / {}", focus + 1, v.options.len());
            c.text_right(geo.x(hx1), geo.y(hy), &position, help_strong, ACCENT);
        }
        hy += 40.0;
        for n in range {
            let (o, current) = &v.options[n];
            if v.choosing == Some(n) {
                c.rect(geo.x(hx0), geo.y(hy - 19.0), geo.x(hx1), geo.y(hy + 19.0), WHITE, 0.25, true);
                c.rect(geo.x(hx0), geo.y(hy - 19.0), geo.x(hx0 + 6.0), geo.y(hy + 19.0), ACCENT, 0.9, true);
            }
            c.text(geo.x(hx0 + 26.0), geo.y(hy), o, if *current { help_strong } else { help_font }, if *current { IVORY } else { WHITE });
            hy += 38.0;
        }
    }
    if !v.notes.is_empty() {
        hy += 18.0;
        for note in &v.notes {
            // A line after a tab: plain help under the highlighted warning, in white.
            let (warn, plain) = note.split_once('\t').unwrap_or((note.as_str(), ""));
            for (part, ink, f) in [(warn, ACCENT, (BODY_FACE, geo.px(23.0), 400)), (plain, WHITE, help_font)] {
                for l in c.wrap(part, f, geo.s(hx1 - hx0)) {
                    if hy > 990.0 {
                        break;
                    }
                    c.text(geo.x(hx0), geo.y(hy), &l, f, ink);
                    hy += step;
                }
            }
        }
    }

    // The foot: what the menu says, and the buttons.
    let foot_mid = geo.y(1036.0);
    let foot_px = geo.px(30.0);
    let mut right = geo.x(1884.0);
    for (word, key) in v.words.buttons.iter().rev() {
        right = foot_button(&mut c, geo, right, foot_mid, word, *key, v.pad, foot_px);
        right -= geo.s(36.0);
    }
    if let Some(note) = &v.foot_note {
        let f = (BODY_FACE, geo.px(24.0), 400);
        let beside = right - geo.x(33.0);
        let (mid, room) = if c.width(note, f) <= beside { (foot_mid, beside) } else { (geo.y(990.0), geo.s(1851.0)) };
        let note = c.fitted(note, f, room);
        c.text(geo.x(33.0), mid, &note, f, ACCENT);
    }

    // Keep the action strip outside both the scrolling list and footer.
    let ink = if v.edits > 0 { ACCENT } else { DIM };
    let key = if v.pad { "L3" } else { "P" };
    let small = (TITLE_FACE, geo.s(23.0).round().max(8.0) as u32, 600);
    c.rect(geo.x(33.0), geo.y(917.0), geo.x(273.0), geo.y(970.0), ink, if v.edits > 0 { 1.0 } else { 0.17 }, true);
    c.text(geo.x(55.0), geo.y(943.0), &format!("[ {key} ]   APPLY"), small, if v.edits > 0 { INK } else { DIM });
    let note = if v.edits == 0 {
        "No pending edits".to_owned()
    } else if v.pad {
        format!("{} pending    /    Circle or B to review", v.edits)
    } else {
        format!("{} pending    /    [ Del ]  Discard", v.edits)
    };
    c.text(geo.x(301.0), geo.y(943.0), &note, small, ink);
    if v.exit_prompt {
        c.rect(0.0, 0.0, w as f32, h as f32, INK, 0.74, true);
        c.rect(geo.x(476.0), geo.y(424.0), geo.x(1444.0), geo.y(656.0), BASE_TL, 1.0, true);
        c.rect(geo.x(476.0), geo.y(424.0), geo.x(1444.0), geo.y(429.0), ACCENT, 1.0, true);
        c.text(geo.x(520.0), geo.y(489.0), "APPLY CHANGES BEFORE CLOSING?", heading_font, IVORY);
        c.text(geo.x(520.0), geo.y(548.0), "Discard keeps the last applied settings.", small, DIM);
        let actions = if v.pad { "[ L3 ] Apply     [ Square / X ] Discard     [ Circle / B ] Keep editing" }
                      else { "[ P ] Apply     [ Del ] Discard     [ Esc ] Keep editing" };
        c.text(geo.x(520.0), geo.y(608.0), actions, small, ACCENT);
    }
    // Reset the tab? Over all of it.
    if v.ask_reset {
        c.rect(0.0, 0.0, w as f32, h as f32, (0x3C, 0x52, 0x30), 1.0, true);
        let big = (HEAD_FACE, geo.px(80.0), 400);
        let mut yy = 448.0;
        for l in c.wrap(&v.words.reset_title, big, geo.s(900.0)) {
            c.text(geo.x(480.0), geo.y(yy), &l, big, WHITE);
            yy += 86.0;
        }
        let ly = yy - 86.0 + 53.0;
        c.gradient(geo.x(480.0), geo.y(ly), geo.x(1130.0), geo.y(ly) + geo.s(2.0).max(1.0), ACCENT, mix_rgb(ACCENT, (0x3C, 0x52, 0x30), 0.8));
        let mut ty = ly + 45.0;
        for l in c.wrap(&v.words.reset_text, help_font, geo.s(620.0)) {
            c.text(geo.x(480.0), geo.y(ty), &l, help_font, WHITE);
            ty += 39.0;
        }
        let mut right = geo.x(1884.0);
        right = foot_button(&mut c, geo, right, foot_mid, &v.words.no, 'B', v.pad, foot_px);
        right -= geo.s(36.0);
        foot_button(&mut c, geo, right, foot_mid, &v.words.yes, 'A', v.pad, foot_px);
    }
    Some((w, h, c.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untested_tabs() {
        assert_eq!(untested_tab("shadow_soft_shadows"), 1);
        assert_eq!(untested_tab("rt_local_shadows"), 1);
        assert_eq!(untested_tab("water_quality"), 3);
        assert_eq!(untested_tab("texture_distance_hd_models"), 2);
        assert_eq!(untested_tab("object_detail_distance"), 2);
        assert_eq!(untested_tab("lighting_quality"), 0);
    }

    #[test]
    fn the_display_tab_has_the_hdr_and_screen_effect_rows_and_each_is_an_option() {
        let display = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.display").expect("display tab");
        let section = |title: &str| display.1.iter().find(|(t, _)| *t == title).map(|(_, keys)| *keys);
        assert_eq!(section("look.section.hdr"), Some(&["hdr", "hdr_paper_white", "hdr_peak_nits"][..]));
        assert_eq!(section("look.section.effects"), Some(&["vignette", "film_grain", "lens_flares"][..]));
        for key in ["hdr", "hdr_paper_white", "hdr_peak_nits", "vignette", "film_grain", "lens_flares", "motion_blur"] {
            assert!(larp_game::settings::SETTINGS.iter().any(|s| s.key == key), "{key} is no option");
            assert!(
                LAYOUT.iter().flat_map(|(_, sections)| sections.iter()).any(|(_, keys)| keys.contains(&key)),
                "{key} has no row"
            );
        }
    }

    #[test]
    fn the_display_tab_has_the_weather_fix_row_and_it_is_an_option() {
        let display = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.display").expect("display tab");
        let section = display.1.iter().find(|(title, _)| *title == "look.section.weather").map(|(_, keys)| *keys);
        assert_eq!(section, Some(&["weather_fix"][..]));
        assert!(larp_game::settings::SETTINGS.iter().any(|s| s.key == "weather_fix"), "weather_fix is no option");
        // Its strings are in the catalog (every locale has every English key: `larp_core::i18n`).
        for key in ["look.section.weather", "setting.weather_fix.label", "setting.weather_fix.about"] {
            assert_ne!(larp_core::i18n::text(key), key, "{key} has no text");
        }
    }

    #[test]
    fn native_preview_respects_the_output_grid() {
        for (side, ratio, pixels) in [(1080, 1.0, 1072), (1080, 0.5, 544), (1920, 0.5, 960), (1440, 1.0, 1440)] {
            assert_eq!(preview_side(side, ratio), pixels);
        }
    }

    #[test]
    fn audio_tab_offers_live_dry_gain() {
        let audio = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.audio").expect("audio tab");
        assert!(audio.1.iter().any(|(section, rows)| *section == "look.section.audio" && rows.contains(&"+dry_gain")));
        for key in ["look.tab.audio", "look.section.audio", "look.start.dry_gain.label", "look.start.dry_gain.about"] {
            assert_ne!(larp_core::i18n::text(key), key, "{key} has no text");
        }
    }

    #[test]
    fn controls_tab_includes_keyboard_driving_toggle() {
        let controls = LAYOUT
            .iter()
            .find(|(tab, _)| *tab == "look.tab.controls")
            .expect("controls tab");
        assert!(
            controls
                .1
                .iter()
                .any(|(_, items)| items.contains(&"*keyboard_driving"))
        );
    }

    fn row(label: &str, control: Control) -> Line {
        Line::Row {
            label: label.into(),
            value: "b".into(),
            values: vec!["a".into(), "b".into()],
            control,
            dim: false,
            pending: true,
        }
    }

    fn sample(ask_reset: bool) -> View {
        let lines = vec![Line::Heading("H".into()), row("one", Control::Choice), row("two", Control::Switch(true))];
        View {
            layout: ListLayout::new(&lines, 1, 0.0),
            chinese: false,
            load: Load::Normal,
            edits: 0,
            exit_prompt: false,
            title: "VIVI o7 SETTINGS".into(),
            tabs: (0..7).map(|i| format!("TAB NUMBER {i}")).collect(),
            tab: 5,
            lines,
            picked: 1,
            help_title: "T".into(),
            help_text: "some help text that wraps".into(),
            default_label: Some("Game default · Medium".into()),
            options: vec![("a".into(), true), ("b".into(), false)],
            choosing: None,
            notes: vec!["note\tplain".into()],
            foot_note: Some("pending".into()),
            pad: false,
            ask_reset,
            see: 20,
            text: 1.0,
            words: Words {
                options: "Options".into(),
                buttons: [('Y', "RESET ALL"), ('X', "RESET"), ('T', "TAB"), ('A', "SELECT"), ('B', "BACK")].map(|(k, w)| (w.to_owned(), k)),
                reset_title: "RESET?".into(),
                reset_text: "text".into(),
                yes: "YES".into(),
                no: "NO".into(),
            },
        }
    }

    #[test]
    fn defaults_are_captions_and_reset_is_independent_of_navigation() {
        use crate::settings::{Opt, SETTINGS, file};
        let mut s = State {
            path: Default::default(), file: file::File::parse(""),
            opts: SETTINGS.iter().map(|def| Opt {
                def, wanted: None, running: None, queued: None, title: None, env: None,
            }).collect(),
            menu: Default::default(), manager: None, live: true, applied: false,
        };
        let all = tabs(&s);
        s.menu.look.row.resize(all.len(), 0);
        for (key, initial, count) in [("shadow_particle_shadows", 1, 2), ("motion_blur", 0, 2),
            ("film_grain", 1, 2), ("pom_quality", 1, 4), ("directional_shadow_quality", 3, 4),
            ("upscaler_mode", 4, 6), ("exposure", 6, 13)] {
            let i = s.opts.iter().position(|o| o.def.key == key).unwrap();
            let item = Item::Opt(i);
            let tab = all.iter().position(|t| rows(t).contains(&item)).unwrap();
            s.menu.look.tab = tab;
            s.menu.look.row[tab] = rows(&all[tab]).iter().position(|&k| k == item).unwrap();
            if s.opts[i].uses_game_default() { s.opts[i].title = Some(initial as f64); }
            let original = view(&mut s);
            assert_eq!(original.options.len(), count, "{key}");
            assert_eq!(original.options.iter().position(|p| p.1), Some(initial), "{key}");
            assert!(original.default_label.unwrap().ends_with(&s.opts[i].display_text(Some(initial))), "{key}");
            if count == 2 {
                act_on(&mut s, CONFIRM);
                assert!(s.menu.look.choosing.is_none());
                let pending = view(&mut s);
                assert!(pending.lines.iter().any(|l| matches!(l,
                    Line::Row{control: Control::Switch(on),label,..} if label.starts_with("* ") && *on == (initial == 0))));
                act_on(&mut s, CONFIRM);
            } else {
                act_on(&mut s, CONFIRM);
                assert_eq!(view(&mut s).choosing, Some(initial));
                for _ in 0..count { act_on(&mut s, DOWN); }
                assert_eq!(view(&mut s).choosing, Some(initial));
                act_on(&mut s, CONFIRM);
            }
            assert!(s.menu.look.draft.is_empty(), "{key}");
            act_on(&mut s, LEFT);
            assert_eq!(s.menu.look.draft[&item], 1 + (initial + count - 1) % count);
            act_on(&mut s, RIGHT);
            assert!(s.menu.look.draft.is_empty());
            s.opts[i].wanted = Some((initial + 1) % count);
            act_on(&mut s, RESET);
            assert_eq!(s.menu.look.draft[&item], 0);
            let reset = view(&mut s);
            assert_eq!(reset.options.iter().position(|p| p.1), Some(initial));
            assert_eq!(s.opts[i].wanted, Some((initial + 1) % count));
            s.menu.look.draft.clear();
            s.opts[i].wanted = None;
        }
    }

    #[test]
    fn moving_up_from_the_bottom_moves_the_highlight_inside_the_list() {
        use crate::settings::{Opt, SETTINGS, file};
        let mut state = State {
            path: Default::default(),
            file: file::File::parse(""),
            opts: SETTINGS.iter().map(|def| Opt {
                def, wanted: None, running: None, queued: None, title: None, env: None,
            }).collect(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        };
        // Up on the first Display option wraps to the last one.
        act_on(&mut state, UP);
        let last = view(&mut state);
        assert_eq!(last.layout.bounds[last.picked].1 - last.layout.scroll, LIST_BOTTOM);
        act_on(&mut state, UP);
        let up = view(&mut state);
        assert!(up.picked < last.picked);
        assert_eq!(up.layout.scroll, last.layout.scroll);
        assert!(up.layout.bounds[up.picked].1 - up.layout.scroll < LIST_BOTTOM);

        act_on(&mut state, NEXT_PAGE);
        assert_eq!(view(&mut state).layout.scroll, 0.0);
        act_on(&mut state, PREV_PAGE);
        let back = view(&mut state);
        assert_eq!((back.picked, back.layout.scroll), (up.picked, up.layout.scroll));
    }

    #[test]
    fn scrolling_up_keeps_the_heading_with_its_first_row() {
        let mut lines = vec![row("option", Control::Choice); 24];
        lines[9] = Line::Heading("section".into());
        let bottom = ListLayout::new(&lines, 23, 0.0);
        let up = ListLayout::new(&lines, 10, bottom.scroll);
        assert_eq!(up.bounds[9].0 - up.scroll, LIST_TOP);
        let short = ListLayout::new(&lines[..3], 2, up.scroll);
        assert_eq!(short.scroll, 0.0);
    }

    #[test]
    fn paints() {
        for ask in [false, true] {
            let (w, h, px) = paint(&sample(ask), 1280, 720).expect("painted");
            assert_eq!(px.len(), (w * h) as usize);
            assert!(px.iter().any(|p| p[3] == 255));
        }
        // The background is see-through.
        let (_, _, px) = paint(&sample(false), 1280, 720).unwrap();
        assert!(px.iter().any(|p| p[3] == 204));
    }

    #[test]
    fn the_tab_shown_is_solid_on_a_see_through_background() {
        let mut v = sample(false);
        (v.tab, v.see) = (0, 80);
        let (w, _, px) = paint(&v, 1920, 1080).expect("painted");
        // Inside the first tab, left of its name.
        assert_eq!(px[(80 * w + 84) as usize], [201, 255, 0, 255]);
    }

    #[test]
    fn option_list_follows_every_gain_and_field_of_view_choice() {
        for count in [2, 17, 61] {
            for room in [1, 3, 7, 20] {
                for focus in 0..count {
                    let window = choice_window(count, focus, room);
                    assert!(window.contains(&focus));
                    assert!(window.end <= count);
                    assert_eq!(window.len(), room.min(count));
                }
            }
        }
    }

    /// The menu owns process-wide input and overlay state. Exercise the real
    /// F10 poll path in isolation with a synthetic profile, without game data.
    #[test]
    #[ignore = "run alone with VIVI_MENU_PROOF set to an isolated test profile folder"]
    fn vivi_preview_round_trip() {
        let root = std::path::PathBuf::from(std::env::var_os("VIVI_MENU_PROOF").unwrap());
        larp_core::i18n::initialize(Some("en"));
        crate::settings::load(root.join("settings.ini"));
        let poll = |held| menu::input_with_state(held, 0, &[]);
        let previewing = || crate::settings::state().as_ref().unwrap().menu.previewing;
        assert!(!poll(menu::PREVIEW));
        assert!(!poll(0));
        assert!(poll(menu::TOGGLE));
        assert!(poll(0));
        assert!(menu::is_open() && !previewing());
        let mut guard = crate::settings::state();
        let s = guard.as_mut().unwrap();
        assert!(!menu::classic(s));
        let all = tabs(s);
        assert_eq!(all.len(), 11);
        for opt in &s.opts {
            let caption = format!("{} {} {}", menu::setting_label(opt.def),
                menu::setting_about(opt.def), super::super::file::when_localized(opt.when(true)));
            assert!(!caption.split(|c: char| !c.is_alphabetic()).any(|w| w.eq_ignore_ascii_case("title")), "{caption}");
        }
        for (tab, entry) in all.iter().enumerate() {
            s.menu.look.tab = tab;
            s.menu.look.pad = tab % 2 == 1;
            let v = view(s);
            for line in &v.lines {
                if let Line::Row { label, value, .. } = line {
                    assert!(!label.starts_with("look."), "{label}");
                    assert!(!format!("{label} {value}").to_ascii_lowercase().contains("title"), "{label} {value}");
                }
            }
            if entry.name == "look.tab.audio" {
                assert_eq!(rows(entry).len(), 3);
            }
            println!("{} {} rows", v.tabs[tab], v.lines.len());
            let (_, _, px) = paint(&v, 1920, 1080).unwrap();
            let rgb: Vec<_> = px.into_iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            std::fs::write(root.join(format!("F10-{tab}.rgb")), rgb).unwrap();
        }
        s.menu.look.tab = 0;
        s.menu.look.row.resize(all.len(), 0);
        let gi = s.opts.iter().position(|o| o.def.key == "gamma").unwrap();
        let at = rows(&all[0]).iter().position(|item| *item == Item::Opt(gi)).unwrap();
        s.menu.look.row[0] = at;
        s.menu.look.choosing = Some(1);
        let before = view(s);
        let setting = s.opts[gi].wanted;
        drop(guard);
        for held in [menu::PREVIEW, menu::PREVIEW | DOWN | CONFIRM, menu::PREVIEW | NEXT_PAGE | LEFT] {
            assert!(poll(held));
            assert!(menu::is_open() && previewing());
        }
        assert!(poll(LEFT | CONFIRM));
        assert!(menu::is_open() && !previewing());
        assert!(poll(0));
        {
            let mut guard = crate::settings::state();
            let state = guard.as_mut().unwrap();
            let after = view(state);
            assert_eq!((after.tab, after.picked, after.choosing), (before.tab, before.picked, before.choosing));
            assert_eq!(after.layout.scroll, before.layout.scroll);
            assert_eq!(state.opts[gi].wanted, setting);
        }
        let bytes = || std::fs::read(root.join("settings.ini")).unwrap();
        let original = bytes();
        assert!(poll(CONFIRM));
        assert!(poll(0));
        assert_eq!(bytes(), original);
        assert!(poll(BACK));
        assert!(poll(0));
        {
            let mut g = crate::settings::state();
            let s = g.as_mut().unwrap();
            assert!(s.menu.look.exit_prompt);
            assert_eq!(s.opts[gi].wanted, setting);
            assert_eq!(s.menu.look.draft.len(), 1);
            let snapshot = view(s);
            let (_, _, px) = paint(&snapshot, 1280, 720).unwrap();
            assert_eq!(px.len(), 1280 * 720);
        }
        assert!(poll(BACK));
        assert!(poll(0));
        assert!(poll(menu::DISCARD));
        assert!(poll(0));
        assert_eq!(bytes(), original);
        {
            let mut g = crate::settings::state();
            let s = g.as_mut().unwrap();
            assert!(s.menu.look.draft.is_empty());
            let old_live = s.live;
            s.live = true;
            let ok = Capacity::default();
            let fg = s.opts.iter().position(|o| o.def.key == "frame_generation").unwrap();
            let provider = s.opts.iter().position(|o| o.def.key == "frame_generator").unwrap();
            stage(s, Item::Opt(provider), 2);
            assert!(generator_warning(s).is_none());
            stage(s, Item::Opt(fg), 2);
            assert!(generator_warning(s).is_some()); // No GPU providers in the offline harness.
            assert!(!apply_with_capacity(s, ok));
            assert_eq!(bytes(), original);
            s.menu.look.draft.clear();
            s.live = old_live;
            stage(s, Item::Opt(gi), 1);
        }
        assert!(poll(menu::APPLY));
        assert!(poll(0));
        assert_ne!(bytes(),original);
        let applied = bytes();
        assert!(poll(RIGHT));
        assert!(poll(0));
        assert_eq!(bytes(),applied);
        assert!(poll(menu::TOGGLE));
        assert!(poll(0));
        assert!(poll(RESET));
        assert_eq!(bytes(),applied);
        assert!(!menu::is_open() && !previewing());
        assert!(!poll(0));
        // Run 543 had 373-402 MiB free after a sun shadow rebuild. Exercise
        // both directions plus default, with exhausted or unavailable meters.
        let mut guard = crate::settings::state();
        let s = guard.as_mut().unwrap();
        s.live = true;
        let x = s.opts.iter().position(|o| o.def.key == "directional_shadow_quality").unwrap();
        s.opts[x].title = Some(1.0);
        let audio = super::super::extra::start("dry_mute").unwrap();
        for used in [Some(6755), Some(6784), Some(7157), Some(7691), None] {
            let mut cap = Capacity::default();
            if let Some(used) = used {
                cap.vram = Some((used * MIB, 7157 * MIB));
                cap.free[0] = Some((7157u64.saturating_sub(used) * MIB, 7157 * MIB));
                cap.free[1..].fill(Some((0, 8192 * MIB)));
            }
            for (n, label) in [(4, "ultra"), (2, "medium"), (4, "ultra"), (0, "default")] {
                let old_audio = super::super::extra::current(s, audio);
                let before = bytes();
                stage(s, Item::Opt(x), n);
                // Lower quality on its own, and include audio with increases.
                let include_audio = n == 4;
                if include_audio { stage(s, Item::Start(audio), 1-old_audio); }
                assert_eq!(s.menu.look.draft.len(), 1 + usize::from(include_audio));
                assert_eq!(proposed_load(s, None), Load::Rebuild);
                assert_eq!(bytes(), before);
                assert!(apply_with_capacity(s, cap));
                assert!(s.menu.look.draft.is_empty());
                assert_eq!(s.opts[x].queued, Some(menu::pick(n)));
                assert_eq!(super::super::extra::current(s, audio), if include_audio { 1-old_audio } else { old_audio });
                assert_ne!(bytes(), before);
                assert!(String::from_utf8_lossy(&bytes()).contains(&format!("directional_shadow_quality = {label}")));
                s.opts[x].running = s.opts[x].queued.take().unwrap();
            }
        }
        println!("Verified preview, discard, provider validation and 20 advisory-only shadow batches.");
    }

    /// A picture of the look in `LARP_MENU_SHOT` (a .ppm file), to compare with Darner's.
    #[test]
    #[ignore = "writes a picture; run with LARP_MENU_SHOT"]
    fn look_picture() {
        let Some(path) = std::env::var_os("LARP_MENU_SHOT") else { return };
        let (w, h, px) = paint(&sample(false), 1920, 1080).unwrap();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px {
            ppm.extend_from_slice(&p[..3]);
        }
        std::fs::write(path, ppm).unwrap();
    }
}
