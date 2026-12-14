//! Where the card's time goes: as zones in the profiler (builds that are
//! its client, `larp_tracy::ON`), and in any build with
//! `LARP_CARD_TIMES` set as sums by what ran, printed with the frame
//! line ([`report`]). Nothing otherwise.
//!
//! A host list recorded while a profiler is connected, or with the sums
//! on, takes a timestamp
//! of the card's clock at its start ([`START`]) and wherever the work
//! recorded into it becomes another kind ([`mark`]): draws into another set of targets, dispatches of
//! another program, work of the layer's own, the title's next render
//! phase ([`title_records`]). Each of these places ends the host's render
//! pass anyway, or follows a call that did. The list's close takes the last
//! one and copies them all into a buffer of the list's that stays mapped.
//!
//! Nothing waits for them. When the list's flight lands
//! ([`landed`], the thread that lands flights) the values are there, and
//! each stretch between two of them goes to the profiler as a zone on the
//! row of the host queue that ran the list, inside a zone for the title's
//! phase where one was named.
//!
//! What a zone's length is: the time between two timestamps on one queue.
//! The card runs both queues at once, so a zone holds whatever the other
//! queue's work took from it.
//! A list holds at most [`limit`] marks; what it records past them is in
//! the last zone.
//!
//! The layer's own lists, those no title list is recorded into, take
//! timestamps the same way ([`layer`]): each is one kind of work under a
//! name of its own, its first timestamp at its start, the last at its
//! close ([`layer_close`]). They are the sends ahead of a submission's
//! lists on the graphics queue (uploads into texture objects, the texture
//! events' uploads, readback objects' bytes,
//! card copies brought up to date, copies between card copies), and among
//! its lists on its queue the title's waits recorded again, the state
//! preludes, the copies back behind the lists, the compare of card copies,
//! and the present's copy. Their marks are kept on the thread that
//! prepares the submission ([`LAYERS`]) and go with its flight
//! ([`layers_sent`]), whose landing lands them in the order the queues ran
//! them ([`layers_landed`]). The time between two lists' zones on a queue
//! is the card idle, or lists that take no timestamps: the copy queue's
//! (below), the relay's fetch of card copies' pieces, which is no flight's,
//! and every list of a submission that was waited for at once, which lands
//! nothing.
//!
//! Frame generation's lists are no flight's either: with the sums on they
//! keep their marks themselves ([`OwnerLanded`]), and their owner lands each
//! once its fence says the list has run, when it next looks: at the title's
//! next present, before the next list it records, where its pacer wakes,
//! and when frame generation goes off. That is later than the flights
//! around it land, so a list that ran right before a report is summed in
//! the next one, and its time is in the time between lists of the first as
//! well: at most the lists of one of the title's frames.
//!
//! The copy queue's lists take none. Its timestamps are a query heap of
//! their own kind, and under vkd3d-proton the copy queue is the card's
//! transfer-only queue family where it has one (`device.c`,
//! `VKD3D_QUEUE_FAMILY_TRANSFER`), while the runtime resets and reads a
//! timestamp heap with `vkCmdResetQueryPool` and
//! `vkCmdCopyQueryPoolResults` in the list's own command buffer
//! (`command.c`, `d3d12_command_list_EndQuery`, `_ResolveQueryData`),
//! commands Vulkan allows on graphics and compute queues only. With them
//! on the copy queue's lists the card stopped at the third frame on the
//! NVIDIA driver. A copy wait ahead of a host submission ([`behind`]) marks
//! a dependency. The gap before the submission can include other work and
//! does not measure the duration of the DMA transfer.
//!
//! The sums (`LARP_CARD_TIMES`, [`times`]): each stretch between two
//! timestamps is added to its mark's name when the list lands, by queue, and
//! the frame line is followed by the heaviest forty. Dispatches go under
//! their program, and with the sums on so do draws, under their pipeline's
//! programs (not their set of targets, the profiler's coarser zones): a
//! timestamp wherever the draws change pipeline. Under vkd3d-proton that
//! does not end its render pass: a timestamp whose index the list has not
//! used yet is written inside the open pass, its reset moved to the list's
//! start (`d3d12_command_list_EndQuery`). A stretch runs to the
//! next mark, so it holds what the title recorded after the work it is
//! named for (clears, copies, barriers) and the layer's own work there.
//! The layer's upscaler is the exception: a mark behind it
//! ([`AFTER_UPSCALER`]) ends its stretch where its work ends.
//! Marks a full list could not take are counted ([`FULL`]): their work is
//! in the stretch of the list's last mark. With the sums on, the time
//! between the end of one list and the start of the next on a queue goes
//! there too ([`BETWEEN`], [`between`]): what no timestamp accounts for.
//! It is told apart by how the next list came to the queue ([`sending`]):
//! between two lists of one submission, which the queue had together;
//! before a submission's first list, the part before the submission was
//! sent, where the queue had nothing to run, and the part after, where it
//! had the list and did not begin it, by the waits the queue was told to
//! make ahead of the submission ([`behind`]: for the copy queue's fence,
//! the other queue's, the relay's fetch), with how long the submission
//! had been sent when the list ahead of it ended: one sent long before
//! did not stand for work that was sent just ahead of it. What else stands where the queue
//! had the list: lists that take no timestamps, the host's own step from
//! one list to the next, and the read-back of the list before, which is
//! behind its last timestamp. That last is measured: one
//! close in [`PROBE_EVERY`] appends one timestamp behind the normal
//! read-back. Only that last timestamp needs a second resolve.

use crate::host::HostList;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_READBACK, D3D12_QUERY_HEAP_DESC,
    D3D12_QUERY_HEAP_TYPE_TIMESTAMP, D3D12_QUERY_TYPE_TIMESTAMP, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12GraphicsCommandList, ID3D12QueryHeap,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

mod depth;
pub(crate) use depth::{DepthBoundary, DepthMark, DepthVariant, depth_boundary};

#[cfg(test)]
pub(crate) fn verify_rendered_sample(list: &HostList) {
    let m = list.zones.marks();
    assert_eq!(m.closed, m.marks.len() + 1);
    let mut detail = depth::Detail::default();
    for &(at, start) in &m.depth {
        detail.record(start, 0, &m, at);
    }
    depth::verify_rendered_probe(&detail);
}

/// The mark at the start of a list ([`own`]): what the title records before
/// its first draw or dispatch there (clears, copies, barriers).
pub(crate) const START: &str = "list start, before a draw or dispatch";

/// The mark behind the layer's answer to the title's upscaler dispatch
/// ([`own`]; `crate::dlss`, `crate::fsr`): what the title records from
/// there to its next draw or dispatch (copies, clears, barriers), which
/// the stretches of the upscaler and of the layer's work with it would
/// hold otherwise.
pub(crate) const AFTER_UPSCALER: &str = "the title's work behind its upscaler dispatch";

/// Whether the card's time is summed by what ran (`LARP_CARD_TIMES` on, in
/// the switch words of `larp_core::switch`: `set LARP_CARD_TIMES=0 && ...`
/// stores `"0 "`, which is off).
pub(crate) fn times() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_CARD_TIMES"))
}

/// Whether lists take timestamps at all in this run.
#[inline(always)]
fn on() -> bool {
    larp_tracy::ON || times()
}

/// Whether a draw is marked by its pipeline and not by its targets.
#[inline(always)]
pub(crate) fn draws_by_pipeline() -> bool {
    times()
}


/// VIVI's ordinary gameplay profile needs depth work, upscaling, compute
/// and queue gaps. Keep their boundaries, but avoid a timestamp for every
/// unrelated graphics PSO switch. Full pipeline profiling stays available.
/// This only changes the labels and timestamps on a list, never its draws.
#[inline]
pub(crate) fn focused() -> bool {
    static FOCUS: OnceLock<bool> = OnceLock::new();
    !larp_tracy::ON && times() && *FOCUS.get_or_init(|| larp_core::switch::on("LARP_TIMING_FOCUS"))
}

