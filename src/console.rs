//! 画面への文字出力。文字の控えを持ち、下の端まで来たらスクロールする。

use core::cell::UnsafeCell;
use core::fmt::{self, Write as _};
use core::sync::atomic::{AtomicBool, Ordering};

use crate::framebuffer::{Color, FrameBuffer, GLYPH_SIZE};
use crate::serial_println;

// 大きさと位置は scripts/check-screen.py でも使っているので、変えるときは両方直す
const SCALE: usize = 2;
const CELL_WIDTH: usize = GLYPH_SIZE * SCALE;
/// 行間の 4 画素を含む。
const CELL_HEIGHT: usize = GLYPH_SIZE * SCALE + 4;
/// 画面の上側は kernel_main の描画に使うので、文字を出さない。
const TOP: usize = 160;
/// 左右の余白。
const MARGIN: usize = 40;
/// 右上の、起動してからの秒数を出す場所。
const UPTIME_COLUMNS: usize = 20;
const UPTIME_Y: usize = 50;

/// 文字の控えの大きさ。4K の画面（3840x2160）まで収まる。
const MAX_COLUMNS: usize = 240;
const MAX_ROWS: usize = 100;

struct Screen {
    fb: FrameBuffer,
    foreground: Color,
    background: Color,
    columns: usize,
    rows: usize,
    /// 次に文字を出す位置。右端まで埋まると column は columns と等しくなり、次の文字で折り返す。
    column: usize,
    row: usize,
}

struct Console {
    /// `init` を呼ぶまでは None で、画面には何も出さない。
    screen: Option<Screen>,
    /// 画面に出ている文字の控え。
    cells: [[u8; MAX_COLUMNS]; MAX_ROWS],
}

struct Shared {
    busy: AtomicBool,
    console: UnsafeCell<Console>,
}

// SAFETY: console に触れるのは with_console だけで、busy によって同時に1か所からしか使われない。
unsafe impl Sync for Shared {}

static CONSOLE: Shared = Shared {
    busy: AtomicBool::new(false),
    console: UnsafeCell::new(Console {
        screen: None,
        cells: [[b' '; MAX_COLUMNS]; MAX_ROWS],
    }),
};

/// 使用中でなければ `f` を呼ぶ。使用中なのは描画の途中で例外かパニックが起きたときで、
/// 待っても元の処理には戻らないので、何もせずに戻る。
fn with_console(f: impl FnOnce(&mut Console)) {
    if CONSOLE.busy.swap(true, Ordering::Acquire) {
        return;
    }
    // SAFETY: busy を立てられたので、ほかに console を使っている処理は無い。
    f(unsafe { &mut *CONSOLE.console.get() });
    CONSOLE.busy.store(false, Ordering::Release);
}

/// 画面への文字出力を始める。文字を出す範囲は、先に `background` で塗っておく。
pub fn init(fb: FrameBuffer, foreground: Color, background: Color) {
    let columns = (fb.width().saturating_sub(MARGIN * 2) / CELL_WIDTH).min(MAX_COLUMNS);
    let rows = (fb.height().saturating_sub(TOP) / CELL_HEIGHT).min(MAX_ROWS);
    if columns == 0 || rows == 0 {
        serial_println!("console: screen too small");
        return;
    }
    with_console(|console| {
        console.screen = Some(Screen {
            fb,
            foreground,
            background,
            columns,
            rows,
            column: 0,
            row: 0,
        });
    });
}

/// `println!` の本体。途中で異常が起きても内容が残るように、シリアルに全部出してから画面に出す。
pub fn print_line(args: fmt::Arguments) {
    serial_println!("{args}");
    with_console(|console| {
        // Console の write_str は失敗しない
        let _ = writeln!(console, "{args}");
    });
}

/// 起動してからの秒数を、画面の右上の決まった位置に出す。シリアルには出さない。
pub fn show_uptime(seconds: u64) {
    with_console(|console| {
        if let Some(screen) = &mut console.screen {
            let width = UPTIME_COLUMNS * CELL_WIDTH;
            let x = screen.fb.width().saturating_sub(MARGIN + width);
            screen
                .fb
                .fill_rect(x, UPTIME_Y, width, CELL_HEIGHT, screen.background);
            // Uptime の write_str は失敗しない
            let _ = write!(Uptime { screen, x }, "uptime: {seconds} s");
        }
    });
}

/// 秒数を描く位置。
struct Uptime<'a> {
    screen: &'a mut Screen,
    x: usize,
}

impl fmt::Write for Uptime<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let Screen { fb, foreground, .. } = &mut *self.screen;
        fb.draw_text(self.x, UPTIME_Y, s, *foreground, SCALE);
        self.x += s.chars().count() * CELL_WIDTH;
        Ok(())
    }
}

impl fmt::Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if let Some(screen) = &mut self.screen {
            for c in s.chars() {
                screen.put(&mut self.cells, c);
            }
        }
        Ok(())
    }
}

impl Screen {
    fn put(&mut self, cells: &mut [[u8; MAX_COLUMNS]; MAX_ROWS], c: char) {
        if c == '\n' {
            self.new_line(cells);
            return;
        }
        if self.column == self.columns {
            self.new_line(cells);
        }
        let code = match c {
            ' '..='~' => c as u8,
            _ => b'?',
        };
        self.set_cell(cells, self.column, self.row, code);
        self.column += 1;
    }

    fn new_line(&mut self, cells: &mut [[u8; MAX_COLUMNS]; MAX_ROWS]) {
        self.column = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
            return;
        }
        // 1行ずつ上へ送る。読む行（row + 1）は、まだ書き換えていない
        for row in 0..self.rows {
            for column in 0..self.columns {
                let code = if row + 1 < self.rows {
                    cells[row + 1][column]
                } else {
                    b' '
                };
                self.set_cell(cells, column, row, code);
            }
        }
    }

    /// 控えと違う文字のときだけ描き直す。
    fn set_cell(
        &mut self,
        cells: &mut [[u8; MAX_COLUMNS]; MAX_ROWS],
        column: usize,
        row: usize,
        code: u8,
    ) {
        if cells[row][column] == code {
            return;
        }
        cells[row][column] = code;
        let x = MARGIN + column * CELL_WIDTH;
        let y = TOP + row * CELL_HEIGHT;
        self.fb
            .fill_rect(x, y, CELL_WIDTH, CELL_HEIGHT, self.background);
        self.fb.draw_char(x, y, code.into(), self.foreground, SCALE);
    }
}

/// 画面とシリアルの両方に1行出す。例外やパニックの処理からも使える。
#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => { $crate::console::print_line(format_args!($($arg)*)) };
}
