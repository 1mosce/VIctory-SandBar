//! What shaders changed in copies in the card's memory found by the card,
//! dword by dword, and only that brought down and put into title memory
//! (`VICTORY_LAND_GPU_DIFF=1`, or `=2` over whole pieces; off by default).
//!
//! Why, measured on an RTX 3080 (Series S profile, 2026-12-01, the best
//! configuration then, ~24 fps): some 340 pieces land a frame, ~200 of them
//! in the title's 1,277 MiB pool. Of those 4.2 MB came down (fetched, or
//! captured by the compare) and were compared with the copies' CPU side on
//! our threads, and only 0.43 MB had changed, by dword. Landing stood ~6 ms a
//! frame on the way to presents. The card has both sides at hand: the card's
//! side, which the compare reads anyway, and the CPU's side, a buffer in the
//! PC's memory the card reads (the one sends go up from).
//!
//! What is done: after a flown submission's compare, in the same list (the
//! flight's own place on the queue, as `VICTORY_LAND_CAPTURE`'s capture), a
//! pass of ours ([`CARD_DIFF`]) takes each piece the compare flagged
//! (`differs`, odd) and compares the card's side with the CPU's side, a dword
//! at a time, over the declared part of the piece (`=2`: the piece as
//! hashed). The dwords that differ go out as (offset in the copy, value),
//! packed per piece into the flight's run of a ring in the PC's memory, with
//! the piece's first entry and count beside its result in `differs`. The
//! relay then puts those dwords into title memory through the same merge as
//! a fetched piece ([`crate::land::piece`], [`crate::safecopy::merge`]'s
//! rule): the CPU's side is read only in the 32-byte blocks with a changed
//! dword, title memory only where a byte is new, nothing comes down but the
//! changed dwords, and nothing is fetched.
//!
//! The compare itself is not changed: the pass only reads its flags, so the
//! page marks of upstream #3499 (`VICTORY_WRITTEN_COMPARE=skip`, an
//! unmarked page's piece left unflagged) narrow this pass as they narrow the
//! fetch. A later step can give the pass the marks themselves (the pages
//! table as one more UAV), to diff only pages shaders marked.
//!
//! Why what comes down is all that the fetch would have found. The CPU's
//! side, outside what was left out of a merge (`dirty`, and the sends after
//! the flight's: the title's newer bytes, left out here as there), holds
//! what the card's side held when the flight's shaders started, so long as
//! nothing else wrote it in between: and the only other writer is a landing
//! (of a flight ahead, while this one was in the air), whose writes the
//! pass may or may not have seen. So the relay notes, per piece, the number
//! the order of the queue ([`super::QUEUE_ORDER`]) had once a landing had
//! written it ([`landed`]); a flight numbered after that ran behind those
//! writes, and its diff is whole. A flight numbered before is not used for
//! the piece (counted: "an earlier landing"). Of several flights landing at
//! once the newest that flagged a piece speaks for it (its diff is from the
//! state the CPU's side has now to the newest the card has), as the newest
//! capture does; the others are not merged for it. Each dword found is put
//! only where it still differs from the CPU's side (the merge's rule), so a
//! dword found twice, or one a landing has put since, is no harm.
//!
//! What is not covered goes the way it went (the capture if it has the
//! piece, else the fetch), counted with its reason: a flight with no run of
//! the ring (full), a range whose CPU side the card cannot read (private or
//! file-backed mirrors), a run that ran out, an earlier landing, and a piece
//! landed wider than the part diffed (a piece in two declared ranges).
//!
//! Ordering: the pass runs in the flight's submission, behind its lists; the
//! relay reads its results once the flight's fence has passed, puts them in
//! before the captured and fetched pieces, and tells the title nothing before
//! the whole landing is done (`Host::relay_land`), as before.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::*;
use crate::shadow::Shadow;

/// See the file: `1` the declared part of a flagged piece, `2` the piece as
/// the compare hashes it. Only with the relay, whose landings read it, and
/// with `crate::land`'s merge.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| mode() != 0 && relay() && crate::land::on())
}

