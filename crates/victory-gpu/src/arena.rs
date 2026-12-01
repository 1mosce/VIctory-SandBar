//! The title's big GPU arena uploaded on write (`VICTORY_ARENA_UPLOAD=1`,
//! off by default; an experiment): the copies over it take only what a
//! writer we know of told us it wrote, and nothing there is guarded,
//! write-watched or compared to find out.
//!
//! Why, measured with the copy counter (`crate::copycount`,
//! `VICTORY_CARD_COPIES=1`, RTX 3080, 2026-12-01): the title reserves one
//! 16 GiB placeholder (at 0x500000000 in those runs; `XMemVirtualAlloc`
//! kind 0x20402000, the 2 MiB and 64 KiB page bits and `MEM_RESERVE`) and
//! maps physical pages into it; the card reads ~3.4 GB of it. Refreshes
//! copied 14-19 MB a frame from it, because guard blocks are 64 KiB, of
//! which only 3-4.5 MB had changed. And it took no guard fault at all: no
//! CPU writes there, not the title's, not the C runtime's, not ours. What
//! changes it is DirectStorage (~0.3 MB a frame, told by
//! `crate::watch::stream_written` and its siblings) and the title mapping
//! other pages there (1.6-3 MB a frame, `crate::watch::title_memory_remapped`).
//! Those tell us the bytes, so the guards add only the 64 KiB rounding.
//!
//! How: the reservation is taken out of the guards and the kernel's write
//! watch ([`crate::watch::own`]: the journal alone answers for it), and
//! every writer we know of notes exactly its bytes in the journal
//! ([`wrote`], 4 KiB parts), so the next refresh copies those and no more
//! (the existing copy-on-refresh path: no new upload ring). A page of the
//! arena that is also shown at another address, guarded there, is noted
//! written while that view is open (`crate::watch`'s `ARENA_DUE`).
//!
//! `VICTORY_ARENA_UPLOAD_CHECK=1` (with the above; off by default) looks
//! for a writer that tells nothing: every 5 s a line says how many bytes of
//! a sample of the arena's copies differ from title memory although nothing
//! noted them ([`check`]).
#![cfg(windows)]

pub(crate) mod mirror;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Title memory is noted in 64 KiB blocks (`crate::watch::PAGE`).
const BLOCK: usize = crate::watch::PAGE;
/// The smallest reservation taken for the arena: the title's is 16 GiB, and
/// nothing else it reserves comes near 4.
const SMALLEST: usize = 4 << 30;

/// The arena, `[AT, END)`; `AT` is 0 until one is taken (and always with
/// the switch off).
static AT: AtomicUsize = AtomicUsize::new(0);
static END: AtomicUsize = AtomicUsize::new(0);

/// Bytes noted written in the arena since the last check line.
static NOTED: AtomicU64 = AtomicU64::new(0);

/// Whether the arena is uploaded on write (`VICTORY_ARENA_UPLOAD=1`, or
/// the check below, or the mirror, which is driven by the same notices).
/// Read once: the arena is taken from the guards when it is reserved, for
/// the rest of the run.
pub(crate) fn upload_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        ["VICTORY_ARENA_UPLOAD", "VICTORY_ARENA_UPLOAD_CHECK", "VICTORY_ARENA_MIRROR"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|v| v == "1"))
    })
}

/// Whether a sample of the arena's copies is compared with title memory
/// (`VICTORY_ARENA_UPLOAD_CHECK=1`, off by default).
pub(crate) fn check_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ARENA_UPLOAD_CHECK").is_some_and(|v| v == "1"))
}

