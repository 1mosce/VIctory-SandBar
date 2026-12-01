//! Landing on demand (`VICTORY_LAND_ON_FAULT=1`, off by default): what
//! shaders wrote into a copy goes into title memory when something reads or
//! writes that memory, not when the flight is landed.
//!
//! Why (RTX 3080, Series S profile, 2026-12-01): the title's CPU touches
//! about one landed page a frame (`VICTORY_LAND_READS`), it reads what the
//! card wrote only after it has been told the card is done (the console's
//! rule), and most landing is for our own copies holding the same memory as
//! another one. So a landing here keeps the bytes the card changed, page by
//! page, and makes the page no-access; the first touch, by the title or by
//! our own code, faults, and the page gets its bytes then ([`on_fault`]).
//! Our code that reads or writes title memory through the kernel (which
//! fails on such a page instead of faulting), the guards changing a block's
//! protection, and the kernel's writes the runtime is told of first take the
//! bytes in before ([`settle`]); memory freed or mapped anew drops them
//! ([`drop_range`]).
//!
//! Which pages: those a landing puts through the title's own address
//! (`crate::land`'s `piece`, not through a view of ours), that no other
//! address shows, outside the guards' blocks and not the first page of a
//! 64 KiB block (the guards take that page's protection for the whole
//! block). Every other page is landed as before, as is every page once
//! [`MOST`] pages wait.
//!
//! What it assumes: nothing reads such a page except by an access that can
//! fault, or through a call that settles first. The card does not read title
//! memory in place there (copies placed over title memory are not landed).
//! A thread touching the page in the moment between its protection given
//! back and its bytes put in reads the bytes from before the landing.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, VirtualProtect,
    VirtualQuery,
};

const PAGE: usize = 4096;
/// Pages waiting at most; past it a landing lands as before.
const MOST: usize = 32 << 10;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LAND_ON_FAULT").is_some_and(|v| v == "1"))
}

/// A page's bytes waiting: the protection it had, which bytes the card
/// changed (a bit each) and their values.
struct Waiting {
    old: u32,
    mask: [u64; PAGE / 64],
    bytes: Box<[u8; PAGE]>,
}

impl Waiting {
    /// Puts the waiting bytes into the page at `at`, which can be written.
    ///
    /// # Safety
    /// `at` is the page's address, writable now.
    unsafe fn put(&self, at: usize) {
        for (w, &bits) in self.mask.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let b = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let i = w * 64 + b;
                // SAFETY: inside the page, writable (the caller's).
                unsafe { ((at + i) as *mut u8).write_volatile(self.bytes[i]) };
            }
        }
    }
}

/// Pages waiting, by number, in shards by their 64 KiB block (a landing's
/// piece lies in one block: one lock for it). Never held while title memory
/// is touched by anything that could fault into [`on_fault`] but the puts
/// made here.
static SHARDS: [Mutex<BTreeMap<usize, Waiting>>; SHARD_COUNT] = [const { Mutex::new(BTreeMap::new()) }; SHARD_COUNT];
const SHARD_COUNT: usize = 64;
/// Pages to a block.
const PER_BLOCK: usize = super::BLOCK / PAGE;
/// How many wait (to pass by quickly when none do).
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// The shard of page `page`.
fn shard(page: usize) -> std::sync::MutexGuard<'static, BTreeMap<usize, Waiting>> {
    SHARDS[(page / PER_BLOCK) % SHARD_COUNT].lock().unwrap_or_else(|e| e.into_inner())
}

/// Since the last frame-rate line.
mod n {
    /// Pages made to wait, and pieces of pages added to ones waiting.
    pub(super) const KEPT: usize = 0;
    pub(super) const ADDED: usize = 1;
    /// Bytes kept.
    pub(super) const BYTES: usize = 2;
    /// Put in at a fault: by other code, by ours.
    pub(super) const FAULT: usize = 3;
    pub(super) const FAULT_OURS: usize = 4;
    /// Put in before a read or write of ours or the kernel's, or the guards.
    pub(super) const SETTLED: usize = 5;
    /// Dropped: the memory freed or mapped anew.
    pub(super) const DROPPED: usize = 6;
    /// Not kept: the protection could not be changed, or too many wait.
    pub(super) const REFUSED: usize = 7;
    pub(super) const FULL: usize = 8;
    /// Lost: the page's protection changed by something else first.
    pub(super) const LOST: usize = 9;
    pub(super) const COUNT: usize = 10;
}

