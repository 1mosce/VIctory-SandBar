//! The copy counter (`VICTORY_CARD_COPIES=1`, off by default; a diagnostic,
//! to be taken out with the rest): what of the frame line's CPU copies reads
//! or writes which of the title's allocations, and the parts of a
//! reservation in the card's memory (`crate::cardpool`), by the place that
//! copied; what refreshes found changed against what the writers we see
//! wrote; and whose code took the first write faults on guarded blocks.
//! Each kind every 5 s, per frame.
//!
//! It is what measured the card pools and the arena uploaded on write
//! (`crate::cardpool`, `crate::arena`; RTX 3080, 2026-12-01). Kept apart
//! from them so that it can be dropped whole.
#![cfg(windows)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether CPU copies touching the reservation are counted
/// (`VICTORY_CARD_COPIES=1`, off by default; a diagnostic, to be taken out
/// with the rest): what of the frame line's copies reads or writes the card
/// part, the PC parts before and behind it, by the place that copied.
pub fn copies_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_COPIES").is_some_and(|v| v == "1"))
}

/// Which part of a reservation in the card's memory (`crate::cardpool`)
/// `at` lies in.
fn part_of(at: u64) -> &'static str {
    let Some((front, front_end)) = crate::cardpool::front().filter(|_| crate::cardpool::in_reservation(at, 1)) else {
        // A whole allocation in the card's memory (`VICTORY_CARD_WC_POOL`).
        return if crate::cardpool::in_front(at, 1) { "CARD" } else { "-" };
    };
    match at {
        _ if at < front => "before",
        _ if at < front_end => "CARD",
        _ => "behind",
    }
}

type CopyKey = (&'static str, u32, &'static str, &'static str);

/// The title's allocations of 64 KiB or more ([`copies_on`]), by base: size,
/// kind, protection. A later call at the same base (a commit in a
/// reservation) takes its place.
static ALLOCS: Mutex<std::collections::BTreeMap<u64, (u64, u32, u32)>> = Mutex::new(std::collections::BTreeMap::new());

/// The kind [`noted_alloc`] is given for a run of physical pages the title
/// mapped (`XMemMapPhysicalPages`), not an allocation.
pub const MAPPED: u32 = u32::MAX;

/// The title made an allocation ([`copies_on`]).
pub fn noted_alloc(base: u64, size: u64, kind: u32, protect: u32) {
    if size < 64 << 10 {
        return;
    }
    if kind == MAPPED {
        // (A run mapped at an allocation's base leaves the allocation.)
        if !ALLOCS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&base) {
            RUNS.lock().unwrap_or_else(|e| e.into_inner()).insert(base, size);
        }
        return;
    }
    ALLOCS.lock().unwrap_or_else(|e| e.into_inner()).insert(base, (size, kind, protect));
}

/// Runs of physical pages the title mapped, by base: bytes. Kept apart from
/// [`ALLOCS`]: there are thousands (the arena's), and a lookup that walked
/// them in every copy, under one lock for all copying threads, halved the
/// frame rate of every counted run from 2026-12-01's "writers" on (15 to 7
/// fps).
static RUNS: Mutex<std::collections::BTreeMap<u64, u64>> = Mutex::new(std::collections::BTreeMap::new());

/// The innermost allocation noted that holds `at`: its base (0: none). A
/// mapped run first (they do not overlap: the nearest one below is the only
/// one), then the allocations (few, nested: a short walk).
pub(crate) fn alloc_of(at: u64) -> u64 {
    if let Some((&b, &size)) = RUNS.lock().unwrap_or_else(|e| e.into_inner()).range(..=at).next_back()
        && at < b + size
    {
        return b;
    }
    let allocs = ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
    allocs.range(..=at).rev().take(16).find(|&(&b, &(size, _, _))| at < b + size).map_or(0, |(&b, _)| b)
}

