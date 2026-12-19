#!/usr/bin/env bash
# カーネル（.efi）を QEMU + OVMF で起動する。cargo run から呼ばれる。
#
# 使い方: run-qemu.sh <efi ファイル> [QEMU の引数...]
#   引数を渡すと、既定の「-serial stdio」の代わりに使う。
#   SABI_WORK_DIR: ESP と UEFI 変数を置く場所（既定は target/qemu）
set -euo pipefail

if [ -z "${OVMF_CODE:-}" ] || [ -z "${OVMF_VARS:-}" ]; then
  echo "OVMF が見つかりません。direnv allow するか、nix develop の中で実行してください" >&2
  exit 1
fi

efi=$1
shift
[ $# -gt 0 ] || set -- -serial stdio

work=${SABI_WORK_DIR:-$(cd "$(dirname "$0")/.." && pwd)/target/qemu}
mkdir -p "$work/esp/EFI/BOOT"
cp "$efi" "$work/esp/EFI/BOOT/BOOTX64.EFI"
# UEFI 変数は書き換わるが、Nix ストアには書き込めないので複製する
install -m 644 "$OVMF_VARS" "$work/OVMF_VARS.fd"

# -accel: KVM が使えなければ TCG（ソフトウェア実行）に切り替わる。
#   kernel-irqchip=split は外さない。既定の on だと、OVMF がタイマー割り込みを待ったまま
#   高い確率で止まる（Core i7-12700F、Linux 6.8、QEMU 11.1.2、OVMF 202611 で確認）
# -no-reboot: トリプルフォルトなどで再起動を繰り返さず、QEMU を終了させる
exec qemu-system-x86_64 \
  -machine q35 -accel kvm,kernel-irqchip=split -accel tcg -cpu max -m 256M \
  -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" \
  -drive if=pflash,format=raw,file="$work/OVMF_VARS.fd" \
  -drive format=raw,file=fat:rw:"$work/esp" \
  -net none -no-reboot \
  "$@"
