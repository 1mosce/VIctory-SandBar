//! Diagnostics (`VICTORY_GPU_READS=1` with `VICTORY_CARD_COPIES=1`; off by
//! default; to be taken out with the rest): how the CPU touches the title
//! memory the card uses, to see what of it could live in the card's own
//! memory mapped for the CPU (`crate::cardpool`), where a store is cheap and
//! a load costs half a microsecond, with no copies, compares or landings.
//!
//! The memory the card uses: every 64 KiB block a CPU copy of ours read
//! (sent up to the card) or wrote (landed back) at title addresses
//! (`crate::copycount::noted_copy`), grouped by the title's allocation that
//! holds it. Every [`PERIOD`] seconds after [`FIRST`], for [`WINDOW`]
//! seconds, the sixth page of 4 KiB of every such block (never the first: the
//! guards take that one's protection for the block) is made no-access; each
//! touch faults, is counted (load, store, read-modify-write, `lock`ed; by the
//! title's image, the C runtime's copy routines, ours or another module), the
//! page is opened for that one instruction (single step) and closed again.
//! Counts are scaled by the 16 pages of a block. Not seen: a touch while a
//! page is open for another thread, and the kernel's (a call given such a
//! page fails, and our copies through the kernel read zeros there for the
//! window: the picture may show it). The probe of `rtx3080-capture-marks`'s
//! stash (`poolprobe.rs`), pointed at the blocks copied.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, Once, RwLock};

use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_SINGLE_STEP, NTSTATUS};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_PROTECTION_FLAGS, VirtualProtect, VirtualQuery,
};

const PAGE: usize = 4096;
const BLOCK: u64 = 64 << 10;
/// Pages of a block: one sampled in each.
const SCALE: f64 = (BLOCK as usize / PAGE) as f64;
/// Protections that allow stores: a page is sampled only with one, and is
/// given back only one (a read-only one is the guards', set while it was open).
const WRITABLE: PAGE_PROTECTION_FLAGS = 0x04 | 0x08 | 0x40 | 0x80;
/// Seconds after the first copy noted before the first window.
const FIRST: u64 = 45;
const PERIOD: u64 = 12;
const WINDOW: u64 = 3;
/// Groups told apart (the rest share the last).
const GROUPS: usize = 16;

pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_GPU_READS").is_some_and(|v| v == "1"))
}

const KINDS: [&str; 4] = ["loads", "stores", "read-modify-writes", "locked"];
const WHO: [&str; 4] = ["title", "C runtime", "ours", "other"];

static COUNTS: [[[AtomicU64; 4]; 4]; GROUPS] = [const { [const { [const { AtomicU64::new(0) }; 4] }; 4] }; GROUPS];
/// Sampled pages: group, protection before.
static SAMPLED: RwLock<Option<HashMap<usize, (usize, PAGE_PROTECTION_FLAGS)>>> = RwLock::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Load sites of the title: (instruction, count).
static LOAD_SITES: Mutex<Option<HashMap<usize, u64>>> = Mutex::new(None);
/// Blocks copied since the start: bytes sent up, bytes landed back.
static BLOCKS: Mutex<Option<HashMap<u64, (u64, u64)>>> = Mutex::new(None);

thread_local! {
    /// Pages opened for the instruction being stepped.
    static OPEN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// A CPU copy of ours read (`back` false) or wrote `[at, at + len)` of title
/// memory in the allocation at `alloc` (`crate::copycount::noted_copy`).
pub(crate) fn noted(at: u64, len: u64, alloc: u64, back: bool) {
    if alloc == 0 || len == 0 {
        return;
    }
    {
        let mut blocks = BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
        let blocks = blocks.get_or_insert_with(HashMap::new);
        let mut b = at / BLOCK;
        while b * BLOCK < at + len {
            let (lo, hi) = ((b * BLOCK).max(at), ((b + 1) * BLOCK).min(at + len));
            let e = blocks.entry(b).or_default();
            if back { e.1 += hi - lo } else { e.0 += hi - lo }
            b += 1;
        }
    }
    static START: Once = Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-gpu-reads".into()).spawn(run);
    });
}

