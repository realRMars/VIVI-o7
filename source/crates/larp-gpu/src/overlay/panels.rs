//! How the performance panels look, from the settings menu (live) or the
//! start (`LARP_PANEL_*`, set by `larp run` from the menu's file): the corner
//! the small and medium panels sit in, how dark the shade behind the panels
//! is, and which of their parts show.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

/// A part of the panels that can be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The frame time and the 1 % low after the rate (small).
    SmallDetail = 0,
}

/// Each part's start variable and key in the menu's file.
pub const PARTS: [(Part, &str); 1] = [(Part::SmallDetail, "panel_small_detail")];

const UNREAD: u32 = u32::MAX;
/// The hidden parts, a bit each ([`UNREAD`] until the start was read).
static HIDDEN: AtomicU32 = AtomicU32::new(UNREAD);
/// Ordinary corners use bits 0 (right) and 1 (bottom). 4/5 select VIVI placement (`u8::MAX` unread).
static CORNER: AtomicU8 = AtomicU8::new(u8::MAX);
/// The shade's strength in percent (`u8::MAX` unread).
static OPACITY: AtomicU8 = AtomicU8::new(u8::MAX);
/// The background's colour, an index into [`COLOURS`] (`u8::MAX` unread).
static COLOUR: AtomicU8 = AtomicU8::new(u8::MAX);

/// The background's colours by their keys in the menu's file, black first (the default); each at
/// its corners (top left, top right, bottom left, bottom right): a little lighter at the top right.
pub const COLOURS: [(&str, [[f32; 3]; 4]); 10] = [
    ("black", [[0.0, 0.0, 0.0], [22.0, 22.0, 26.0], [0.0, 0.0, 0.0], [8.0, 8.0, 10.0]]),
    ("plum", [[90.0, 46.0, 99.0], [146.0, 77.0, 138.0], [69.0, 36.0, 86.0], [91.0, 37.0, 101.0]]),
    ("graphite", [[38.0, 40.0, 44.0], [62.0, 65.0, 70.0], [30.0, 32.0, 35.0], [44.0, 46.0, 50.0]]),
    ("navy", [[14.0, 24.0, 58.0], [32.0, 52.0, 104.0], [10.0, 18.0, 44.0], [18.0, 30.0, 70.0]]),
    ("petrol", [[8.0, 50.0, 60.0], [18.0, 88.0, 100.0], [6.0, 38.0, 46.0], [10.0, 58.0, 68.0]]),
    ("forest", [[16.0, 52.0, 30.0], [34.0, 90.0, 52.0], [12.0, 40.0, 22.0], [20.0, 58.0, 34.0]]),
    ("wine", [[76.0, 14.0, 30.0], [124.0, 30.0, 52.0], [58.0, 10.0, 22.0], [86.0, 18.0, 34.0]]),
    ("violet", [[52.0, 26.0, 96.0], [90.0, 52.0, 150.0], [40.0, 18.0, 76.0], [60.0, 30.0, 106.0]]),
    ("brown", [[64.0, 40.0, 22.0], [104.0, 70.0, 42.0], [50.0, 30.0, 16.0], [72.0, 46.0, 26.0]]),
    ("midnight", [[10.0, 12.0, 30.0], [26.0, 30.0, 64.0], [6.0, 8.0, 22.0], [14.0, 16.0, 38.0]]),
];

/// The background's colour at its corners.
pub fn background() -> [[f32; 3]; 4] {
    let i = initial(&COLOUR, || {
        let wanted = var("panel_color").unwrap_or_default();
        COLOURS.iter().position(|c| c.0 == wanted.trim()).unwrap_or(0) as u8
    });
    COLOURS[usize::from(i).min(COLOURS.len() - 1)].1
}

/// A live edit made while the painter reads its start value wins.
fn initial(at: &AtomicU8, start: impl FnOnce() -> u8) -> u8 {
    let current = at.load(Ordering::Relaxed);
    if current != u8::MAX {
        return current;
    }
    let value = start();
    match at.compare_exchange(u8::MAX, value, Ordering::Relaxed, Ordering::Relaxed) {
        Ok(_) => value,
        Err(edited) => edited,
    }
}

