//! The small performance panel follows VODKA v0.5.3's two-row layout:
//! real FPS and frame time on top, the 1 % low below. With frame
//! generation the displayed rate is shown in brackets.

use super::super::panels::{self, Part};
use super::canvas::{Align, Canvas};
use super::paint::{O_CYAN, O_LABEL, O_WHITE, Snapshot};

/// The reference's height: layouts are drawn for a screen of this many pixels and scaled to the
/// screen's own.
const REF_H: f32 = 941.0;

/// Reference units to pixels for a screen `height` high.
pub(super) fn scale(height: u32) -> f32 {
    (height as f32 / REF_H).max(0.5)
}

pub(super) fn paint(s: &Snapshot, height: u32) -> Canvas {
    let k = scale(height) * panels::scale();
    let details = panels::shows(Part::SmallDetail);
    let width = if details { 222.0 } else { 138.0 };
    let height = if details { 55.0 } else { 38.0 };
    let pad = 12.0;
    let mut c = Canvas::new((width * k).ceil() as u32, (height * k).ceil() as u32);
    c.k = k;
    let rate = s.fps.map_or_else(|| "-".into(), |fps| format!("{fps:.0}"));
    let mut x = pad * k + c.text(pad * k, 4.0 * k, 25.0 * k, 600, crate::overlay::UPG_LIME, 1.0, Align::Left, &rate);
    x += c.text(x + 5.0 * k, 13.0 * k, 14.0 * k, 400, O_LABEL, 1.0, Align::Left, "FPS") + 5.0 * k;
    if let Some(fps) = s.screen_fps {
        c.text(x + 6.0 * k, 12.0 * k, 15.0 * k, 400, O_CYAN, 1.0, Align::Left, &format!("({fps:.0})"));
    }
    if details {
        let right = (width - pad) * k;
        let time = s.frame_ms.map_or_else(|| "-".into(), |ms| format!("{ms:.1} ms"));
        c.text(right, 11.0 * k, 17.0 * k, 600, O_WHITE, 1.0, Align::Right, &time);
        c.text(pad * k, 34.0 * k, 14.0 * k, 400, O_LABEL, 1.0, Align::Left, "1% low");
        let low = s.low1_ms.map_or_else(|| "-".into(), |ms| format!("{:.0} FPS   {ms:.1} ms", 1000.0 / ms));
        c.text(right, 33.0 * k, 14.0 * k, 600, O_WHITE, 1.0, Align::Right, &low);
    }
    c
}