#[inline]
pub(crate) fn mark_pipeline(
    list: &HostList, what: u64, grouped: bool,
    describe: impl FnOnce() -> (Cow<'static, str>, Option<DepthMark>),
) {
    if !grouped {
        mark_with_depth(list, what, describe);
        return;
    }
    // A whole recording gets the same decision. Mix the non-repeating
    // recording id rather than taking every Nth frame (which can alias
    // cascades or a predictable list order).
    ordinary(list, what, sample_recording(list.id()), describe);
}

const ORDINARY: &str = "draws: other graphics (grouped)";

#[inline]
fn sample_recording(id: u64) -> bool {
    let x = id.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (x ^ (x >> 31)) & 15 == 0
}

/// Only called with focused timing on. Sampled stretches replace grouped
/// stretches on their own lists; neither the draws nor their order change.
#[inline]
fn ordinary(
    list: &HostList, what: u64, sampled: bool,
    describe: impl FnOnce() -> (Cow<'static, str>, Option<DepthMark>),
) {
    let scope = SCOPE.get();
    let id = if sampled { what } else { ORDINARY.as_ptr() as u64 };
    let key = marker_key(id, scope);
    if list.zones.key.load(Ordering::Relaxed) == key { return; }
    let name = if sampled { describe().0 } else { Cow::Borrowed(ORDINARY) };
    marked(&list.list, &list.zones, key, scope, name, None, sampled);
}

#[inline(always)]
fn marker_key(what: u64, scope: Option<&'static str>) -> u64 {
    (what ^ scope.map_or(0, |s| (s.as_ptr() as u64).rotate_left(32))) | 1
}

/// Marks a list keeps: one timestamp each and one at the close. By
/// pipeline a list marks far more often than for the profiler's zones.
fn limit() -> usize {
    if times() { 4095 } else { 255 }
}

/// Marks not taken since the last report because their list was full.
static FULL: AtomicU64 = AtomicU64::new(0);

/// Frames presented since the last report: what the sums are divided by.
/// (The frame line's own count is of its last second only, and the line
/// and the report come every five.)
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// At each frame presented.
#[inline(always)]
pub(crate) fn frame() {
    if times() {
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

thread_local! {
    /// What the title is recording on this thread ([`title_records`]).
    static SCOPE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Says what the title records on this thread from here on (`None`:
/// nothing named), and what was said before: the name of a zone around
/// the work recorded meanwhile. For a hook around a stretch of the
/// title's recording, which puts back what it got.
pub fn title_records(what: Option<&'static str>) -> Option<&'static str> {
    SCOPE.replace(what)
}

/// The timestamps of a list and where they are read.
struct Stamps {
    heap: ID3D12QueryHeap,
    /// One u64 per timestamp, including the optional read-back probe.
    back: ID3D12Resource,
    /// `back`, mapped for as long as it lives.
    at: *const u64,
}

/// A place in a list where its work became another kind.
struct Mark {
    sampled: bool,
    scope: Option<&'static str>,
    name: Cow<'static, str>,
}

#[derive(Default)]
struct Marks {
    stamps: Option<Stamps>,
    /// Mark `i` is at timestamp `i`.
    marks: Vec<Mark>,
    /// Only the tracked depth pipeline carries target and state metadata.
    depth: Vec<(u32, DepthMark)>,
    sample: Option<depth::Sample>,
    /// Whether this recording takes timestamps: a profiler was connected
    /// at its first mark.
    on: bool,
    /// Timestamps the close copied out (0: none): one for each mark and
    /// the close's.
    closed: usize,
    /// The close measured its read-back ([`PROBE_EVERY`]): one more
    /// timestamp is behind those, taken after a read-back.
    probed: bool,
}

// SAFETY: the pointer is into a mapped buffer the struct owns.
unsafe impl Send for Marks {}

/// A host list's marks.
#[derive(Default)]
pub(crate) struct OnList {
    /// What the last mark was for (0: none since the reset).
    key: AtomicU64,
    depth_region: AtomicU8,
    marks: Mutex<Marks>,
}

impl OnList {
    fn marks(&self) -> std::sync::MutexGuard<'_, Marks> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// For a list taken into use again.
    pub(crate) fn reset(&self) {
        if !on() {
            return;
        }
        self.key.store(0, Ordering::Relaxed);
        self.depth_region.store(0, Ordering::Relaxed);
        let mut m = self.marks();
        m.marks.clear();
        m.depth.clear();
        m.sample = None;
        (m.on, m.closed, m.probed) = (false, 0, false);
    }
}

/// Discards any recorded marks on a list that is skipped without submission,
/// so `landed` does not read stale or unpopulated GPU timestamps for it.
pub(crate) fn discard(list: &HostList) {
    list.zones.reset();
}

/// A heap of `count` timestamps for a list and its read-back buffer: one
/// for each mark the list may take, the close's, and the one a close that
/// measures its read-back takes.
fn stamps(count: u32) -> Option<Stamps> {
    let device = &crate::host::host()?.device;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let mut back: Option<ID3D12Resource> = None;
    let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: depth::buffer_bytes(count),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut at = std::ptr::null_mut();
    // SAFETY: plain object creation; a read-back buffer may stay mapped.
    unsafe {
        device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 },
                &mut heap,
            )
            .ok()?;
        device
            .CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)
            .ok()?;
        back.as_ref()?.Map(0, None, Some(&mut at)).ok()?;
    }
    crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &readback, back.as_ref()?);
    Some(Stamps { heap: heap?, back: back?, at: at.cast() })
}

/// Before work of kind `what` (not 0) is recorded into `list`: a mark
/// named by `name` if the last one was for another kind or under another
/// phase of the title's.
#[inline(always)]
pub(crate) fn mark(list: &HostList, what: u64, name: impl FnOnce() -> Cow<'static, str>) {
    mark_with_depth(list, what, || (name(), None));
}

/// Record initial clipping and the actual surface only on a pipeline change
/// or after a recorded boundary. Identical draws keep their original key.
#[inline(always)]
pub(crate) fn mark_with_depth(
    list: &HostList,
    what: u64,
    describe: impl FnOnce() -> (Cow<'static, str>, Option<DepthMark>),
) {
    if !on() {
        return;
    }
    let scope = SCOPE.get();
    let key = marker_key(what, scope);
    if list.zones.key.load(Ordering::Relaxed) != key {
        let (name, depth) = describe();
        marked(&list.list, &list.zones, key, scope, name, depth, false);
    }
}

/// [`mark`] for work of the layer's own, by its name.
#[inline(always)]
pub(crate) fn own(list: &HostList, name: &'static str) {
    mark(list, name.as_ptr() as u64, || Cow::Borrowed(name));
}

/// A mark of `zones`, the marks of `list`, open.
fn marked(
    list: &ID3D12GraphicsCommandList,
    zones: &OnList,
    key: u64,
    scope: Option<&'static str>,
    name: Cow<'static, str>,
    depth: Option<DepthMark>,
    sampled: bool,
) {
    zones.key.store(key, Ordering::Relaxed);
    let mut m = zones.marks();
    if m.marks.is_empty() {
        m.on = times() || larp_tracy::connected();
        if m.on && m.stamps.is_none() {
            m.stamps = stamps(limit() as u32 + 2);
            m.on = m.stamps.is_some();
        }
    }
    if !m.on {
        return;
    }
    if m.marks.len() == limit() {
        FULL.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let at = m.marks.len() as u32;
    depth::finish(list, &mut m.sample);
    if let Some(stamps) = &m.stamps {
        // SAFETY: an open list and its own heap.
        unsafe { list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, at) };
    }
    depth::region(zones, &name, depth.is_some());
    // When this is the last mark, later PSOs can share its interval because
    // their marks no longer fit. Do not credit those draws to a mesh query.
    let partner = if sampled && m.sample.is_none() && m.marks.len() + 1 < limit() {
        if camera_on() { watched(&name).map(|slot| slot + PARTNERS.len()) }
        else { family_bucket(&name).map(|(base, _)| mesh_partner(base)) }
    } else { None };
    m.marks.push(Mark { scope, name, sampled });
    if let Some(start) = depth {
        m.depth.push((at, start));
        if m.sample.is_none() {
            m.sample = depth::sample(list, at, start.area);
        }
    } else if let Some(partner) = partner {
        m.sample = depth::mesh_sample(list, at, partner);
    }
}

/// At the close of `list`, behind everything recorded into it: the last
/// timestamp, and all of them into the list's buffer.
pub(crate) fn close(list: &HostList) {
    if !on() {
        return;
    }
    close_on(&list.list, &list.zones);
}

/// [`close`] of `list`, whose marks are `zones`.
fn close_on(list: &ID3D12GraphicsCommandList, zones: &OnList) {
    let mut m = zones.marks();
    let count = m.marks.len() as u32;
    if !m.on || count == 0 {
        return;
    }
    depth::finish(list, &mut m.sample);
    let Some(stamps) = &m.stamps else {
        return;
    };
    // Keep the first result. Resolving all the original queries a second
    // time just to get the last timestamp duplicates work on the GPU.
    let probed = times() && PROBES.fetch_add(1, Ordering::Relaxed) % PROBE_EVERY == 0;
    // SAFETY: an open list, its own heap and read-back buffer.
    unsafe {
        list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count);
        list.ResolveQueryData(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count + 1, &stamps.back, 0);
        if probed {
            // stamps() reserves limit + 2 entries. This final write is
            // aligned and disjoint even when every normal mark was used.
            let last = count + 1;
            list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, last);
            list.ResolveQueryData(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, last, 1, &stamps.back, u64::from(last) * 8);
        }
    }
    if let Some(sample) = &m.sample {
        sample.resolve(list, stamps);
    }
    (m.closed, m.probed) = (count as usize + 1, probed);
}

/// A list's read-back of its timestamps is on the card behind its last
/// timestamp, in the time before the next list ([`between`]). One close in
/// this many measures it, on lists as they come.
const PROBE_EVERY: u64 = 8;

/// The closes since the start, for [`PROBE_EVERY`].
static PROBES: AtomicU64 = AtomicU64::new(0);

/// What the measured read-backs took since the last report, per host queue.
static READ_BACKS: [Mutex<Sum>; 2] = [const { Mutex::new(Sum { stretches: 0, ticks: 0, longest: 0 }) }; 2];

/// A list of the layer's own ([`layer`]), one recording of it: its one
/// mark, the host queue that runs it, and where among its submission's
/// lists it runs.
pub(crate) struct Layer {
    /// The list, for [`layer_close`] to find it by.
    list: usize,
    zones: OnList,
    queue: usize,
    /// Sent to the graphics queue at once, ahead of its submission's
    /// lists; else among them, on the submission's queue.
    ahead: bool,
    /// Among them: before the submission's title list of this place in
    /// the order they run (their number: behind all of them). Set by
    /// [`layers_before`].
    at: Option<usize>,
    /// Sent ahead: how it was sent, a submission of its own. Among the
    /// submission's lists, it is sent as they are.
    sent: Sending,
}

thread_local! {
    /// The layer's own lists recorded on this thread for the submission
    /// it prepares, in the order they were closed ([`layers_sent`] takes
    /// them).
    static LAYERS: RefCell<Vec<Layer>> = const { RefCell::new(Vec::new()) };
}

/// Layers whose runs were read, or will not be: their timestamps are
/// used again by the next [`layer`].
static SPARE: Mutex<Vec<Layer>> = Mutex::new(Vec::new());

/// At the start of `list`, a list of the layer's own, open and recorded
/// while a submission is prepared on this thread (or, the present's copy,
/// right before it): its first timestamp, under `name`. `ahead`: the list
/// goes to the graphics queue at once, ahead of the submission's lists;
/// else it runs among them. [`layer_close`] takes its last.
pub(crate) fn layer(list: &ID3D12GraphicsCommandList, ahead: bool, name: &'static str) {
    if !on() || !(times() || larp_tracy::connected()) {
        return;
    }
    let spare = SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop();
    let mut layer = match spare {
        Some(layer) => layer,
        None => {
            // One mark, the close's, and a measured read-back's.
            let Some(stamps) = stamps(3) else {
                return;
            };
            let zones = OnList::default();
            zones.marks().stamps = Some(stamps);
            Layer { list: 0, zones, queue: 0, ahead: false, at: None, sent: Sending::default() }
        }
    };
    layer.zones.reset();
    (layer.list, layer.queue, layer.ahead, layer.at) = (list.as_raw() as usize, crate::queues::GRAPHICS, ahead, None);
    layer.sent = Sending::default();
    marked(list, &layer.zones, key(name), None, Cow::Borrowed(name), None, false);
    LAYERS.with(|l| l.borrow_mut().push(layer));
}

/// Before `list`, a list of the layer's own that [`layer`] began, is
/// closed: [`close`] for it.
pub(crate) fn layer_close(list: &ID3D12GraphicsCommandList) {
    if !on() {
        return;
    }
    let at = list.as_raw() as usize;
    LAYERS.with(|layers| {
        if let Some(layer) = layers.borrow_mut().iter_mut().rev().find(|x| x.list == at && x.zones.marks().closed == 0) {
            close_on(list, &layer.zones);
            // (A send ahead goes to its queue right after its close.)
            if layer.ahead
                && times()
                && let Some(host) = crate::host::host()
            {
                layer.sent = Sending::now(host, crate::queues::GRAPHICS);
            }
        }
    });
}

/// What a mark of the layer's own work under `name` is told from the one
/// before it by ([`OnList::key`]).
fn key(name: &'static str) -> u64 {
    name.as_ptr() as u64 | 1
}

/// Marks a list its owner lands keeps ([`OwnerLanded`]): frame generation's
/// second pass.
const OWNER_LANDED_MARKS: usize = 2;

/// The marks of a list of the layer's own that is no flight's (frame
/// generation's, `crate::dlssfg`): its owner sends it to the graphics
/// queue itself, and lands it once it knows the list has run. With the
/// sums on only; nothing otherwise.
#[derive(Default)]
pub(crate) struct OwnerLanded {
    zones: OnList,
    /// How the list was sent, a submission of its own.
    sent: Sending,
}

impl OwnerLanded {
    /// At the start of `list`, open: its first timestamp, under `name`.
    /// The marks of a run before it that did not land ([`Self::landed`])
    /// are dropped.
    pub(crate) fn begin(&mut self, list: &ID3D12GraphicsCommandList, name: &'static str) {
        if !times() {
            return;
        }
        self.zones.reset();
        {
            let mut m = self.zones.marks();
            if m.stamps.is_none() {
                // Its marks, the close's, and a measured read-back's.
                m.stamps = stamps(OWNER_LANDED_MARKS as u32 + 2);
            }
            if m.stamps.is_none() {
                return;
            }
        }
        marked(list, &self.zones, key(name), None, Cow::Borrowed(name), None, false);
    }

    /// Before work of another kind is recorded into `list`: a mark under
    /// `name`, if the last one was under another. Nothing if [`Self::begin`]
    /// took no timestamp; a mark past [`OWNER_LANDED_MARKS`] is not taken
    /// but counted ([`FULL`]).
    pub(crate) fn mark(&self, list: &ID3D12GraphicsCommandList, name: &'static str) {
        if !times() {
            return;
        }
        let key = key(name);
        if self.zones.key.load(Ordering::Relaxed) == key {
            return;
        }
        let taken = self.zones.marks().marks.len();
        if taken == 0 {
            return;
        }
        if taken == OWNER_LANDED_MARKS {
            FULL.fetch_add(1, Ordering::Relaxed);
            return;
        }
        marked(list, &self.zones, key, None, Cow::Borrowed(name), None, false);
    }

    /// Before `list` is closed and sent to the graphics queue, behind
    /// everything recorded into it: [`close`] for it, and how it is sent.
    pub(crate) fn close(&mut self, host: &crate::host::Host, list: &ID3D12GraphicsCommandList) {
        if !times() {
            return;
        }
        close_on(list, &self.zones);
        if self.zones.marks().closed != 0 {
            self.sent = Sending::now(host, crate::queues::GRAPHICS);
        }
    }

    /// The list was closed and not sent after all: nothing of it lands.
    pub(crate) fn not_sent(&mut self) {
        if times() {
            self.zones.reset();
        }
    }

    /// The card has run the list, which the caller knows by the fence it
    /// signalled behind it: [`landed`] for it, once for each run. Lists of
    /// one owner land in the order they ran.
    pub(crate) fn landed(&mut self) {
        if !times() {
            return;
        }
        landed_on(crate::queues::GRAPHICS, &self.zones, self.sent);
        self.zones.reset();
    }
}

/// A wait a host queue was told to make before it runs what is sent to it
/// from then on ([`behind`]): for the copy queue's fence.
pub(crate) const WAIT_COPY: u8 = 1;
/// For the other host queue's fence.
pub(crate) const WAIT_OTHER: u8 = 2;
/// The compute queue's, for the relay's fetch of card copies.
pub(crate) const WAIT_FETCH: u8 = 4;

/// The waits (`WAIT_`) put on each host queue since a submission's first
/// lists were last sent to it.
static WAITS: [AtomicU8; 2] = [const { AtomicU8::new(0) }; 2];

/// Host queue `queue` was told to make the wait `what` (a `WAIT_`): the
/// next submission sent to it stands behind it. With the sums on only.
pub(crate) fn behind(queue: usize, what: u8) {
    if times() {
        WAITS[queue].fetch_or(what, Ordering::Relaxed);
    }
}

/// What a submission stood behind, for the report: the waits `behind`
/// (`WAIT_` bits) put on its queue ahead of it.
fn behind_name(behind: u8) -> &'static str {
    match behind {
        0 => "no wait put on the queue",
        WAIT_COPY => "behind a wait for the copy queue",
        WAIT_OTHER => "behind a wait for the other queue",
        WAIT_FETCH => "behind a wait for the relay's fetch",
        _ => "behind waits of several kinds",
    }
}

/// How lists came to their queue: the submission they were sent as, by a
/// number of its own (0: none taken); what the queue's clock read before
/// the call that sent its first lists (0: not read); and the waits put on
/// the queue ahead of them (`WAIT_` bits).
#[derive(Clone, Copy, Default)]
pub(crate) struct Sending {
    submission: u64,
    clock: u64,
    behind: u8,
}

impl Sending {
    /// A submission about to go to host queue `queue`.
    fn now(host: &crate::host::Host, queue: usize) -> Self {
        static SUBMISSIONS: AtomicU64 = AtomicU64::new(0);
        Sending {
            submission: SUBMISSIONS.fetch_add(1, Ordering::Relaxed) + 1,
            clock: host.queue_clock(queue).map_or(0, |(now, _)| now),
            behind: WAITS[queue].swap(0, Ordering::Relaxed),
        }
    }
}

thread_local! {
    /// How the submission this thread prepares was sent, from its first
    /// lists' send on.
    static SENT: Cell<Sending> = const { Cell::new(Sending { submission: 0, clock: 0, behind: 0 }) };
}

/// Before lists of the submission this thread prepares go to host queue
/// `queue`: noted at the first of them, for the time between lists
/// ([`between`]). With the sums on only.
pub(crate) fn sending(host: &crate::host::Host, queue: usize) {
    if !times() {
        return;
    }
    if SENT.get().submission == 0 {
        SENT.set(Sending::now(host, queue));
    } else {
        // A wait put between a submission's sends holds lists inside it,
        // not the next submission.
        WAITS[queue].store(0, Ordering::Relaxed);
    }
}

/// What [`sending`] noted for the submission this thread prepared, for its
/// flight, which lands its lists with it ([`landed`]).
pub(crate) fn sent_at() -> Sending {
    SENT.take()
}

/// In a submission's preparing on host queue `queue`, once the lists of
/// the layer's own that run before its title list of place `run` (in the
/// order they run) are recorded: those not placed yet are placed there.
pub(crate) fn layers_before(run: usize, queue: usize) {
    if !on() {
        return;
    }
    LAYERS.with(|layers| {
        for layer in layers.borrow_mut().iter_mut().filter(|x| !x.ahead && x.at.is_none()) {
            (layer.at, layer.queue) = (Some(run), queue);
        }
    });
}

/// At the end of a submission's preparing on host queue `queue`, with
/// `runs` title lists: the lists of the layer's own it recorded, those not
/// placed yet behind every title list, in the order the queues run them
/// (the sends ahead first). For its flight, which lands them
/// ([`layers_landed`]).
pub(crate) fn layers_sent(runs: usize, queue: usize) -> Vec<Layer> {
    if !on() {
        return Vec::new();
    }
    layers_before(runs, queue);
    let mut layers = LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    layers.sort_by_key(|l| (l.at.unwrap_or(0), !l.ahead));
    layers
}

/// At the end of a submission waited for at once, once it has run: the
/// lists of the layer's own it recorded are not read, as its title lists
/// are not.
pub(crate) fn layers_unread() {
    if !on() {
        return;
    }
    SENT.take();
    let layers = LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).extend(layers);
}

