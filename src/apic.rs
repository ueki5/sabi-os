//! Local APIC（x2APIC）の設定と、内蔵タイマーの較正。

use core::arch::asm;
use core::arch::x86_64::__cpuid;
use core::hint::spin_loop;

use crate::interrupts::{SPURIOUS_VECTOR, TIMER_VECTOR};
use crate::port::{inb, outb};
use crate::timer;

// MSR の番号
const APIC_BASE: u32 = 0x1b;
const EOI: u32 = 0x80b;
const SPURIOUS: u32 = 0x80f;
const LVT_TIMER: u32 = 0x832;
const LVT_LINT0: u32 = 0x835;
const TIMER_INITIAL_COUNT: u32 = 0x838;
const TIMER_CURRENT_COUNT: u32 = 0x839;
const TIMER_DIVIDE: u32 = 0x83e;

const LVT_MASKED: u64 = 1 << 16;
const LVT_PERIODIC: u64 = 1 << 17;
const DIVIDE_BY_16: u64 = 0b0011;

// PIC の割り込みマスクのポート
const PIC1_MASK: u16 = 0x21;
const PIC2_MASK: u16 = 0xa1;

// PIT のポート。チャンネル2の開始と状態は、ポート 0x61 で扱う
const PIT_CHANNEL2: u16 = 0x42;
const PIT_COMMAND: u16 = 0x43;
const PIT_GATE: u16 = 0x61;
const PIT_HZ: u32 = 1_193_182;
const PIT_OUTPUT: u8 = 1 << 5;

/// 較正で測る回数。
const MEASUREMENTS: usize = 5;
/// PIT を待つときの、ポートの読み取り回数の上限。1回が 10 ナノ秒でも 10 ミリ秒を超える。
const MAX_POLLS: u32 = 2_000_000;

/// PIC を止めて Local APIC を有効にし、タイマーを動かし始める。1周期の数を返す。
///
/// 割り込みは禁止したままにする。`interrupts::init` の後に呼ぶ。
pub fn init() -> u32 {
    assert!(__cpuid(1).ecx & 1 << 21 != 0, "x2APIC is not supported");

    // SAFETY: 割り込みの設定を変えるだけで、メモリには触れない。割り込みは禁止されていて、
    // 使う番号の入口は interrupts::init で登録してある。MSR は x2APIC の対応を確かめてから使う。
    unsafe {
        outb(PIC1_MASK, 0xff);
        outb(PIC2_MASK, 0xff);

        // ビット 11 で APIC を、ビット 10 で x2APIC を有効にする
        write_msr(APIC_BASE, read_msr(APIC_BASE) | 1 << 11 | 1 << 10);
        write_msr(SPURIOUS, 1 << 8 | u64::from(SPURIOUS_VECTOR));
        // PIC からの入力を受けない
        write_msr(LVT_LINT0, LVT_MASKED);

        write_msr(LVT_TIMER, LVT_MASKED);
        write_msr(TIMER_DIVIDE, DIVIDE_BY_16);
    }

    // 途中で仮想マシンが待たされると多めに出るので、最小の値を使う
    let count = (0..MEASUREMENTS).map(|_| measure_tick()).min().unwrap_or(0);
    // 0 を設定するとタイマーが動かない
    assert!(count > 0, "APIC timer is not running");

    // SAFETY: 上と同じ。
    unsafe {
        write_msr(LVT_TIMER, LVT_PERIODIC | u64::from(TIMER_VECTOR));
        write_msr(TIMER_INITIAL_COUNT, count.into());
    }
    count
}

/// PIT で割り込み1回分の時間を測り、その間に Local APIC のタイマーが数えた数を返す。
fn measure_tick() -> u32 {
    let [low, high] = ((PIT_HZ / timer::HZ) as u16).to_le_bytes();
    // SAFETY: PIT のチャンネル2と、マスクしてある Local APIC のタイマーだけを操作する。
    unsafe {
        // ビット 0 で数えるのを止め、ビット 1 でスピーカーを切る
        let stopped = inb(PIT_GATE) & !0b11;
        outb(PIT_GATE, stopped);
        // チャンネル2、下位・上位の順に書く、モード0（0 になると出力が 1 になる）
        outb(PIT_COMMAND, 0b1011_0000);
        outb(PIT_CHANNEL2, low);
        outb(PIT_CHANNEL2, high);
        // PIT が無いと、読み取った値のビットがすべて 1 になることがある
        assert!(inb(PIT_GATE) & PIT_OUTPUT == 0, "PIT is not available");

        write_msr(TIMER_INITIAL_COUNT, u32::MAX.into());
        outb(PIT_GATE, stopped | 1);
        let mut polls = 0;
        while inb(PIT_GATE) & PIT_OUTPUT == 0 {
            polls += 1;
            assert!(polls < MAX_POLLS, "PIT is not running");
            spin_loop();
        }
        let remaining = read_msr(TIMER_CURRENT_COUNT) as u32;
        outb(PIT_GATE, stopped);
        write_msr(TIMER_INITIAL_COUNT, 0);
        u32::MAX - remaining
    }
}

/// 割り込みの処理が終わったことを知らせる。知らせるまで、次のタイマー割り込みは来ない。
pub fn end_of_interrupt() {
    // SAFETY: 割り込みの処理から、x2APIC を有効にした後にだけ呼ばれる。
    unsafe { write_msr(EOI, 0) };
}

/// # Safety
/// `msr` が存在し、読み込みがメモリ安全性を損なう動作を起こさないこと。
unsafe fn read_msr(msr: u32) -> u64 {
    let (low, high): (u32, u32);
    unsafe {
        asm!("rdmsr", in("ecx") msr, out("eax") low, out("edx") high,
            options(nomem, nostack, preserves_flags))
    };
    u64::from(high) << 32 | u64::from(low)
}

/// # Safety
/// `msr` が存在し、`value` の書き込みがメモリ安全性を損なう動作を起こさないこと。
unsafe fn write_msr(msr: u32, value: u64) {
    unsafe {
        asm!("wrmsr", in("ecx") msr, in("eax") value as u32, in("edx") (value >> 32) as u32,
            options(nostack, preserves_flags))
    };
}