static COUNTS: [AtomicU64; n::COUNT] = [const { AtomicU64::new(0) }; n::COUNT];

fn count(which: usize, by: u64) {
    COUNTS[which].fetch_add(by, Ordering::Relaxed);
}

/// The protection of the page at `at`, if committed.
fn protection(at: usize) -> Option<u32> {
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let got = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    (got != 0 && info.State == MEM_COMMIT).then_some(info.Protect)
}

/// Whether the page `page` may wait: see the file.
pub(crate) fn may_wait(page: usize) -> bool {
    on() && !page.is_multiple_of(super::BLOCK / PAGE) && !crate::watch::guarded(page * PAGE, page * PAGE + PAGE)
}

/// A landing's piece of one 64 KiB block: its `parts` (title address, the
/// card's bytes, the copy's CPU side, bytes; each in one page) in pages that
/// may wait. Their bytes wait instead of going in: those that differ from
/// the CPU side are kept and put into it, and pages not yet waiting are made
/// no-access, runs of them at a time. Returns a bit for each page of the
/// block that waits now (the rest are landed as before).
///
/// # Safety
/// Each part's two pointers are its bytes of ours that nothing else writes
/// (the card's are done being written).
pub(crate) unsafe fn keep_piece(parts: &[(usize, *const u8, *mut u8, usize)]) -> u32 {
    let Some(&(first, ..)) = parts.first() else {
        return 0;
    };
    let base = first / super::BLOCK * PER_BLOCK;
    let mut w = shard(base);
    let mut waits = 0u32;
    let mut new: Vec<usize> = Vec::with_capacity(PER_BLOCK);
    for &(at, ..) in parts {
        let page = at / PAGE;
        if w.contains_key(&page) {
            waits |= 1 << (page - base);
        } else if new.last() != Some(&page) {
            new.push(page);
        }
    }
    new.dedup();
    if COUNT.load(Ordering::Relaxed) + new.len() > MOST {
        count(n::FULL, new.len() as u64);
        new.clear();
    }
    // Runs of new pages next to each other, one protection call a run.
    let mut i = 0;
    while i < new.len() {
        let mut end = i + 1;
        while end < new.len() && new[end] == new[end - 1] + 1 {
            end += 1;
        }
        let at = new[i] * PAGE;
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let got = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        let old = info.Protect;
        if got == 0 || info.State != MEM_COMMIT || old == PAGE_NOACCESS || old & PAGE_GUARD != 0 {
            count(n::REFUSED, (end - i) as u64);
            i = end;
            continue;
        }
        // (As far as the pages have one protection.)
        let same = (info.BaseAddress as usize + info.RegionSize - at) / PAGE;
        let end = end.min(i + same.max(1));
        let mut was = 0;
        // SAFETY: committed pages of title memory with one protection; given
        // back at the first touch or before anything that cannot fault reads
        // them. Under the shard's lock: a fault on them waits for it.
        if unsafe { VirtualProtect(at as *const _, (end - i) * PAGE, PAGE_NOACCESS, &mut was) } == 0 {
            count(n::REFUSED, (end - i) as u64);
            i = end;
            continue;
        }
        for &page in &new[i..end] {
            w.insert(page, Waiting { old, mask: [0; PAGE / 64], bytes: Box::new([0; PAGE]) });
            waits |= 1 << (page - base);
        }
        COUNT.fetch_add(end - i, Ordering::Relaxed);
        count(n::KEPT, (end - i) as u64);
        i = end;
    }
    let mut kept = 0u64;
    let mut added = 0u64;
    for &(at, now, held, len) in parts {
        let page = at / PAGE;
        if waits & (1 << (page - base)) == 0 {
            continue;
        }
        let entry = w.get_mut(&page).expect("waiting above");
        // SAFETY: the caller's.
        kept += unsafe { entry.take(at % PAGE, now, held, len) };
        added += 1;
    }
    count(n::ADDED, added);
    count(n::BYTES, kept);
    waits
}