/// Whether the switch is set at all (read before the relay is known): then
/// copies in the card's memory keep their CPU side in a buffer the card reads
/// (`crate::shadow`'s `CardCpu`), not in private or file-backed memory
/// (`VICTORY_CARD_CPU_HEAP`, `VICTORY_CARD_CPU_FILE`, which `victory play`
/// sets), which the pass could not read: with those, no flight had a pass
/// (run best-gpudiff, 2026-12-01: every piece "of flights without a diff").
pub(crate) fn asked() -> bool {
    mode() != 0
}

fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_LAND_GPU_DIFF").ok().as_deref().map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    })
}

/// The ring's bytes (`VICTORY_LAND_GPU_DIFF_MB`, 32: four million dwords).
/// A flight takes up to an eighth of it.
fn ring_bytes() -> u64 {
    static MB: OnceLock<u64> = OnceLock::new();
    *MB.get_or_init(|| std::env::var("VICTORY_LAND_GPU_DIFF_MB").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(32).clamp(4, 1024))
        << 20
}

/// The flights' counters past the per-piece results, as the capture's.
const COUNTERS: u32 = 4096;

/// A piece's dwords, as many as a piece of 64 KiB widened by 16 bytes at
/// both ends has, in bits: as `WORDS` in [`CARD_DIFF`].
#[cfg(test)]
const WORDS: usize = 520;

