//! Constant-buffer fills whose source lies in the card's memory mapped for
//! the CPU (`crate::cardpool`) made by the card, not the CPU
//! (`VICTORY_CARD_FILLS=1`; off by default).
//!
//! Why, measured on an RTX 3080 (Series S profile, 2026-12-01, with
//! `VICTORY_CARD_POOLS` and `VICTORY_CARD_COPIES=1`): some 3,500 of the CPU's
//! copies a frame read from the card part of the title's reservation, at
//! 10.5 us each (a load from there is ~540 ns), 37 ms a frame; the same
//! copies out of the PC's memory take 0.3 us. They are the fills of constant
//! buffers: a descriptor table's constant view, and root constant views off
//! 256 bytes. D3D12 wants a constant view on 256 bytes and the console 16,
//! hence the copies into upload memory, which the CPU makes at submission
//! (`Step::Fill`).
//!
//! What is done: the view is made over a buffer of ours in the card's own
//! memory (a ring the list keeps until it is reset, [`HostList::card_fill`])
//! and the copy is noted on the list instead of a `Step::Fill`. At
//! submission the copies of all the submission's lists are recorded into the
//! prelude of its first list ([`gather`], [`record`]), the first list of the
//! `ExecuteCommandLists` call: one `CopyBufferRegion` each out of the title
//! memory in place (the placed copy's buffer, `Shadow::in_place`), then the
//! rings and the sources back to the common state, from which the lists read
//! the rings as constants (implicit promotion of a buffer to a read state).
//!
//! Why that reads what the CPU's fill would have read: the CPU's fill is done
//! at submission, before any of the submission's lists run; the copy here is
//! done in front of all of them, behind every earlier submission on the
//! queue (whose shaders' writes to memory in place are there by then; the
//! CPU's fill waited for flights for those), and behind the title's CPU
//! stores made before it submitted (`crate::cardpool`'s fence in
//! `crate::queue`). What the CPU's fill would *not* have seen: the
//! submission's steps done on the CPU behind the fill, at their place among
//! the steps (title buffer copies, `Step::Copy`, and work, `Step::Run`, that
//! write its source), and copies at their place in a list (`Step::Placed`,
//! whose bytes go into title memory at submission too). A fill with such a
//! step on its source is made as before after all, at its place, into upload
//! memory, and the card's copy then reads that (counted as "behind a title
//! write").
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::*;
use crate::shadow::Shadow;

/// Whether fills from the card part are made by the card (read once).
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_CARD_FILLS")
}

/// Bytes of one ring buffer, one size class of `uav_pool`: hundreds of a
/// table's small views, or eight root views (taken as up to 64 KiB each,
/// `crate::shadow::ROOT_CBV_LEN`).
const RING: u64 = 512 << 10;

/// Since the last frame line: fills made by the card, their bytes, and
/// those refused (no title memory in place there, more than a constant view
/// holds, no ring buffer to be had) or made into upload memory first (behind
/// a write of the submission's on their source).
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
const MADE: usize = 0;
const BYTES: usize = 1;
const NOT_IN_PLACE: usize = 2;
const TOO_BIG: usize = 3;
const NO_RING: usize = 4;
const BEHIND_WRITE: usize = 5;

/// Where the card's copy reads from.
#[derive(Clone)]
pub(super) enum Source {
    /// Title memory in place: its buffer (kept alive by the copy), the
    /// offset in it.
    InPlace(Arc<Shadow>, u64),
    /// Upload memory a `Step::Fill` put the bytes into, at its place among
    /// the list's steps ([`gather`]): the buffer and the offset in it.
    Upload(ID3D12Resource, u64),
}

/// A fill noted on a list ([`HostList::card_fill`]).
pub(super) struct Fill {
    from: Source,
    /// The ring buffer and the offset in it.
    to: ID3D12Resource,
    at: u64,
    len: u64,
    /// The title address read.
    src: usize,
    /// The number of the list's steps when the fill was noted: it stands
    /// in front of the step of that index.
    step: usize,
}

/// A copy for the prelude ([`record`]): source, offset, destination,
/// offset, bytes, and whether the source is a buffer of the default kind
/// (moved between states; upload memory stays in its one state).
pub(super) type Copy = (ID3D12Resource, u64, ID3D12Resource, u64, u64, bool);