/// Copies counted by the allocation of their source and the place that
/// copied: copies, bytes.
type AllocKey = (u64, &'static str, u32);
static BY_ALLOC: Mutex<Option<std::collections::HashMap<AllocKey, (u64, u64)>>> = Mutex::new(None);

/// Copies counted by the MiB of title memory their source starts in: copies,
/// bytes.
static BY_MIB: Mutex<Option<std::collections::HashMap<u64, (u64, u64)>>> = Mutex::new(None);

/// Refresh copies (`Shadow::copy`) by the allocation of their source:
/// copies, bytes, bytes in dwords that changed, in 64-byte lines, in 4 KiB
/// pages, copies that changed nothing.
static REFRESHED: Mutex<Option<(std::collections::HashMap<(u64, &'static str), [u64; 6]>, std::time::Instant, u64)>> = Mutex::new(None);

/// Bytes written into title memory by each channel we see (`crate::watch`'s
/// notices, our own copies), by allocation ([`copies_on`]).
static WRITES: Mutex<std::collections::BTreeMap<(u64, &'static str), u64>> = Mutex::new(std::collections::BTreeMap::new());

/// First writes to guarded blocks ([`copies_on`]): by (MiB of the address,
/// instruction), how many. Taken without waiting (from the guards' fault
/// handler): a fault that finds it busy is counted in [`GUARD_FAULTS_MISSED`].
static GUARD_FAULTS: Mutex<Option<std::collections::HashMap<(u64, u64), u64>>> = Mutex::new(None);
static GUARD_FAULTS_MISSED: AtomicU64 = AtomicU64::new(0);

/// The guards' handler: a write at `at` by the instruction at `rip` faulted
/// on a guarded block ([`copies_on`]).
pub(crate) fn noted_guard_fault(at: u64, rip: u64) {
    match GUARD_FAULTS.try_lock() {
        Ok(mut f) => *f.get_or_insert_with(|| std::collections::HashMap::with_capacity(4096)).entry((at >> 20, rip)).or_default() += 1,
        Err(_) => {
            GUARD_FAULTS_MISSED.fetch_add(1, Relaxed);
        }
    }
}

/// The module holding `rip`, as `file+offset`. The file name as it is: the
/// loader maps the title's images under `victory-image-<hash>.dll` names, and
/// not every one is the title's own (`victory-image-cb71456919aada87.dll` is
/// the video codec's, `Bink2Scarlett.dll`), so none is called "title".
fn code_at(rip: u64) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut handle = std::ptr::null_mut();
    // SAFETY: looks up the module holding the address, no reference.
    if unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, rip as *const u16, &mut handle)
    } == 0
    {
        return format!("{rip:#x}");
    }
    let mut name = [0u16; 260];
    // SAFETY: a loaded module; room for the name.
    let n = unsafe { GetModuleFileNameW(handle, name.as_mut_ptr(), name.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&name[..n]);
    let file = path.rsplit(['\\', '/']).next().unwrap_or(&path);
    format!("{file}+{:#x}", rip - handle as u64)
}

/// Blocks of 64 KiB of title memory a channel we see wrote, by number: the
/// count of the notice that last did and its channel ([`copies_on`]). For
/// telling whether a texture's new bytes came through a notice.
static NOTICED: Mutex<Option<std::collections::HashMap<u64, (u64, &'static str)>>> = Mutex::new(None);
static NOTICES: AtomicU64 = AtomicU64::new(0);

fn note_range(channel: &'static str, at: u64, len: u64) {
    const BLOCK: u64 = 64 << 10;
    let n = NOTICES.fetch_add(1, Relaxed) + 1;
    let mut noticed = NOTICED.lock().unwrap_or_else(|e| e.into_inner());
    let noticed = noticed.get_or_insert_with(std::collections::HashMap::new);
    let mut b = at / BLOCK;
    while b * BLOCK < at.saturating_add(len.max(1)) {
        noticed.insert(b, (n, channel));
        b += 1;
    }
}

/// Textures whose new bytes were found, since the last line, by the
/// title's allocation: textures, bytes, of them explained by a notice
/// (textures, bytes); explained by channel; the biggest unexplained.
#[derive(Default)]
struct TextureNotices {
    by_alloc: std::collections::HashMap<u64, [u64; 4]>,
    by_channel: std::collections::BTreeMap<&'static str, u64>,
    unexplained: Vec<(u64, u64)>,
}

/// The notice count at each texture's last change found, by its memory.
static TEXTURE_SEEN: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);
static TEXTURES: Mutex<Option<(TextureNotices, std::time::Instant, u64)>> = Mutex::new(None);

/// The texture path found new bytes in a texture at `memory`, `size` bytes,
/// and detiles them ([`copies_on`]): whether a notice covered it since the
/// last time.
pub(crate) fn texture_changed(memory: u64, size: u64) {
    const BLOCK: u64 = 64 << 10;
    let newest = {
        let noticed = NOTICED.lock().unwrap_or_else(|e| e.into_inner());
        noticed.as_ref().and_then(|m| {
            (memory / BLOCK..(memory + size.max(1)).div_ceil(BLOCK)).filter_map(|b| m.get(&b).copied()).max_by_key(|e| e.0)
        })
    };
    let last = TEXTURE_SEEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(memory, NOTICES.load(Relaxed))
        .unwrap_or(0);
    let explained = newest.filter(|e| e.0 > last);
    let alloc = alloc_of(memory);
    let mut t = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    let (stats, since, frame) = t.get_or_insert_with(|| (TextureNotices::default(), std::time::Instant::now(), crate::frame::current()));
    let e = stats.by_alloc.entry(alloc).or_default();
    e[0] += 1;
    e[1] += size;
    match explained {
        Some((_, channel)) => {
            e[2] += 1;
            e[3] += size;
            *stats.by_channel.entry(channel).or_default() += 1;
        }
        None => stats.unexplained.push((memory, size)),
    }
    if since.elapsed().as_secs() < 5 {
        return;
    }
    let now = crate::frame::current();
    let frames = now.saturating_sub(*frame).max(1) as f64;
    let mut taken = std::mem::take(stats);
    *since = std::time::Instant::now();
    *frame = now;
    drop(t);
    let mut rows: Vec<(u64, [u64; 4])> = taken.by_alloc.into_iter().collect();
    rows.sort_by_key(|(_, v)| std::cmp::Reverse(v[1]));
    let mb = |b: u64| b as f64 / frames / (1u64 << 20) as f64;
    let rows: Vec<String> = rows
        .iter()
        .take(8)
        .map(|(a, v)| {
            format!(
                "{}: {:.1} textures {:.2} MB changed, {:.1} textures {:.2} MB of them after a notice",
                label_of(*a),
                v[0] as f64 / frames,
                mb(v[1]),
                v[2] as f64 / frames,
                mb(v[3])
            )
        })
        .collect();
    let channels: Vec<String> = taken.by_channel.iter().map(|(c, n)| format!("{c} {:.1}", *n as f64 / frames)).collect();
    taken.unexplained.sort_by_key(|u| std::cmp::Reverse(u.1));
    taken.unexplained.dedup_by_key(|u| u.0);
    let worst: Vec<String> = taken.unexplained.iter().take(8).map(|&(m, s)| format!("{m:#x}+{s:#x} ({})", label_of(alloc_of(m)))).collect();
    tracing::info!(
        "textures with new bytes per frame against the notices that wrote them (VICTORY_CARD_COPIES=1): {}; explained by channel: {}; biggest unexplained: {}",
        rows.join("; "),
        channels.join(", "),
        worst.join(", ")
    );
}

/// The console's rule, tested ([`copies_on`]): what a submission reads was
/// written before the title submitted it, and is not written again before
/// the title is told the card is done. By submission: the journal's asking
/// when it was sent, and the ranges its lists refreshed (what the card
/// reads). When the title is told, each range is asked whether it was
/// written since.
static RULE: Mutex<Option<std::collections::HashMap<u64, (u64, Vec<(usize, usize)>)>>> = Mutex::new(None);
/// Since the last line, by allocation: ranges looked at, their bytes,
/// ranges written before the title was told, their bytes.
static RULE_SEEN: Mutex<Option<(std::collections::HashMap<u64, [u64; 4]>, std::time::Instant, u64)>> = Mutex::new(None);

/// Submission `number` was sent; its lists refreshed `ranges`.
pub(crate) fn rule_submitted(number: u64, mut ranges: Vec<(usize, usize)>) {
    ranges.sort_unstable();
    ranges.dedup();
    let asked = crate::watch::asking_now();
    RULE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(std::collections::HashMap::new).insert(number, (asked, ranges));
}

/// The title is told submission `number` is done: were its ranges written
/// meanwhile? Ranges the submission's own shaders write (`gpu_written`,
/// title addresses) are left out: their landing, just before, is a write.
pub(crate) fn rule_told(number: u64, gpu_written: &[(usize, usize)]) {
    let Some((asked, ranges)) = RULE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&number)) else {
        return;
    };
    let mut found: Vec<(u64, u64, bool)> = Vec::with_capacity(ranges.len());
    for &(at, len) in &ranges {
        if gpu_written.iter().any(|&(a, b)| a < at + len && b > at) {
            continue;
        }
        let written = crate::watch::writes_since(at, at + len, false, asked).is_some_and(|(_, w)| w);
        found.push((alloc_of(at as u64), len as u64, written));
    }
    let mut r = RULE_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let (map, since, frame) = r.get_or_insert_with(|| (std::collections::HashMap::new(), std::time::Instant::now(), crate::frame::current()));
    for (alloc, len, written) in found {
        let e = map.entry(alloc).or_default();
        e[0] += 1;
        e[1] += len;
        if written {
            e[2] += 1;
            e[3] += len;
        }
    }
    if since.elapsed().as_secs() < 5 {
        return;
    }
    let now = crate::frame::current();
    let frames = now.saturating_sub(*frame).max(1) as f64;
    let taken = std::mem::take(map);
    *since = std::time::Instant::now();
    *frame = now;
    drop(r);
    let mut rows: Vec<(u64, [u64; 4])> = taken.into_iter().collect();
    rows.sort_by_key(|(_, v)| std::cmp::Reverse(v[3]));
    let mb = |b: u64| b as f64 / frames / (1u64 << 20) as f64;
    let all: [u64; 4] = rows.iter().fold([0; 4], |mut a, (_, v)| {
        for i in 0..4 {
            a[i] += v[i];
        }
        a
    });
    let list: Vec<String> = rows
        .iter()
        .take(8)
        .map(|(a, v)| {
            format!(
                "{}: {:.0} of {:.0} ranges ({:.2} of {:.2} MB) written before the title was told",
                label_of(*a),
                v[2] as f64 / frames,
                v[0] as f64 / frames,
                mb(v[3]),
                mb(v[1])
            )
        })
        .collect();
    tracing::info!(
        "the console's rule per frame (VICTORY_CARD_COPIES=1): of the ranges submissions read, {:.0} of {:.0} ({:.2} of {:.2} MB) were written after being sent and before the title was told the card was done; by allocation: {}",
        all[2] as f64 / frames,
        all[0] as f64 / frames,
        mb(all[3]),
        mb(all[1]),
        list.join("; ")
    );
}

