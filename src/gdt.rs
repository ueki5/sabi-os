//! 自前の GDT。UEFI が用意した GDT から切り替える。

use core::arch::asm;

pub const KERNEL_CODE: u16 = 0x08;
const KERNEL_DATA: u16 = 0x10;

/// 並びは上のセレクタ（8 × 添字）と揃える。
/// 読み込み時に CPU が書き込まないように、accessed ビットは最初から立てておく。
static GDT: [u64; 3] = [
    0,                     // null（必須）
    0x00af_9b00_0000_ffff, // 64bit コード（実行・読み取り可、DPL 0）
    0x00cf_9300_0000_ffff, // データ（読み書き可、DPL 0）
];

/// `lgdt` に渡す形式。
#[repr(C, packed)]
struct GdtPointer {
    limit: u16,
    base: *const u64,
}

/// 自前の GDT に切り替え、セグメントレジスタを入れ直す。割り込みは禁止したままにする。
///
/// UEFI の IDT は UEFI の GDT のセレクタを指しているので、これ以降、
/// `interrupts::init` で自前の IDT に切り替えるまで CPU 例外は処理できない。
pub fn init() {
    let pointer = GdtPointer {
        limit: (size_of_val(&GDT) - 1) as u16,
        base: GDT.as_ptr(),
    };
    // SAFETY: GDT は 'static で、コードとデータのセグメントは UEFI のものと同じく
    // カーネル権限でベースが 0 なので、切り替えの前後で同じメモリを指し続ける。
    // FS と GS は使っていない。割り込みは先に禁止する。
    unsafe {
        asm!(
            "cli",
            "lgdt [{pointer}]",
            // CS は mov では変えられないので、セレクタと戻り先を積んで retfq で移る
            "push {code}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {data:x}",
            "mov es, {data:x}",
            "mov ss, {data:x}",
            "mov fs, {null:x}",
            "mov gs, {null:x}",
            pointer = in(reg) &pointer,
            code = in(reg) u64::from(KERNEL_CODE),
            data = in(reg) KERNEL_DATA,
            null = in(reg) 0u16,
            tmp = out(reg) _,
        );
    }
}
