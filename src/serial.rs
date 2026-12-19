//! COM1 (16550 UART) への出力。UEFI に頼らないので、ブートサービスの終了後やパニック中でも使える。

use core::arch::asm;
use core::fmt;

const COM1: u16 = 0x3f8;

/// 115200bps, 8N1 に設定する。
pub fn init() {
    // SAFETY: COM1 の標準的な初期化手順。
    unsafe {
        outb(COM1 + 1, 0x00); // 割り込みを使わない
        outb(COM1 + 3, 0x80); // 分周値の設定に切り替える
        outb(COM1, 0x01); // 分周値（下位）: 115200bps
        outb(COM1 + 1, 0x00); // 分周値（上位）
        outb(COM1 + 3, 0x03); // 8ビット、パリティなし、ストップビット1
        outb(COM1 + 2, 0xc7); // FIFO を有効にして空にする
        outb(COM1 + 4, 0x03); // DTR と RTS を立てる
    }
}

pub struct Serial;

impl fmt::Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            if byte == b'\n' {
                write_byte(b'\r');
            }
            write_byte(byte);
        }
        Ok(())
    }
}

fn write_byte(byte: u8) {
    // SAFETY: COM1 のレジスタだけを読み書きする。
    unsafe {
        // 送信バッファが空くまで待つ
        while inb(COM1 + 5) & 0x20 == 0 {
            core::hint::spin_loop();
        }
        outb(COM1, byte);
    }
}

/// # Safety
/// `port` への書き込みが、メモリ安全性を損なう動作を起こさないこと。
unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags))
    };
}

/// # Safety
/// `port` からの読み込みが、メモリ安全性を損なう動作を起こさないこと。
unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags))
    };
    value
}

#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {{
        use core::fmt::Write as _;
        // Serial の write_str は失敗しない
        let _ = writeln!($crate::serial::Serial, $($arg)*);
    }};
}