impl HostList {
    /// The buffer and GPU address of a constant view of the `size` bytes of
    /// title memory at `address`, filled by the card in front of the
    /// submission, if they lie in the card part of a reservation
    /// (`crate::cardpool`) in place and the switch is on. `None`: filled as
    /// before.
    pub(crate) fn card_fill(&self, address: u64, size: u64) -> Option<(ID3D12Resource, u64)> {
        if !on() || size == 0 || !crate::cardpool::in_front(address, size) {
            return None;
        }
        let key = (address as usize, size);
        if let Some(known) = self.deferred().card_filled.get(&key).cloned() {
            return Some(known);
        }
        let refused = |why: usize| {
            COUNTS[why].fetch_add(1, Ordering::Relaxed);
            None
        };
        let Some(shadow) = crate::shadow::find(address, size).filter(|s| s.in_place()) else {
            return refused(NOT_IN_PLACE);
        };
        // (64 KiB is the most a constant view holds.)
        if size > 64 << 10 || shadow.offset_in(address).is_none() || size > shadow.left(address) {
            return refused(TOO_BIG);
        }
        let alloc = size.next_multiple_of(256);
        let mut deferred = self.deferred();
        let place = match deferred.card_ring.as_mut() {
            Some((buffer, cap, used)) if *used + alloc <= *cap => {
                let at = *used;
                *used += alloc;
                Some((buffer.clone(), at))
            }
            _ => None,
        };
        let (to, at) = match place {
            Some(place) => place,
            None => {
                // A new ring; the full one goes back to the pool when the
                // list is reset (its fills still read it until then).
                drop(deferred);
                let Some(buffer) = host().and_then(|host| uav_pool::take_uav(host, RING)) else {
                    return refused(NO_RING);
                };
                name(&buffer, || "constants filled by the card".into());
                deferred = self.deferred();
                if let Some((old, cap, _)) = deferred.card_ring.replace((buffer.clone(), RING, alloc)) {
                    deferred.retired_uavs.push((old, cap));
                }
                (buffer, 0)
            }
        };
        let step = deferred.copies.len();
        deferred.card_fills.push(Fill {
            from: Source::InPlace(shadow.clone(), shadow.offset(address)),
            to: to.clone(),
            at,
            len: size,
            src: address as usize,
            step,
        });
        // SAFETY: a live buffer.
        let gpu = unsafe { to.GetGPUVirtualAddress() } + at;
        deferred.card_filled.insert(key, (to.clone(), gpu));
        drop(deferred);
        COUNTS[MADE].fetch_add(1, Ordering::Relaxed);
        COUNTS[BYTES].fetch_add(size, Ordering::Relaxed);
        Some((to, gpu))
    }
}

