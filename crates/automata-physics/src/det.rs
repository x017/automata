//! Determinism helpers (H3a): maps that iterate in insertion order and
//! math that gives the same bits on every platform.
//!
//! The physics wrapper keeps per-entity state in maps and sometimes walks
//! them while it changes the world (removing bodies, building joints,
//! pushing the ground under two cars). A `HashMap` walks in an order that
//! depends on the platform's SIMD group width and a random seed, so two
//! machines fed the same inputs could remove bodies in different orders,
//! hand out different handles and drift apart. [`Map`] and [`Set`] walk in
//! the order things went in, which is the same everywhere. A few
//! `HashMap`s stay where only lookups happen, never walks that change the
//! world: motion smoothing (display only), vehicles' wheel nodes by name
//! and the tilemap outliner's corner index.
//!
//! `f32::sin` and friends call the platform's C library, whose last bit
//! differs between glibc, MSVC, Apple, bionic and musl/emscripten. The
//! functions here use the pure-Rust `libm` port instead (what Rapier uses
//! with `enhanced-determinism`).

/// An insertion-ordered map (see the module docs).
pub type Map<K, V> = indexmap::IndexMap<K, V>;
/// An insertion-ordered set (see the module docs).
pub type Set<T> = indexmap::IndexSet<T>;

/// `sin`, the same bits on every platform.
#[must_use]
#[inline]
pub fn sin(x: f32) -> f32 {
    libm::sinf(x)
}

/// `cos`, the same bits on every platform.
#[must_use]
#[inline]
pub fn cos(x: f32) -> f32 {
    libm::cosf(x)
}

/// `(sin, cos)`, the same bits on every platform.
#[must_use]
#[inline]
pub fn sin_cos(x: f32) -> (f32, f32) {
    libm::sincosf(x)
}

/// `tan`, the same bits on every platform.
#[must_use]
#[inline]
pub fn tan(x: f32) -> f32 {
    libm::tanf(x)
}

/// `asin`, the same bits on every platform.
#[must_use]
#[inline]
pub fn asin(x: f32) -> f32 {
    libm::asinf(x)
}

/// `atan2(y, x)`, the same bits on every platform.
#[must_use]
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

/// `e^x`, the same bits on every platform.
#[must_use]
#[inline]
pub fn exp(x: f32) -> f32 {
    libm::expf(x)
}
