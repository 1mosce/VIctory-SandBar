//! One switch for the memory model (`VICTORY_MEMORY_MODEL`; `classic`, the
//! default, is the copies and their watching as always).
//!
//! `optimistic` trusts what was measured of the title's use of its memory
//! (RTX 3080, Series S profile, 2026-12-01): it writes what a submission
//! reads before it submits it and reads the card's results only after their
//! fence (of what submissions read, ~98% is not written between the send and
//! the title being told, the rest rings and streaming); every writer of the
//! GPU arena is told (DirectStorage, file reads, remaps, Bink frames, our
//! own copies, the title's stores through the arena's other views); and the
//! title reads back hardly any of what the card wrote (one landed page in
//! ~490 a frame). So each region of title memory gets the cheapest way that
//! holds for it, instead of every region being copied, watched and compared:
//!
//! | region | way |
//! |---|---|
//! | the write-combined part of the 185 MiB reservation | in the card's memory, the title's bytes in place (`VICTORY_CARD_POOLS`) |
//! | constant buffers there | copied by the card into a ring of ours (`VICTORY_CARD_FILLS`) |
//! | the 16 GiB arena | not watched, refreshed as its writers tell (`VICTORY_ARENA_UPLOAD`) |
//! | cached GPU memory the title reads back | the card writes it in place (`VICTORY_LAND_IN_PLACE=2`) |
//! | the rest | as always |
//!
//! It only gives those switches their defaults: one set by hand wins (a part
//! of the model can be turned off for an A/B: `VICTORY_ARENA_UPLOAD=0`).
//! Left out until they hold up: the arena's mirror, the card's diff of
//! landings and the capture (no gain measured), the title's 1277 MiB pool in
//! the card's memory (the title reads it: its streaming thread ran 6x longer).

/// The defaults `optimistic` gives, in order.
const OPTIMISTIC: [(&str, &str, &str); 4] = [
    ("VICTORY_CARD_POOLS", "185:38:47", "the write-combined part of the 185 MiB reservation in the card's memory, in place"),
    ("VICTORY_CARD_FILLS", "1", "constant buffers in the card's memory copied by the card"),
    ("VICTORY_ARENA_UPLOAD", "1", "the arena refreshed as its writers tell, not watched"),
    ("VICTORY_LAND_IN_PLACE", "2", "cached GPU memory the title reads back written by the card in place"),
];

/// Applies `VICTORY_MEMORY_MODEL` to the environment. Called first thing in
/// `main`, before any switch is read and before any thread is started.
pub fn apply() {
    let model = std::env::var("VICTORY_MEMORY_MODEL").unwrap_or_default();
    if model.trim() != "optimistic" {
        return;
    }
    let (mut set, mut kept) = (Vec::new(), Vec::new());
    for (name, value, _) in OPTIMISTIC {
        if std::env::var_os(name).is_some() {
            kept.push(name);
            continue;
        }
        // SAFETY: called before any other thread exists (the start of `main`),
        // so nothing reads the environment meanwhile.
        unsafe { std::env::set_var(name, value) };
        set.push(name);
    }
    SAID.get_or_init(|| (set.join(" "), kept.join(" ")));
}

/// What [`apply`] did, for [`say`] once the log is open.
static SAID: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

/// Logs the memory model and each region's way (once the log is open).
pub fn say() {
    let Some((set, kept)) = SAID.get() else { return };
    let ways: Vec<String> = OPTIMISTIC
        .iter()
        .map(|(name, _, what)| {
            let value = std::env::var(name).unwrap_or_default();
            format!("{what} ({name}={value})")
        })
        .collect();
    tracing::info!(
        set = %set,
        kept = %kept,
        "memory model optimistic (VICTORY_MEMORY_MODEL): {}; the rest as always",
        ways.join("; ")
    );
}
