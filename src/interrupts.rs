//! 自前の IDT と、CPU 例外の内容の表示、割り込みの入口。

use core::arch::{asm, naked_asm};
use core::cell::UnsafeCell;
use core::fmt;

use crate::{apic, gdt, halt, println, timer};

/// IDT の項目の数。
const VECTORS: usize = 256;
/// CPU 例外の数（番号 0〜31）。32 以降は割り込みに使う。
const EXCEPTIONS: usize = 32;
pub const TIMER_VECTOR: u8 = 32;
/// Local APIC が、取り消された割り込みの代わりに送ってくる番号。
pub const SPURIOUS_VECTOR: u8 = 255;
const DOUBLE_FAULT: u64 = 8;
const PAGE_FAULT: u64 = 14;

/// 画面のフォントに漢字が無いので英語で書く。
const NAMES: [&str; EXCEPTIONS] = [
    "#DE divide error",
    "#DB debug",
    "NMI",
    "#BP breakpoint",
    "#OF overflow",
    "#BR bound range exceeded",
    "#UD invalid opcode",
    "#NM device not available",
    "#DF double fault",
    "reserved",
    "#TS invalid TSS",
    "#NP segment not present",
    "#SS stack-segment fault",
    "#GP general protection fault",
    "#PF page fault",
    "reserved",
    "#MF x87 floating-point exception",
    "#AC alignment check",
    "#MC machine check",
    "#XM SIMD floating-point exception",
    "#VE virtualization exception",
    "#CP control protection exception",
    "reserved",
    "reserved",
    "reserved",
    "reserved",
    "reserved",
    "reserved",
    "#HV hypervisor injection exception",
    "#VC VMM communication exception",
    "#SX security exception",
    "reserved",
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

struct Idt(UnsafeCell<[Gate; VECTORS]>);

// SAFETY: 書き込むのは init だけで、そのとき動いている CPU は1つで、割り込みも禁止されている。
unsafe impl Sync for Idt {}

/// 処理のアドレスは実行時に決まるので、init で埋める。
/// 空のままの番号の割り込みが来ると、CPU が #NP の例外を起こす。
static IDT: Idt = Idt(UnsafeCell::new([Gate::EMPTY; VECTORS]));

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
    let mut gates = [Gate::EMPTY; VECTORS];
    gates[..EXCEPTIONS].copy_from_slice(&entries.map(Gate::new));
    // スタックが壊れていても処理に入れるように、専用のスタックに切り替える
    gates[DOUBLE_FAULT as usize].ist = gdt::DOUBLE_FAULT_IST;
    gates[usize::from(TIMER_VECTOR)] = Gate::new(timer_entry);
    gates[usize::from(SPURIOUS_VECTOR)] = Gate::new(spurious_entry);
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

/// 表示する例外の内容。
struct Report<'a> {
    frame: &'a ExceptionFrame,
    /// アクセスしたアドレス（CR2）。意味のある値になり得る例外のときだけ入れる。
    address: Option<u64>,
}

impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let frame = self.frame;
        let name = NAMES[frame.vector as usize];
        writeln!(f, "exception: {name} (vector {})", frame.vector)?;
        writeln!(f, "  error code: {:#x}", frame.error_code)?;
        if let Some(address) = self.address {
            writeln!(f, "  address:    {address:#018x}")?;
        }
        writeln!(f, "  rip:        {:#018x}  cs: {:#x}", frame.rip, frame.cs)?;
        writeln!(f, "  rsp:        {:#018x}  ss: {:#x}", frame.rsp, frame.ss)?;
        // scripts/test-qemu.sh がこの行を待つ
        write!(f, "  rflags:     {:#x}", frame.rflags)
    }
}

/// 例外の内容をシリアルと画面に出して停止する。
extern "win64" fn handle_exception(frame: &ExceptionFrame) -> ! {
    // ダブルフォルトでは、元の原因がページフォルトのときだけ意味のある値になる
    let address = matches!(frame.vector, PAGE_FAULT | DOUBLE_FAULT).then(|| {
        let address: u64;
        // SAFETY: CR2 を読むだけで、メモリには触れない。
        unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };
        address
    });
    // 1回の println! にまとめ、画面に出す前にすべての行をシリアルに出す
    println!("{}", Report { frame, address });
    halt()
}

/// タイマー割り込みの入口。元の処理に戻るので、Rust の関数が書き換えてよいレジスタを保存する。
/// このターゲットは SSE を使わないので、XMM レジスタは保存しない。
#[unsafe(naked)]
extern "C" fn timer_entry() {
    naked_asm!(
        "push rax",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "push rbp",
        "cld",
        // 呼び出し規約に合わせ、スタックを16バイト境界に揃えて32バイト空ける。
        // RBP は呼び出し先で保存されるので、元の RSP を入れておく
        "mov rbp, rsp",
        "and rsp, -16",
        "sub rsp, 32",
        "call {handler}",
        "mov rsp, rbp",
        "pop rbp",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "iretq",
        handler = sym handle_timer,
    )
}

/// 通常の処理の出力の途中にも入るので、ここでは出力しない（画面に出ない行ができるため）。
extern "win64" fn handle_timer() {
    timer::tick();
    apic::end_of_interrupt();
}

/// スプリアス割り込みの入口。EOI を送らずに戻る。
#[unsafe(naked)]
extern "C" fn spurious_entry() {
    naked_asm!("iretq")
}

/// `ready` が true を返すまで、割り込みを待って CPU を休ませる。割り込みを許可して戻る。
pub fn wait_until(ready: impl Fn() -> bool) {
    loop {
        // SAFETY: 割り込みを禁止するだけである。確かめてから hlt までの間に割り込みが入り、
        // 次の割り込みまで気づかなくなるのを防ぐ。
        unsafe { asm!("cli", options(nostack)) };
        if ready() {
            // SAFETY: 使う割り込みの入口は init で登録してある。
            unsafe { asm!("sti", options(nostack)) };
            return;
        }
        // SAFETY: 上と同じ。sti の直後の1命令の間は割り込みが入らないので、必ず hlt で待てる。
        unsafe { asm!("sti", "hlt", options(nostack)) };
    }
}
