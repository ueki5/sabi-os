//! 自前の IDT と、CPU 例外の内容の表示。

use core::arch::{asm, naked_asm};
use core::cell::UnsafeCell;

use crate::{gdt, halt, serial_println};

/// CPU 例外の数（番号 0〜31）。割り込みに使う 32 以降はまだ登録しない。
const EXCEPTIONS: usize = 32;
const DOUBLE_FAULT: u64 = 8;
const PAGE_FAULT: u64 = 14;

const NAMES: [&str; EXCEPTIONS] = [
    "#DE 除算エラー",
    "#DB デバッグ",
    "NMI",
    "#BP ブレークポイント",
    "#OF オーバーフロー",
    "#BR 範囲外",
    "#UD 未定義命令",
    "#NM FPU 使用不可",
    "#DF ダブルフォルト",
    "予約",
    "#TS 無効な TSS",
    "#NP セグメント不在",
    "#SS スタックセグメントフォルト",
    "#GP 一般保護例外",
    "#PF ページフォルト",
    "予約",
    "#MF x87 浮動小数点例外",
    "#AC アラインメントチェック",
    "#MC マシンチェック",
    "#XM SIMD 浮動小数点例外",
    "#VE 仮想化例外",
    "#CP 制御保護例外",
    "予約",
    "予約",
    "予約",
    "予約",
    "予約",
    "予約",
    "#HV ハイパーバイザー注入例外",
    "#VC VMM 通信例外",
    "#SX セキュリティ例外",
    "予約",
];

/// CPU がエラーコードも積む例外か。
const fn has_error_code(vector: u8) -> bool {
    matches!(vector, 8 | 10..=14 | 17 | 21 | 29 | 30)
}

/// IDT の1項目。
#[derive(Clone, Copy)]
#[repr(C)]
struct Gate {
    offset_low: u16,
    selector: u16,
    ist: u8,
    attributes: u8,
    offset_middle: u16,
    offset_high: u32,
    reserved: u32,
}

impl Gate {
    const EMPTY: Self = Self {
        offset_low: 0,
        selector: 0,
        ist: 0,
        attributes: 0,
        offset_middle: 0,
        offset_high: 0,
        reserved: 0,
    };

    fn new(entry: extern "C" fn()) -> Self {
        let address = entry as usize as u64;
        Self {
            offset_low: address as u16,
            selector: gdt::KERNEL_CODE,
            ist: 0,           // スタックを切り替えない（ダブルフォルトだけ init で変える）
            attributes: 0x8e, // 有効、DPL 0、割り込みゲート
            offset_middle: (address >> 16) as u16,
            offset_high: (address >> 32) as u32,
            reserved: 0,
        }
    }
}

struct Idt(UnsafeCell<[Gate; EXCEPTIONS]>);

// SAFETY: 書き込むのは init だけで、そのとき動いている CPU は1つで、割り込みも禁止されている。
unsafe impl Sync for Idt {}

/// 処理のアドレスは実行時に決まるので、init で埋める。
static IDT: Idt = Idt(UnsafeCell::new([Gate::EMPTY; EXCEPTIONS]));

/// `lidt` に渡す形式。
#[repr(C, packed)]
struct IdtPointer {
    limit: u16,
    base: *const Gate,
}

/// 例外の入口を番号順に並べた配列を作る。
macro_rules! entries {
    ($($vector:literal)*) => { [$(entry::<$vector> as extern "C" fn()),*] };
}

/// 自前の IDT を登録する。自前の GDT のセレクタを使うので、`gdt::init` の後に呼ぶ。
pub fn init() {
    let entries: [extern "C" fn(); EXCEPTIONS] = entries![
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
        16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31
    ];
    let mut gates = entries.map(Gate::new);
    // スタックが壊れていても処理に入れるように、専用のスタックに切り替える
    gates[DOUBLE_FAULT as usize].ist = gdt::DOUBLE_FAULT_IST;
    let pointer = IdtPointer {
        limit: (size_of::<Idt>() - 1) as u16,
        base: IDT.0.get().cast(),
    };
    // SAFETY: IDT は 'static で、ここ以外に書き込む場所は無い（Sync の説明を参照）。
    // 各項目は、下の入口の関数と、自前の GDT のコードセグメントを指す。
    // IST の指すスタックは gdt::init で登録してある。
    unsafe {
        IDT.0.get().write(gates);
        asm!("lidt [{}]", in(reg) &pointer, options(readonly, nostack, preserves_flags));
    }
}

/// 例外の処理に入った時点のスタックの内容。先頭の2つは入口で積む（番号と、無い場合のエラーコード）。
#[repr(C)]
struct ExceptionFrame {
    vector: u64,
    error_code: u64,
    rip: u64,
    cs: u64,
    rflags: u64,
    rsp: u64,
    ss: u64,
}

/// 例外の入口。CPU が IDT から直接呼ぶもので、Rust のコードからは呼ばない。
#[unsafe(naked)]
extern "C" fn entry<const VECTOR: u8>() {
    naked_asm!(
        // エラーコードが無い例外でも、スタックの並びを同じにする
        ".if {has_error_code} == 0",
        "push 0",
        ".endif",
        "push {vector}",
        "jmp {common}",
        has_error_code = const has_error_code(VECTOR) as u8,
        vector = const VECTOR,
        common = sym common_entry,
    )
}

/// 積んだ内容のアドレスを渡して `handle_exception` を呼ぶ。戻らないので、レジスタは保存しない。
#[unsafe(naked)]
extern "C" fn common_entry() {
    naked_asm!(
        "cld",
        "mov rcx, rsp", // 第1引数
        // 呼び出し規約に合わせ、スタックを16バイト境界に揃えて32バイト空ける
        "and rsp, -16",
        "sub rsp, 32",
        "call {handler}",
        "ud2",
        handler = sym handle_exception,
    )
}

/// 例外の内容をシリアルに出して停止する。
extern "win64" fn handle_exception(frame: &ExceptionFrame) -> ! {
    let vector = frame.vector;
    serial_println!("exception: {} (vector {vector})", NAMES[vector as usize]);
    serial_println!("  error code: {:#x}", frame.error_code);
    // ダブルフォルトでは、元の原因がページフォルトのときだけ意味のある値になる
    if matches!(vector, PAGE_FAULT | DOUBLE_FAULT) {
        let address: u64;
        // SAFETY: CR2 を読むだけで、メモリには触れない。
        unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };
        serial_println!("  address:    {address:#018x}");
    }
    serial_println!("  rip:        {:#018x}  cs: {:#x}", frame.rip, frame.cs);
    serial_println!("  rsp:        {:#018x}  ss: {:#x}", frame.rsp, frame.ss);
    // scripts/test-qemu.sh がこの行を待つ
    serial_println!("  rflags:     {:#x}", frame.rflags);
    halt()
}