/// `channel` wrote `[at, at + len)` of title memory ([`copies_on`]).
pub(crate) fn noted_write(channel: &'static str, at: u64, len: u64) {
    note_range(channel, at, len);
    let alloc = alloc_of(at);
    WRITES.lock().unwrap_or_else(|e| e.into_inner()).entry((alloc, channel)).and_modify(|n| *n += len).or_insert(len);
}

thread_local! {
    /// Why this thread's next refresh copies are made ([`copy_reason`]).
    static REASON: std::cell::Cell<&'static str> = const { std::cell::Cell::new("other") };
}

/// Why this thread's refresh copies are made now ([`copy_reason`]).
pub(crate) fn current_reason() -> &'static str {
    REASON.with(|r| r.get())
}

/// The refresh copies this thread makes from here on are for `why`
/// ([`copies_on`]; the call sites into `Shadow::copy` say it).
pub(crate) fn copy_reason(why: &'static str) {
    if copies_on() {
        REASON.with(|r| r.set(why));
    }
}

/// A refresh copy of title memory at `src` turned our bytes `before` into
/// `now` ([`copies_on`]): what of it changed, by dword, line and page of
/// title memory.
pub(crate) fn noted_refresh(src: u64, before: &[u8], now: &[u8]) {
    let len = before.len().min(now.len());
    let (mut dwords, mut lines, mut pages) = (0u64, 0u64, 0u64);
    // Pieces of title memory of `unit` bytes the range touches, cut to it.
    let count = |unit: u64| -> u64 {
        let mut changed = 0u64;
        let mut at = src;
        let end = src + len as u64;
        while at < end {
            let next = ((at / unit) + 1) * unit;
            let (a, b) = ((at - src) as usize, (next.min(end) - src) as usize);
            if before[a..b] != now[a..b] {
                changed += (b - a) as u64;
            }
            at = next;
        }
        changed
    };
    if before[..len] != now[..len] {
        dwords = count(4);
        lines = count(64);
        pages = count(4096);
    }
    let alloc = alloc_of(src);
    let why = REASON.with(|r| r.get());
    let mut r = REFRESHED.lock().unwrap_or_else(|e| e.into_inner());
    let (map, since, frame) =
        r.get_or_insert_with(|| (std::collections::HashMap::new(), std::time::Instant::now(), crate::frame::current()));
    let e = map.entry((alloc, why)).or_default();
    e[0] += 1;
    e[1] += len as u64;
    e[2] += dwords;
    e[3] += lines;
    e[4] += pages;
    e[5] += u64::from(dwords == 0);
    if since.elapsed().as_secs() < 5 {
        return;
    }
    let now_frame = crate::frame::current();
    let frames = now_frame.saturating_sub(*frame).max(1) as f64;
    let taken = std::mem::take(map);
    *since = std::time::Instant::now();
    *frame = now_frame;
    drop(r);
    let mb = |b: u64| b as f64 / frames / (1u64 << 20) as f64;
    let mut all = [0u64; 6];
    for v in taken.values() {
        for i in 0..6 {
            all[i] += v[i];
        }
    }
    let mut reasons: std::collections::BTreeMap<&str, [u64; 6]> = std::collections::BTreeMap::new();
    for (&(_, why), v) in &taken {
        let e = reasons.entry(why).or_default();
        for i in 0..6 {
            e[i] += v[i];
        }
    }
    let mut list: Vec<((u64, &str), [u64; 6])> = taken.into_iter().collect();
    list.sort_by_key(|(_, v)| std::cmp::Reverse(v[1]));
    let allocs = ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
    let line = |v: &[u64; 6]| {
        format!(
            "{:.0} copies {:.2} MB, changed: {:.2} MB by dword, {:.2} by 64-byte line, {:.2} by 4 KiB page; {:.0} copies changed nothing",
            v[0] as f64 / frames,
            mb(v[1]),
            mb(v[2]),
            mb(v[3]),
            mb(v[4]),
            v[5] as f64 / frames
        )
    };
    let top: Vec<String> =
        list.iter().take(10).map(|((b, why), v)| format!("{} [{why}]: {}", alloc_label(&allocs, *b), line(v))).collect();
    // Changed bytes found by refreshes, against what the channels we see
    // wrote, by allocation.
    let writes = std::mem::take(&mut *WRITES.lock().unwrap_or_else(|e| e.into_inner()));
    let mut changed: std::collections::BTreeMap<u64, [u64; 3]> = std::collections::BTreeMap::new();
    for ((b, _), v) in &list {
        let e = changed.entry(*b).or_default();
        e[0] += v[2];
        e[1] += v[4];
        e[2] += v[1];
    }
    let mut seen: std::collections::BTreeMap<u64, Vec<(&str, u64)>> = std::collections::BTreeMap::new();
    for (&(b, ch), &n) in &writes {
        seen.entry(b).or_default().push((ch, n));
        changed.entry(b).or_default();
    }
    let mut rows: Vec<(u64, [u64; 3])> = changed.into_iter().collect();
    rows.sort_by_key(|(b, v)| std::cmp::Reverse(v[2] + seen.get(b).map_or(0, |s| s.iter().map(|x| x.1).sum())));
    let against: Vec<String> = rows
        .iter()
        .take(10)
        .map(|(b, v)| {
            let by: Vec<String> = seen.get(b).map_or_else(Vec::new, |s| s.iter().map(|(ch, n)| format!("{ch} {:.2}", mb(*n))).collect());
            format!(
                "{}: refreshes copied {:.2} MB, found changed {:.2} by dword ({:.2} by page); written by channels we see: {}",
                alloc_label(&allocs, *b),
                mb(v[2]),
                mb(v[0]),
                mb(v[1]),
                if by.is_empty() { "none".to_string() } else { by.join(", ") }
            )
        })
        .collect();
    drop(allocs);
    tracing::info!("card pools: refresh copies per frame (Shadow::copy, VICTORY_CARD_COPIES=1), all: {}", line(&all));
    let by_reason: Vec<String> = reasons.iter().map(|(why, v)| format!("[{why}] {}", line(v))).collect();
    tracing::info!("card pools: refresh copies per frame by why they were made (VICTORY_CARD_COPIES=1): {}", by_reason.join("; "));
    tracing::info!(
        "card pools: title memory per frame, changed bytes the refreshes found against bytes written by the channels we see (MB, VICTORY_CARD_COPIES=1): {}",
        against.join("; ")
    );
    // Guard faults: by allocation, then by module, with the busiest
    // instructions.
    let faults = GUARD_FAULTS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    let missed = GUARD_FAULTS_MISSED.swap(0, Relaxed);
    let mut by_alloc: std::collections::HashMap<u64, (u64, std::collections::HashMap<u64, u64>)> = std::collections::HashMap::new();
    for (&(mib, rip), &n) in &faults {
        let e = by_alloc.entry(alloc_of(mib << 20)).or_default();
        e.0 += n;
        *e.1.entry(rip).or_default() += n;
    }
    let mut by_alloc: Vec<_> = by_alloc.into_iter().collect();
    by_alloc.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
    let allocs = ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
    let rows: Vec<String> = by_alloc
        .iter()
        .take(8)
        .map(|(b, (n, rips))| {
            let mut modules: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
            let mut sites: Vec<(u64, u64)> = rips.iter().map(|(&r, &c)| (r, c)).collect();
            sites.sort_by_key(|s| std::cmp::Reverse(s.1));
            for &(r, c) in &sites {
                let m = code_at(r);
                *modules.entry(m.split('+').next().unwrap_or("?").to_owned()).or_default() += c;
            }
            let top: Vec<String> = sites.iter().take(4).map(|&(r, c)| format!("{} x{:.1}", code_at(r), c as f64 / frames)).collect();
            let m: Vec<String> = modules.iter().map(|(k, c)| format!("{k} {:.1}", *c as f64 / frames)).collect();
            format!("{}: {:.1} faults ({}; busiest {})", alloc_label(&allocs, *b), *n as f64 / frames, m.join(", "), top.join(", "))
        })
        .collect();
    drop(allocs);
    tracing::info!(
        "card pools: first writes to guarded 64 KiB blocks per frame, by allocation and whose code ({:.1} not counted, the counter busy; VICTORY_CARD_COPIES=1): {}",
        missed as f64 / frames,
        rows.join("; ")
    );
    tracing::info!("card pools: refresh copies per frame by the title's allocation of their source (VICTORY_CARD_COPIES=1): {}", top.join("; "));
}