/// The title reserved `[at, at + len)` as a placeholder (`xmem`'s
/// `XMemVirtualAlloc`): if it is the arena, it is uploaded on write from
/// here on.
pub fn arena_reserved(at: usize, len: usize, protect: u32) {
    if !upload_on() || len < SMALLEST || at == 0 {
        return;
    }
    // Only GPU memory: the title's arena asks with protection 0x801 (a GPU
    // bit set). The first big placeholder of a run (0x100000000, 16 GiB) is
    // not it (run arena-upload, 2026-12-01: taken for it, the run fell to
    // 7 fps and the arena stayed guarded).
    if protect & 0xf800 == 0 {
        tracing::info!(
            at = format_args!("{at:#x}"),
            bytes = format_args!("{len:#x}"),
            protect = format_args!("{protect:#x}"),
            "arena upload-on-write: a big placeholder without GPU protection, left to the guards"
        );
        return;
    }
    if AT.load(Ordering::Acquire) != 0 {
        tracing::info!(
            at = format_args!("{at:#x}"),
            bytes = format_args!("{len:#x}"),
            "arena upload-on-write: another big placeholder, left to the guards (only the first is the arena)"
        );
        return;
    }
    if !crate::watch::own(at, len) {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            bytes = format_args!("{len:#x}"),
            "arena upload-on-write: the arena could not be taken from the guards (VICTORY_MEMORY_OWNED=0, or not 64 KiB aligned); left to them"
        );
        return;
    }
    if check_on() {
        // (Only the first arena: `AT` is taken once.)
        let _ = LAST.set(Last {
            at,
            began: std::time::Instant::now(),
            blocks: (0..len / BLOCK).map(|_| AtomicU64::new(0)).collect(),
        });
    }
    END.store(at + len, Ordering::Release);
    AT.store(at, Ordering::Release);
    tracing::info!(
        at = format_args!("{at:#x}"),
        end = format_args!("{:#x}", at + len),
        check = check_on(),
        "arena upload-on-write: the arena is neither guarded nor write-watched; the copies over it take what its writers tell (VICTORY_ARENA_UPLOAD=1)"
    );
}

/// The title freed or decommitted `[at, at + len)` (no length: the whole
/// allocation at `at`): the arena, if it was that, goes back to the guards.
pub(crate) fn freed(at: usize, len: usize) {
    let lo = AT.load(Ordering::Acquire);
    if lo == 0 || at != lo || (len != 0 && len != END.load(Ordering::Acquire) - lo) {
        return;
    }
    AT.store(0, Ordering::Release);
    crate::watch::disown(lo);
    tracing::info!(at = format_args!("{lo:#x}"), "arena upload-on-write: the arena was freed");
}

/// For tests: `[at, at + len)` is the arena, taken from the guards as
/// [`arena_reserved`] takes it (with no switch, and of any size); `0` lets
/// it go again.
#[cfg(test)]
pub(crate) fn take_for_test(at: usize, len: usize) {
    if at == 0 {
        if let Some((lo, _)) = range() {
            AT.store(0, Ordering::Release);
            crate::watch::disown(lo);
        }
        return;
    }
    assert!(crate::watch::own(at, len));
    END.store(at + len, Ordering::Release);
    AT.store(at, Ordering::Release);
}

/// The part of `[at, at + len)` in the arena, as `(at, len)`.
pub(crate) fn part(at: usize, len: usize) -> Option<(usize, usize)> {
    let lo = AT.load(Ordering::Acquire);
    if lo == 0 || len == 0 {
        return None;
    }
    let hi = END.load(Ordering::Acquire);
    let (from, to) = (at.max(lo), at.saturating_add(len).min(hi));
    (from < to).then(|| (from, to - from))
}

/// Whether 64 KiB block `block` lies in the arena.
#[inline]
pub(crate) fn holds_block(block: usize) -> bool {
    let lo = AT.load(Ordering::Relaxed);
    lo != 0 && (lo / BLOCK..END.load(Ordering::Relaxed) / BLOCK).contains(&block)
}

/// The arena, `(at, end)`, if one is taken.
pub(crate) fn range() -> Option<(usize, usize)> {
    let lo = AT.load(Ordering::Acquire);
    (lo != 0).then(|| (lo, END.load(Ordering::Acquire)))
}