fn run() {
    std::thread::sleep(std::time::Duration::from_secs(FIRST));
    // SAFETY: a handler of ours, first in line, for the process's life.
    unsafe { AddVectoredExceptionHandler(1, Some(on_exception)) };
    tracing::info!("GPU reads: windows of {WINDOW} s every {PERIOD} s, a page of every 64 KiB block copied (VICTORY_GPU_READS)");
    let mut copied_since = HashMap::new();
    loop {
        let (groups, pages, used) = open();
        let frame = crate::frame::current();
        std::thread::sleep(std::time::Duration::from_secs(WINDOW));
        close(&pages);
        let frames = crate::frame::current().saturating_sub(frame).max(1);
        report(&groups, &used, pages.len(), frames, &mut copied_since);
        std::thread::sleep(std::time::Duration::from_secs(PERIOD - WINDOW));
    }
}

/// The blocks copied, grouped by allocation (most bytes first), each block's
/// sixth page closed. Returns the groups' allocations, the pages closed and
/// per group: blocks, bytes sent up, bytes landed since the start.
fn open() -> (Vec<u64>, Vec<usize>, Vec<(u64, u64, u64)>) {
    let blocks: Vec<(u64, (u64, u64))> =
        BLOCKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|b| b.iter().map(|(&k, &v)| (k, v)).collect()).unwrap_or_default();
    let mut blocks = blocks;
    // The card pools' card part too: placed in place, no copy of ours names
    // its blocks, and it is what is asked about (whether anything reads it).
    #[cfg(windows)]
    if let Some((front, end)) = crate::cardpool::front() {
        let known: std::collections::HashSet<u64> = blocks.iter().map(|b| b.0).collect();
        let mut b = front / BLOCK;
        while b * BLOCK < end {
            if !known.contains(&b) {
                blocks.push((b, (0, 0)));
            }
            b += 1;
        }
    }
    let mut by: HashMap<u64, Vec<(u64, u64, u64)>> = HashMap::new();
    for (b, (up, back)) in blocks {
        by.entry(crate::copycount::alloc_of(b * BLOCK)).or_default().push((b, up, back));
    }
    let mut groups: Vec<(u64, Vec<(u64, u64, u64)>)> = by.into_iter().collect();
    groups.sort_by_key(|(_, v)| std::cmp::Reverse(v.iter().map(|x| x.1 + x.2).sum::<u64>()));
    let used: Vec<(u64, u64, u64)> = groups
        .iter()
        .take(GROUPS)
        .map(|(_, v)| (v.len() as u64, v.iter().map(|x| x.1).sum(), v.iter().map(|x| x.2).sum()))
        .collect();
    let mut chosen: Vec<(usize, usize, PAGE_PROTECTION_FLAGS)> = Vec::new();
    for (i, (_, v)) in groups.iter().enumerate() {
        for &(b, _, _) in v {
            let at = (b * BLOCK) as usize + 5 * PAGE;
            // SAFETY: plain data filled in by the query.
            let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a valid out pointer of the right size.
            let ok = unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } != 0;
            if ok && m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && m.Protect & WRITABLE != 0 {
                chosen.push((at, i.min(GROUPS - 1), m.Protect));
            }
        }
    }
    // Known before any is closed: a touch of one finds it. Never let go: a
    // page left closed by a step that ended after the window is opened again
    // at its next touch.
    SAMPLED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .extend(chosen.iter().map(|&(p, i, prot)| (p, (i, prot))));
    ACTIVE.store(true, Relaxed);
    for &(p, _, _) in &chosen {
        let mut was = 0;
        // SAFETY: a committed page of the title's; closed for the window.
        unsafe { VirtualProtect(p as *const _, PAGE, PAGE_NOACCESS, &mut was) };
    }
    (groups.iter().take(GROUPS).map(|(a, _)| *a).collect(), chosen.into_iter().map(|c| c.0).collect(), used)
}

fn close(pages: &[usize]) {
    ACTIVE.store(false, Relaxed);
    // (Steps under way end first.)
    std::thread::sleep(std::time::Duration::from_millis(200));
    let sampled = SAMPLED.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    for &p in pages {
        // SAFETY: plain data filled in by the query.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(p as *const _, &mut m, size_of_val(&m)) } != 0
            && m.Protect == PAGE_NOACCESS
            && let Some(&(_, prot)) = sampled.get(&p)
        {
            let mut was = 0;
            // SAFETY: a page we closed, given its protection back.
            unsafe { VirtualProtect(p as *const _, PAGE, prot, &mut was) };
        }
    }
}