/// The copies the fills of `runs` (one submission's lists, in order) need,
/// for the prelude of its first list. Fills with a write of the
/// submission's on their source that the CPU's fill would have stood in
/// front of (see the module's notes) are given a `Step::Fill` into upload
/// memory at their place first, and read from there. To be called before
/// anything looks at the lists' steps by their index.
pub(super) fn gather(runs: &[&HostList]) -> Vec<Copy> {
    if runs.iter().all(|list| list.deferred().card_fills.is_empty()) {
        return Vec::new();
    }
    // The writes of the submission to title memory, in order: the list, the
    // step, the range, whether it is a copy at its place in a list.
    let mut writes: Vec<(usize, usize, usize, usize, bool)> = Vec::new();
    // (Stage 2 of `card_steps` does title buffer copies on the card, behind
    // the copies here: in front of the fill or not, they are not seen.)
    let copies_on_card = card_steps::stage() > 1;
    for (n, list) in runs.iter().enumerate() {
        for (i, step) in list.deferred().copies.iter().enumerate() {
            match step {
                &Step::Copy(dst, _, len) => writes.push((n, i, dst, dst.saturating_add(len), copies_on_card)),
                Step::Run(_) => writes.push((n, i, 0, usize::MAX, false)),
                Step::Placed(p) => writes.push((n, i, p.dst, p.dst.saturating_add(p.len), true)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (n, list) in runs.iter().enumerate() {
        // The fills that must be made at their place after all, latest first.
        let behind: Vec<(usize, usize, u64)> = {
            let deferred = list.deferred();
            let mut behind: Vec<(usize, usize, u64)> = deferred
                .card_fills
                .iter()
                .enumerate()
                .filter(|(_, fill)| matches!(fill.from, Source::InPlace(..)))
                .filter(|(_, fill)| {
                    let (start, end) = (fill.src, fill.src + fill.len as usize);
                    writes.iter().any(|&(wn, wi, a, b, anywhere)| {
                        a < end && start < b && (anywhere || (wn, wi) >= (n, fill.step))
                    })
                })
                .map(|(k, fill)| (k, fill.step, fill.len))
                .collect();
            behind.sort_by_key(|&(_, step, _)| std::cmp::Reverse(step));
            behind
        };
        for (k, step, len) in behind {
            let Some((buffer, offset, data)) = list.scratch_at(len) else {
                // No upload memory: read in place, as the card finds it.
                continue;
            };
            let mut deferred = list.deferred();
            let src = deferred.card_fills[k].src;
            deferred.copies.insert(step, Step::Fill(data as usize, src, len as usize, None));
            for fill in deferred.card_fills.iter_mut() {
                if fill.step > step {
                    fill.step += 1;
                }
            }
            deferred.card_fills[k].from = Source::Upload(buffer, offset);
            COUNTS[BEHIND_WRITE].fetch_add(1, Ordering::Relaxed);
        }
        out.extend(list.deferred().card_fills.iter().map(|fill| match &fill.from {
            Source::InPlace(shadow, offset) => (shadow.buffer.clone(), *offset, fill.to.clone(), fill.at, fill.len, true),
            Source::Upload(buffer, offset) => (buffer.clone(), *offset, fill.to.clone(), fill.at, fill.len, false),
        }));
    }
    out
}

/// Records `copies` into `list` (open; the first list of its
/// `ExecuteCommandLists` call, where every buffer is in the common state):
/// the copies, then the rings and the sources back to the common state, as
/// the submission's lists expect them.
///
/// # Safety
/// `list` is open; the buffers are live and the ranges lie in them.
pub(super) unsafe fn record(list: &ID3D12GraphicsCommandList, copies: &[Copy]) {
    if copies.is_empty() {
        return;
    }
    let mut sources: Vec<&ID3D12Resource> = Vec::new();
    let mut rings: Vec<&ID3D12Resource> = Vec::new();
    for (from, _, to, _, _, default) in copies {
        if *default && !sources.iter().any(|b| b.as_raw() == from.as_raw()) {
            sources.push(from);
        }
        if !rings.iter().any(|b| b.as_raw() == to.as_raw()) {
            rings.push(to);
        }
    }
    let common = D3D12_RESOURCE_STATE_COMMON;
    let mut done: Vec<D3D12_RESOURCE_BARRIER> =
        rings.iter().map(|b| transition(b, D3D12_RESOURCE_STATE_COPY_DEST, common)).collect();
    done.extend(sources.iter().map(|b| transition(b, D3D12_RESOURCE_STATE_COPY_SOURCE, common)));
    // SAFETY: as the caller promises; each buffer is promoted by its first use
    // (a ring to the copy destination, a source to the copy source).
    unsafe {
        // What earlier lists' shaders wrote to the sources, first.
        let uav = scoped_uav_barriers(sources.iter().copied());
        if !uav.is_empty() {
            crate::barstat::rb(list, &uav);
        }
        for (from, offset, to, at, len, _) in copies {
            list.CopyBufferRegion(to, *at, from, *offset, *len);
        }
        crate::barstat::rb(list, &done);
    }
}

/// The frame line.
pub(super) fn line(frames: f64) {
    if !on() {
        return;
    }
    let [made, bytes, not_in_place, too_big, no_ring, behind] =
        [MADE, BYTES, NOT_IN_PLACE, TOO_BIG, NO_RING, BEHIND_WRITE].map(|i| COUNTS[i].swap(0, Ordering::Relaxed) as f64 / frames);
    if made + not_in_place + too_big + no_ring > 0.0 {
        tracing::info!(
            "card fills (VICTORY_CARD_FILLS=1): {made:.0} fills on the card a frame, {:.1} KB, {:.1} refused \
             ({not_in_place:.1} no title memory in place, {too_big:.1} too big, {no_ring:.1} no ring buffer), \
             {behind:.1} behind a title write (filled into upload memory first)",
            bytes / 1024.0,
            not_in_place + too_big + no_ring,
        );
    }
}
