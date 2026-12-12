// Ported from the author's own panels for VIctory and Darner (their `hud.rs`): the palette.
//! What a painted panel is drawn from: the figures of the moment ([`Snapshot`]) and the palette.

/// The figures a painted panel is drawn from, taken every quarter second.
#[derive(Clone)]
pub(super) struct Snapshot {
    /// The title's frame rate and frame time over the last second.
    pub(super) fps: Option<f64>,
    pub(super) frame_ms: Option<f64>,
    /// The average frame time of the slowest 1 % of counted frames.
    pub(super) low1_ms: Option<f32>,
    /// The displayed rate with frame generation active.
    pub(super) screen_fps: Option<f64>,
}

// Palette (sRGB 0..255), the settings menu's.
pub(super) const O_WHITE: [u8; 3] = [255, 255, 255];
pub(super) const O_LABEL: [u8; 3] = [198, 207, 219];
pub(super) const O_CYAN: [u8; 3] = [124, 219, 246];