/// As a flight lands, before its title list of place `run` in the order
/// they ran (`usize::MAX`: behind the last): its lists of the layer's own
/// that ran before it ([`layers_sent`]), each as [`landed`] lands a list.
/// `sent`: the flight's [`sent_at`].
pub(crate) fn layers_landed(layers: &mut Vec<Layer>, run: usize, sent: Sending) {
    if layers.is_empty() {
        return;
    }
    let n = layers.iter().take_while(|l| l.at.unwrap_or(0) <= run).count();
    let done: Vec<Layer> = layers.drain(..n).collect();
    for layer in &done {
        landed_on(layer.queue, &layer.zones, if layer.ahead { layer.sent } else { sent });
    }
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).extend(done);
}

/// A host queue's row in the profiler, and when the profiler was last told
/// what the queue's clock reads.
struct Row {
    row: larp_tracy::CardRow,
    synced: Mutex<std::time::Instant>,
}

/// Host queue `queue`'s row, made at its first use; the profiler is told
/// the clock's reading again every second.
fn row(queue: usize) -> Option<&'static larp_tracy::CardRow> {
    static ROWS: [OnceLock<Option<Row>>; 2] = [const { OnceLock::new() }; 2];
    let host = crate::host::host()?;
    let row = ROWS[queue]
        .get_or_init(|| {
            let made = host.queue_clock(queue).and_then(|(now, hz)| {
                let name = ["card: graphics queue", "card: compute queue"][queue];
                larp_tracy::CardRow::new(name, now as i64, (1e9 / hz.max(1) as f64) as f32)
            });
            if made.is_none() {
                tracing::warn!(queue, "card time zones: none for this queue; its clock could not be read against ours");
            }
            made.map(|row| Row { row, synced: Mutex::new(std::time::Instant::now()) })
        })
        .as_ref()?;
    let mut synced = row.synced.lock().unwrap_or_else(|e| e.into_inner());
    if synced.elapsed().as_secs() >= 1
        && let Some((now, _)) = host.queue_clock(queue)
    {
        row.row.sync(now as i64);
        *synced = std::time::Instant::now();
    }
    Some(&row.row)
}

