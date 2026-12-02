//! `VICTORY_SPIN=<-1 to 1>` (off by default): the right stick held at that
//! much to the right (negative: left) from `VICTORY_SPIN_AFTER` seconds (10)
//! after the first frame of 500 draws or more, so the camera turns round and
//! round: a bench of the textures and buffers coming into view (their loads,
//! detiling and uploads), with no one at the pad (`victory_hle`'s game input
//! merges it with the other pads). `VICTORY_SPIN_CYCLE=<on s>,<off s>`: from
//! then on it turns for `on` seconds and holds still for `off`, again and
//! again, so one run has both (each change is logged).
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

/// `VICTORY_SPIN_CYCLE`: seconds turning, then seconds still.
fn cycle() -> Option<(f64, f64)> {
    static CYCLE: OnceLock<Option<(f64, f64)>> = OnceLock::new();
    *CYCLE.get_or_init(|| parse_cycle(std::env::var("VICTORY_SPIN_CYCLE").ok().as_deref()))
}

fn parse_cycle(v: Option<&str>) -> Option<(f64, f64)> {
    let (on, off) = v?.split_once(',')?;
    let (on, off) = (on.trim().parse::<f64>().ok()?, off.trim().parse::<f64>().ok()?);
    (on > 0.0 && off >= 0.0).then_some((on, off))
}

/// Whether it turns `t` seconds after the world started, given the wait and
/// the cycle.
fn turning(t: f64, after: f64, cycle: Option<(f64, f64)>) -> bool {
    if t < after {
        return false;
    }
    match cycle {
        Some((on, off)) => (t - after) % (on + off) < on,
        None => true,
    }
}

/// The right stick's X that [`spin`] holds now: 0 when off, not yet, or in
/// a still part of the cycle.
pub fn spin_stick() -> f32 {
    static WAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let (Some((x, after)), Some(at)) = (spin(), WORLD_AT.get()) else {
        return 0.0;
    };
    let t = at.elapsed().as_secs_f64();
    let now = turning(t, after, cycle());
    if WAS.swap(now, Relaxed) != now {
        tracing::info!(seconds_after_world = format_args!("{t:.1}"), "VICTORY_SPIN: {}", if now { "turning" } else { "still" });
    }
    if now { x } else { 0.0 }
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

    #[test]
    fn the_cycle_turns_then_holds_still() {
        assert_eq!(parse_cycle(None), None);
        assert_eq!(parse_cycle(Some("20,20")), Some((20.0, 20.0)));
        assert_eq!(parse_cycle(Some("0,5")), None);
        assert_eq!(parse_cycle(Some("20")), None);
        let c = Some((20.0, 10.0));
        assert!(!turning(5.0, 10.0, c));
        assert!(turning(10.0, 10.0, c));
        assert!(turning(29.9, 10.0, c));
        assert!(!turning(30.0, 10.0, c));
        assert!(!turning(39.9, 10.0, c));
        assert!(turning(40.0, 10.0, c));
        assert!(turning(1000.0, 10.0, None));
    }
}
