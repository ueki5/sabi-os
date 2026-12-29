#![no_std]
#![no_main]

mod apic;
mod console;
mod framebuffer;
mod gdt;
mod interrupts;
mod port;
mod serial;
mod timer;

use core::arch::{asm, naked_asm};
use core::panic::PanicInfo;

use framebuffer::{Color, FrameBuffer};
use uefi::boot;
use uefi::prelude::*;
use uefi::proto::console::gop::GraphicsOutput;

// 色と座標は scripts/check-screen.py でも照合しているので、変えるときは両方直す
const BACKGROUND: Color = Color::new(0x1e, 0x2a, 0x3a);
const FOREGROUND: Color = Color::new(0xf0, 0xf0, 0xf0);
const RED: Color = Color::new(0xe0, 0x40, 0x40);
const GREEN: Color = Color::new(0x40, 0xc0, 0x60);
const BLUE: Color = Color::new(0x40, 0x80, 0xe0);

#[entry]
fn efi_main() -> Status {
    serial::init();

    let fb = open_framebuffer();

    // SAFETY: GOP は open_framebuffer の中で閉じてあり、ブートサービスへの参照は残っていない。
    // これ以降はブートサービス（UEFI のコンソール出力やメモリ確保）を使わない。
    let _memory_map = unsafe { boot::exit_boot_services(None) };

    kernel_main(fb)
}

/// GOP の現在のモードから、ブートサービス終了後も使えるフレームバッファの情報を取り出す。
fn open_framebuffer() -> FrameBuffer {
    let handle = boot::get_handle_for_protocol::<GraphicsOutput>().expect("GOP が見つからない");
    let mut gop = boot::open_protocol_exclusive::<GraphicsOutput>(handle).expect("GOP を開けない");
    FrameBuffer::from_gop(&mut gop)
}

/// UEFI から独立した後の処理。
fn kernel_main(mut fb: FrameBuffer) -> ! {
    gdt::init();
    interrupts::init();

    fb.clear(BACKGROUND);
    fb.fill_rect(40, 40, 40, 40, RED);
    fb.fill_rect(100, 40, 40, 40, GREEN);
    fb.fill_rect(160, 40, 40, 40, BLUE);
    fb.draw_text(40, 110, "Hello, sabi-os!", FOREGROUND, 3);

    // これ以降の出力は println! で行う。画面に出せるのは ASCII だけなので、英語で書く
    let (width, height) = (fb.width(), fb.height());
    console::init(fb, FOREGROUND, BACKGROUND);
    println!("framebuffer: {width}x{height}");
    let count = apic::init();
    println!("timer: {} Hz ({count} counts per tick)", timer::HZ);
    // scripts/test-qemu.sh がこの行を待つ
    println!("boot ok");

    if cfg!(feature = "scroll-test") {
        // 行数と内容は scripts/test-qemu.sh と揃える
        for i in 0..40 {
            println!("scroll-test {i}");
        }
    }

    if cfg!(feature = "panic-test") {
        panic!("panic-test");
    }
    if cfg!(feature = "ud-test") {
        println!("ud2: {:#018x}", undefined_instruction as *const () as usize);
        undefined_instruction();
    }
    if cfg!(feature = "pf-test") {
        // SAFETY: 何も割り当てられていないアドレスなので、書き込まれずにページフォルトになる。
        unsafe { (0xffff_8000_dead_b000 as *mut u8).write_volatile(0) };
    }
    if cfg!(feature = "df-test") {
        // SAFETY: スタックを何も割り当てられていないアドレスに変えるので、push は書き込まれずに
        // ページフォルトになり、その情報も積めずにダブルフォルトになる。元の処理には戻らない。
        unsafe {
            asm!("mov rsp, {}", "push 0", "ud2", in(reg) 0xffff_8000_dead_b000_u64, options(noreturn))
        };
    }
    idle()
}

/// 割り込みを待ちながら、起動してからの秒数を表示し続ける。
fn idle() -> ! {
    loop {
        let seconds = timer::seconds();
        console::show_uptime(seconds);
        if cfg!(feature = "timer-test") {
            // scripts/test-qemu.sh がこの行の間隔を測る
            serial_println!("timer-test {seconds}");
        }
        interrupts::wait_until(|| timer::seconds() != seconds);
    }
}

/// わざと未定義命令の例外を起こす（検証用）。関数のアドレスが `ud2` のアドレスになる。
#[unsafe(naked)]
extern "C" fn undefined_instruction() -> ! {
    naked_asm!("ud2")
}

/// 割り込みを止めて CPU を休ませ続ける。例外やパニックで停止するときに使う。
fn halt() -> ! {
    loop {
        // SAFETY: 停止するだけで、メモリには触れない。
        // 割り込みで処理が再開しないように、割り込みは禁止しておく。
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("{info}");
    halt()
}