/// A writer we know of wrote `[at, at + len)`: what of it is in the arena
/// is noted in the journal, so the next refresh of a copy over it takes it.
/// Told after the bytes are in where the writer can; a note before them is
/// taken by a refresh that may come before them, and the bytes are then
/// missed until the next note (as with [`Noting`]).
#[track_caller]
pub(crate) fn wrote(at: usize, len: usize) {
    wrote_by(at, len, std::panic::Location::caller());
}

/// [`wrote`], told by the code at `by` (for the check's notes, [`Last`]).
fn wrote_by(at: usize, len: usize, by: &'static std::panic::Location<'static>) {
    // The mirror's bytes to send, first: a texture that sees the count
    // raised below then finds them among the ones its submission sends
    // (`mirror`'s notes).
    mirror::wrote(at, len);
    // (Every channel comes through here: the card's memory's notices too.)
    crate::cardpool::card_written(at as u64, len as u64);
    let Some((at, len)) = part(at, len) else {
        return;
    };
    NOTED.fetch_add(len as u64, Ordering::Relaxed);
    if check_on() {
        last_noted(at, len, by);
    }
    crate::watch::owner_wrote(at, len);
}

/// Notes `[at, at + len)` ([`wrote`]) when dropped: for a writer told of
/// before it writes, so that the note also comes after the bytes.
pub(crate) struct Noting(usize, usize, &'static std::panic::Location<'static>);

impl Noting {
    #[track_caller]
    pub(crate) fn new(at: usize, len: usize) -> Noting {
        Noting(at, len, std::panic::Location::caller())
    }
}

impl Drop for Noting {
    fn drop(&mut self) {
        wrote_by(self.0, self.1, self.2);
    }
}

/// `VICTORY_ARENA_UPLOAD_CHECK=1`: who last noted each 64 KiB block of the
/// arena and when, for the check's line about the pieces that differ with
/// nothing noted ([`check`]). A word a block: the writer's number in
/// [`WHO`] plus one, above the milliseconds since the arena was taken.
struct Last {
    at: usize,
    began: std::time::Instant,
    blocks: Box<[AtomicU64]>,
}

static LAST: std::sync::OnceLock<Last> = std::sync::OnceLock::new();

/// The writers that noted blocks of the arena (by the code that told
/// [`wrote`]); the last place takes every one past it.
const WHOS: usize = 32;
static WHO: [std::sync::atomic::AtomicPtr<std::panic::Location<'static>>; WHOS] =
    [const { std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()) }; WHOS];

/// `by`'s number in [`WHO`].
fn who(by: &'static std::panic::Location<'static>) -> usize {
    let p = std::ptr::from_ref(by).cast_mut();
    for (i, slot) in WHO.iter().enumerate().take(WHOS - 1) {
        let had = slot.load(Ordering::Acquire);
        if had == p {
            return i;
        }
        if had.is_null() {
            match slot.compare_exchange(std::ptr::null_mut(), p, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return i,
                Err(now) if now == p => return i,
                Err(_) => continue,
            }
        }
    }
    WHOS - 1
}

/// The name of writer `i` of [`WHO`]: its file (without the folders) and line.
fn who_name(i: usize) -> String {
    let p = WHO.get(i).map_or(std::ptr::null_mut(), |slot| slot.load(Ordering::Acquire));
    if p.is_null() {
        return "others".into();
    }
    // SAFETY: only `&'static Location`s are stored.
    let by = unsafe { &*p };
    let file = by.file().rsplit(['/', '\\']).next().unwrap_or(by.file());
    format!("{file}:{}", by.line())
}

/// [`Last`] of `[at, at + len)` (in the arena) is `by`, now.
fn last_noted(at: usize, len: usize, by: &'static std::panic::Location<'static>) {
    let Some(last) = LAST.get() else {
        return;
    };
    let word = ((who(by) as u64 + 1) << 48) | (last.began.elapsed().as_millis() as u64 & ((1 << 48) - 1));
    let (first, end) = ((at - last.at) / BLOCK, (at + len - last.at).div_ceil(BLOCK));
    for slot in last.blocks.get(first..end.min(last.blocks.len())).into_iter().flatten() {
        slot.store(word, Ordering::Relaxed);
    }
}