/// After the card ran `list` on host queue `queue`, lists in the order it
/// ran them: the list's zones, to the profiler. `sent`: how the list's
/// submission was sent ([`sent_at`]).
pub(crate) fn landed(queue: usize, list: &HostList, sent: Sending) {
    if !on() {
        return;
    }
    landed_on(queue, &list.zones, sent);
}

/// [`landed`] for a list whose marks are `zones`.
fn landed_on(queue: usize, zones: &OnList, sent: Sending) {
    let m = zones.marks();
    let Some(stamps) = m.stamps.as_ref().filter(|_| m.closed == m.marks.len() + 1) else {
        return;
    };
    // SAFETY: the mapped buffer the list's run copied `closed` timestamps
    // into; the run is over.
    let t = unsafe { std::slice::from_raw_parts(stamps.at, m.closed + usize::from(m.probed)) };
    if times() {
        sum(queue, &m, t);
        // The list's end: its close, or behind the read-back a close that
        // measured it took first, so that the time to the next list holds
        // one read-back as any list's does.
        let mut end = t[m.closed - 1];
        if m.probed {
            READ_BACKS[queue].lock().unwrap_or_else(|e| e.into_inner()).add(t[m.closed].saturating_sub(end));
            end = end.max(t[m.closed]);
        }
        SPANS[queue].lock().unwrap_or_else(|e| e.into_inner()).spans.push(Span {
            start: t[0],
            end,
            sent,
            last: m.marks[m.marks.len() - 1].name.clone(),
        });
    }
    if !larp_tracy::ON || !larp_tracy::connected() {
        return;
    }
    let Some(row) = row(queue) else {
        return;
    };
    let same = |a: Option<&str>, b: Option<&str>| a.map(str::as_ptr) == b.map(str::as_ptr);
    let mut i = 0;
    while i < m.marks.len() {
        let scope = m.marks[i].scope;
        let end = (i + 1..m.marks.len()).find(|&j| !same(m.marks[j].scope, scope)).unwrap_or(m.marks.len());
        if let Some(scope) = scope {
            row.begin(scope, t[i] as i64);
        }
        for k in i..end {
            row.begin(&m.marks[k].name, t[k] as i64);
            row.end(t[k + 1] as i64);
        }
        if scope.is_some() {
            row.end(t[end] as i64);
        }
        i = end;
    }
}

/// What the card's time by what ran holds of one kind of work on one queue
/// since the last report: its stretches, their ticks, the longest one's.
#[derive(Default, Clone, Copy)]
struct Sum {
    stretches: u64,
    ticks: u64,
    longest: u64,
}

/// Clipped area at the start of a tracked depth stretch. These are bounds,
/// not shaded pixels. Adjacent clears and barriers have separate boundaries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DepthStart {
    Unknown,
    Empty,
    UpTo512Sq,
    UpTo1024Sq,
    UpTo2048Sq,
    Larger,
}

/// Keep the breakdown outside the main sums, under the same lock and in
/// the same report window. Do not double count it as more work on the card.
#[derive(Default)]
struct QueueSums {
    sampled: std::collections::HashMap<String, Sum>,
    names: std::collections::HashMap<String, Sum>,
    depth: [Sum; DepthStart::Larger as usize + 1],
    depth_detail: depth::Detail,
    family: [FamilyCost; FAMILY_BUCKETS.len()],
    plain_six: [PartnerCost; PARTNERS.len()],
    camera: [FamilyCost; WATCH.len()],
    phases: std::collections::HashMap<&'static str, Sum>,
    joined: [[Sum; 2]; WATCH.len()],
    linked: [Sum; WATCH.len()],
    associations: std::collections::HashMap<(usize,&'static str,bool),Sum>,
}

// Report only the samples already taken on grouped lists. A pipeline
// interval includes the pixel pass. Neither phase nor shader subsets are
// additional queue time. The linked counter is a subset, not additional time.
const WATCH: [&str; 8] = ["29f7805ffefc2e63", "fd08d25a8c755b78",
    "18bbb989c875c8fb", "0a2ea81ca59d6510", "adc5c689b0552cc2",
    "674e860f9713b8ce", "dbbc6ccc56963935", "ff2afa5e9a460ff0"];

fn camera_on() -> bool {
    static ENABLE: OnceLock<bool> = OnceLock::new();
    *ENABLE.get_or_init(|| larp_core::switch::on("VIVI_CAMERA_MESH")) && focused()
}

fn watched(name: &str) -> Option<usize> {
    let text = name.strip_prefix("draws: ")?;
    let stage = text.split_once(" + ").map_or(text, |(first,_)|first);
    let rest = stage.strip_prefix("mesh ").or_else(|| stage.rsplit_once("[mesh ").map(|s|s.1))?;
    let hash = rest.split([' ', ']']).next()?;
    let i = WATCH[..8].iter().position(|&m| m==hash)?;
    Some(i)
}

#[test]
fn watched_mesh_requires_exact_stage_and_link() {
    assert_eq!(watched("draws: mesh ff2afa5e9a460ff0 [vivi:linked]"),Some(7));
    assert_eq!(watched("draws: mesh ff2afa5e9a460ff0 + pixel 3084ebdc38f9b9ec"),Some(7));
    assert_eq!(watched("draws: x [mesh 29f7805ffefc2e63] + pixel other"),Some(0));
    assert_eq!(watched("draws: mesh ff2afa5e9a460ff00 [vivi:linked]"),None);
    assert_eq!(watched("draws: vertex x + pixel 29f7805ffefc2e63"),None);
}

// 553's top pixel program ran behind two different mesh programs. Keep
// the measured interval attached to the whole pipeline. These are subsets
// of the ordinary sample, never more time to add to the queue or to depth.
const FAMILY_BUCKETS: [&str; 8] = [
    "1:plain:fixed", "1:plain:counted", "1:quad:fixed", "1:quad:counted",
    "6:plain:fixed", "6:plain:counted", "6:quad:fixed", "6:quad:counted",
];

fn family_bucket(name: &str) -> Option<(&str, usize)> {
    let (base, label) = name.strip_suffix(']')?.rsplit_once(" [vivi:")?;
    let mesh = base.starts_with("draws: mesh ") || base.contains("[mesh ");
    let pixel = base.ends_with(" + pixel 3b8e20bfbc47af72") || base.ends_with("[pixel 3b8e20bfbc47af72]");
    if !mesh || !pixel { return None; }
    let bucket = FAMILY_BUCKETS.iter().position(|&key| key == label)?;
    Some((base, bucket))
}

// In 554 the longest detailed probe was shorter than the average
// measured interval. Use all landed timestamps for the duration split,
// leaving the existing single query slot and retirement path untouched.
const PARTNERS: [&str; 3] = ["674e860f9713b8ce", "dbbc6ccc56963935", "other"];
const SIX_PLAIN_COUNTED: usize = 5;
static REPORT_HZ: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn mesh_partner(base: &str) -> usize {
    let key = base.split_once("mesh ").map(|(_, tail)| tail.split([' ', ']']).next().unwrap_or(""));
    PARTNERS[..2].iter().position(|&p| Some(p) == key).unwrap_or(2)
}

#[derive(Default)]
struct PartnerCost {
    all: FamilyCost,
    // Under 200 us, 200 us to below 1 ms, 1 ms and up, no clock yet.
    bins: [Sum; 4],
}

impl PartnerCost {
    fn record(&mut self, ticks: u64, hz: u64, stats: Option<depth::MeshStats>) {
        self.all.record(ticks, stats);
        let bin = if hz == 0 { 3 } else if ticks < hz.div_ceil(5000) { 0 }
            else if ticks < hz.div_ceil(1000) { 1 } else { 2 };
        self.bins[bin].record(ticks);
    }

    fn report(&self, queue: usize, ms: &impl Fn(u64) -> f64, partner: &str) {
        if self.all.total.stretches == 0 { return; }
        let counts = self.bins.map(|s| s.stretches);
        let costs = self.bins.map(|s| ms(s.ticks));
        tracing::info!(target: "larp_gpu::host", queue, partner, counts = ?counts, costs_ms = ?costs,
            max_ms = ms(self.all.total.longest), samples = self.all.measured.stretches,
            sampled_ms = ms(self.all.measured.ticks), ms_invocations = self.all.mesh,
            ms_primitives = self.all.primitives, ps_invocations = self.all.pixels,
            "six target counted: durations by mesh partner");
    }
}

#[test]
fn counted_six_preserves_every_tick_including_uncalibrated_intervals() {
    assert_eq!(FAMILY_BUCKETS[SIX_PLAIN_COUNTED], "6:plain:counted");
    assert_eq!(mesh_partner("draws: mesh 674e860f9713b8ce + pixel test"), 0);
    assert_eq!(mesh_partner("draws: A [mesh dbbc6ccc56963935] + pixel test"), 1);
    assert_eq!(mesh_partner("draws: mesh dbbc6ccc569639350 + pixel test"), 2);
    let mut cost = PartnerCost::default();
    for ticks in [199, 200, 999, 1000, 1001] { cost.record(ticks, 1_000_000, None); }
    cost.record(301, 0, None);
    assert_eq!(cost.bins.map(|s| s.stretches), [1, 2, 2, 1]);
    assert_eq!(cost.bins.map(|s| s.ticks), [199, 1199, 2001, 301]);
    assert_eq!(cost.all.total.ticks, 3700);
}

#[derive(Default)]
struct FamilyCost {
    total: Sum,
    measured: Sum,
    mesh: u64,
    primitives: u64,
    pixels: u64,
}

impl FamilyCost {
    fn record(&mut self, ticks: u64, probe: Option<depth::MeshStats>) {
        self.total.record(ticks);
        if let Some(s) = probe {
            self.measured.record(ticks);
            self.mesh += s.MSInvocations;
            self.primitives += s.MSPrimitives;
            self.pixels += s.PSInvocations;
        }
    }

