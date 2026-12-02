//! `VICTORY_SPIN=<-1 to 1>` (off by default): the right stick held at that
//! much to the right (negative: left) from `VICTORY_SPIN_AFTER` seconds (10)
//! after the first frame of 500 draws or more, so the camera turns round and
//! round: a bench of the textures and buffers coming into view (their loads,
//! detiling and uploads), with no one at the pad (`victory_hle`'s game input
//! merges it with the other pads).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

fn spin() -> Option<(f32, f64)> {
    static SPIN: OnceLock<Option<(f32, f64)>> = OnceLock::new();
    *SPIN.get_or_init(|| parse(std::env::var("VICTORY_SPIN").ok().as_deref(), std::env::var("VICTORY_SPIN_AFTER").ok().as_deref()))
}

/// The stick's X and the seconds to wait, from the two switches' values.
fn parse(x: Option<&str>, after: Option<&str>) -> Option<(f32, f64)> {
    let x = x?.trim().parse::<f32>().ok()?.clamp(-1.0, 1.0);
    let after = after.and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(10.0);
    (x != 0.0).then_some((x, after))
}

/// When the world started (a frame of 500 draws or more), with [`spin`] on.
static WORLD_AT: OnceLock<Instant> = OnceLock::new();

/// At the present of a frame: the draws run on the host so far.
pub(crate) fn frame_drew(drawn: u64) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let before = LAST.swap(drawn, Relaxed);
    if spin().is_some() && drawn.saturating_sub(before) >= 500 && WORLD_AT.set(Instant::now()).is_ok() {
        tracing::info!("VICTORY_SPIN: the world started; the right stick is held from {:.0} s on", spin().map_or(0.0, |s| s.1));
    }
}

/// The right stick's X that [`spin`] holds now: 0 when off or not yet.
pub fn spin_stick() -> f32 {
    match (spin(), WORLD_AT.get()) {
        (Some((x, after)), Some(at)) if at.elapsed().as_secs_f64() >= after => x,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spin_switch_is_read() {
        assert_eq!(parse(None, None), None);
        assert_eq!(parse(Some("0"), None), None);
        assert_eq!(parse(Some("x"), None), None);
        assert_eq!(parse(Some("1"), None), Some((1.0, 10.0)));
        assert_eq!(parse(Some("-0.5"), Some("30")), Some((-0.5, 30.0)));
        assert_eq!(parse(Some("3"), Some("y")), Some((1.0, 10.0)));
    }
}