/// Of [`Last`]: the writer's number in [`WHO`] and how many milliseconds ago
/// it noted block `block` (an address's block number), if any did.
fn last_of(block: usize) -> Option<(usize, u64)> {
    let last = LAST.get()?;
    let word = last.blocks.get(block.checked_sub(last.at / BLOCK)?)?.load(Ordering::Relaxed);
    if word == 0 {
        return None;
    }
    let ms = last.began.elapsed().as_millis() as u64;
    Some(((word >> 48) as usize - 1, ms.saturating_sub(word & ((1 << 48) - 1))))
}

/// How long a check window is.
const EVERY: std::time::Duration = std::time::Duration::from_secs(5);
/// Bytes one refresh compares at most: a sample, not the whole of the arena.
const SAMPLE: usize = 1 << 20;
/// A comparison is made of 4 KiB at a time.
const PIECE: usize = 4096;

/// The check's tallies of one window.
struct Window {
    began: Option<std::time::Instant>,
    /// Refreshes looked at, bytes compared, bytes differing, 4 KiB pieces
    /// differing, and of those, pieces that differed in the window before
    /// too.
    refreshes: u64,
    compared: u64,
    differing: u64,
    pieces: u64,
    again: u64,
    /// A few of the pieces, for the line, as [`whose`] says them.
    examples: Vec<String>,
    /// The pieces found differing in this window and the one before
    /// (at most `KEPT` of each).
    now: std::collections::BTreeSet<usize>,
    before: std::collections::BTreeSet<usize>,
    /// Of the differing pieces looked at ([`whose`]), counted by [`Kind`].
    kinds: [u64; KINDS],
    /// Of those, by the writer that last noted their block ([`WHO`]).
    by: [u64; WHOS],
}

const KEPT: usize = 4096;

/// What the check finds of a differing piece's page ([`whose`]), counted.
#[derive(Clone, Copy)]
enum Kind {
    /// Pieces looked at.
    Looked,
    /// Not a view the runtime told of (`crate::inplace::pages_of` empty).
    NoView,
    /// Shown at the arena's address alone.
    Alone,
    /// Shown elsewhere too, all of it in the arena.
    ArenaOnly,
    /// Shown outside the arena too, at a view guarded there.
    OutsideGuarded,
    /// Shown outside the arena too, at a view nothing guards: the title's
    /// writes there go unseen.
    OutsideOpen,
    /// Shown in more than `MANY_VIEWS` views.
    Many,
    /// Shaders' writes landed in its 4 KiB in the last frames.
    Landed,
    /// Its block is held open (`crate::watch`'s `ARENA_DUE`).
    Due,
    /// No writer ever noted its block.
    NeverNoted,
    /// Title memory there is all zero; the copy's bytes all zero.
    TitleZero,
    HeldZero,
}

const KINDS: usize = Kind::HeldZero as usize + 1;
const KIND_NAMES: [&str; KINDS] = [
    "looked",
    "no_view",
    "alone",
    "arena_only",
    "outside_guarded",
    "outside_open",
    "many_views",
    "landed",
    "due",
    "never_noted",
    "title_zero",
    "held_zero",
];

/// Differing pieces looked at closely per refresh, at most.
const LOOKED: usize = 64;