    fn report(&self, queue: usize, frames: f64, ms: &impl Fn(u64) -> f64, bucket: &str) {
        if self.total.stretches == 0 { return; }
        tracing::info!(target: "larp_gpu::host", queue, frames, bucket,
            intervals = self.total.stretches, total_ms = ms(self.total.ticks),
            samples = self.measured.stretches, sampled_ms = ms(self.measured.ticks),
            ms_invocations = self.mesh, ms_primitives = self.primitives, ps_invocations = self.pixels,
            "ordinary family: sampled pipeline intervals");
    }
}

static SUMS: [Mutex<Option<QueueSums>>; 2] = [const { Mutex::new(None) }; 2];

/// Adds a landed list's stretches to the sums of `queue`.
fn sum(queue: usize, marks: &Marks, t: &[u64]) {
    let mut sums = SUMS[queue].lock().unwrap_or_else(|e| e.into_inner());
    sum_marks_at(sums.get_or_insert_with(Default::default), marks, t, REPORT_HZ[queue].load(Ordering::Relaxed));
}

#[cfg(test)]
fn sum_marks(sums: &mut QueueSums, marks: &Marks, t: &[u64]) {
    sum_marks_at(sums, marks, t, 0);
}

fn sum_marks_at(sums: &mut QueueSums, marks: &Marks, t: &[u64], hz: u64) {
    for &(at, start) in &marks.depth {
        let k = at as usize;
        let ticks = t[k + 1].saturating_sub(t[k]);
        sums.depth[start.area as usize].record(ticks);
        sums.depth_detail.record(start, ticks, marks, at);
    }
    let mut k = 0;
    while k < marks.marks.len() {
        let mark = &marks.marks[k];
        if !mark.sampled {
            record_ticks(&mut sums.names, &mark.name, t[k + 1].saturating_sub(t[k]));
            k += 1;
            continue;
        }
        // Preserve the original grouped count and longest stretch. Keep
        // the per-pipeline distribution out of queue totals and boundaries.
        let begin = k;
        while let Some(m) = marks.marks.get(k)
            && m.sampled && m.scope == mark.scope
        {
            let ticks = t[k + 1].saturating_sub(t[k]);
            if camera_on() {
                sums.phases.entry(m.scope.unwrap_or("unattributed")).or_default().record(ticks);
                if let Some(slot) = watched(&m.name) {
                    if slot==5 || slot==6 {
                        let exact=m.name.contains("pixel 3b8e20bfbc47af72");
                        sums.associations.entry((slot,m.scope.unwrap_or("unattributed"),exact)).or_default().record(ticks);
                    }
                    sums.camera[slot].record(ticks, depth::mesh_counts(marks, k as u32));
                    if m.name.ends_with(" [vivi:linked]") { sums.linked[slot].record(ticks); }
                    match m.scope {
                        Some("phase 67") => sums.joined[slot][0].record(ticks),
                        Some("phase 76: g-buffer, trees") => sums.joined[slot][1].record(ticks),
                        _ => {}
                    }
                }
            }
            let pair = if let Some((base, bucket)) = family_bucket(&m.name) {
                let stats = depth::mesh_counts(marks, k as u32);
                sums.family[bucket].record(ticks, stats);
                if bucket == SIX_PLAIN_COUNTED {
                    sums.plain_six[mesh_partner(base)].record(ticks, hz, stats);
                }
                base
            } else {
                m.name.as_ref()
            };
            record_ticks(&mut sums.sampled, pair, ticks);
            k += 1;
        }
        record_ticks(&mut sums.names, ORDINARY, t[k].saturating_sub(t[begin]));
    }
}

fn record_ticks(map: &mut std::collections::HashMap<String, Sum>, name: &str, ticks: u64) {
    match map.get_mut(name) {
        Some(s) => s,
        None => map.entry(name.to_owned()).or_default(),
    }.record(ticks);
}

/// Raw ticks are converted once at the landing queue frequency. Only the
/// sampled duration has programme identities. The rest is left unassigned.
fn report_sampled(
    queue: usize, frames: f64, ms: &impl Fn(u64) -> f64, grouped_ticks: u64,
    sampled: std::collections::HashMap<String, Sum>,
) {
    if sampled.is_empty() { return; }
    let mut stages = std::collections::HashMap::<&str, u64>::new();
    let mut families = [0_u64; 3];
    let mut pairs = Vec::with_capacity(sampled.len());
    let mut intervals = 0;
    for (name, sum) in &sampled {
        let programs = name.strip_prefix(DRAWS).unwrap_or(name);
        let family = if programs.starts_with("mesh ") { 0 } else if programs.starts_with("vertex ") { 1 } else { 2 };
        families[family] += sum.ticks;
        *stages.entry(programs.rsplit(" + ").next().unwrap_or(programs)).or_default() += sum.ticks;
        intervals += sum.stretches;
        pairs.push((programs, sum.ticks));
    }
    let heaviest = |mut items: Vec<(&str, u64)>| {
        items.sort_unstable_by_key(|(_, t)| std::cmp::Reverse(*t));
        items.iter().take(10).map(|(name, ticks)| format!("{name}={:.5}", ms(*ticks)))
            .collect::<Vec<_>>().join("; ")
    };
    tracing::info!(target: "larp_gpu::host", queue, frames, intervals, grouped_ms = ms(grouped_ticks),
        mesh_ms = ms(families[0]), vertex_ms = ms(families[1]), other_ms = ms(families[2]),
        last_stage_ms = %heaviest(stages.into_iter().collect()), pairs_ms = %heaviest(pairs),
        "ordinary graphics sample: measured totals in ms within the grouped time");
}

#[cfg(test)]
pub(crate) fn sample_for_test(list: &HostList, what: u64, name: &'static str) {
    ordinary(list, what, true, || (Cow::Borrowed(name), None));
}

#[cfg(test)]
pub(crate) fn verify_ordinary_sample_for_test(list: &HostList) {
    let m = list.zones.marks();
    assert_eq!(m.closed, m.marks.len() + 1);
    let mut sums = QueueSums::default();
    // SAFETY: called after synchronous execute and before the recording is recycled.
    let t = unsafe { std::slice::from_raw_parts(m.stamps.as_ref().unwrap().at, m.closed) };
    sum_marks(&mut sums, &m, t);
    let sampled = sums.sampled.values().map(|s| s.ticks).sum::<u64>();
    let grouped = sums.names[ORDINARY].ticks;
    assert!(sampled > 0 && sampled <= grouped);
    assert_eq!(sums.sampled.len(), 2);
    assert!(sums.sampled.values().all(|s| s.stretches == 1024));
    assert_eq!(sums.names.values().map(|s| s.ticks).sum::<u64>(), t[m.closed - 1] - t[0]);
    eprintln!("2048 GPU intervals resolved across two sampled programs, grouped ticks {grouped}, sampled {sampled}");
}

#[cfg(test)]
pub(crate) fn family_sample_for_test(list: &HostList, counted: bool) {
    sample_for_test(list, 0x5540, if counted {
        "draws: mesh synthetic + pixel 3b8e20bfbc47af72 [vivi:1:plain:counted]"
    } else {
        "draws: mesh synthetic + pixel 3b8e20bfbc47af72 [vivi:1:plain:fixed]"
    });
    let mut m = list.zones.marks();
    let at = m.marks.len().checked_sub(1).expect("enable LARP_CARD_TIMES") as u32;
    if m.sample.is_none() {
        m.sample = depth::force_mesh_for_test(&list.list, at);
    }
    assert!(m.sample.is_some(), "requires mesh pipeline statistics");
}

#[cfg(test)]
pub(crate) fn verify_family_sample_for_test(list: &HostList, counted: bool) {
    let m = list.zones.marks();
    assert_eq!(m.closed, m.marks.len() + 1);
    let mut sums = QueueSums::default();
    // SAFETY: called only after blocking execution and before list recycling.
    let t = unsafe { std::slice::from_raw_parts(m.stamps.as_ref().unwrap().at, m.closed) };
    sum_marks(&mut sums, &m, t);
    let f = &sums.family[usize::from(counted)];
    assert_eq!((f.total.stretches, f.measured.stretches), (1, 1));
    assert_eq!(f.total.ticks, f.measured.ticks);
    assert_eq!(sums.sampled["draws: mesh synthetic + pixel 3b8e20bfbc47af72"].ticks, f.total.ticks);
    assert_eq!(sums.names.values().map(|s| s.ticks).sum::<u64>(), t[m.closed - 1] - t[0]);
    eprintln!("Synthetic mesh sample counted={counted}: MSInvocations={} MSPrimitives={} PSInvocations={}",
        f.mesh, f.primitives, f.pixels);
    assert!(f.mesh > 0 && f.primitives > 0 && f.pixels > 0);
}

#[test]
fn family_buckets_split_only_sampled_stretches_and_preserve_rankings() {
    let named = |name, sampled| Mark { scope: None, name: Cow::Borrowed(name), sampled };
    let m = Marks { marks: vec![
        named("draws: mesh a + pixel 3b8e20bfbc47af72 [vivi:6:plain:counted]", true),
        named("draws: mesh a + pixel 3b8e20bfbc47af72 [vivi:1:plain:counted]", true),
        named("draws: mesh b + pixel 3b8e20bfbc47af72 [vivi:6:quad:fixed]", true),
        named(ORDINARY, false),
        named("draws: mesh b + pixel 3b8e20bfbc47af72 [vivi:6:quad:fixed]", true),
    ], ..Default::default() };
    let mut sums = QueueSums::default();
    sum_marks(&mut sums, &m, &[0, 3, 9, 17, 29, 31]);
    assert_eq!(sums.names[ORDINARY].ticks, 31);
    assert_eq!(sums.sampled.len(), 2);
    assert_eq!(sums.sampled["draws: mesh a + pixel 3b8e20bfbc47af72"].ticks, 9);
    assert_eq!(sums.family[5].total.ticks, 3);
    assert_eq!(sums.plain_six[2].bins[3].ticks, 3);
    assert_eq!(sums.family[1].total.ticks, 6);
    assert_eq!((sums.family[6].total.stretches, sums.family[6].total.ticks), (2, 10));
    assert_eq!(sums.family.iter().map(|s| s.total.ticks).sum::<u64>(), 19);
    assert_eq!(sums.family.iter().map(|s| s.measured.stretches).sum::<u64>(), 0);
    assert_eq!(family_bucket("draws: M [mesh a] + P [pixel 3b8e20bfbc47af72] [vivi:6:quad:counted]").unwrap().1, 7);
    assert!(family_bucket("draws: mesh a + pixel other [vivi:6:plain:fixed]").is_none());
    assert!(family_bucket("draws: mesh a + pixel 3b8e20bfbc47af72 [vivi:2:plain:fixed]").is_none());
    assert!(family_bucket("draws: vertex a + pixel 3b8e20bfbc47af72 [vivi:1:plain:counted]").is_none());
    let mut f = FamilyCost::default();
    f.record(3, None);
    f.record(4, Some(depth::MeshStats {
        MSInvocations: 10, MSPrimitives: 11, PSInvocations: 123, ..Default::default()
    }));
    assert_eq!((f.measured.stretches, f.measured.ticks, f.total.ticks), (1, 4, 7));
    assert_eq!((f.mesh, f.primitives, f.pixels), (10, 11, 123));
}

#[test]
fn ordinary_samples_partition_the_group_without_inflating_the_queue() {
    let named = |name, sampled| Mark { scope: None, name: Cow::Borrowed(name), sampled };
    let mut m = Marks { marks: vec![
        named("draws: mesh a + pixel x", true), named("draws: vertex b + pixel x", true),
        named("draws: mesh a + pixel x", true), named("depth", false),
        named("draws: vertex b + pixel x", true), named("dispatch", false),
    ], depth: vec![(3, DepthStart::Larger.into())], ..Default::default() };
    m.marks[2].scope = Some("second");
    let mut s = QueueSums::default();
    sum_marks(&mut s, &m, &[0, 5, 12, 15, 19, 21, 27, 999]);
    assert_eq!(s.names.values().map(|v| v.ticks).sum::<u64>(), 27);
    assert_eq!(s.names[ORDINARY].ticks, 17);
    assert_eq!(s.names[ORDINARY].stretches, 3);
    assert_eq!(s.names[ORDINARY].longest, 12);
    assert_eq!(s.sampled["draws: mesh a + pixel x"].ticks, 8);
    assert_eq!(s.sampled["draws: vertex b + pixel x"].ticks, 9);
    assert_eq!(s.depth[DepthStart::Larger as usize].ticks, 4);
    let picked = (1..65537).filter(|&id| sample_recording(id)).count();
    assert!((3700..4500).contains(&picked), "{picked}");
}

#[test]
fn depth_start_uses_only_named_intervals_without_adding_queue_time_or_probe() {
    let mark = |name: &'static str| Mark { sampled: false, scope: None, name: Cow::Borrowed(name) };
    let marks = Marks {
        marks: vec![mark("other"), mark("depth"), mark("depth"), mark("other"), mark("depth")],
        depth: vec![(1, DepthStart::Larger.into()), (2, DepthStart::Empty.into()), (4, DepthStart::Larger.into())],
        ..Default::default()
    };
    let mut sums = QueueSums::default();
    // Last stamp is the probe. A zero-duration stretch still counts.
    sum_marks(&mut sums, &marks, &[0, 3, 12, 12, 17, 27, 90]);
    let large = sums.depth[DepthStart::Larger as usize];
    assert_eq!((large.ticks, large.stretches, large.longest), (19, 2, 10));
    assert_eq!(sums.depth[DepthStart::Empty as usize].stretches, 1);
    assert_eq!(sums.names.len(), 2);
    assert_eq!(sums.names["other"].ticks, 8);
    assert_eq!(sums.names["depth"].ticks, 19);
    assert_eq!(sums.names.values().map(|s| s.ticks).sum::<u64>(), 27);
}

/// The name of the time on a queue between its lists ([`between`]).
const BETWEEN: &str = "between lists";

/// A list landed on a host queue: its first and last timestamp, how it was
/// sent, and the name of its last mark.
struct Span {
    start: u64,
    end: u64,
    sent: Sending,
    last: Cow<'static, str>,
}

/// A host queue's lists landed since the last report, and of those before
/// the one that reached furthest: its last timestamp, its last mark and
/// its submission.
struct Spans {
    spans: Vec<Span>,
    reach: u64,
    last: Cow<'static, str>,
    submission: u64,
}

/// [`Spans`] per host queue.
static SPANS: [Mutex<Spans>; 2] =
    [const { Mutex::new(Spans { spans: Vec::new(), reach: 0, last: Cow::Borrowed(""), submission: 0 }) }; 2];

/// The time on a host queue that no landed list's timestamps cover
/// ([`between`]).
#[derive(Default)]
struct Gaps {
    all: Sum,
    /// Between two lists of one submission.
    inside: Sum,
    /// Before a submission's first list, until the submission was sent:
    /// the queue had nothing to run.
    unsent: Sum,
    /// Before a submission's first list, from when it was sent; and by the
    /// waits put on the queue ahead of the submission (`WAIT_` bits).
    sent: Sum,
    /// The lead and wait bits of the very stretch counted in `sent.longest`.
    longest_lead: u64,
    longest_waits: u8,
    sent_behind: [Sum; 8],
    /// Of `sent_behind`, the stretches before a submission sent less than
    /// [`SENT_LATE_MS`] before the list ahead of it ended, or after: what
    /// the queue was told to wait for may still have been running.
    sent_late: [Sum; 8],
    /// For the remaining stretches, how long the submission had been sent
    /// when the list ahead of it ended, by the same waits.
    sent_lead: [Sum; 8],
    /// Before a submission's first list, when it was sent not read.
    unknown: Sum,
    /// `inside` and `sent`, by the last kind of work before the stretch.
    after: std::collections::HashMap<String, Sum>,
}

impl Sum {
    fn record(&mut self, ticks: u64) {
        self.stretches += 1;
        self.ticks += ticks;
        self.longest = self.longest.max(ticks);
    }