/// What a copy that held landed bytes is ([`noted_landed`]): its kind
/// (`Shadow::landing_class`), its bytes, whether its title memory is
/// write-combined (0 not known yet, 1 no, 2 yes).
pub(crate) type Held = (&'static str, u64, u8);

/// Landings by (allocation of the destination, path, kind of copy, size of
/// the copy, write-combined): pieces, bytes landed, bytes in dwords changed,
/// bytes in 4 KiB pages changed.
type LandKey = (u64, &'static str, &'static str, &'static str, u8);
static LANDED: Mutex<Option<(std::collections::HashMap<LandKey, [u64; 4]>, std::time::Instant, u64)>> = Mutex::new(None);

/// The size class of a copy of `len` bytes, for the landing line.
fn size_class(len: u64) -> &'static str {
    match len {
        0 => "-",
        _ if len < 64 << 10 => "<64K",
        _ if len < 1 << 20 => "<1M",
        _ if len < 16 << 20 => "<16M",
        _ if len < 256 << 20 => "<256M",
        _ => ">=256M",
    }
}

/// `was` and `now` (title memory at `at`) compared: bytes in dwords that
/// differ, and in 4 KiB pages of title memory that do.
pub(crate) fn changed_of(at: u64, was: &[u8], now: &[u8]) -> (u64, u64) {
    let len = was.len().min(now.len());
    let mut dwords = 0u64;
    for (a, b) in was[..len].chunks(4).zip(now[..len].chunks(4)) {
        if a != b {
            dwords += a.len() as u64;
        }
    }
    let mut pages = 0u64;
    let mut from = 0usize;
    while from < len {
        let n = (4096 - (at as usize + from) % 4096).min(len - from);
        if was[from..from + n] != now[from..from + n] {
            pages += n as u64;
        }
        from += n;
    }
    (dwords, pages)
}

/// A piece of `bytes` landed at `at` of title memory by `path` out of a copy
/// `held`, of which `changed` bytes by dword and `pages` by 4 KiB page were
/// new ([`copies_on`]). Paths that begin with "refresh" are refreshes of
/// landed pages, not landings: kept out of the totals. Every 5 s: the top 12
/// and a line of totals, per frame.
pub(crate) fn noted_landed(path: &'static str, held: Held, at: u64, bytes: u64, changed: u64, pages: u64) {
    note_range("our landings", at, bytes);
    let alloc = alloc_of(at);
    let mut l = LANDED.lock().unwrap_or_else(|e| e.into_inner());
    let (map, since, frame) = l.get_or_insert_with(|| (std::collections::HashMap::new(), std::time::Instant::now(), crate::frame::current()));
    let e = map.entry((alloc, path, held.0, size_class(held.1), held.2)).or_default();
    e[0] += 1;
    e[1] += bytes;
    e[2] += changed;
    e[3] += pages;
    if since.elapsed().as_secs() < 5 {
        return;
    }
    let now_frame = crate::frame::current();
    let frames = now_frame.saturating_sub(*frame).max(1) as f64;
    let taken = std::mem::take(map);
    *since = std::time::Instant::now();
    *frame = now_frame;
    drop(l);
    let mb = |b: u64| b as f64 / frames / (1u64 << 20) as f64;
    let line = |v: &[u64; 4]| format!("{:.1} pieces {:.2} MB, changed {:.2} MB by dword, {:.2} by page", v[0] as f64 / frames, mb(v[1]), mb(v[2]), mb(v[3]));
    let wc = |w: u8| match w {
        2 => " WC",
        1 => "",
        _ => " wc?",
    };
    let add = |into: &mut [u64; 4], v: &[u64; 4]| (0..4).for_each(|i| into[i] += v[i]);
    let (mut all, mut refreshed) = ([0u64; 4], [0u64; 4]);
    let mut by_path: std::collections::BTreeMap<&str, [u64; 4]> = std::collections::BTreeMap::new();
    let mut by_kind: std::collections::BTreeMap<(&str, u8), [u64; 4]> = std::collections::BTreeMap::new();
    let mut by_alloc: std::collections::HashMap<u64, [u64; 4]> = std::collections::HashMap::new();
    for (&(alloc, path, kind, _, w), v) in &taken {
        if path.starts_with("refresh") {
            add(&mut refreshed, v);
            continue;
        }
        add(&mut all, v);
        add(by_path.entry(path).or_default(), v);
        add(by_kind.entry((kind, w)).or_default(), v);
        add(by_alloc.entry(alloc).or_default(), v);
    }
    let mut rows: Vec<(LandKey, [u64; 4])> = taken.into_iter().collect();
    rows.sort_by_key(|(_, v)| std::cmp::Reverse(v[0]));
    let mut by_alloc: Vec<(u64, [u64; 4])> = by_alloc.into_iter().collect();
    by_alloc.sort_by_key(|(_, v)| std::cmp::Reverse(v[0]));
    let allocs = ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
    let top: Vec<String> = rows
        .iter()
        .take(12)
        .map(|((b, path, kind, size, w), v)| format!("{} [{path}; {kind} {size}{}]: {}", alloc_label(&allocs, *b), wc(*w), line(v)))
        .collect();
    let allocs_top: Vec<String> = by_alloc.iter().take(8).map(|(b, v)| format!("{}: {}", alloc_label(&allocs, *b), line(v))).collect();
    drop(allocs);
    let paths: Vec<String> = by_path.iter().map(|(p, v)| format!("[{p}] {}", line(v))).collect();
    let kinds: Vec<String> = by_kind.iter().map(|((k, w), v)| format!("[{k}{}] {}", wc(*w), line(v))).collect();
    tracing::info!(
        "landing split per frame (VICTORY_CARD_COPIES=1), all: {}; by path: {}; by copy kind: {}; by allocation: {}; refreshes of landed pages (take_landed, not landings): {}",
        line(&all),
        paths.join("; "),
        kinds.join("; "),
        allocs_top.join("; "),
        line(&refreshed)
    );
    tracing::info!("landing split per frame by allocation, path and copy (VICTORY_CARD_COPIES=1), most pieces first: {}", top.join("; "));
}

/// [`alloc_label`] of the allocation at `base`, for other modules.
pub(crate) fn label_of(base: u64) -> String {
    alloc_label(&ALLOCS.lock().unwrap_or_else(|e| e.into_inner()), base)
}

/// What [`alloc_of`] found, for a line.
fn alloc_label(allocs: &std::collections::BTreeMap<u64, (u64, u32, u32)>, base: u64) -> String {
    let run = RUNS.lock().unwrap_or_else(|e| e.into_inner()).get(&base).copied();
    match run.map(|size| (size, MAPPED, 0)).or_else(|| allocs.get(&base).copied()).as_ref() {
        Some(&(size, MAPPED, _)) => {
            let within = allocs
                .range(..base)
                .rev()
                .take(4096)
                .find(|&(&b, &(n, kind, _))| kind != MAPPED && base < b + n)
                .map_or_else(|| "no allocation".to_string(), |(&b, &(n, kind, protect))| format!("{b:#x}+{} MiB kind {kind:#x} protect {protect:#x}", n >> 20));
            format!("{base:#x}+{:.1} MiB mapped run in {within}", size as f64 / (1u64 << 20) as f64)
        }
        Some(&(size, kind, protect)) => {
            format!("{base:#x}+{} MiB kind {kind:#x} protect {protect:#x} part {}", size >> 20, part_of(base))
        }
        None => "not in a title allocation noted".into(),
    }
}

/// Copies counted, by (file, line, source part, destination part): copies,
/// bytes.
static COPIES: Mutex<Option<(std::collections::HashMap<CopyKey, (u64, u64)>, std::time::Instant, u64)>> = Mutex::new(None);

/// Time of the CPU copies by the part of the reservation their source lies
/// in (before, card, behind, outside): nanoseconds, copies.
static COPY_TIME: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(0) }; 2] }; 4];