/// What a differing piece's page is ([`Kind`]), for the check's line, and a
/// word for its example: its views (`v`), those outside the arena (`o`,
/// `g`uarded or `u`nguarded), and the writer that last noted its block and
/// how long ago.
fn whose(at: usize, title: &[u8], held: &[u8], kinds: &mut [u64; KINDS], by: &mut [u64; WHOS]) -> String {
    let mut count = |kind: Kind| kinds[kind as usize] += 1;
    count(Kind::Looked);
    let (lo, hi) = range().unwrap_or((0, 0));
    let block = at / BLOCK;
    let views = crate::inplace::pages_of(block * BLOCK);
    let outside: Vec<usize> = views.iter().copied().filter(|&view| !(lo..hi).contains(&view)).collect();
    let open = outside.iter().filter(|&&view| !crate::watch::guards_any(view, BLOCK)).count();
    match (views.len(), outside.len()) {
        (0, _) => count(Kind::NoView),
        (1, _) => count(Kind::Alone),
        (_, 0) => count(Kind::ArenaOnly),
        _ if open == 0 => count(Kind::OutsideGuarded),
        _ => count(Kind::OutsideOpen),
    }
    if views.len() > crate::watch::MANY_VIEWS {
        count(Kind::Many);
    }
    if crate::watch::landed_lately(at, PIECE, 4) {
        count(Kind::Landed);
    }
    if crate::watch::arena_due_blocks(block * BLOCK, (block + 1) * BLOCK) != 0 {
        count(Kind::Due);
    }
    if title.iter().all(|&b| b == 0) {
        count(Kind::TitleZero);
    }
    if held.iter().all(|&b| b == 0) {
        count(Kind::HeldZero);
    }
    let last = last_of(block);
    match last {
        Some((who, _)) => by[who] += 1,
        None => count(Kind::NeverNoted),
    }
    let last = last.map_or_else(|| "never".to_string(), |(who, ms)| format!("{}@{ms}ms", who_name(who)));
    let outside = match outside.first() {
        Some(first) => format!("o{}{}={first:#x}", outside.len(), if open == 0 { "g" } else { "u" }),
        None => "o0".into(),
    };
    format!("{at:#x}:v{}/{outside}/{last}", views.len())
}

static WINDOW: Mutex<Window> = Mutex::new(Window {
    began: None,
    refreshes: 0,
    compared: 0,
    differing: 0,
    pieces: 0,
    again: 0,
    examples: Vec::new(),
    now: std::collections::BTreeSet::new(),
    before: std::collections::BTreeSet::new(),
    kinds: [0; KINDS],
    by: [0; WHOS],
});

/// Where each refresh's sample begins, turned on at every one.
static TURN: AtomicU64 = AtomicU64::new(0);