    fn add(&mut self, ticks: u64) {
        if ticks > 0 {
            self.record(ticks);
        }
    }
}

/// A submission sent less than this before the list ahead of it ended is
/// counted apart ([`Gaps`]): the copies and the other queue's work it was
/// put behind are sent just ahead of it, and take about this long or less.
const SENT_LATE_MS: u64 = 1;

impl Gaps {
    /// Split a gap at the send clock. The lead is zero for a send at or
    /// after the preceding list's end. Keep the first peak in a tie.
    fn split_sent(&mut self, reach: u64, start: u64, sent: Sending, late: u64) -> u64 {
        let cut = sent.clock.clamp(reach, start);
        self.unsent.add(cut - reach);
        let ticks = start - cut;
        if ticks == 0 {
            return 0;
        }
        let lead = reach.saturating_sub(sent.clock);
        let waits = sent.behind & (WAIT_COPY | WAIT_OTHER | WAIT_FETCH);
        if ticks > self.sent.longest {
            self.longest_lead = lead;
            self.longest_waits = waits;
        }
        self.sent.add(ticks);
        let behind = usize::from(waits);
        self.sent_behind[behind].add(ticks);
        if lead < late {
            self.sent_late[behind].add(ticks);
        } else {
            self.sent_lead[behind].add(lead);
        }
        ticks
    }
}

/// The time on host queue `queue` since the last report that no landed
/// list's timestamps cover: each stretch from the end of one list to the
/// start of the next, in the order of their timestamps, by how the next
/// came to the queue ([`Gaps`]). The clock at a send is read on the
/// sending thread before the call that sends, so what the host's own
/// queueing of the call takes counts as time the queue had the list.
/// `late`: [`SENT_LATE_MS`] in the queue's ticks.
fn between(queue: usize, late: u64) -> Gaps {
    let mut spans = SPANS[queue].lock().unwrap_or_else(|e| e.into_inner());
    let mut landed = std::mem::take(&mut spans.spans);
    landed.sort_unstable_by_key(|s| s.start);
    let mut gaps = Gaps::default();
    for s in landed {
        if spans.reach != 0 && s.start > spans.reach {
            let gap = s.start - spans.reach;
            gaps.all.add(gap);
            let had = if s.sent.submission != 0 && s.sent.submission == spans.submission {
                gaps.inside.add(gap);
                gap
            } else if s.sent.clock == 0 {
                gaps.unknown.add(gap);
                0
            } else {
                gaps.split_sent(spans.reach, s.start, s.sent, late)
            };
            if had > 0 {
                match gaps.after.get_mut(spans.last.as_ref()) {
                    Some(sum) => sum.add(had),
                    None => gaps.after.entry(spans.last.as_ref().to_owned()).or_default().add(had),
                }
            }
        }
        if s.end >= spans.reach {
            (spans.reach, spans.last, spans.submission) = (s.end, s.last, s.sent.submission);
        }
    }
    gaps
}

/// With `LARP_CARD_TIMES`, behind the frame line: the card's time since
/// the last report by what ran, over the frames presented since. Per queue the sum of all
/// stretches a frame and the marks full lists did not take; then the
/// heaviest forty kinds of both queues with their milliseconds a frame,
/// stretches a frame and longest stretch, the time between lists
/// ([`between`]) among them but not in the queue's sum (all of it, its
/// parts, what the lists' read-backs took by those measured, and on the
/// graphics queue the three heaviest kinds of work that the time a list
/// was the queue's and not begun followed); then the draws
/// summed over all pipelines by the program of their last stage, the
/// heaviest thirty.
pub(crate) fn report() {
    crate::draw::hybrid::report();
    if !times() {
        return;
    }
    let frames = FRAMES.swap(0, Ordering::Relaxed).max(1) as f64;
    let mut all: Vec<(f64, f64, f64, String)> = Vec::new();
    let mut queues = [(0.0, 0); 2];
    // The draws again by the program of their last stage: one pixel
    // program is in many pipelines, each too light for the forty.
    let mut last_stage: std::collections::HashMap<String, f64> = Default::default();
    // Per queue, by the waits put on it: how its submissions stood.
    let mut stood: Vec<String> = Vec::new();
    for queue in 0..2 {
        let hz = crate::host::host_if_initialized()
            .and_then(|h| h.queue_clock(queue))
            .map(|(_, hz)| hz)
            .filter(|&hz| hz != 0);
        let gaps = between(queue, hz.map_or(0, |hz| (hz * SENT_LATE_MS).div_ceil(1000)));
        if let Some(freq) = hz { REPORT_HZ[queue].store(freq, Ordering::Relaxed); }
        let Some(QueueSums { names: sums, depth, depth_detail, sampled, family, plain_six, camera, phases, joined, linked, associations }) = SUMS[queue].lock().unwrap_or_else(|e| e.into_inner()).take() else {
            continue;
        };
        let Some(hz) = hz else {
            continue;
        };
        let ms = |ticks: u64| ticks as f64 * 1e3 / hz as f64;
        report_sampled(queue, frames, &ms, sums.get(ORDINARY).map_or(0, |s| s.ticks), sampled);
        for (slot, (key, cost)) in WATCH.iter().zip(&camera).enumerate() {
            if cost.total.stretches == 0 { continue; }
            tracing::info!(target: "larp_gpu::host", queue, frames, mesh_key = *key,
                intervals = cost.total.stretches, total_ms = ms(cost.total.ticks),
                phase67_ms = ms(joined[slot][0].ticks), tree_ms = ms(joined[slot][1].ticks),
                linked_intervals = linked[slot].stretches, linked_ms = ms(linked[slot].ticks),
                samples = cost.measured.stretches, measured_ms = ms(cost.measured.ticks),
                ms_invocations = cost.mesh, ms_primitives = cost.primitives, ps_invocations = cost.pixels,
                "camera mesh sample");
        }
        for ((slot,phase,exact),sum) in associations {
            tracing::info!(target:"larp_gpu::host",queue,mesh_key=WATCH[slot],phase,exact,
                intervals=sum.stretches,ms=ms(sum.ticks),"mesh phase location");
        }
        let mut ranked: Vec<_> = phases.into_iter().collect();
        ranked.sort_unstable_by_key(|(_,v)| std::cmp::Reverse(v.ticks));
        for (phase,time) in ranked.iter().take(8) {
            tracing::info!(target:"larp_gpu::host", queue, frames, phase = *phase,
                total_ms = ms(time.ticks), intervals = time.stretches, "camera phase sample");
        }
        for (partner, cost) in PARTNERS.iter().zip(&plain_six) {
            cost.report(queue, &ms, partner);
        }
        for (bucket, cost) in FAMILY_BUCKETS.iter().zip(&family) {
            cost.report(queue, frames, &ms, bucket);
        }
        if depth.iter().any(|s| s.stretches != 0) {
            depth_detail.report(queue, frames, &ms, &sums);
            let times = depth.map(|s| ms(s.ticks) / frames);
            let counts = depth.map(|s| s.stretches as f64 / frames);
            tracing::info!(target: "larp_gpu::host", queue, frames,
                ms_per_frame = ?times, stretches_per_frame = ?counts,
                "depth pass: initial clip area in pixels [unknown, empty, <=262144, <=1048576, <=4194304, larger]");
        }
        queues[queue] = (sums.values().map(|s| ms(s.ticks)).sum::<f64>() / frames, sums.len());
        let tag = ["", " (compute queue)"][queue];
        for (name, s) in &sums {
            if let Some(programs) = name.strip_prefix(DRAWS) {
                let last = programs.rsplit(" + ").next().unwrap_or(programs);
                *last_stage.entry(last.to_owned()).or_default() += ms(s.ticks) / frames;
            }
        }
        all.extend(
            sums.into_iter()
                .map(|(name, s)| (ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest), format!("{name}{tag}"))),
        );
        let mut gap = |s: Sum, name: String| {
            if s.stretches > 0 {
                all.push((ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest), name));
            }
        };
        gap(gaps.all, format!("{BETWEEN}{tag}"));
        gap(gaps.inside, format!("{BETWEEN}: lists of one submission{tag}"));
        gap(gaps.unsent, format!("{BETWEEN}: a submission not yet sent{tag}"));
        gap(gaps.sent, format!("{BETWEEN}: a submission sent and not begun{tag}"));
        for (behind, s) in gaps.sent_behind.into_iter().enumerate() {
            if s.stretches > 0 {
                let (late, lead) = (gaps.sent_late[behind], gaps.sent_lead[behind]);
                stood.push(format!(
                    "{}{tag} {:.3} ms in {:.1} stretches, of them {:.3} ms in {:.1} before a submission sent under \
                     {SENT_LATE_MS} ms before the list ahead of it ended or after; {:.1} were sent before that, by {:.2} \
                     ms on average and {:.2} at most",
                    behind_name(behind as u8),
                    ms(s.ticks) / frames,
                    s.stretches as f64 / frames,
                    ms(late.ticks) / frames,
                    late.stretches as f64 / frames,
                    lead.stretches as f64 / frames,
                    ms(lead.ticks) / lead.stretches.max(1) as f64,
                    ms(lead.longest),
                ));
            }
            gap(s, format!("{BETWEEN}: a submission sent and not begun, {}{tag}", behind_name(behind as u8)));
        }
        if gaps.sent.longest > 0 {
            stood.push(format!(
                "longest post-send gap queue={} gap_ms={:.3} lead_ms={:.3} wait_bits={} \
                 (1=copy 2=other 4=fetch, preceding waits only, DMA duration unmeasured)",
                ["graphics", "compute"][queue],
                ms(gaps.sent.longest),
                ms(gaps.longest_lead),
                gaps.longest_waits,
            ));
        }
        gap(gaps.unknown, format!("{BETWEEN}: when a submission was sent not read{tag}"));
        // What the read-backs of all the lists took, by those measured.
        let mut read = std::mem::take(&mut *READ_BACKS[queue].lock().unwrap_or_else(|e| e.into_inner()));
        (read.ticks, read.stretches) = (read.ticks * PROBE_EVERY, read.stretches * PROBE_EVERY);
        gap(read, format!("{BETWEEN}: the lists' read-backs of their timestamps, by one in {PROBE_EVERY} measured{tag}"));
        if queue == crate::queues::GRAPHICS {
            let mut after: Vec<(String, Sum)> = gaps.after.into_iter().collect();
            after.sort_by_key(|(_, s)| std::cmp::Reverse(s.ticks));
            for (name, s) in after.into_iter().take(3) {
                gap(s, format!("{BETWEEN}: a list the queue had and not begun, after {name}"));
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let heaviest: Vec<String> =
        all.iter().take(40).map(|(ms, n, longest, name)| format!("{name} {ms:.3} ({n:.1}, {longest:.3})")).collect();
    let mut last_stage: Vec<(String, f64)> = last_stage.into_iter().collect();
    last_stage.sort_by(|a, b| b.1.total_cmp(&a.1));
    let draws: Vec<String> = last_stage.iter().take(30).map(|(name, ms)| format!("{name} {ms:.3}")).collect();
    tracing::info!(
        "the card's time by what ran (LARP_CARD_TIMES), per frame over {frames:.0} frames: graphics queue {:.2} ms in {} kinds, compute \
         queue {:.2} ms in {} kinds, {:.1} marks not taken (list full); the heaviest as ms a frame (stretches a \
         frame, the longest stretch in ms): {}; the draws of all pipelines by their last stage's program (the pixel \
         program where there is one), the heaviest thirty of {} as ms a frame: {}",
        queues[0].0,
        queues[0].1,
        queues[1].0,
        queues[1].1,
        FULL.swap(0, Ordering::Relaxed) as f64 / frames,
        heaviest.join("; "),
        last_stage.len(),
        draws.join("; ")
    );
    crate::framewaits::report(frames);
    crate::tablefill::report(frames);
    crate::descriptor::stage::ways::report(frames);
    if !stood.is_empty() {
        tracing::info!(
            "the time submissions stood sent and not begun (LARP_CARD_TIMES), per frame over {frames:.0} frames, by the \
             waits put on their queue ahead of them: {}",
            stood.join("; ")
        );
    }
}

/// What the name of a graphics pipeline's work starts with ([`pipeline`];
/// [`report`] finds the draws by it).
const DRAWS: &str = "draws: ";

/// What a pipeline's work goes under: its programs, each by [`program`]
/// and joined by " + ". Made once per pipeline and kept.
pub(crate) fn pipeline(p: &crate::pipeline::host::HostPipeline, first_compute: impl FnOnce()) -> Cow<'static, str> {
    let mut observe = false;
    let &name = p.card_name.get_or_init(|| {
        observe = p.compute;
        let programs: Vec<Cow<'static, str>> = p.stages.iter().map(|s| program(s.shader.stage, &s.shader.hash)).collect();
        let text = match (p.compute, programs.is_empty()) {
            (true, true) => "dispatches".to_owned(),
            (true, false) => programs.join(" + "),
            (false, true) => "draws".to_owned(),
            (false, false) => {
                let suffix = if !focused() { "" } else { p.family_label };
                format!("{DRAWS}{}{suffix}", programs.join(" + "))
            },
        };
        Box::leak(text.into_boxed_str())
    });
    // A descriptor read can wait for a concurrent writer. Finish publishing
    // the name before observing the first bind, outside both zone locks.
    if observe {
        first_compute();
    }
    Cow::Borrowed(name)
}

/// A program's name in a mark: the name the names file gives its hash
/// (`LARP_SHADER_NAMES`: a file of lines `hash<TAB>name`, read once),
/// else its stage and hash. With the sums on, the stage and hash follow a
/// name: the sums are read to find a program by.
pub(crate) fn program(stage: &str, hash: &str) -> Cow<'static, str> {
    static NAMES: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let text = std::env::var_os("LARP_SHADER_NAMES").and_then(|path| std::fs::read_to_string(path).ok());
        text.iter()
            .flat_map(|t| t.lines())
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let (hash, name) = (columns.next()?, columns.next()?);
                (!name.is_empty()).then(|| (hash.to_owned(), name.to_owned()))
            })
            .collect()
    });
    match names.get(hash) {
        Some(name) if times() => Cow::Owned(format!("{name} [{stage} {hash}]")),
        Some(name) => Cow::Owned(name.clone()),
        None => Cow::Owned(format!("{stage} {hash}")),
    }
}