fn var(key: &str) -> Option<String> {
    std::env::var(format!("LARP_{}", key.to_ascii_uppercase())).ok().filter(|v| !v.trim().is_empty())
}

fn corner_of(value: &str) -> u8 {
    match value.trim() {
        "top-right" | "right" => 1,
        "bottom-left" => 2,
        "bottom-right" => 3,
        "custom" => 4,
        "status" => 5,
        _ => 0,
    }
}

fn opacity_of(value: &str) -> u8 {
    value.trim().parse::<u32>().map_or(50, |p| p.min(100) as u8)
}

fn off(value: &str) -> bool {
    matches!(value.trim(), "0" | "off" | "false")
}

fn hidden() -> u32 {
    let h = HIDDEN.load(Ordering::Acquire);
    if h != UNREAD {
        return h;
    }
    let read = PARTS.iter().fold(0, |acc, (part, key)| match var(key) {
        Some(v) if off(&v) => acc | 1 << *part as u32,
        _ => acc,
    });
    let _ = HIDDEN.compare_exchange(UNREAD, read, Ordering::AcqRel, Ordering::Acquire);
    HIDDEN.load(Ordering::Acquire)
}

/// Whether `part` shows.
pub fn shows(part: Part) -> bool {
    hidden() & 1 << part as u32 == 0
}

/// The shade's strength behind the panels, 0 to 1.
pub fn opacity() -> f32 {
    let p = initial(&OPACITY, || var("panel_opacity").map_or(50, |v| opacity_of(&v)));
    f32::from(p) / 100.0
}

/// The panels' size and their letters' size, in percent (`u8::MAX` unread).
static SCALE: AtomicU8 = AtomicU8::new(u8::MAX);

fn scale_of(value: &str) -> u8 {
    value.trim().parse::<u32>().map_or(100, |v| v.clamp(50, 200) as u8)
}

/// How much larger (or smaller) the panels are drawn than their own size.
pub fn scale() -> f32 {
    f32::from(initial(&SCALE, || scale_of(&var("panel_scale").unwrap_or_default()))) / 100.0
}

/// Sets an option of the panels by its key in the menu's file, at once.
/// False if the key is not one of theirs.
pub fn set(key: &str, value: &str) -> bool {
    match key {
        "panel_corner" => CORNER.store(corner_of(value), Ordering::Relaxed),
        "panel_opacity" => OPACITY.store(opacity_of(value), Ordering::Relaxed),
        "panel_scale" => {
            let scale = scale_of(value);
            if SCALE.swap(scale, Ordering::Relaxed) != scale {
                super::SLOTS[super::Place::Corner as usize].resize_text();
            }
        }
        "panel_color" => COLOUR.store(COLOURS.iter().position(|c| c.0 == value.trim()).unwrap_or(0) as u8, Ordering::Relaxed),
        _ => {
            let Some(&(part, _)) = PARTS.iter().find(|(_, k)| *k == key) else { return false };
            let bit = 1 << part as u32;
            hidden();
            if off(value) {
                HIDDEN.fetch_or(bit, Ordering::AcqRel);
            } else {
                HIDDEN.fetch_and(!bit, Ordering::AcqRel);
            }
        }
    }
    true
}

/// Keep the small rate display below the upper-right status area.
/// Use presentation pixels so changing the internal render scale has no effect.
pub(crate) fn place((w, h): (u32, u32), (width, height): (u32, u32), margin: u32) -> (u32, u32) {
    let anchor = initial(&CORNER, || corner_of(&var("panel_corner").unwrap_or_default()));
    match anchor {
        4 => {
            // Read once. Use the remaining travel, so the full panel stays on
            // screen when its contents or the presentation size change.
            static XY: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
            let (x, y) = *XY.get_or_init(|| {
                (coordinate(var("panel_x"), 990), coordinate(var("panel_y"), 215))
            });
            (offset(width, w, x), offset(height, h, y))
        }
        5 => position((w, h), (width, height), margin, (true, false), true),
        _ => position((w, h), (width, height), margin, (anchor & 1 != 0, anchor & 2 != 0),
                      super::perf::size() == super::perf::Size::Small),
    }
}

