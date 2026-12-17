//! The link conditioner: a transport wrapper that makes a good connection
//! behave like a bad one (latency, jitter, loss, duplicates), so games can
//! be tried and tested the way players on Wi-Fi or across a country will
//! see them.

use std::time::Duration;

use crate::transport::{Addr, Transport};

/// How bad to make a connection. All zero (the default) is a clear line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkConditions {
    /// Seconds added to every packet sent (one way).
    pub latency: f64,
    /// Up to this many seconds more or less, at random per packet (so
    /// packets also arrive out of order, as on real networks).
    pub jitter: f64,
    /// The share of packets lost, 0 to 1.
    pub loss: f64,
    /// The share of packets that arrive twice, 0 to 1.
    pub duplicate: f64,
}

impl LinkConditions {
    /// Whether these change nothing.
    #[must_use]
    pub fn is_clear(&self) -> bool {
        self.latency <= 0.0 && self.jitter <= 0.0 && self.loss <= 0.0 && self.duplicate <= 0.0
    }

    /// The same, with every value made sensible: no negatives, shares at
    /// most 1, and NaN as zero.
    #[must_use]
    pub fn clamped(self) -> Self {
        let pos = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        Self {
            latency: pos(self.latency).min(10.0),
            jitter: pos(self.jitter).min(10.0),
            loss: pos(self.loss).min(1.0),
            duplicate: pos(self.duplicate).min(1.0),
        }
    }
}

struct Delayed {
    due: Duration,
    seq: u64,
    to: Addr,
    packet: Vec<u8>,
}

/// Wraps a transport and applies [`LinkConditions`] to what it sends.
/// Packets wait in a queue until the clock ([`Transport::tick`]) reaches
/// their time. The randomness is seeded, so a test sees the same losses
/// every run.
pub struct Conditioned {
    inner: Box<dyn Transport>,
    conditions: LinkConditions,
    queue: Vec<Delayed>,
    now: Duration,
    seq: u64,
    rng: u64,
}

impl Conditioned {
    /// `inner` with a clear line.
    #[must_use]
    pub fn new(inner: Box<dyn Transport>) -> Self {
        Self {
            inner,
            conditions: LinkConditions::default(),
            queue: Vec::new(),
            now: Duration::ZERO,
            seq: 0,
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }

    /// Changes the conditions (packets already waiting keep their times).
    pub fn set_conditions(&mut self, conditions: LinkConditions) {
        self.conditions = conditions.clamped();
    }

    /// The conditions in force.
    #[must_use]
    pub fn conditions(&self) -> LinkConditions {
        self.conditions
    }

    /// Re-seeds the randomness.
    pub fn seed(&mut self, seed: u64) {
        self.rng = seed | 1;
    }

    /// Sends past the conditions and the queue (used for goodbyes, which
    /// must leave before the session lets go of the transport).
    pub fn send_now(&mut self, to: Addr, packet: &[u8]) {
        self.inner.send(to, packet);
    }

    /// Packets waiting to go out.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// A number in `[0, 1)` (xorshift64*).
    fn roll(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        #[allow(clippy::cast_precision_loss)]
        let v = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64;
        v / (1u64 << 53) as f64
    }

    fn delay(&mut self) -> Duration {
        let c = self.conditions;
        let jitter = if c.jitter > 0.0 {
            c.jitter * (self.roll() * 2.0 - 1.0)
        } else {
            0.0
        };
        Duration::from_secs_f64((c.latency + jitter).max(0.0))
    }

    fn enqueue(&mut self, to: Addr, packet: &[u8]) {
        let due = self.now + self.delay();
        self.seq += 1;
        self.queue.push(Delayed {
            due,
            seq: self.seq,
            to,
            packet: packet.to_vec(),
        });
    }
}

impl Transport for Conditioned {
    fn send(&mut self, to: Addr, packet: &[u8]) {
        if self.conditions.is_clear() && self.queue.is_empty() {
            self.inner.send(to, packet);
            return;
        }
        if self.conditions.loss > 0.0 && self.roll() < self.conditions.loss {
            return;
        }
        self.enqueue(to, packet);
        if self.conditions.duplicate > 0.0 && self.roll() < self.conditions.duplicate {
            self.enqueue(to, packet);
        }
        if self.conditions.latency <= 0.0 && self.conditions.jitter <= 0.0 {
            self.tick(self.now);
        }
    }

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        self.inner.recv()
    }

