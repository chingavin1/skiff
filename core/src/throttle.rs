//! Token-bucket speed limiting for transfers (M3).
//!
//! A [`Throttle`] holds one or more [`Bucket`]s (bytes/sec). Transfers are
//! gated through `gate()` (async poll context — used by the counting I/O
//! wrappers) or `wait()` (awaitable — used by adapters with manual chunk
//! loops). Buckets can be chained so a transfer must satisfy both a per-job
//! and the app-wide global limit.
//!
//! The bucket uses a debt model: an oversized chunk is admitted immediately
//! and the deficit is paid back over time, so small rate limits with large
//! chunks pace correctly instead of deadlocking.

use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

#[derive(Debug)]
struct Bucket {
    rate: f64,
    /// Available tokens; may go negative (debt) when a chunk exceeds the
    /// current budget.
    tokens: f64,
    last: Instant,
    /// Burst ceiling: idle time never banks more than this.
    capacity: f64,
}

#[derive(Debug, Default)]
struct Wake {
    waker: Option<Waker>,
    scheduled: bool,
}

#[derive(Debug)]
pub struct Throttle {
    buckets: Vec<Arc<Mutex<Bucket>>>,
    state: Arc<Mutex<Wake>>,
}

impl Throttle {
    /// Single-bucket throttle at `bytes_per_sec`.
    pub fn new(bytes_per_sec: u64) -> Arc<Self> {
        let rate = bytes_per_sec.max(1) as f64;
        Arc::new(Self {
            buckets: vec![Arc::new(Mutex::new(Bucket {
                rate,
                tokens: rate,
                last: Instant::now(),
                capacity: rate.max(64.0 * 1024.0),
            }))],
            state: Arc::new(Mutex::new(Wake::default())),
        })
    }

    /// Smallest configured rate in bytes/sec — the effective limit when
    /// buckets are chained.
    pub fn min_rate_bps(&self) -> u64 {
        self.buckets
            .iter()
            .filter_map(|b| b.lock().ok().map(|bk| bk.rate))
            .fold(f64::INFINITY, |a, b| a.min(b))
            .max(0.0) as u64
    }

    /// Combine a per-job throttle with the app-wide global one: the transfer
    /// must satisfy every bucket. `None` when neither is set.
    pub fn chain(
        job: Option<Arc<Throttle>>,
        global: Option<Arc<Throttle>>,
    ) -> Option<Arc<Throttle>> {
        match (job, global) {
            (None, None) => None,
            (Some(j), None) => Some(j),
            (None, Some(g)) => Some(g),
            (Some(j), Some(g)) => {
                let mut buckets = j.buckets.clone();
                buckets.extend(g.buckets.iter().cloned());
                Some(Arc::new(Self {
                    buckets,
                    state: Arc::new(Mutex::new(Wake::default())),
                }))
            }
        }
    }

    /// Check whether `n` bytes fit the current budget across all buckets,
    /// without reserving. `Err(wait)` carries the longest shortfall.
    fn peek(&self, n: usize) -> Result<(), Duration> {
        let need = n as f64;
        let mut wait = None;
        for b in &self.buckets {
            let mut bk = b.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let elapsed = now.duration_since(bk.last).as_secs_f64();
            bk.last = now;
            bk.tokens = (bk.tokens + elapsed * bk.rate).min(bk.capacity);
            if bk.tokens < need {
                let shortfall = Duration::from_secs_f64((need - bk.tokens) / bk.rate);
                wait = Some(wait.map_or(shortfall, |w: Duration| w.max(shortfall)));
            }
        }
        match wait {
            None => Ok(()),
            Some(w) => Err(w),
        }
    }

    /// Reserve `n` bytes across all buckets (tokens may go into debt).
    fn commit(&self, n: usize) {
        let need = n as f64;
        for b in &self.buckets {
            let mut bk = b.lock().unwrap_or_else(|e| e.into_inner());
            bk.tokens -= need;
        }
    }