#[cfg(test)]
mod gap_tests {
    use super::*;

    fn send(clock: u64, behind: u8) -> Sending {
        Sending { submission: 1, clock, behind }
    }

    #[test]
    fn late_sends_and_early_leads_partition_positive_gaps_at_one_millisecond() {
        let mut gaps = Gaps::default();
        let copy = usize::from(WAIT_COPY);
        // At 1 MHz the 999-tick lead still counts as late. The 1000-tick
        // lead counts only towards the early sends' count and average.
        for (clock, ticks) in [(2401, 0), (2100, 300), (2000, 400), (1001, 400), (1000, 400), (800, 400)] {
            assert_eq!(gaps.split_sent(2000, 2400, send(clock, WAIT_COPY), 1000), ticks);
        }
        assert_eq!(gaps.unsent.ticks, 500);
        assert_eq!(gaps.sent_behind[copy].stretches, 5);
        assert_eq!(gaps.sent_late[copy].stretches, 3);
        assert_eq!(gaps.sent_late[copy].ticks, 1100);
        assert_eq!(gaps.sent_lead[copy].stretches, 2);
        assert_eq!(gaps.sent_lead[copy].ticks, 2200);
    }

    #[test]
    fn longest_post_send_gap_keeps_its_own_lead_and_wait_bits() {
        let mut gaps = Gaps::default();
        gaps.split_sent(2000, 2200, send(250, WAIT_COPY), 1000);
        gaps.split_sent(4000, 5300, send(3500, WAIT_OTHER | WAIT_FETCH), 1000);
        // A longer overall gap with only its last 800 ticks after the send,
        // then a tie and a gap entirely before the send.
        gaps.split_sent(6000, 8000, send(7200, WAIT_COPY), 1000);
        gaps.split_sent(9000, 10300, send(9000, 0), 1000);
        gaps.split_sent(11000, 14000, send(14000, WAIT_COPY), 1000);
        assert_eq!(gaps.sent.longest, 1300);
        assert_eq!(gaps.longest_lead, 500);
        assert_eq!(gaps.longest_waits, WAIT_OTHER | WAIT_FETCH);
        assert_eq!(gaps.sent_lead[usize::from(WAIT_COPY)].longest, 1750);
    }
}

