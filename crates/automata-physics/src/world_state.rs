//! Saving, restoring and fingerprinting the physics worlds (H3a).
//!
//! Physics is deterministic: the same scene fed the same inputs steps to
//! the same bits on every platform the engine ships on (Rapier's
//! `enhanced-determinism`, [`crate::det`]'s ordered maps and libm math).
//! This module is how you use that:
//!
//! - **Step numbers.** Every world counts its steps
//!   ([`PhysicsWorld3D::steps`](crate::PhysicsWorld3D::steps)). Scripts'
//!   physics changes (impulses, restores) land between two numbered
//!   steps, never inside one.
//! - **Fingerprints.** [`PhysicsWorld3D::state_hash`](crate::PhysicsWorld3D::state_hash)
//!   folds the step number and every body's pose and velocity into 64
//!   bits: two machines (or a replay and the run it recorded) agree iff
//!   their hashes do. [`world_hash`] combines both worlds.
//! - **Snapshots.** [`PhysicsWorld3D::save_state`](crate::PhysicsWorld3D::save_state)
//!   copies everything the next steps depend on (bodies, colliders,
//!   joints, contacts and their warm-start impulses, islands, the broad
//!   phase, characters, vehicles, zones, water ripples...) into an opaque
//!   [`PhysicsState3D`](crate::PhysicsState3D); `restore_state` puts it
//!   back. Restoring and stepping gives the same bits as the first time.
//!   Shapes are shared, not copied, so a snapshot costs about what the
//!   moving parts weigh.
//!
//! A restore rewinds the physics world, not the scene: it writes the
//! saved poses back to the bodies' [`Transform`](automata_scene::Transform)s,
//! but entities made since the snapshot keep existing (and get fresh
//! bodies at the next sync) and despawned ones stay gone. Colliders without
//! a body (walls, terrain) aren't written back: the next sync puts them
//! where the scene has them. Scene-side state the physics reads each step
//! (`CharacterVelocity`, vehicle inputs, scripts' own variables) is the
//! caller's to rewind alongside.

use crate::{PhysicsWorld2D, PhysicsWorld3D};

/// A fingerprint over 32-bit words: FNV-1a's multiply-xor taken a word
/// at a time (four times fewer multiplies than byte-wise), then
/// splitmix64's finalizer so every input bit reaches every output bit.
/// The same on every platform (unlike `std`'s `DefaultHasher`, which may
/// change between Rust releases).
#[derive(Debug, Clone, Copy)]
pub(crate) struct StateHasher(u64);

impl StateHasher {
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    pub(crate) const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn word(&mut self, w: u32) {
        self.0 = (self.0 ^ u64::from(w)).wrapping_mul(Self::PRIME);
    }

    pub(crate) fn u64(&mut self, v: u64) {
        #[allow(clippy::cast_possible_truncation)]
        {
            self.word(v as u32);
            self.word((v >> 32) as u32);
        }
    }

    /// The float's bits, with every NaN and both zeros folded together
    /// (they compare equal; their bits may not).
    pub(crate) fn f32(&mut self, f: f32) {
        let bits = if f.is_nan() {
            0x7fc0_0000
        } else if f == 0.0 {
            0
        } else {
            f.to_bits()
        };
        self.word(bits);
    }

    pub(crate) fn floats(&mut self, fs: &[f32]) {
        for &f in fs {
            self.f32(f);
        }
    }

    pub(crate) const fn finish(self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// Both worlds' fingerprints in one: what `ctx.physics.hash()` returns
/// and what the cross-platform CI job compares.
#[must_use]
pub fn world_hash(world3d: &PhysicsWorld3D, world2d: &PhysicsWorld2D) -> u64 {
    combine_hashes(world3d.state_hash(), world2d.state_hash())
}

/// [`world_hash`] from the two worlds' own fingerprints.
#[must_use]
pub fn combine_hashes(hash3d: u64, hash2d: u64) -> u64 {
    let mut h = StateHasher::new();
    h.u64(hash3d);
    h.u64(hash2d);
    h.finish()
}

/// A fingerprint as scripts and logs show it: 16 hex digits.
#[must_use]
pub fn hash_hex(hash: u64) -> String {
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PINNED: &str = "aff85e54b7e7b7c4";

    #[test]
    fn the_hash_is_pinned() {
        // Pinned: a change here changes every fingerprint (and CI's).
        let mut h = StateHasher::new();
        h.word(0x6463_6261);
        h.u64(7);
        h.f32(1.5);
        assert_eq!(hash_hex(h.finish()), PINNED);
        let one = |f: f32| {
            let mut x = StateHasher::new();
            x.f32(f);
            x.finish()
        };
        assert_eq!(one(0.0), one(-0.0));
        assert_eq!(one(f32::NAN), one(-f32::NAN));
        assert_ne!(one(1.0), one(-1.0));
    }
}
