//! 自前の GDT と TSS。UEFI が用意した GDT から切り替え、例外の処理に使う専用スタックを登録する。

use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::offset_of;

pub const KERNEL_CODE: u16 = 0x08;
const KERNEL_DATA: u16 = 0x10;
const TSS_SELECTOR: u16 = 0x18;

/// ダブルフォルトの処理に使う専用スタックの IST の番号（1〜7）。
pub const DOUBLE_FAULT_IST: u8 = 1;
const DOUBLE_FAULT_STACK_SIZE: usize = 16 * 1024;

/// `init` で1回だけ書き込む `static` を包む型。スタックに合わせて16バイト境界に揃える。
#[repr(C, align(16))]
struct InitCell<T>(UnsafeCell<T>);

// SAFETY: Rust のコードで書き込むのは init だけで、そのとき動いている CPU は1つで、
// 割り込みも禁止されている。その後は CPU だけが読み書きする。
unsafe impl<T> Sync for InitCell<T> {}

/// 64bit の TSS。8バイトの項目が4バイト境界から始まるので、詰めて並べる。
#[repr(C, packed(4))]
struct Tss {
    reserved0: u32,
    /// 権限の高いリングへ移るときのスタック（ユーザーモードを作るまで使わない）
    rsp: [u64; 3],
    reserved1: u64,
    /// IST1〜7 のスタックの末尾のアドレス
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    io_map_base: u16,
}

const _: () = assert!(size_of::<Tss>() == 104 && offset_of!(Tss, ist) == 36);

static TSS: InitCell<Tss> = InitCell(UnsafeCell::new(Tss {
    reserved0: 0,
    rsp: [0; 3],
    reserved1: 0,
    ist: [0; 7],
    reserved2: 0,
    reserved3: 0,
    // TSS の大きさと同じ値で、I/O 許可ビットマップが無いことを示す
    io_map_base: size_of::<Tss>() as u16,
}));

/// ガードページは無いので、あふれると隣のデータを壊す。
static DOUBLE_FAULT_STACK: InitCell<[u8; DOUBLE_FAULT_STACK_SIZE]> =
    InitCell(UnsafeCell::new([0; DOUBLE_FAULT_STACK_SIZE]));

/// 並びは上のセレクタ（8 × 添字）と揃える。
/// 読み込み時に CPU が書き込まないように、accessed ビットは最初から立てておく。
/// TSS の記述子は、アドレスが実行時に決まるので init で埋める。`ltr` で CPU も書き込む。
static GDT: InitCell<[u64; 5]> = InitCell(UnsafeCell::new([
    0,                     // null（必須）
    0x00af_9b00_0000_ffff, // 64bit コード（実行・読み取り可、DPL 0）
    0x00cf_9300_0000_ffff, // データ（読み書き可、DPL 0）
    0,                     // TSS（2項目分を使う）
    0,
]));

/// TSS の記述子（16バイト）を作る。
fn tss_descriptor(base: u64) -> [u64; 2] {
    let limit = size_of::<Tss>() as u64 - 1;
    let kind = 0x89; // 有効、DPL 0、64bit TSS
    [
        limit | (base & 0xff_ffff) << 16 | kind << 40 | (base >> 24 & 0xff) << 56,
        base >> 32,
    ]
}

/// `lgdt` に渡す形式。
#[repr(C, packed)]
struct GdtPointer {
    limit: u16,
    base: *const u64,
}

/// 自前の GDT に切り替え、セグメントレジスタと TSS を読み込む。割り込みは禁止したままにする。
///
/// UEFI の IDT は UEFI の GDT のセレクタを指しているので、これ以降、
/// `interrupts::init` で自前の IDT に切り替えるまで CPU 例外は処理できない。
/// `ltr` は使用中の TSS を読み込めないので、1回だけ呼ぶ。
pub fn init() {
    let stack_top = DOUBLE_FAULT_STACK.0.get() as u64 + DOUBLE_FAULT_STACK_SIZE as u64;
    let descriptor = tss_descriptor(TSS.0.get() as u64);
    // SAFETY: GDT も TSS もまだ CPU に登録しておらず、他に参照しているものは無い
    // （Sync の説明を参照）。
    unsafe {
        (*TSS.0.get()).ist[usize::from(DOUBLE_FAULT_IST) - 1] = stack_top;
        let gdt = &mut *GDT.0.get();
        let index = usize::from(TSS_SELECTOR) / 8;
        gdt[index..index + 2].copy_from_slice(&descriptor);
    }
    let pointer = GdtPointer {
        limit: (size_of::<[u64; 5]>() - 1) as u16,
        base: GDT.0.get().cast(),
    };
    // SAFETY: GDT は 'static で、コードとデータのセグメントは UEFI のものと同じく
    // カーネル権限でベースが 0 なので、切り替えの前後で同じメモリを指し続ける。
    // FS と GS は使っていない。TSS と専用スタックも 'static である。割り込みは先に禁止する。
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
            "ltr {tss:x}",
            pointer = in(reg) &pointer,
            code = in(reg) u64::from(KERNEL_CODE),
            data = in(reg) KERNEL_DATA,
            null = in(reg) 0u16,
            tss = in(reg) TSS_SELECTOR,
            tmp = out(reg) _,
        );
    }
}