/// A CPU copy from `src` took `took` ([`copies_on`]).
pub(crate) fn noted_copy_time(src: u64, took: std::time::Duration) {
    let i = match part_of(src) {
        "before" => 0,
        "CARD" => 1,
        "behind" => 2,
        _ => 3,
    };
    COPY_TIME[i][0].fetch_add(took.as_nanos() as u64, Relaxed);
    COPY_TIME[i][1].fetch_add(1, Relaxed);
}

/// A CPU copy of `len` bytes from `src` to `dst` made at `at` ([`copies_on`]).
pub(crate) fn noted_copy(dst: u64, src: u64, len: u64, at: &'static std::panic::Location<'static>) {
    let (from, to) = (part_of(src), part_of(dst));
    let file = at.file().rsplit(['/', '\\']).next().unwrap_or(at.file());
    let alloc = alloc_of(src);
    let into = alloc_of(dst);
    if into != 0 {
        note_range("our copies into title memory", dst, len);
        WRITES.lock().unwrap_or_else(|e| e.into_inner()).entry((into, "our copies into title memory")).and_modify(|n| *n += len).or_insert(len);
    }
    if crate::gpureads::on() {
        crate::gpureads::noted(src, len, alloc, false);
        crate::gpureads::noted(dst, len, alloc_of(dst), true);
    }
    {
        let mut by = BY_ALLOC.lock().unwrap_or_else(|e| e.into_inner());
        let e = by.get_or_insert_with(std::collections::HashMap::new).entry((alloc, file, at.line())).or_default();
        e.0 += 1;
        e.1 += len;
        drop(by);
        let mut mib = BY_MIB.lock().unwrap_or_else(|e| e.into_inner());
        let e = mib.get_or_insert_with(std::collections::HashMap::new).entry(src >> 20).or_default();
        e.0 += 1;
        e.1 += len;
    }
    let mut copies = COPIES.lock().unwrap_or_else(|e| e.into_inner());
    let (map, since, frame) =
        copies.get_or_insert_with(|| (std::collections::HashMap::new(), std::time::Instant::now(), crate::frame::current()));
    let e = map.entry((file, at.line(), from, to)).or_default();
    e.0 += 1;
    e.1 += len;
    if since.elapsed().as_secs() < 5 {
        return;
    }
    let now = crate::frame::current();
    let frames = now.saturating_sub(*frame).max(1) as f64;
    let taken = std::mem::take(map);
    *since = std::time::Instant::now();
    *frame = now;
    drop(copies);
    let mb = |b: u64| b as f64 / frames / (1u64 << 20) as f64;
    let mut by_part: std::collections::BTreeMap<(&str, &str), (u64, u64)> = std::collections::BTreeMap::new();
    for (&(_, _, f, t), &(n, b)) in &taken {
        let e = by_part.entry((f, t)).or_default();
        e.0 += n;
        e.1 += b;
    }
    let parts: Vec<String> =
        by_part.iter().map(|(&(f, t), &(n, b))| format!("{f} -> {t}: {:.0} copies {:.2} MB", n as f64 / frames, mb(b))).collect();
    tracing::info!("card pools: CPU copies per frame by part, source -> destination (VICTORY_CARD_COPIES=1): {}", parts.join("; "));
    let times: Vec<String> = ["before", "CARD", "behind", "outside"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let (ns, n) = (COPY_TIME[i][0].swap(0, Relaxed), COPY_TIME[i][1].swap(0, Relaxed));
            format!("from {name}: {:.2} ms in {:.0} copies ({:.2} us each)", ns as f64 / frames / 1e6, n as f64 / frames, if n == 0 { 0.0 } else { ns as f64 / n as f64 / 1e3 })
        })
        .collect();
    tracing::info!("card pools: CPU copy time per frame by the part their source lies in, all threads (VICTORY_CARD_COPIES=1): {}", times.join("; "));
    let mut sites: Vec<(&CopyKey, &(u64, u64))> = taken.iter().filter(|((_, _, f, t), _)| *f != "-" || *t != "-").collect();
    sites.sort_by_key(|(_, (_, b))| std::cmp::Reverse(*b));
    let sites: Vec<String> = sites
        .iter()
        .take(16)
        .map(|&(&(file, line, f, t), &(n, b))| format!("{file}:{line} {f} -> {t} {:.0} copies {:.2} MB", n as f64 / frames, mb(b)))
        .collect();
    tracing::info!("card pools: CPU copies touching the reservation per frame, most bytes first (VICTORY_CARD_COPIES=1): {}", sites.join("; "));
    let by = BY_ALLOC.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    let mut alloc: std::collections::HashMap<u64, (u64, u64, Vec<(&str, u32, u64)>)> = std::collections::HashMap::new();
    for (&(base, file, line), &(n, b)) in &by {
        let e = alloc.entry(base).or_default();
        e.0 += n;
        e.1 += b;
        e.2.push((file, line, b));
    }
    let mut alloc: Vec<_> = alloc.into_iter().collect();
    alloc.sort_by_key(|(_, (_, b, _))| std::cmp::Reverse(*b));
    let allocs = ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
    let list: Vec<String> = alloc
        .iter_mut()
        .take(16)
        .map(|(base, (n, b, sites))| {
            sites.sort_by_key(|s| std::cmp::Reverse(s.2));
            let top: Vec<String> = sites.iter().take(2).map(|(f, l, b)| format!("{f}:{l} {:.2}", mb(*b))).collect();
            let what = alloc_label(&allocs, *base);
            format!("{what}: {:.0} copies {:.2} MB (by {})", *n as f64 / frames, mb(*b), top.join(", "))
        })
        .collect();
    let mib = BY_MIB.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    let mut mib: Vec<(u64, (u64, u64))> = mib.into_iter().collect();
    mib.sort_by_key(|(_, (_, b))| std::cmp::Reverse(*b));
    let all: u64 = mib.iter().map(|(_, (_, b))| b).sum();
    let mut running = 0u64;
    let half = mib.iter().take_while(|(_, (_, b))| {
        running += b;
        running - b < all / 2
    }).count();
    let busiest: Vec<String> = mib
        .iter()
        .take(16)
        .map(|&(m, (n, b))| {
            let at = m << 20;
            let base = {
                let a = allocs.range(..=at).rev().take(256).find(|&(&b, &(size, _, _))| at < b + size).map_or(0, |(&b, _)| b);
                alloc_label(&allocs, a)
            };
            format!("{at:#x} {:.0} copies {:.2} MB (in {base})", n as f64 / frames, mb(b))
        })
        .collect();
    drop(allocs);
    tracing::info!(
        "card pools: CPU copies per frame by the title's allocation of their source, most bytes first (VICTORY_CARD_COPIES=1): {}",
        list.join("; ")
    );
    tracing::info!(
        "card pools: CPU copies per frame by the MiB their source starts in (VICTORY_CARD_COPIES=1): {} MiB touched, half the bytes          from the busiest {half}; busiest: {}",
        mib.len(),
        busiest.join("; ")
    );
}