impl Waiting {
    /// Bytes `now` from `from` in the page that differ from `held` are kept
    /// and put into `held`; how many. Eight at a time.
    ///
    /// # Safety
    /// [`keep_piece`]'s, for `len` bytes, inside the page.
    unsafe fn take(&mut self, from: usize, now: *const u8, held: *mut u8, len: usize) -> u64 {
        let mut kept = 0;
        let mut i = 0;
        let byte = |this: &mut Self, i: usize| -> u64 {
            // SAFETY: inside both.
            let (b, h) = unsafe { (now.add(i).read(), held.add(i)) };
            // SAFETY: as above.
            if b == unsafe { h.read() } {
                return 0;
            }
            // SAFETY: as above.
            unsafe { h.write(b) };
            let j = from + i;
            this.mask[j / 64] |= 1 << (j % 64);
            this.bytes[j] = b;
            1
        };
        while i < len && !(from + i).is_multiple_of(8) {
            kept += byte(self, i);
            i += 1;
        }
        while i + 8 <= len {
            // SAFETY: inside both.
            let (a, h) = unsafe { (now.add(i).cast::<u64>().read_unaligned(), held.add(i).cast::<u64>().read_unaligned()) };
            let x = a ^ h;
            if x != 0 {
                // SAFETY: as above.
                unsafe { held.add(i).cast::<u64>().write_unaligned(a) };
                let j = from + i;
                for k in 0..8 {
                    if (x >> (8 * k)) & 0xff != 0 {
                        self.mask[(j + k) / 64] |= 1 << ((j + k) % 64);
                        self.bytes[j + k] = (a >> (8 * k)) as u8;
                        kept += 1;
                    }
                }
            }
            i += 8;
        }
        while i < len {
            kept += byte(self, i);
            i += 1;
        }
        kept
    }
}

/// Puts page `page`'s waiting bytes in, its protection back; whether it
/// waited. Under its shard's lock.
fn put_in(w: &mut BTreeMap<usize, Waiting>, page: usize) -> bool {
    let Some(entry) = w.remove(&page) else {
        return false;
    };
    COUNT.fetch_sub(1, Ordering::Relaxed);
    note_recent(page);
    let at = page * PAGE;
    if protection(at) != Some(PAGE_NOACCESS) {
        // Something else changed it: the bytes are no longer ours to put.
        count(n::LOST, 1);
        return true;
    }
    // Writable for the put, then what it had.
    let writable = match entry.old {
        PAGE_READONLY => windows_sys::Win32::System::Memory::PAGE_READWRITE,
        PAGE_EXECUTE_READ => windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE,
        p => p,
    };
    let mut was = 0;
    // SAFETY: the page made no-access here, given what it had.
    if unsafe { VirtualProtect(at as *const _, PAGE, writable, &mut was) } == 0 {
        count(n::LOST, 1);
        return true;
    }
    // SAFETY: writable now.
    unsafe { entry.put(at) };
    if writable != entry.old {
        // SAFETY: as above.
        unsafe { VirtualProtect(at as *const _, PAGE, entry.old, &mut was) };
    }
    true
}

/// The pages waiting in `[at, at + len)`, shard by shard: `f` with each
/// shard's lock and its pages there.
fn each_waiting(at: usize, len: usize, mut f: impl FnMut(&mut BTreeMap<usize, Waiting>, Vec<usize>)) {
    let (lo, hi) = (at / PAGE, (at + len).div_ceil(PAGE));
    let (first, last) = (lo / PER_BLOCK, hi.div_ceil(PER_BLOCK));
    let mut one = |s: usize| {
        let mut w = SHARDS[s].lock().unwrap_or_else(|e| e.into_inner());
        let pages: Vec<usize> = w.range(lo..hi).map(|(&p, _)| p).collect();
        if !pages.is_empty() {
            f(&mut w, pages);
        }
    };
    if last - first < SHARD_COUNT {
        (first..last).for_each(|block| one(block % SHARD_COUNT));
    } else {
        (0..SHARD_COUNT).for_each(one);
    }
}

/// Before `[at, at + len)` is read or written by something that cannot fault
/// into [`on_fault`] (the kernel, our reads through it, the guards' change of
/// protection): the waiting bytes there go in.
pub(crate) fn settle(at: usize, len: usize) {
    if COUNT.load(Ordering::Relaxed) == 0 || len == 0 {
        return;
    }
    each_waiting(at, len, |w, pages| {
        for page in pages {
            if put_in(w, page) {
                count(n::SETTLED, 1);
            }
        }
    });
}

/// `[at, at + len)` is freed or mapped anew: what waits there is dropped.
pub(crate) fn drop_range(at: usize, len: usize) {
    if COUNT.load(Ordering::Relaxed) == 0 || len == 0 {
        return;
    }
    each_waiting(at, len, |w, pages| {
        for page in pages {
            w.remove(&page);
            COUNT.fetch_sub(1, Ordering::Relaxed);
            count(n::DROPPED, 1);
        }
    });
}