#[cfg(test)]
mod name_tests {
    use super::{AFTER_UPSCALER, START};
    use crate::ffx::Library;

    /// The card's time is summed by a mark's name: two kinds of work under
    /// one name are one row, and a name changed changes the rows a report
    /// is read by.
    #[test]
    fn the_upscalers_and_the_work_around_them_have_card_names_of_their_own() {
        let names = [
            START,
            crate::dlss::CARD_UPSCALING,
            crate::fsr::card_name(Library::Amd),
            crate::fsr::card_name(Library::Ditto),
            crate::dlssfg::CARD_INPUTS,
            AFTER_UPSCALER,
            crate::hudless::CARD_COPY,
        ];
        let wanted = [
            "list start, before a draw or dispatch",
            "layer: DLSS upscaling",
            "layer: FSR upscaling",
            "layer: DittoSR upscaling",
            "layer: frame generation's copies of depth and motion vectors",
            "the title's work behind its upscaler dispatch",
            "layer: frame generation's copy of the colour without the interface",
        ];
        assert_eq!(names, wanted);
    }
}

#[cfg(test)]
mod owner_landed_tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON, ID3D12CommandAllocator, ID3D12Fence,
    };

    const NOTHING: &str = "test: nothing recorded";
    const FIRST: &str = "test: the first copies";
    const SECOND: &str = "test: the second copies";
    const REFUSED: &str = "test: a mark past the list's two";
    const UNSENT: &str = "test: a list not sent";
    const UNLANDED: &str = "test: a run not landed";

    /// The bytes of each buffer the copies read and write.
    const BYTES: u64 = 256 << 20;

    /// A buffer of [`BYTES`] on the card.
    fn buffer(host: &crate::host::Host) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: BYTES,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let state = D3D12_RESOURCE_STATE_COMMON;
        // SAFETY: plain object creation.
        unsafe {
            host.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                state,
                None,
                &mut made,
            )
        }
        .expect("a buffer on the card");
        made.expect("a buffer on the card")
    }

    /// The sum under `name` on the graphics queue, if a list landed one.
    fn summed(name: &str) -> Option<Sum> {
        let sums = SUMS[crate::queues::GRAPHICS].lock().unwrap();
        sums.as_ref().and_then(|sums| sums.names.get(name).copied())
    }

    /// With a D3D12 device and the sums on (the switch is read once, so it
    /// is set for the whole process):
    /// `LARP_CARD_TIMES=1 <larp-gpu test binary> --ignored owner_landed`.
    /// Without the switch nothing is taken and there is nothing to check.
    #[test]
    #[ignore = "requires a D3D12 device and LARP_CARD_TIMES=1"]
    fn a_list_its_owner_lands_is_summed_stretch_by_stretch_under_its_names() {
        if !times() {
            eprintln!("skipped: LARP_CARD_TIMES is not set, so no list takes timestamps");
            return;
        }
        let host = crate::host::host().expect("a D3D12 device");
        // SAFETY: plain object creation.
        let (allocator, list, fence) = unsafe {
            let allocator: ID3D12CommandAllocator = host
                .device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .unwrap();
            let list: ID3D12GraphicsCommandList = host
                .device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                .unwrap();
            list.Close().unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            (allocator, list, fence)
        };
        let (from, to) = (buffer(host), buffer(host));
        let copies = || {
            for _ in 0..4 {
                // SAFETY: an open list and two live buffers of this size.
                unsafe { list.CopyBufferRegion(&to, 0, &from, 0, BYTES) };
            }
        };
        let open = || {
            // SAFETY: the list's last run is over, or it never ran.
            unsafe {
                allocator.Reset().unwrap();
                list.Reset(&allocator, None).unwrap();
            }
        };
        let run = |value: u64| {
            // SAFETY: an open list, closed before it runs; our fence.
            unsafe { list.Close().unwrap() };
            host.run_own(&list, &fence, value).unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            // SAFETY: our fence.
            while unsafe { fence.GetCompletedValue() } < value {
                assert!(std::time::Instant::now() < until, "the list did not run");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let mut marks = OwnerLanded::default();

        // Work behind the second mark only; a third mark is not taken but
        // counted (other tests' lists may count theirs meanwhile).
        open();
        marks.begin(&list, NOTHING);
        marks.mark(&list, FIRST);
        copies();
        let full = FULL.load(Ordering::Relaxed);
        marks.mark(&list, REFUSED);
        assert!(FULL.load(Ordering::Relaxed) > full);
        marks.close(host, &list);
        run(1);
        marks.landed();

        // A run that is not landed: the list's next run drops its marks.
        open();
        marks.begin(&list, UNLANDED);
        marks.close(host, &list);
        run(2);

        // Work behind the first mark; the same name again is no mark; a
        // second landing of one run adds nothing.
        open();
        marks.begin(&list, SECOND);
        copies();
        marks.mark(&list, SECOND);
        marks.close(host, &list);
        run(3);
        marks.landed();
        marks.landed();

        // A list closed and not sent lands nothing.
        open();
        marks.begin(&list, UNSENT);
        marks.close(host, &list);
        // SAFETY: an open list.
        unsafe { list.Close().unwrap() };
        marks.not_sent();
        marks.landed();

        let (first, second) = (summed(FIRST).expect(FIRST), summed(SECOND).expect(SECOND));
        let nothing = summed(NOTHING).expect(NOTHING);
        eprintln!(
            "ticks: {NOTHING} {}, {FIRST} {}, {SECOND} {}",
            nothing.ticks, first.ticks, second.ticks
        );
        assert_eq!(
            (first.stretches, second.stretches, nothing.stretches),
            (1, 1, 1)
        );
        assert!(first.ticks > 0 && second.ticks > 0);
        // The control: a stretch holds the work behind its own mark only.
        assert!(nothing.ticks < first.ticks / 100);
        for name in [REFUSED, UNSENT, UNLANDED] {
            assert!(summed(name).is_none(), "{name}");
        }

        // A full-size list with a sampled interval ending first at a
        // boundary, then at close. Copies perform no vertex or pixel work.
        let zones = OnList::default();
        for value in 4..=5 {
            open();
            zones.reset();
            let area = if value == 4 { DepthStart::Larger } else { DepthStart::UpTo2048Sq };
            marked(&list, &zones, 1, None, Cow::Borrowed("test depth"), Some(area.into()), false);
            // Ensure deterministic coverage when a prior test advanced either cadence.
            depth::force_sample_for_test(&list, &zones);
            copies();
            if value == 4 {
                marked(&list, &zones, 3, None, Cow::Borrowed("after depth: barrier"), None, false);
            }
            close_on(&list, &zones);
            run(value);
            landed_on(crate::queues::GRAPHICS, &zones, sent_at());
            let sums = SUMS[crate::queues::GRAPHICS].lock().unwrap();
            depth::verify_copy_probe(&sums.as_ref().unwrap().depth_detail, value - 3);
        }
        zones.reset();
        assert!(zones.marks().sample.is_none());
        eprintln!("Depth statistics matched two copy-only intervals after fence completion");
    }
}