/// Whether the instruction at `rip` is `lock`ed, and whether it reads and
/// writes memory in one (read-modify-write).
fn decode(rip: usize) -> (bool, bool) {
    let mut b = [0u8; 15];
    if !crate::host::read_into(rip as *const u8, &mut b) {
        return (false, false);
    }
    let mut i = 0;
    let mut lock = false;
    while i < 14 {
        match b[i] {
            0xf0 => lock = true,
            0x66 | 0x67 | 0xf2 | 0xf3 | 0x2e | 0x36 | 0x3e | 0x26 | 0x64 | 0x65 | 0x40..=0x4f => {}
            _ => break,
        }
        i += 1;
    }
    let op = b[i];
    if matches!(op, 0xc4 | 0xc5 | 0x62) {
        return (lock, false);
    }
    let memory = |m: u8| m >> 6 != 3;
    let reg = |m: u8| m >> 3 & 7;
    let rmw = if op == 0x0f {
        let (op2, m) = (b[i + 1], b[(i + 2).min(14)]);
        memory(m) && (matches!(op2, 0xb0 | 0xb1 | 0xc0 | 0xc1 | 0xab | 0xb3 | 0xbb) || op2 == 0xba && reg(m) >= 5)
    } else {
        let m = b[(i + 1).min(14)];
        memory(m)
            && (matches!(op, 0x00 | 0x01 | 0x08 | 0x09 | 0x10 | 0x11 | 0x18 | 0x19 | 0x20 | 0x21 | 0x28 | 0x29 | 0x30 | 0x31 | 0x86 | 0x87)
                || matches!(op, 0x80 | 0x81 | 0x83) && reg(m) != 7
                || matches!(op, 0xfe | 0xff) && reg(m) <= 1
                || matches!(op, 0xd0..=0xd3 | 0xc0 | 0xc1)
                || matches!(op, 0xf6 | 0xf7) && matches!(reg(m), 2 | 3))
    };
    (lock, rmw)
}

/// The module holding `rip`: its file name, lower case, and base.
fn module(rip: usize) -> Option<(String, usize)> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut handle = std::ptr::null_mut();
    // SAFETY: looks up the module holding the address, no reference.
    if unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, rip as *const u16, &mut handle)
    } == 0
    {
        return None;
    }
    let mut name = [0u16; 260];
    // SAFETY: a loaded module; room for the name.
    let n = unsafe { GetModuleFileNameW(handle, name.as_mut_ptr(), name.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&name[..n]).to_ascii_lowercase();
    let file = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned();
    Some((file, handle as usize))
}

/// Whose code `rip` is: 0 the title's, 1 the C runtime's, 2 ours, 3 other.
fn who(rip: usize) -> usize {
    let Some((name, _)) = module(rip) else { return 3 };
    if name.contains("victory-image") || name.contains("game_scarlett") {
        0
    } else if name.contains("vcruntime") || name.contains("ucrtbase") {
        1
    } else if name == "victory.exe" {
        2
    } else {
        3
    }
}