/// Where our own code lies: from, to.
fn ours() -> (usize, usize) {
    static OURS: OnceLock<(usize, usize)> = OnceLock::new();
    *OURS.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
        };
        const FLAGS: u32 = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        let mut module = std::ptr::null_mut();
        // SAFETY: an address of ours, and room for the answer.
        if unsafe { GetModuleHandleExW(FLAGS, ours as *const u16, &mut module) } == 0 {
            return (0, 0);
        }
        let base = module as usize;
        // SAFETY: a loaded image's headers: e_lfanew at 0x3c, and in the
        // optional header (24 bytes after the signature) SizeOfImage at 56.
        let size = unsafe {
            let nt = base + std::ptr::read_unaligned((base + 0x3c) as *const u32) as usize;
            std::ptr::read_unaligned((nt + 24 + 56) as *const u32) as usize
        };
        (base, base + size)
    })
}

/// The fault handler, put first, once (from the first [`keep_piece`]'s landing).
pub(crate) fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        ours();
        // SAFETY: the handler only acts on the pages waiting here.
        unsafe { AddVectoredExceptionHandler(1, Some(on_fault)) };
    });
}

unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system passes the exception being dispatched.
    let r = unsafe { &*(*info).ExceptionRecord };
    if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 || COUNT.load(Ordering::Relaxed) == 0 {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let at = r.ExceptionInformation[1];
    let mut w = shard(at / PAGE);
    if !put_in(&mut w, at / PAGE) {
        drop(w);
        // Another thread put it in first: go on if it can be read now (a
        // write to a page that cannot be written is the guards').
        let write = r.ExceptionInformation[0] == 1;
        let p = protection(at);
        let readable = p.is_some_and(|p| p != PAGE_NOACCESS && p & PAGE_GUARD == 0);
        let writable = p.is_some_and(|p| p & 0xcc != 0);
        let was_ours = readable && (!write || writable) && was_waiting_once(at / PAGE);
        return if was_ours { EXCEPTION_CONTINUE_EXECUTION } else { EXCEPTION_CONTINUE_SEARCH };
    }
    drop(w);
    let (from, to) = ours();
    count(if (from..to).contains(&(r.ExceptionAddress as usize)) { n::FAULT_OURS } else { n::FAULT }, 1);
    EXCEPTION_CONTINUE_EXECUTION
}

/// Whether page `page` ever waited (so a fault on it, now open, was a race
/// with another thread putting it in, not something for other handlers).
/// Kept loosely: a page that waited once in the last pages seen.
fn was_waiting_once(page: usize) -> bool {
    // A small ring of pages put in lately: enough for a race of a few threads.
    let ring = recent();
    ring.iter().any(|p| p.load(Ordering::Relaxed) == page)
}

fn recent() -> &'static [AtomicUsize; 64] {
    static RING: [AtomicUsize; 64] = [const { AtomicUsize::new(usize::MAX) }; 64];
    &RING
}

/// Notes page `page` put in, for [`was_waiting_once`].
fn note_recent(page: usize) {
    static AT: AtomicUsize = AtomicUsize::new(0);
    let i = AT.fetch_add(1, Ordering::Relaxed) % 64;
    recent()[i].store(page, Ordering::Relaxed);
}

/// For the frame-rate line.
pub(super) fn log(frames: f64) {
    if !on() {
        return;
    }
    let c: Vec<f64> = COUNTS.iter().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    tracing::info!(
        "landing on demand per frame (VICTORY_LAND_ON_FAULT=1): {:.0} pages made to wait (+{:.0} pieces added to waiting ones, {:.2} MB of new bytes); \
         put in at a fault {:.1} (by our code {:.1}), before a read or write that cannot fault {:.1}; dropped {:.1}; landed as before: {:.1} refused, {:.1} full; \
         lost {:.1}; waiting now {}",
        c[n::KEPT],
        c[n::ADDED],
        c[n::BYTES] / 1e6,
        c[n::FAULT] + c[n::FAULT_OURS],
        c[n::FAULT_OURS],
        c[n::SETTLED],
        c[n::DROPPED],
        c[n::REFUSED],
        c[n::FULL],
        c[n::LOST],
        COUNT.load(Ordering::Relaxed),
    );
}
