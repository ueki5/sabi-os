#!/usr/bin/env bash
# QEMU を画面なしで起動し、起動・GDT と TSS・描画・スクロール・タイマー・パニック処理・CPU 例外の表示を確かめる。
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
  [ ! -f "$dir/screen.txt" ] || { echo "--- 画面の文字" >&2; cat "$dir/screen.txt" >&2; }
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

# finish_halted: 再起動せず、CPU が hlt で停止していることを確かめて終わらせる。
# 画面の文字は $dir/screen.txt、右上の秒数は $dir/uptime.txt に残す
finish_halted() {
  # 再起動すると -no-reboot で QEMU が終了するので、生き続けていれば停止できている
  sleep 2
  kill -0 "$qemu_pid" 2>/dev/null || fail "停止せずに再起動した"
  finish "screendump $dir/screen.ppm" "info registers"
  grep -q "HLT=1" "$dir/qemu.log" || fail "CPU が停止していない"
  # 背景と矩形を照合し、画面の文字を読み取る
  python3 scripts/check-screen.py "$dir/screen.ppm" "$dir/uptime.txt" >"$dir/screen.txt" || fail "画面が期待と違う"
}

# expect <文字列>: シリアルにその文字列が出ていることを確かめる
expect() {
  grep -qF "$1" "$dir/serial.log" || fail "シリアルに「$1」が出ていない"
}

# expect_screen <文字列>: 画面にその文字列が出ていることを確かめる
expect_screen() {
  grep -qF "$1" "$dir/screen.txt" || fail "画面に「$1」が出ていない"
}

echo "== 起動と描画"
cargo build
boot normal "boot ok"
finish_halted
# セレクタと GDT の大きさは src/gdt.rs と揃える
for want in "CS =0008" "DS =0010" "ES =0010" "SS =0010" "FS =0000" "GS =0000" \
  "GDT= *[0-9a-f]* 00000027" "TR =0018"; do
  grep -q "^$want" "$dir/qemu.log" || fail "GDT か TSS が切り替わっていない（$want にならない）"
done
echo "GDT と TSS: OK"
expect_screen "boot ok"
grep -Eq '^uptime: [1-9][0-9]* s$' "$dir/uptime.txt" || fail "右上の秒数が進んでいない（$(cat "$dir/uptime.txt")）"
cat "$dir/uptime.txt"

echo "== タイマー"
cargo build --features timer-test
boot timer "timer-test 1"
start=$(date +%s%N)
for _ in $(seq 100); do
  ! grep -q "timer-test 6" "$dir/serial.log" || break
  sleep 0.1
done
elapsed=$((($(date +%s%N) - start) / 1000000))
# 5秒分を QEMU の外の時計で測る
{ [ "$elapsed" -ge 4000 ] && [ "$elapsed" -le 6000 ]; } || fail "5秒分に $elapsed ミリ秒かかった"
finish_halted
echo "5秒分: $elapsed ミリ秒"

echo "== スクロール"
cargo build --features scroll-test
boot scroll "scroll-test 39"
finish_halted
# 出した行（src/main.rs と揃える）のうち、画面に残るのは末尾の「行数 - 1」行で、一番下は空行になる
rows=$(wc -l <"$dir/screen.txt")
{
  grep -E "^(framebuffer|timer): " "$dir/serial.log" | tr -d '\r'
  echo "boot ok"
  seq -f "scroll-test %g" 0 39
} >"$dir/printed.txt"
[ "$rows" -le "$(wc -l <"$dir/printed.txt")" ] || fail "画面の行数が多く、スクロールしない"
{ tail -n "$((rows - 1))" "$dir/printed.txt"; echo; } >"$dir/expected.txt"
diff "$dir/expected.txt" "$dir/screen.txt" >&2 || fail "スクロール後の画面が期待と違う"
echo "スクロール: OK"

echo "== パニック処理"
cargo build --features panic-test
boot panic "panic-test"
finish_halted
grep "panicked" "$dir/serial.log"
expect_screen "panicked"
expect_screen "panic-test"

echo "== CPU 例外（未定義命令）"
cargo build --features ud-test
boot ud "rflags:"
finish_halted
expect "exception: #UD invalid opcode (vector 6)"
expect_screen "exception: #UD invalid opcode (vector 6)"
expect "error code: 0x0"
# 例外の前に出した ud2 のアドレスと、表示された RIP が一致する
address=$(sed -n 's/^ud2: \(0x[0-9a-f]*\).*/\1/p' "$dir/serial.log")
[ -n "$address" ] || fail "ud2 のアドレスが出ていない"
expect "rip:        $address  cs: 0x8"
expect_screen "rflags:"
grep "exception" "$dir/serial.log"

echo "== CPU 例外（ページフォルト）"
cargo build --features pf-test
boot pf "rflags:"
finish_halted
expect "exception: #PF page fault (vector 14)"
expect_screen "exception: #PF page fault (vector 14)"
expect "error code: 0x2"
# src/main.rs で書き込むアドレスと揃える
expect "address:    0xffff8000deadb000"
expect_screen "rflags:"
grep "exception" "$dir/serial.log"

echo "== CPU 例外（ダブルフォルト）"
cargo build --features df-test
boot df "rflags:"
finish_halted
expect "exception: #DF double fault (vector 8)"
expect_screen "exception: #DF double fault (vector 8)"
expect "error code: 0x0"
# src/main.rs で RSP に入れるアドレスと、push が書き込む8バイト下のアドレス
expect "rsp:        0xffff8000deadb000"
expect "address:    0xffff8000deadaff8"
expect_screen "rflags:"
grep "exception" "$dir/serial.log"

# target に検証用の機能を有効にした版を残さない
cargo build --quiet
echo "すべて成功"