fn coordinate(s: Option<String>, fallback: u32) -> u32 {
    s.and_then(|v| v.trim().parse::<u32>().ok()).filter(|&v| v <= 1000).unwrap_or(fallback)
}

fn offset(output: u32, panel: u32, thousandths: u32) -> u32 {
    ((u64::from(output.saturating_sub(panel)) * u64::from(thousandths.min(1000)) + 500) / 1000) as u32
}

fn position(
    (w, h): (u32, u32),
    (width, height): (u32, u32),
    margin: u32,
    (right, bottom): (bool, bool),
    small: bool,
) -> (u32, u32) {
    let (room_x, room_y) = (width.saturating_sub(w), height.saturating_sub(h));
    let x = if right { room_x.saturating_sub(margin) } else { margin.min(room_x) };
    let y = if bottom {
        room_y.saturating_sub(margin)
    } else if right && small {
        margin.max(height.div_ceil(5)).min(room_y)
    } else {
        margin.min(room_y)
    };
    (x, y)
}

#[cfg(test)]
mod placement_tests {
    use super::{AtomicU8, Ordering, initial, position, scale_of};

    #[test]
    fn custom_travel_matches_launcher_and_survives_resize() {
        use super::{coordinate, corner_of, offset};
        assert_eq!((corner_of("custom"), corner_of("status")), (4, 5));
        for invalid in [None, Some("1.0"), Some("-1"), Some("1001"), Some("NaN")] {
            assert_eq!(coordinate(invalid.map(str::to_owned), 215), 215);
        }
        assert_eq!(coordinate(Some(" 0 ".into()), 215), 0);
        assert_eq!(offset(1920, 255, 990), 1648);
        assert_eq!(offset(1080, 64, 213), 216);
        for (output, panel) in [(1920_u32, 255), (3440, 139), (1080, 640), (320, 384), (0, 1), (u32::MAX, 0)] {
            let travel = output.saturating_sub(panel);
            assert_eq!(offset(output, panel, 0), 0);
            assert_eq!(offset(output, panel, 500), travel.div_ceil(2));
            assert_eq!(offset(output, panel, 1000), travel);
            assert_eq!(offset(output, panel, u32::MAX), travel);
        }
    }

    #[test]
    fn live_size_wins_during_the_first_paint() {
        let scale = AtomicU8::new(u8::MAX);
        assert_eq!(initial(&scale, || {
            scale.store(scale_of("130"), Ordering::Relaxed);
            scale_of("100")
        }), 130);
        assert_eq!(initial(&scale, || panic!("already chosen")), 130);
        assert_eq!([scale_of("1"), scale_of(""), scale_of("500")], [50, 100, 200]);
    }

    #[test]
    fn mini_reserves_the_upper_right_fifth_in_output_pixels() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160), (2560, 1081)] {
            let (x, y) = position((255, 64), (w, h), 17, (true, false), true);
            assert_eq!((x, y), (w - 272, h.div_ceil(5)));
        }
    }

    #[test]
    fn other_corners_and_the_large_panel_keep_their_original_margins() {
        for r in [false, true] {
            for b in [false, true] {
                for mini in [false, true] {
                    if r && !b && mini { continue; }
                    assert_eq!(position((255, 64), (1920, 1080), 17, (r, b), mini),
                        (if r { 1648 } else { 17 }, if b { 999 } else { 17 }));
                }
            }
        }
    }

    #[test]
    fn oversized_panels_and_margins_stay_clamped() {
        assert_eq!(position((300, 91), (280, 100), 17, (true, false), true), (0, 9));
        assert_eq!(position((5, 5), (0, 0), 17, (true, false), true), (0, 0));
        assert_eq!(position((20, 20), (100, 100), 24, (true, false), true), (56, 24));
    }
}