unsafe extern "system" fn on_exception(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system's pointers for this exception.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    if record.ExceptionCode == EXCEPTION_SINGLE_STEP as NTSTATUS {
        let pages = OPEN.with_borrow_mut(std::mem::take);
        if pages.is_empty() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if ACTIVE.load(Relaxed) {
            for p in pages {
                let mut was = 0;
                // SAFETY: a sampled page, closed again after its instruction.
                unsafe { VirtualProtect(p as *const _, PAGE, PAGE_NOACCESS, &mut was) };
                // (What it had meanwhile, for giving back: the guards may
                // have opened it.)
                if let Some(map) = SAMPLED.write().unwrap_or_else(|e| e.into_inner()).as_mut()
                    && let Some(e) = map.get_mut(&p)
                    && was & WRITABLE != 0
                {
                    e.1 = was;
                }
            }
        }
        context.EFlags &= !0x100;
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || record.NumberParameters < 2 {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let (kind, at) = (record.ExceptionInformation[0], record.ExceptionInformation[1]);
    let page = at & !(PAGE - 1);
    let Some((group, prot)) = SAMPLED.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&page).copied()) else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    // What the page is now decides, not what this thread opened.
    // SAFETY: plain data filled in by the query.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    unsafe { VirtualQuery(page as *const _, &mut m, size_of_val(&m)) };
    if m.Protect != PAGE_NOACCESS {
        // Open: a store into a page the guards hold read-only is theirs;
        // anything else was opened by another thread's step meanwhile.
        let writable = m.Protect & WRITABLE != 0;
        return if kind == 1 && !writable { EXCEPTION_CONTINUE_SEARCH } else { EXCEPTION_CONTINUE_EXECUTION };
    }
    if !ACTIVE.load(Relaxed) {
        // Left closed after its window: opened, not counted.
        let mut was = 0;
        // SAFETY: a page of ours to give back.
        unsafe { VirtualProtect(page as *const _, PAGE, prot, &mut was) };
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    let rip = context.Rip as usize;
    let (lock, rmw) = decode(rip);
    let k = if lock {
        3
    } else if rmw {
        2
    } else if kind == 1 {
        1
    } else {
        0
    };
    let w = who(rip);
    COUNTS[group][k][w].fetch_add(1, Relaxed);
    if w == 0
        && k != 1
        && let Ok(mut sites) = LOAD_SITES.try_lock()
    {
        *sites.get_or_insert_with(HashMap::new).entry(rip).or_default() += 1;
    }
    let mut was = 0;
    // SAFETY: a sampled page, opened for this one instruction.
    unsafe { VirtualProtect(page as *const _, PAGE, prot, &mut was) };
    OPEN.with_borrow_mut(|o| {
        if !o.contains(&page) {
            o.push(page);
        }
    });
    context.EFlags |= 0x100;
    EXCEPTION_CONTINUE_EXECUTION
}

fn report(groups: &[u64], used: &[(u64, u64, u64)], pages: usize, frames: u64, copied_since: &mut HashMap<u64, (u64, u64)>) {
    let f = frames as f64 / SCALE;
    tracing::info!(
        "GPU reads (VICTORY_GPU_READS=1): a window of {frames} frames, {pages} pages sampled (a page of each 64 KiB block copied); \
         per frame, scaled to the blocks, by the title's allocation:"
    );
    for (i, &alloc) in groups.iter().enumerate() {
        let c: Vec<Vec<u64>> = COUNTS[i].iter().map(|k| k.iter().map(|w| w.swap(0, Relaxed)).collect()).collect();
        let parts: Vec<String> = (0..4)
            .map(|k| {
                let by: Vec<String> =
                    (0..4).filter(|&w| c[k][w] > 0).map(|w| format!("{} {:.0}", WHO[w], c[k][w] as f64 / f)).collect();
                format!("{} {:.0} ({})", KINDS[k], c[k].iter().sum::<u64>() as f64 / f, if by.is_empty() { "-".into() } else { by.join(", ") })
            })
            .collect();
        let (blocks, up, back) = used[i];
        let was = copied_since.insert(alloc, (up, back)).unwrap_or((0, 0));
        tracing::info!(
            "  {}: {} blocks copied so far ({} MiB); since the last window {:.1} MB sent up, {:.1} MB landed back; CPU touches: {}",
            crate::copycount::label_of(alloc),
            blocks,
            (blocks * BLOCK) >> 20,
            (up - was.0.min(up)) as f64 / (1u64 << 20) as f64,
            (back - was.1.min(back)) as f64 / (1u64 << 20) as f64,
            parts.join("; "),
        );
    }
    if let Some(sites) = LOAD_SITES.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let mut sites: Vec<_> = sites.into_iter().collect();
        sites.sort_unstable_by_key(|s| std::cmp::Reverse(s.1));
        let top: Vec<String> = sites
            .iter()
            .take(12)
            .map(|&(rip, n)| match module(rip) {
                Some((name, base)) => format!("{name}+{:#x} x{n}", rip - base),
                None => format!("{rip:#x} x{n}"),
            })
            .collect();
        tracing::info!("  GPU reads: the title's busiest loads and read-modify-writes in the window: {}", top.join(", "));
    }
}