    fn closed(&mut self) -> Option<(Addr, String)> {
        self.inner.closed()
    }

    fn failed(&mut self) -> Option<String> {
        self.inner.failed()
    }

    fn join_code(&self) -> Option<String> {
        self.inner.join_code()
    }

    fn tick(&mut self, now: Duration) {
        self.now = now;
        self.inner.tick(now);
        if self.queue.is_empty() {
            return;
        }
        let (mut due, wait): (Vec<Delayed>, Vec<Delayed>) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition(|d| d.due <= now);
        self.queue = wait;
        due.sort_by_key(|d| (d.due, d.seq));
        for d in due {
            self.inner.send(d.to, &d.packet);
        }
    }

    fn port(&self) -> u16 {
        self.inner.port()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MemoryNetwork;

    fn pair() -> (Conditioned, crate::transport::MemoryTransport) {
        let net = MemoryNetwork::new();
        let a = net.bind(1).unwrap();
        let b = net.bind(2).unwrap();
        (Conditioned::new(Box::new(a)), b)
    }

    fn drain(t: &mut dyn Transport) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| t.recv().map(|(_, p)| p)).collect()
    }

    #[test]
    fn a_clear_line_sends_at_once() {
        let (mut a, mut b) = pair();
        a.send(Addr::Memory(2), b"x");
        assert_eq!(drain(&mut b), vec![b"x".to_vec()]);
    }

    #[test]
    fn latency_holds_packets_until_their_time() {
        let (mut a, mut b) = pair();
        a.set_conditions(LinkConditions {
            latency: 0.1,
            ..LinkConditions::default()
        });
        a.send(Addr::Memory(2), b"x");
        a.tick(Duration::from_millis(50));
        assert_eq!(drain(&mut b), Vec::<Vec<u8>>::new());
        assert_eq!(a.queued(), 1);
        a.tick(Duration::from_millis(100));
        assert_eq!(drain(&mut b), vec![b"x".to_vec()]);
    }

    #[test]
    fn loss_and_duplicates_are_about_the_share_asked_for() {
        let (mut a, mut b) = pair();
        a.set_conditions(LinkConditions {
            loss: 0.25,
            duplicate: 0.1,
            ..LinkConditions::default()
        });
        for _ in 0..2000 {
            a.send(Addr::Memory(2), b"p");
        }
        a.tick(Duration::from_millis(1));
        let got = drain(&mut b).len();
        // 75 % arrive, a tenth of those twice: about 1650.
        assert!((1500..1800).contains(&got), "{got}");
    }

    #[test]
    fn jitter_reorders_but_loses_nothing() {
        let (mut a, mut b) = pair();
        a.set_conditions(LinkConditions {
            latency: 0.05,
            jitter: 0.04,
            ..LinkConditions::default()
        });
        for i in 0..50u8 {
            a.send(Addr::Memory(2), &[i]);
        }
        a.tick(Duration::from_secs(1));
        let got: Vec<u8> = drain(&mut b).into_iter().map(|p| p[0]).collect();
        assert_eq!(got.len(), 50);
        assert!(
            got.windows(2).any(|w| w[0] > w[1]),
            "some arrive out of order"
        );
    }

    #[test]
    fn nonsense_conditions_are_clamped() {
        let c = LinkConditions {
            latency: -1.0,
            jitter: f64::NAN,
            loss: 3.0,
            duplicate: 0.5,
        }
        .clamped();
        assert_eq!(
            c,
            LinkConditions {
                latency: 0.0,
                jitter: 0.0,
                loss: 1.0,
                duplicate: 0.5
            }
        );
        assert!(!c.is_clear());
        assert!(LinkConditions::default().is_clear());
    }
}