/// After the compare, in the same list: for each piece of a span the compare
/// flagged, the dwords where the card's side and the CPU's side differ, with
/// the card's value, packed into the flight's run of `entries`; beside the
/// piece's result in `differs`, its first entry and how many (all ones: the
/// run ran out). A group per piece: its 64 threads walk it side by side
/// (each every 64th 16 bytes, as the compare), setting a bit per dword that
/// differs; then each takes nine words of bits, in order, so that a piece's
/// entries come in the order of their offsets.
pub(super) const CARD_DIFF: &str = r#"
#define RS "RootConstants(num32BitConstants=10, b0), SRV(t0), SRV(t1), UAV(u0), UAV(u1), UAV(u2)"
#define WORDS 520u
#define PER 9u
cbuffer Span : register(b0) {
    uint first;    // the first piece
    uint skew;     // where the copy starts in its piece 0
    uint size;     // the bytes the compare hashes of the copy
    uint out_at;   // the first piece's dword in `differs`, in bytes
    uint from;     // the declared offsets of the copy (with whole == 0)
    uint to;
    uint counter;  // the flight's counter in `found` (bytes)
    uint base;     // its first entry, and how many it has
    uint limit;
    uint whole;    // 1: the piece as the compare hashes it
};
ByteAddressBuffer now : register(t0);
ByteAddressBuffer held : register(t1);
RWByteAddressBuffer differs : register(u0);
// Two dwords per dword of `differs`: first entry, count; past them the counters.
RWByteAddressBuffer found : register(u1);
// Two dwords an entry: offset in the copy, the card's value.
RWByteAddressBuffer entries : register(u2);
groupshared uint bits[WORDS];
groupshared uint counts[64];
groupshared uint begun;
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_GroupID, uint thread : SV_GroupIndex) {
    // The same for the whole group; not a return here, which the system's
    // compiler takes for flow that may differ by thread before the syncs
    // below (X4026): a piece not flagged has nothing to walk, and no entries.
    bool flagged = (differs.Load(out_at + id.x * 4u) & 1u) != 0u;
    uint piece = first + id.x;
    uint lo = piece * 65536u;
    lo = lo > skew ? lo - skew : 0u;
    uint hi = min((piece + 1u) * 65536u - skew, size);
    if (whole != 0u) {
        lo = lo & ~15u;
        hi = (hi + 15u) & ~15u;
    } else {
        lo = max(lo, from) & ~3u;
        hi = (min(hi, to) + 3u) & ~3u;
    }
    if (!flagged) {
        lo = 0u;
        hi = 0u;
    }
    uint at0 = lo & ~15u;
    for (uint w = thread; w < WORDS; w += 64u) bits[w] = 0u;
    GroupMemoryBarrierWithGroupSync();
    [loop]
    for (uint at = at0 + thread * 16u; at < hi; at += 1024u) {
        uint4 a = now.Load4(at);
        uint4 b = held.Load4(at);
        [unroll]
        for (uint i = 0u; i < 4u; ++i) {
            uint o = at + i * 4u;
            if (a[i] != b[i] && o >= lo && o < hi) {
                uint k = (o - at0) >> 2;
                InterlockedOr(bits[k >> 5], 1u << (k & 31u));
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    uint n = 0u;
    [unroll]
    for (uint j = 0u; j < PER; ++j) {
        uint w = thread * PER + j;
        if (w < WORDS) n += countbits(bits[w]);
    }
    counts[thread] = n;
    GroupMemoryBarrierWithGroupSync();
    if (thread == 0u && !flagged) {
        begun = 0xFFFFFFFFu;
    } else if (thread == 0u) {
        uint total = 0u;
        for (uint t = 0u; t < 64u; ++t) {
            uint c = counts[t];
            counts[t] = total;
            total += c;
        }
        uint got;
        found.InterlockedAdd(counter, total, got);
        bool fits = got <= limit && total <= limit - got;
        found.Store2(out_at * 2u + id.x * 8u, uint2(base + got, fits ? total : 0xFFFFFFFFu));
        begun = fits ? base + got : 0xFFFFFFFFu;
    }
    GroupMemoryBarrierWithGroupSync();
    if (begun == 0xFFFFFFFFu) return;
    uint e = begun + counts[thread];
    [loop]
    for (uint j2 = 0u; j2 < PER; ++j2) {
        uint w = thread * PER + j2;
        if (w >= WORDS) break;
        uint m = bits[w];
        [loop]
        while (m != 0u) {
            uint bit = firstbitlow(m);
            m &= m - 1u;
            uint o = at0 + ((w * 32u + bit) << 2);
            entries.Store2(e * 8u, uint2(o, now.Load(o)));
            e += 1u;
        }
    }
}
"#;

/// The pass's pipeline and buffers, made at the first ask.
struct Shared {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    /// Per dword of the compare's `differs`, the piece's first entry and
    /// count; past them the flights' counters. PC memory, mapped.
    found: (ID3D12Resource, usize, u64),
    /// Where the per-piece results end in `found`: the counters' first byte.
    counters_at: u64,
    /// The entries: PC memory, mapped.
    entries: (ID3D12Resource, usize, u64),
}

// SAFETY: D3D12 objects (free-threaded) and persistent mappings, published
// once and read only afterwards.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

fn shared() -> Option<&'static Shared> {
    static MADE: OnceLock<Option<Shared>> = OnceLock::new();
    static ASKED: std::sync::Once = std::sync::Once::new();
    made_aside(&MADE, &ASKED, "victory-land-diff", || {
        let made = make();
        if made.is_none() {
            tracing::warn!("no pass for the card's diff (VICTORY_LAND_GPU_DIFF): pieces land as before");
        }
        made
    })
}

fn make() -> Option<Shared> {
    let host = host()?;
    let results = CARD_SHARED.get()?.differs.2;
    let code = crate::hlsl::compile_for("card diff", CARD_DIFF, "main", "cs_5_1").ok()?;
    let counters_at = results * 2;
    let found_bytes = counters_at + u64::from(COUNTERS) * 4;
    let (found, found_data) = host.shared_buffer(found_bytes)?;
    name(&found, || "card diff: pieces' entries".into());
    let (entries, entries_data) = host.shared_buffer(ring_bytes())?;
    name(&entries, || "card diff: changed dwords".into());
    // SAFETY: the blob's own bytes; the root signature is inside the shader.
    unsafe {
        let bytes = code.as_slice();
        let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes).ok()?;
        let pso: ID3D12PipelineState = host
            .device
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: bytes.as_ptr().cast(),
                    BytecodeLength: bytes.len(),
                },
                ..Default::default()
            })
            .ok()?;
        Some(Shared {
            root,
            pso,
            found: (found, found_data as usize, found_bytes),
            counters_at,
            entries: (entries, entries_data as usize, ring_bytes()),
        })
    }
}

/// Which entries of the ring the flights out hold, and the next counter.
struct Work {
    ring: CaptureRing,
    counter: u32,
}

static WORK: Mutex<Option<Work>> = Mutex::new(None);

/// A flight's diff: its run of the ring, and the ranges of its plan that
/// were diffed (indices, in order); or, with no run, why no pass was
/// recorded for it ([`why`]), and its pieces land as before.
pub(super) struct Plan {
    run: Option<(u32, u32)>,
    ranges: Vec<usize>,
    why: usize,
}

