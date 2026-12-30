//! Shared core: every interface (CLI, REST, MCP, studio, SDKs) goes through these types.
pub mod anim;
pub mod brand;
pub mod expr;
pub mod library;
pub mod ops;
pub mod project;
pub mod spec;

pub use anim::{Col, Ctx, Num};
pub use project::{Issue, Loaded, Severity};
pub use spec::*;

/// Stable hash used for cache keys.
pub fn hash(parts: &[&[u8]]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().to_hex()[..24].to_string()
}

/// Deterministic hash noise in 0..1 for (seed, a, b).
pub fn rand01(seed: u64, a: u64, b: u64) -> f64 {
    let mut x = seed ^ a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth 1D value noise in -1..1.
pub fn noise1(seed: u64, x: f64) -> f64 {
    let i = x.floor();
    let f = x - i;
    let u = f * f * (3.0 - 2.0 * f);
    let g = |k: f64| rand01(seed, k as i64 as u64, 77) * 2.0 - 1.0;
    g(i) * (1.0 - u) + g(i + 1.0) * u
}
