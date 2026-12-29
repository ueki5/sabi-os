//! タイマー割り込みの回数と、数え始めてからの秒数。

use core::sync::atomic::{AtomicU64, Ordering};

/// 1秒あたりの割り込みの回数。
pub const HZ: u32 = 100;

static TICKS: AtomicU64 = AtomicU64::new(0);

/// タイマー割り込みの処理から、1回ごとに呼ぶ。
pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

pub fn seconds() -> u64 {
    TICKS.load(Ordering::Relaxed) / u64::from(HZ)
}