impl Plan {
    fn not(why: usize) -> Option<Plan> {
        Some(Plan { run: None, ranges: Vec::new(), why })
    }
}

/// After a flown submission's compare, in its list: the pass over the
/// ranges whose CPU side the card can read. `None` with the switch off.
///
/// # Safety
/// `list` is open, and the compare of `ranges` into the results at
/// `differs_gpu` was recorded in it.
pub(super) unsafe fn record(list: &ID3D12GraphicsCommandList, ranges: &[CardRange], differs_gpu: u64) -> Option<Plan> {
    if !on() {
        return None;
    }
    let Some(shared) = shared() else {
        return Plan::not(why::NOT_MADE);
    };
    let diffed: Vec<usize> = ranges
        .iter()
        .enumerate()
        .filter(|(_, r)| r.compared && !r.picked && r.span.pieces > 0)
        .filter(|(_, r)| r.shadow.card_sides().is_some_and(|(staging, _, _)| staging.is_some()))
        .map(|(i, _)| i)
        .collect();
    if diffed.is_empty() {
        return Plan::not(why::UNREADABLE);
    }
    let slots = (shared.entries.2 / 8) as u32;
    let (counter, run) = {
        let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
        let work = work.get_or_insert_with(|| Work { ring: CaptureRing::default(), counter: 0 });
        let Some(run) = work.ring.take(slots / 8, slots) else {
            return Plan::not(why::NO_ROOM);
        };
        let counter = shared.counters_at as u32 + work.counter * 4;
        work.counter = (work.counter + 1) % COUNTERS;
        (counter, run)
    };
    // SAFETY: inside the mapping of `found`; the flight that had this
    // counter last is done with (far fewer are ever out).
    unsafe { ((shared.found.1 + counter as usize) as *mut u32).write_volatile(0) };
    let whole = u32::from(mode() == 2);
    // SAFETY: the caller's; live buffers of ours and of the copies, which
    // the plan holds until its flight has run.
    unsafe {
        // The compare's results are written before they are read.
        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                    pResource: std::mem::ManuallyDrop::new(None),
                }),
            },
        }]);
        list.SetComputeRootSignature(&shared.root);
        list.SetPipelineState(&shared.pso);
        list.SetComputeRootUnorderedAccessView(3, differs_gpu);
        list.SetComputeRootUnorderedAccessView(4, shared.found.0.GetGPUVirtualAddress());
        list.SetComputeRootUnorderedAccessView(5, shared.entries.0.GetGPUVirtualAddress());
        for &i in &diffed {
            let r = &ranges[i];
            let Some((Some(staging), _, _)) = r.shadow.card_sides() else {
                continue;
            };
            list.SetComputeRootShaderResourceView(1, r.shadow.buffer_gpu());
            list.SetComputeRootShaderResourceView(2, staging.GetGPUVirtualAddress());
            let size = r.shadow.card_hash_size() as u32;
            const MOST: u32 = D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
            let mut done = 0;
            while done < r.span.pieces {
                let n = (r.span.pieces - done).min(MOST);
                let constants = [
                    r.span.first + done,
                    r.span.skew,
                    size,
                    (r.at + done) * 4,
                    r.span.from,
                    r.span.to,
                    counter,
                    run.0,
                    run.1,
                    whole,
                ];
                list.SetComputeRoot32BitConstants(0, 10, constants.as_ptr().cast(), 0);
                list.Dispatch(n, 1, 1);
                done += n;
                STATS[stat::PASSES].fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    Some(Plan { run: Some(run), ranges: diffed, why: 0 })
}

/// The flight is done with (`Host::card_done`): its run of the ring goes back.
pub(super) fn done(plan: Plan) {
    if let Some(run) = plan.run
        && let Some(work) = WORK.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
    {
        work.ring.give_back(run);
    }
}

/// A piece's diff: where its entries are, how many, the offsets of the copy
/// they cover, and the send its flight ran behind.
#[derive(Clone, Copy)]
pub(super) struct Found {
    at: usize,
    count: u32,
    cover: (usize, usize),
    after: u64,
}

/// Why a piece was not landed from the card's diff (see the file).
mod why {
    /// The flight had no plan of ours for it (not flown, or the switch read
    /// after it was made).
    pub(super) const NO_PLAN: usize = 0;
    /// Of a range whose CPU side the card cannot read, in a flight with others.
    pub(super) const RANGE: usize = 1;
    pub(super) const RAN_OUT: usize = 2;
    pub(super) const EARLIER: usize = 3;
    pub(super) const WIDER: usize = 4;
    /// No pass for the flight: the ring was full; none of its ranges has a
    /// CPU side the card reads (private or file-backed mirrors,
    /// `VICTORY_CARD_CPU_FILE`, `VICTORY_CARD_CPU_HEAP`); the pass was not
    /// made (yet: `VICTORY_MADE_ASIDE`, or it failed, said once).
    pub(super) const NO_ROOM: usize = 5;
    pub(super) const UNREADABLE: usize = 6;
    pub(super) const NOT_MADE: usize = 7;
    pub(super) const COUNT: usize = 8;
}

/// By piece (the copy's address, the piece's number): the newest flight's
/// diff that flagged it, or why there is none.
pub(super) type Map = HashMap<(usize, u32), Result<Found, usize>>;

/// For the flights being landed (oldest first): the diffs of the pieces
/// their compares flagged, as [`Map`] says. `differs`: the compare's results.
pub(super) fn found(plans: &[(&CardPlan, u64)], differs: &[u32]) -> Map {
    let mut all = Map::new();
    let Some(shared) = shared() else {
        return all;
    };
    let slots = (shared.entries.2 / 8) as usize;
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    for &(plan, _) in plans {
        let mut this = Map::new();
        for (i, r) in plan.ranges.iter().enumerate().filter(|(_, r)| !r.picked) {
            let diffed = match &plan.diff {
                None => Err(why::NO_PLAN),
                Some(d) if d.run.is_none() => Err(d.why),
                Some(d) => Ok(d.ranges.binary_search(&i).is_ok()),
            };
            for p in 0..r.span.pieces {
                let at = (r.at + p) as usize;
                if r.compared && !differs.get(at).is_none_or(|&d| torn::flagged(d)) {
                    continue;
                }
                let piece = r.span.first + p;
                let key = (Arc::as_ptr(&r.shadow) as usize, piece);
                let result = match diffed {
                    Err(why) => Err(why),
                    Ok(false) => Err(why::RANGE),
                    // (Past the results: fetched whole, as the compare's caller does.)
                    Ok(true) if at >= differs.len() => Err(why::RANGE),
                    Ok(true) => {
                        // SAFETY: inside the mapping of `found` (two dwords per
                        // dword of `differs`); the flight's pass has run, and
                        // its dwords are no other flight's before it is done with.
                        let [first, count] = unsafe { ((shared.found.1 + at * 8) as *const [u32; 2]).read_volatile() };
                        if count == u32::MAX || first as usize + count as usize > slots {
                            Err(why::RAN_OUT)
                        } else if held.as_ref().and_then(|h| h.get(&(r.shadow.id(), piece))).is_some_and(|&v| v >= plan.sent_as) {
                            Err(why::EARLIER)
                        } else {
                            let cover = if mode() == 2 {
                                r.shadow.card_hashed(piece)
                            } else {
                                let (lo, hi) = r.shadow.card_piece(&r.span, p);
                                (lo & !3, hi.next_multiple_of(4))
                            };
                            Ok(Found { at: shared.entries.1 + first as usize * 8, count, cover, after: plan.sent_as })
                        }
                    }
                };
                // (A piece in two ranges of a flight: the first that has a diff.)
                if !matches!(this.get(&key), Some(Ok(_))) {
                    this.insert(key, result);
                }
            }
        }
        all.extend(this);
    }
    all
}

/// For a piece `[lo, hi)` of a copy to land, what [`found`] has of it: its
/// entries and the send they are as of, if the diff covers it; else `None`
/// (counted), and it lands as before.
pub(super) fn take(found: &Result<Found, usize>, lo: usize, hi: usize) -> Option<(usize, u32, u64)> {
    let why = match found {
        Ok(f) if f.cover.0 <= lo && hi <= f.cover.1 => return Some((f.at, f.count, f.after)),
        Ok(_) => why::WIDER,
        Err(why) => *why,
    };
    WHY[why].fetch_add(1, Ordering::Relaxed);
    None
}

/// A piece to land from the card's diff: the copy, its offsets, where its
/// entries are, how many, and the send they are as of.
pub(super) type Diffed = (Arc<Shadow>, usize, usize, usize, u32, u64);

/// The pieces go into title memory, on the landing's threads, as fetched
/// pieces do ([`Shadow::land_card_diff`]).
pub(super) fn land(diffed: Vec<Diffed>) {
    use crate::land;
    let landing = std::time::Instant::now();
    let _landing = crate::timeline::span("landing: pieces from the card's diff");
    // In the order they are landed, each byte of a copy once.
    let keys: Vec<land::Piece> = diffed.iter().map(|(s, lo, hi, ..)| (s.id(), s.span().0 as usize + lo, hi - lo)).collect();
    let diffed: Vec<Diffed> = land::ordered(&keys)
        .into_iter()
        .map(|(i, title, len)| {
            let (shadow, _, _, at, count, after) = &diffed[i];
            let lo = title - shadow.span().0 as usize;
            (shadow.clone(), lo, lo + len, *at, *count, *after)
        })
        .collect();
    let entries: u64 = diffed.iter().map(|d| u64::from(d.4)).sum();
    STATS[stat::PIECES].fetch_add(diffed.len() as u64, Ordering::Relaxed);
    STATS[stat::READ].fetch_add(entries * 8 + diffed.len() as u64 * 8, Ordering::Relaxed);
    let titles: Vec<(usize, usize)> = diffed.iter().map(|(s, lo, hi, ..)| (s.span().0 as usize + lo, hi - lo)).collect();
    let jobs = land::jobs(&titles);
    let put = AtomicU64::new(0);
    let job_notes: Vec<Mutex<land::Notes>> = (0..jobs.len()).map(|_| Default::default()).collect();
    land::each(jobs.len(), &|j| {
        let working = std::time::Instant::now();
        let mut notes = land::Notes::default();
        for run in diffed[jobs[j].clone()].chunk_by(|a, b| Arc::ptr_eq(&a.0, &b.0) && a.5 == b.5) {
            let pieces: Vec<(usize, usize, &[[u32; 2]])> = run
                .iter()
                // SAFETY: inside the ring's mapping ([`found`] checked the
                // run); the flight's pass has run, and the entries are no
                // other flight's before it is done with.
                .map(|(_, lo, hi, at, count, _)| (*lo, *hi, unsafe { std::slice::from_raw_parts(*at as *const [u32; 2], *count as usize) }))
                .collect();
            // SAFETY: as above.
            put.fetch_add(unsafe { run[0].0.land_card_diff(&pieces, run[0].5, &mut notes) }, Ordering::Relaxed);
        }
        *job_notes[j].lock().unwrap_or_else(|e| e.into_inner()) = notes;
        STATS[stat::ALL_US].fetch_add(working.elapsed().as_micros() as u64, Ordering::Relaxed);
    });
    let mut all_notes: Vec<land::Notes> = job_notes.into_iter().map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner())).collect();
    land::Notes::flush_all(&mut all_notes);
    let put = put.into_inner();
    STATS[stat::PUT].fetch_add(put, Ordering::Relaxed);
    COPY_BACK[1].fetch_add(put, Ordering::Relaxed);
    landed(diffed.iter().map(|(s, lo, ..)| (s.id(), s.card_piece_of(*lo))));
    STATS[stat::US].fetch_add(landing.elapsed().as_micros() as u64, Ordering::Relaxed);
}

