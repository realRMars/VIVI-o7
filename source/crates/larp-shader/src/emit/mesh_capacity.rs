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
    Counted,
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

/// The count placement follows VODKA's meshexact approach (GIMZZY).
/// Restrict it to the existing audited one-request path. Its two operands
/// must already be available to the whole group before the sender branches.
/// The declaration stays 128/128. Only the requested output counts change.
#[derive(Clone, Copy)]
pub(super) struct Counts {
    pub block: usize,
    pub vertices: crate::ir::Value,
    pub primitives: crate::ir::Value,
}

pub(super) fn counts(p: &Program, request: u16, exports: impl Iterator<Item = usize>) -> Option<Counts> {
    use crate::gfx10::Operand;
    use crate::ir::{M0, Reg, Value};
    use std::collections::HashMap;
    let (sender, inst) = allocation(p, request)?;
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (pos, &b) in order.iter().enumerate() {
        index[b] = pos;
    }
    if sender == 0 || index[sender] == usize::MAX { return None; }
    let block = crate::ir::idoms(&p.blocks, &order, &index)[sender];
    if block >= p.blocks.len() || block == sender { return None; }
    // No exit, loop or export may bypass the meeting. Reject a cycle
    // through the meeting too: SetMeshOutputCounts must execute only once.
    let mut incoming = vec![0usize; p.blocks.len()];
    let mut reachable = vec![false; p.blocks.len()];
    let mut stack = vec![0];
    while let Some(b) = stack.pop() {
        if b == block || std::mem::replace(&mut reachable[b], true) { continue; }
        let next = p.blocks[b].exit.successors();
        if next.is_empty() { return None; }
        for s in next {
            incoming[s] += 1;
            stack.push(s);
        }
    }
    if exports.into_iter().any(|b| b == block || reachable[b]) { return None; }
    let mut remaining = reachable.iter().filter(|&&r| r).count();
    if block != 0 && incoming[0] == 0 { stack.push(0); }
    while let Some(b) = stack.pop() {
        remaining -= 1;
        for s in p.blocks[b].exit.successors() {
            incoming[s] -= 1;
            if s != block && incoming[s] == 0 { stack.push(s); }
        }
    }
    if remaining != 0 { return None; }
    let mut after = vec![false; p.blocks.len()];
    stack.extend(p.blocks[block].exit.successors());
    while let Some(b) = stack.pop() {
        if b == block { return None; }
        if !std::mem::replace(&mut after[b], true) {
            stack.extend(p.blocks[b].exit.successors());
        }
    }

    // Recognise the packed request V | (P << 12), ignoring plain copies.
    let mut defs = HashMap::new();
    for (b, body) in p.blocks.iter().enumerate() {
        for op in &body.insts {
            for &(_, value) in &op.writes { defs.insert(value, (b, op)); }
        }
    }
    let arg = |op: &crate::ir::Inst, i: usize| {
        let Fields::Sop { src, .. } = &op.fields else { return None };
        let &Operand::Scalar { code, dwords: 1 } = src.get(i)? else { return None };
        op.read(Reg::S(code))
    };
    let strip = |mut v: Value| {
        for _ in 0..32 {
            let Some(&(_, op)) = defs.get(&v) else { break };
            if op.name() != "s_mov_b32" { break; }
            let Some(src) = arg(op, 0) else { break };
            v = src;
        }
        v
    };
    let packed = p.blocks[sender].insts[inst].read(Reg::S(M0))?;
    let (_, or) = *defs.get(&strip(packed))?;
    if or.name() != "s_or_b32" { return None; }
    let left = strip(arg(or, 0)?);
    let right = strip(arg(or, 1)?);
    let unpack = |v| {
        let (_, op) = *defs.get(&v)?;
        let Fields::Sop { src, .. } = &op.fields else { return None };
        if op.name() != "s_lshl_b32" || !matches!(src.get(1), Some(Operand::Const(140) | Operand::Literal(12))) {
            return None;
        }
        Some(strip(arg(op, 0)?))
    };
    let (vertices, primitives) = match (unpack(left), unpack(right)) {
        (Some(p), None) => (right, p),
        (None, Some(p)) => (left, p),
        _ => return None,
    };
    for value in [vertices, primitives] {
        if defs.get(&value).is_some_and(|(b, _)| after[*b])
            || p.blocks.iter().enumerate().any(|(b, body)| after[b] && body.phis.iter().any(|q| q.value == value)) {
            return None;
        }
    }
    Some(Counts { block, vertices, primitives })
}
