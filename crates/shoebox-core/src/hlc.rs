//! Hybrid logical clock used to stamp every synced write.
//!
//! Layout of the i64: `wall_millis << 16 | counter`. It is monotonic per process
//! even if the wall clock goes backwards, and orders writes across devices well
//! enough for last-writer-wins merging (M5).

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[derive(Debug, Default)]
pub struct Hlc {
    last: AtomicI64,
}

impl Hlc {
    pub fn new(seed: i64) -> Self {
        Self { last: AtomicI64::new(seed) }
    }

    pub fn tick(&self) -> i64 {
        let wall = now_millis() << 16;
        let mut prev = self.last.load(Ordering::Relaxed);
        loop {
            let next = if wall > prev { wall } else { prev + 1 };
            match self.last.compare_exchange_weak(prev, next, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return next,
                Err(p) => prev = p,
            }
        }
    }

    /// Fold in a clock observed from another device so later local writes win.
    pub fn observe(&self, remote: i64) {
        self.last.fetch_max(remote, Ordering::AcqRel);
    }

    pub fn millis(hlc: i64) -> i64 {
        hlc >> 16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic() {
        let c = Hlc::new(0);
        let mut last = 0;
        for _ in 0..10_000 {
            let t = c.tick();
            assert!(t > last);
            last = t;
        }
    }

    #[test]
    fn observe_future() {
        let c = Hlc::new(0);
        let future = (now_millis() + 60_000) << 16;
        c.observe(future);
        assert!(c.tick() > future);
    }
}
