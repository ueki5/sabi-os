//! GOP のフレームバッファへ直接描画する。

use font8x8::legacy::BASIC_LEGACY;
use uefi::proto::console::gop::{GraphicsOutput, PixelFormat};

/// フォントの1文字の縦横の画素数。
pub const GLYPH_SIZE: usize = 8;

#[derive(Clone, Copy)]
pub struct Color {
    r: u8,
    g: u8,
    b: u8,
}

impl Color {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

pub struct FrameBuffer {
    base: *mut u32,
    width: usize,
    height: usize,
    /// 1行の画素数。width より大きいことがある。
    stride: usize,
    format: PixelFormat,
}

impl FrameBuffer {
    /// 現在のモードの情報を控える。直接描けない画素形式ならパニックする。
    pub fn from_gop(gop: &mut GraphicsOutput) -> Self {
        let info = gop.current_mode_info();
        let (width, height) = info.resolution();
        let stride = info.stride();
        let format = info.pixel_format();
        assert!(
            matches!(format, PixelFormat::Rgb | PixelFormat::Bgr),
            "対応していない画素形式: {format:?}"
        );

        let mut raw = gop.frame_buffer();
        // put_pixel の範囲検査だけで安全になるように、ここで全体の大きさを確かめる
        assert!(width <= stride && stride * height * size_of::<u32>() <= raw.size());

        Self {
            base: raw.as_mut_ptr().cast(),
            width,
            height,
            stride,
            format,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn clear(&mut self, color: Color) {
        self.fill_rect(0, 0, self.width, self.height, color);
    }

    /// 画面からはみ出した部分は描かない。
    pub fn fill_rect(&mut self, x: usize, y: usize, width: usize, height: usize, color: Color) {
        for py in y..y.saturating_add(height).min(self.height) {
            for px in x..x.saturating_add(width).min(self.width) {
                self.put_pixel(px, py, color);
            }
        }
    }

    /// 文字列を横1行に描く。文字の扱いは `draw_char` と同じ。
    pub fn draw_text(&mut self, x: usize, y: usize, text: &str, color: Color, scale: usize) {
        for (i, c) in text.chars().enumerate() {
            self.draw_char(x + i * GLYPH_SIZE * scale, y, c, color, scale);
        }
    }

    /// 1文字を、8x8 のフォントを `scale` 倍にして描く。ASCII 以外は `?` にする。背景は塗らない。
    pub fn draw_char(&mut self, x: usize, y: usize, c: char, color: Color, scale: usize) {
        let code = if c.is_ascii() { c } else { '?' } as usize;
        for (row, bits) in BASIC_LEGACY[code].iter().enumerate() {
            for col in 0..GLYPH_SIZE {
                // 最下位ビットが左端
                if bits & (1 << col) != 0 {
                    self.fill_rect(x + col * scale, y + row * scale, scale, scale, color);
                }
            }
        }
    }

    fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
        if x >= self.width || y >= self.height {
            return;
        }
        let Color { r, g, b } = color;
        // from_gop で Rgb と Bgr に限っている
        let bytes = match self.format {
            PixelFormat::Rgb => [r, g, b, 0],
            _ => [b, g, r, 0],
        };
        // SAFETY: x と y は上で検査済みで、バッファの大きさは from_gop で確かめた。
        // 画面への書き込みが最適化で消えないように volatile を使う。
        unsafe {
            self.base
                .add(y * self.stride + x)
                .write_volatile(u32::from_le_bytes(bytes))
        };
    }
}