/// `VICTORY_ARENA_UPLOAD_CHECK=1`: a refresh of the copy whose CPU side for
/// title memory at `start` is `data` took `taken` of `[from, to)` (from, to,
/// in address order); the rest it found nothing noted in, and held as it
/// was. A sample of that rest (1 MiB at most, from a place that turns) is
/// compared with title memory: a byte that differs there changed with no
/// writer telling of it, or is being written now by one that tells when it
/// is done (DirectStorage) - one that differs again five seconds later, at
/// another look, is more likely the first ([`Window::again`]).
///
/// The copy's side may differ for another reason too: where shaders wrote
/// it and what they wrote is not back in title memory yet.
pub(crate) fn check(start: usize, data: *const u8, from: usize, to: usize, taken: &[(usize, usize)]) {
    if !check_on() || part(from, to - from) != Some((from, to - from)) {
        return;
    }
    // The rest: `[from, to)` past `taken`, whole 4 KiB pieces.
    let mut rest: Vec<(usize, usize)> = Vec::new();
    let mut at = from;
    for &(a, b) in taken {
        if a > at {
            rest.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        rest.push((at, to));
    }
    let rest: Vec<(usize, usize)> = rest
        .into_iter()
        .map(|(a, b)| (a.next_multiple_of(PIECE), b / PIECE * PIECE))
        .filter(|&(a, b)| a < b)
        .collect();
    let total: usize = rest.iter().map(|&(a, b)| b - a).sum();
    let (mut compared, mut differing, mut pieces) = (0u64, 0u64, Vec::new());
    // The differing pieces looked at closely: what their pages are.
    let (mut kinds, mut by, mut said) = ([0u64; KINDS], [0u64; WHOS], Vec::new());
    if total != 0 {
        // From a place that turns, round to the start.
        let turn = TURN.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9e37_79b9_7f4a_7c15) as usize;
        let skip = turn % (total / PIECE);
        let all = || rest.iter().flat_map(|&(a, b)| (a..b).step_by(PIECE));
        let mut title = [0u8; PIECE];
        for at in all().skip(skip).chain(all().take(skip)).take(SAMPLE / PIECE) {
            if crate::host::read_into(at as *const u8, &mut title) {
                // SAFETY: `[from, to)` lies inside the copy (`copy_stale`'s
                // range), and the caller holds its copy lock: the refresh
                // that would write these bytes is this one, which leaves them.
                let held = unsafe { std::slice::from_raw_parts(data.add(at - start), PIECE) };
                let n = held.iter().zip(&title).filter(|(a, b)| a != b).count() as u64;
                compared += PIECE as u64;
                if n != 0 {
                    differing += n;
                    if pieces.len() < LOOKED {
                        said.push(whose(at, &title, held, &mut kinds, &mut by));
                    }
                    pieces.push(at);
                }
            }
        }
    }
    let mut w = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let began = *w.began.get_or_insert(now);
    w.refreshes += 1;
    w.compared += compared;
    w.differing += differing;
    w.pieces += pieces.len() as u64;
    for (k, n) in kinds.iter().enumerate() {
        w.kinds[k] += n;
    }
    for (k, n) in by.iter().enumerate() {
        w.by[k] += n;
    }
    for (i, piece) in pieces.into_iter().enumerate() {
        if w.before.contains(&piece) {
            w.again += 1;
        }
        if w.examples.len() < 6
            && let Some(said) = said.get(i)
        {
            w.examples.push(said.clone());
        }
        if w.now.len() < KEPT {
            w.now.insert(piece);
        }
    }
    if now.duration_since(began) < EVERY {
        return;
    }
    let (lo, hi) = range().unwrap_or((0, 0));
    let examples = w.examples.clone();
    let kinds_line: Vec<String> = KIND_NAMES.iter().zip(w.kinds).map(|(name, n)| format!("{name}={n}")).collect();
    let mut writers: Vec<(u64, usize)> = w.by.iter().enumerate().filter(|(_, n)| **n != 0).map(|(i, n)| (*n, i)).collect();
    writers.sort_unstable_by(|a, b| b.cmp(a));
    let writers: Vec<String> = writers.iter().take(8).map(|&(n, i)| format!("{}={n}", who_name(i))).collect();
    tracing::info!(
        pieces = %kinds_line.join(" "),
        last_noted_by = %writers.join(" "),
        "arena upload-on-write check: what the differing pieces' pages are (views: o = outside the arena, g/u = guarded/unguarded there; the writer that last noted the block; VICTORY_ARENA_UPLOAD_CHECK=1)"
    );
    tracing::info!(
        refreshes = w.refreshes,
        compared_mb = format_args!("{:.1}", w.compared as f64 / 1e6),
        differing_mb = format_args!("{:.3}", w.differing as f64 / 1e6),
        pieces_differing = w.pieces,
        differing_before_too = w.again,
        examples = %examples.join(" "),
        noted_mb = format_args!("{:.1}", NOTED.swap(0, Ordering::Relaxed) as f64 / 1e6),
        blocks_held_open = crate::watch::arena_due_blocks(lo, hi),
        seconds = format_args!("{:.1}", now.duration_since(began).as_secs_f64()),
        "arena upload-on-write check: bytes of the arena's copies that differ from title memory with nothing noted (4 KiB pieces; VICTORY_ARENA_UPLOAD_CHECK=1)"
    );
    let seen = std::mem::take(&mut w.now);
    w.before = seen;
    w.began = Some(now);
    w.refreshes = 0;
    w.compared = 0;
    w.differing = 0;
    w.pieces = 0;
    w.again = 0;
    w.examples.clear();
    w.kinds = [0; KINDS];
    w.by = [0; WHOS];
}
