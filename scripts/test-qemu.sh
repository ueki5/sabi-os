#!/usr/bin/env bash
# QEMU を画面なしで起動し、起動・GDT と TSS・描画・パニック処理・CPU 例外の表示を確かめる。
# 結果のログと画面は target/qemu-test/ に残る。
set -euo pipefail
cd "$(dirname "$0")/.."

out=target/qemu-test
efi=target/x86_64-unknown-uefi/debug/sabi-os.efi
qemu_pid=

cleanup() {
  [ -z "$qemu_pid" ] || kill "$qemu_pid" 2>/dev/null || true
}
trap cleanup EXIT

fail() {
  echo "失敗: $1" >&2
  [ ! -f "$dir/serial.log" ] || { echo "--- シリアル出力" >&2; cat "$dir/serial.log" >&2; }
  [ ! -f "$dir/qemu.log" ] || { echo "--- QEMU の出力" >&2; cat "$dir/qemu.log" >&2; }
  exit 1
}

# boot <名前> <シリアルで待つ文字列>: 起動して、文字列が出るまで待つ
boot() {
  dir=$out/$1
  rm -rf "$dir"
  mkdir -p "$dir"
  mkfifo "$dir/monitor"
  # 読み書き両用で開き、QEMU が開くまで待たされないようにする
  exec 3<>"$dir/monitor"
  SABI_WORK_DIR=$dir scripts/run-qemu.sh "$efi" \
    -display none -serial "file:$dir/serial.log" -monitor stdio \
    <"$dir/monitor" >"$dir/qemu.log" 2>&1 &
  qemu_pid=$!
  for _ in $(seq 300); do
    ! grep -q "$2" "$dir/serial.log" 2>/dev/null || return 0
    kill -0 "$qemu_pid" 2>/dev/null || fail "QEMU が途中で終了した"
    sleep 0.1
  done
  fail "30秒待っても「$2」が出ない"
}

# モニターへ命令を送って QEMU を終わらせる
finish() {
  printf '%s\n' "$@" quit >&3
  wait "$qemu_pid" || fail "QEMU が異常終了した"
  qemu_pid=
  exec 3>&-
}

# finish_halted: 再起動せず、CPU が hlt で停止していることを確かめて終わらせる
finish_halted() {
  # 再起動すると -no-reboot で QEMU が終了するので、生き続けていれば停止できている
  sleep 2
  kill -0 "$qemu_pid" 2>/dev/null || fail "停止せずに再起動した"
  finish "info registers"
  grep -q "HLT=1" "$dir/qemu.log" || fail "CPU が停止していない"
}

# expect <文字列>: シリアルにその文字列が出ていることを確かめる
expect() {
  grep -qF "$1" "$dir/serial.log" || fail "シリアルに「$1」が出ていない"
}

echo "== 起動と描画"
cargo build
boot normal "boot ok"
finish "screendump $dir/screen.ppm" "info registers"
# セレクタと GDT の大きさは src/gdt.rs と揃える
for want in "CS =0008" "DS =0010" "ES =0010" "SS =0010" "FS =0000" "GS =0000" \
  "GDT= *[0-9a-f]* 00000027" "TR =0018"; do
  grep -q "^$want" "$dir/qemu.log" || fail "GDT か TSS が切り替わっていない（$want にならない）"
done
echo "GDT と TSS: OK"
python3 - "$dir/screen.ppm" <<'PY' || fail "画面が期待と違う"
import sys

data = open(sys.argv[1], "rb").read()
magic, size, depth, pixels = data.split(b"\n", 3)
assert (magic, depth) == (b"P6", b"255"), (magic, depth)
width, height = map(int, size.split())

def pixel(x, y):
    i = (y * width + x) * 3
    return pixels[i : i + 3].hex()

# 色と座標は src/main.rs と揃える
expected = {
    (0, 0): "1e2a3a",
    (width - 1, height - 1): "1e2a3a",
    (39, 60): "1e2a3a",
    (40, 40): "e04040",
    (79, 79): "e04040",
    (80, 60): "1e2a3a",
    (120, 60): "40c060",
    (180, 60): "4080e0",
}
for (x, y), want in expected.items():
    got = pixel(x, y)
    assert got == want, f"({x}, {y}): 期待 {want}, 実際 {got}"

# 先頭の「H」は左端の縦棒が塗られ、上端の中央が空く
assert pixel(41, 111) == "f0f0f0", "文字が描かれていない"
assert pixel(40 + 3 * 3, 111) == "1e2a3a", "文字の形が違う"
print(f"画面 {width}x{height}: OK")
PY

echo "== パニック処理"
cargo build --features panic-test
boot panic "panic-test"
finish_halted
grep "panicked" "$dir/serial.log"

echo "== CPU 例外（未定義命令）"
cargo build --features ud-test
boot ud "rflags:"
finish_halted
expect "exception: #UD 未定義命令 (vector 6)"
expect "error code: 0x0"
# 例外の前に出した ud2 のアドレスと、表示された RIP が一致する
address=$(sed -n 's/^ud2: \(0x[0-9a-f]*\).*/\1/p' "$dir/serial.log")
[ -n "$address" ] || fail "ud2 のアドレスが出ていない"
expect "rip:        $address  cs: 0x8"
grep "exception" "$dir/serial.log"

echo "== CPU 例外（ページフォルト）"
cargo build --features pf-test
boot pf "rflags:"
finish_halted
expect "exception: #PF ページフォルト (vector 14)"
expect "error code: 0x2"
# src/main.rs で書き込むアドレスと揃える
expect "address:    0xffff8000deadb000"
grep "exception" "$dir/serial.log"

echo "== CPU 例外（ダブルフォルト）"
cargo build --features df-test
boot df "rflags:"
finish_halted
expect "exception: #DF ダブルフォルト (vector 8)"
expect "error code: 0x0"
# src/main.rs で RSP に入れるアドレスと、push が書き込む8バイト下のアドレス
expect "rsp:        0xffff8000deadb000"
expect "address:    0xffff8000deadaff8"
grep "exception" "$dir/serial.log"

# target に検証用の機能を有効にした版を残さない
cargo build --quiet
echo "すべて成功"
