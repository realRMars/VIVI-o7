//! Mesh output variants for an order-preserving draw. The probe runs the
//! unchanged group IDs, reads the console allocation word, and acknowledges
//! a group at most once. Unacknowledged groups keep the draw on its ordinary
//! pipeline. The small variant changes the two declared output limits.

use std::cell::Cell;

use crate::gfx10::Fields;
use crate::ir::Program;

pub(crate) const SMALL: u32 = 32;

/// GPU address of a private counter, bound only for the probe pipeline.
pub const SLOT_MESH_FITS: u8 = 241;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Normal,
    Probe,
    Small,
}

thread_local! {
    static MODE: Cell<Mode> = const { Cell::new(Mode::Normal) };
}

pub(super) fn mode() -> Mode {
    MODE.get()
}

pub(super) fn with_mode<T>(mode: Mode, f: impl FnOnce() -> T) -> T {
    struct Restore(Mode);
    impl Drop for Restore {
        fn drop(&mut self) {
            MODE.set(self.0);
        }
    }
    let _restore = Restore(MODE.replace(mode));
    f()
}

/// A request can acknowledge a group only if the translated program contains
/// a single allocation instruction and never revisits its block.
pub(super) fn allocation(p: &Program, request: u16) -> Option<(usize, usize)> {
    let mut allocs = p.blocks.iter().enumerate().flat_map(|(b, block)| {
        block.insts.iter().enumerate().filter_map(move |(i, inst)| {
            (matches!(inst.name(), "s_sendmsg" | "s_sendmsghalt")
                && matches!(inst.fields, Fields::Sopp { imm } if imm & 0xf == request))
                .then_some((b, i, inst.name()))
        })
    });
    let (block, inst, "s_sendmsg") = allocs.next()? else { return None };
    if allocs.next().is_some() {
        return None;
    }
    let mut seen = vec![false; p.blocks.len()];
    let mut next = p.blocks[block].exit.successors().to_vec();
    while let Some(b) = next.pop() {
        if b == block {
            return None;
        }
        if !std::mem::replace(&mut seen[b], true) {
            next.extend(p.blocks[b].exit.successors());
        }
    }
    Some((block, inst))
}
