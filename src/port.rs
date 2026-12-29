//! I/O ポートの読み書き。

use core::arch::asm;

/// # Safety
/// `port` への書き込みが、メモリ安全性を損なう動作を起こさないこと。
pub unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags))
    };
}

/// # Safety
/// `port` からの読み込みが、メモリ安全性を損なう動作を起こさないこと。
pub unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags))
    };
    value
}
