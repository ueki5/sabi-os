#!/usr/bin/env python3
"""QEMU の screendump（PPM）の背景・矩形・見出しを照合し、文字を読み取る。

文字出力の範囲は標準出力に、右上の秒数は <uptime.txt> に出す。
文字は、フォントの 8x8 の形と画素がすべて一致するものだけを認める。合わなければ失敗する。

使い方: check-screen.py <screen.ppm> <uptime.txt>
"""

import json
import pathlib
import re
import subprocess
import sys

# 色と座標は src/main.rs と揃える
BACKGROUND = "1e2a3a"
FOREGROUND = "f0f0f0"
# 大きさと位置は src/console.rs と揃える
SCALE = 2
CELL_WIDTH, CELL_HEIGHT = 16, 20
TOP, MARGIN = 160, 40
MAX_COLUMNS, MAX_ROWS = 240, 100
UPTIME_COLUMNS, UPTIME_Y = 20, 50


def load_font():
    """カーネルが使う font8x8 の crate のソースから、文字の形を読む。"""
    metadata = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        check=True,
        stdout=subprocess.PIPE,
    ).stdout
    manifest = next(
        p["manifest_path"] for p in json.loads(metadata)["packages"] if p["name"] == "font8x8"
    )
    source = (pathlib.Path(manifest).parent / "src/legacy.rs").read_text()
    table = source.split("pub const BASIC_LEGACY", 1)[1].split("= [", 1)[1].split("];", 1)[0]
    # 形の無い文字は定数の名前で書かれている
    table = table.replace("NOTHING_TO_DISPLAY", "[" + "0x00, " * 8 + "]")
    rows = re.findall(r"\[((?:\s*0x[0-9A-Fa-f]{2}\s*,?){8})\s*\]", table)
    assert len(rows) == 128, f"フォントを読めない（{len(rows)} 文字）"
    return [[int(v, 16) for v in re.findall(r"0x[0-9A-Fa-f]{2}", row)] for row in rows]


def main():
    data = pathlib.Path(sys.argv[1]).read_bytes()
    magic, size, depth, pixels = data.split(b"\n", 3)
    assert (magic, depth) == (b"P6", b"255"), (magic, depth)
    width, height = map(int, size.split())

    def pixel(x, y):
        i = (y * width + x) * 3
        return pixels[i : i + 3].hex()

    expected = {
        (0, 0): BACKGROUND,
        (width - 1, height - 1): BACKGROUND,
        (39, 60): BACKGROUND,
        (40, 40): "e04040",
        (79, 79): "e04040",
        (80, 60): BACKGROUND,
        (120, 60): "40c060",
        (180, 60): "4080e0",
        # 見出しの先頭の「H」は左端の縦棒が塗られ、上端の中央が空く
        (41, 111): FOREGROUND,
        (40 + 3 * 3, 111): BACKGROUND,
    }
    for (x, y), want in expected.items():
        got = pixel(x, y)
        assert got == want, f"({x}, {y}): 期待 {want}, 実際 {got}"

    # 1文字分の画素の並び（行間は背景色）から文字を引く表を作る
    fg, bg = bytes.fromhex(FOREGROUND), bytes.fromhex(BACKGROUND)
    glyphs = {}
    font = load_font()
    for code in range(0x20, 0x7F):
        lines = []
        for bits in font[code]:
            # 最下位ビットが左端
            line = b"".join((fg if bits >> col & 1 else bg) * SCALE for col in range(8))
            lines += [line] * SCALE
        lines += [bg * CELL_WIDTH] * (CELL_HEIGHT - len(lines))
        glyphs[b"".join(lines)] = chr(code)
    assert len(glyphs) == 0x7F - 0x20, "形の同じ文字がある"

    def read_line(left, y, columns):
        text = ""
        for x in range(left, left + columns * CELL_WIDTH, CELL_WIDTH):
            cell = b"".join(
                pixels[(py * width + x) * 3 : (py * width + x + CELL_WIDTH) * 3]
                for py in range(y, y + CELL_HEIGHT)
            )
            assert cell in glyphs, f"({x}, {y}) の文字の形が違う"
            text += glyphs[cell]
        return text.rstrip()

    uptime = read_line(width - MARGIN - UPTIME_COLUMNS * CELL_WIDTH, UPTIME_Y, UPTIME_COLUMNS)
    pathlib.Path(sys.argv[2]).write_text(uptime + "\n")

    columns = min((width - MARGIN * 2) // CELL_WIDTH, MAX_COLUMNS)
    rows = min((height - TOP) // CELL_HEIGHT, MAX_ROWS)
    for row in range(rows):
        print(read_line(MARGIN, TOP + row * CELL_HEIGHT, columns))


main()