/// Per piece (copy number, piece) that a landing put into the CPU's side:
/// the order of the queue once it had ([`landed`]). Only while a flight
/// numbered at or below it may still land.
static HELD: Mutex<Option<HashMap<(u64, u32), u64>>> = Mutex::new(None);

/// A landing wrote these pieces into the CPU's side of their copies (all
/// its writes are done): a flight numbered after the order of the queue now
/// ran behind them.
pub(super) fn landed(pieces: impl Iterator<Item = (u64, u32)>) {
    if !on() {
        return;
    }
    let now = *QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let held = held.get_or_insert_with(HashMap::new);
    for key in pieces {
        held.insert(key, now);
    }
}

/// Flights from the one numbered `first` on land next (they land in their
/// order): notes below it are of no use to any.
pub(super) fn landing(first: u64) {
    if let Some(held) = HELD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        held.retain(|_, v| *v >= first);
    }
}

/// Since the last frame-rate line.
mod stat {
    /// Pieces landed from the diff; bytes read of its results; bytes put
    /// into title memory; the landing's time, and its jobs' on all threads
    /// (microseconds); the passes recorded.
    pub(super) const PIECES: usize = 0;
    pub(super) const READ: usize = 1;
    pub(super) const PUT: usize = 2;
    pub(super) const US: usize = 3;
    pub(super) const ALL_US: usize = 4;
    pub(super) const PASSES: usize = 5;
    pub(super) const COUNT: usize = 6;
}