    /// Awaitable gate for manual chunk loops: returns once `n` bytes fit the
    /// budget, sleeping in between otherwise.
    pub async fn wait(&self, n: usize) {
        loop {
            match self.peek(n) {
                Ok(()) => {
                    self.commit(n);
                    return;
                }
                Err(d) => tokio::time::sleep(d).await,
            }
        }
    }

    /// Poll-context gate for the counting I/O wrappers: `Pending` (with a
    /// scheduled wakeup) while the budget is exhausted.
    pub fn gate(&self, n: usize, cx: &Context<'_>) -> Poll<()> {
        match self.peek(n) {
            Ok(()) => {
                self.commit(n);
                Poll::Ready(())
            }
            Err(d) => {
                self.schedule(d, cx.waker());
                Poll::Pending
            }
        }
    }

    /// Wake the gated poll after `d`. Single-flight: at most one sleep task
    /// per throttle is in flight; the latest waker wins.
    fn schedule(&self, d: Duration, waker: &Waker) {
        // The task owns an Arc of the wake state, so it outlives this call
        // (E0521: a &self borrow cannot be captured by tokio::spawn).
        let state = self.state.clone();
        {
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.waker = Some(waker.clone());
            if st.scheduled {
                return;
            }
            st.scheduled = true;
        }
        tokio::spawn(async move {
            tokio::time::sleep(d).await;
            let w = {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.scheduled = false;
                st.waker.take()
            };
            if let Some(w) = w {
                w.wake();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(rate: f64, capacity: f64, tokens: f64) -> Arc<Mutex<Bucket>> {
        Arc::new(Mutex::new(Bucket {
            rate,
            tokens,
            last: Instant::now(),
            capacity,
        }))
    }

    fn throttle(buckets: Vec<Arc<Mutex<Bucket>>>) -> Throttle {
        Throttle {
            buckets,
            state: Arc::new(Mutex::new(Wake::default())),
        }
    }

    #[test]
    fn admit_then_debt_and_wait() {
        let t = throttle(vec![bucket(1000.0, 1000.0, 1000.0)]);
        assert!(t.peek(500).is_ok());
        t.commit(500);
        // 500 left; asking for 600 leaves debt of 100 -> ~0.1 s wait.
        match t.peek(600) {
            Err(d) => assert!((d.as_secs_f64() - 0.1).abs() < 0.03, "{d:?}"),
            Ok(()) => panic!("expected a wait"),
        }
    }

    #[test]
    fn refill_over_idle_time() {
        let t = throttle(vec![bucket(1000.0, 1000.0, 0.0)]);
        {
            let mut b = t.buckets[0].lock().unwrap();
            b.last -= Duration::from_millis(500);
        }
        // 0.5 s of refill at 1000 B/s = 500 tokens.
        assert!(t.peek(400).is_ok());
    }

    #[test]
    fn capacity_caps_the_banked_burst() {
        let t = throttle(vec![bucket(1000.0, 1000.0, 0.0)]);
        {
            let mut b = t.buckets[0].lock().unwrap();
            b.last -= Duration::from_secs(10);
        }
        // Idle 10 s at 1000 B/s would bank 10 000 — capped at 1000.
        assert!(t.peek(1000).is_ok());
        t.commit(1000);
        assert!(t.peek(1).is_err());
    }

    #[test]
    fn chained_buckets_all_must_admit() {
        let fast = bucket(10_000.0, 10_000.0, 10_000.0);
        let slow = bucket(1_000.0, 1_000.0, 1_000.0);
        let t = throttle(vec![fast.clone(), slow.clone()]);
        t.commit(500);
        // fast: 9500 left (fine); slow: 500 left -> 600 waits on slow only.
        match t.peek(600) {
            Err(d) => assert!(d.as_secs_f64() > 0.05, "{d:?}"),
            Ok(()) => panic!("slow bucket should gate"),
        }
    }

    #[test]
    fn min_rate_reflects_the_tightest_bucket() {
        let t = throttle(vec![bucket(10_000.0, 1.0, 1.0), bucket(2_048.0, 1.0, 1.0)]);
        assert_eq!(t.min_rate_bps(), 2_048);
    }
}