static STATS: [AtomicU64; stat::COUNT] = [const { AtomicU64::new(0) }; stat::COUNT];
static WHY: [AtomicU64; why::COUNT] = [const { AtomicU64::new(0) }; why::COUNT];

/// For the frame-rate line: what landed from the card's diff, and what not.
pub(super) fn line(frames: f64) {
    if !on() {
        return;
    }
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    let w: Vec<f64> = WHY.iter().map(|s| s.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    if s.iter().chain(&w).all(|&v| v == 0.0) {
        return;
    }
    let mb = |v: f64| v / (1 << 20) as f64;
    tracing::info!(
        "landing from the card's diff per frame (VICTORY_LAND_GPU_DIFF={}): {:.0} pieces, {:.2} MB of results read, {:.2} MB \
         put into title memory, {:.2} ms ({:.2} ms on all threads), {:.0} passes; landed as before (the capture or a fetch): \
         {:.0} pieces of flights with no pass: {:.0} the ring full, {:.0} no copy whose CPU side the card reads (private or \
         file-backed mirrors), {:.0} the pass not made, {:.0} no plan; {:.0} of ranges not diffed (their CPU side is not \
         one the card reads), {:.0} past their flight's room, {:.0} that an earlier landing wrote since the flight's send, \
         {:.0} landed wider than the part diffed",
        mode(),
        s[stat::PIECES],
        mb(s[stat::READ]),
        mb(s[stat::PUT]),
        s[stat::US] / 1000.0,
        s[stat::ALL_US] / 1000.0,
        s[stat::PASSES],
        w[why::NO_ROOM] + w[why::UNREADABLE] + w[why::NOT_MADE] + w[why::NO_PLAN],
        w[why::NO_ROOM],
        w[why::UNREADABLE],
        w[why::NOT_MADE],
        w[why::NO_PLAN],
        w[why::RANGE],
        w[why::RAN_OUT],
        w[why::EARLIER],
        w[why::WIDER],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader's bits hold a piece as the compare hashes it: 64 KiB
    /// widened to 16 bytes at both ends, from a 16-byte boundary.
    #[test]
    fn bits_hold_a_widened_piece() {
        const { assert!((65536 + 32) / 4 <= WORDS * 32 && WORDS <= 64 * 9) };
        assert!(CARD_DIFF.contains(&format!("#define WORDS {WORDS}u")));
        assert!(CARD_DIFF.contains("#define PER 9u"));
    }

    /// The pass compiles with the system's compiler (`cs_5_1`), not only with
    /// DXC behind it: a run's first try (X4026 once refused it).
    #[test]
    fn card_diff_compiles() {
        match crate::hlsl::system_compile("card diff", CARD_DIFF) {
            Ok(code) => assert!(!code.is_empty()),
            Err((e, messages)) => panic!("{e}: {messages}"),
        }
    }

    /// A piece's diff covers what it says, and no wider.
    #[test]
    fn take_wants_the_piece_inside_the_cover() {
        let found = Ok(Found { at: 0, count: 3, cover: (64, 128), after: 7 });
        assert_eq!(take(&found, 64, 128), Some((0, 3, 7)));
        assert_eq!(take(&found, 80, 100), Some((0, 3, 7)));
        assert_eq!(take(&found, 60, 100), None);
        assert_eq!(take(&found, 64, 132), None);
        assert_eq!(take(&Err(why::EARLIER), 64, 128), None);
    }
}
