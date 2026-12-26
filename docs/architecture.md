# sabi-os 実装の全体像

現在の実装の説明。常に main の最新の状態と一致させる。決めた理由は各 step の設計記録（`stepNNN.md`）にある。

## 1. 起動の流れ

カーネルは1つの UEFI アプリ（`.efi`）で、ブートローダーを別に持たない。

```
OVMF（UEFI ファームウェア）
  → EFI/BOOT/BOOTX64.EFI（= sabi-os.efi）を読み込む
  → efi_main
      1. COM1 を初期化する
      2. GOP からフレームバッファの情報を取り出す
      3. ExitBootServices でブートサービスを終える
  → kernel_main（ここから UEFI に頼らない）
      4. 自前の GDT に切り替える（割り込みも禁止する）
      5. 背景・3色の矩形・「Hello, sabi-os!」を描く
      6. シリアルに解像度と「boot ok」を出す
      7. 割り込みを禁止して hlt で停止する
```

## 2. モジュール

| ファイル | 役割 |
|---|---|
| `src/main.rs` | エントリ（`efi_main`）、`kernel_main`、停止（`halt`）、パニック処理 |
| `src/gdt.rs` | 自前の GDT の定義と切り替え |
| `src/framebuffer.rs` | フレームバッファへの描画（`FrameBuffer`・`Color`） |
| `src/serial.rs` | COM1 への出力（`serial_println!`） |

## 3. 画面

`FrameBuffer` は、GOP の現在のモードのアドレス・解像度・stride・画素形式を控えたもの。ブートサービスの終了後も使える。

- 画素の位置は `y * stride + x` で求める。stride（1行の画素数）は横の解像度より大きいことがある
- 対応する画素形式は RGB と BGR（1画素 32bit）。それ以外は `from_gop` でパニックする
- `from_gop` でバッファの大きさを確かめ、`put_pixel` で座標の範囲を検査する。はみ出した部分は描かない
- 書き込みには `write_volatile` を使う
- 文字は `font8x8` の 8×8 ビットマップを整数倍に拡大して描く。ASCII だけに対応し、それ以外は `?` になる。改行は扱わない

## 4. シリアル

COM1（I/O ポート `0x3f8`）を 115200bps・8N1 で使う。割り込みは使わず、送信バッファが空くまで待って1バイトずつ書く。`\n` は `\r\n` にして送る。

UEFI にもメモリ確保にも頼らないので、ブートサービスの終了後やパニック中でも使える。

## 5. 異常時の動作

| 異常 | 動作 |
|---|---|
| Rust のパニック | 場所と内容をシリアルに出し、`cli` と `hlt` で停止する |
| CPU 例外 | 自前の IDT が無いため、内容を表示できない。UEFI の IDT は自前の GDT に無いセレクタを指すので、トリプルフォルトになり、`-no-reboot` で QEMU が終了する |

## 6. メモリ

メモリは管理していない。ヒープも無い。

- `ExitBootServices` が返すメモリマップは、受け取るだけで使っていない
- ページテーブル・IDT・スタックは、UEFI が用意したものをそのまま使っている。これらが置かれた領域は、自前のものに切り替えるまで再利用できない

### GDT

`src/gdt.rs` の `static` な配列で、カーネルのイメージの中にある。

| セレクタ | 内容 | 使うレジスタ |
|---|---|---|
| `0x00` | null | FS・GS |
| `0x08` | カーネルコード（64bit） | CS |
| `0x10` | カーネルデータ | DS・ES・SS |

## 7. 開発環境

| もの | 版の管理 |
|---|---|
| Rust（1.95.0）・`x86_64-unknown-uefi` ターゲット | `rust-toolchain.toml`（rustup） |
| QEMU・OVMF | `flake.nix` と `flake.lock`（Nix の devShell） |
| crate | `Cargo.toml` と `Cargo.lock` |

devShell は環境変数 `OVMF_CODE` と `OVMF_VARS` でファームウェアの場所を渡す。

| crate | 用途 |
|---|---|
| `uefi` | エントリ、GOP、ExitBootServices |
| `font8x8` | 文字のビットマップ |

### 起動スクリプト

`cargo run` は、`.cargo/config.toml` の設定で `scripts/run-qemu.sh` を呼ぶ。

1. `target/qemu/esp/` に `.efi` を `EFI/BOOT/BOOTX64.EFI` として置く（QEMU がこのフォルダを FAT のディスクとして見せる）
2. UEFI 変数のファイルを複製する（Nix ストアには書き込めないため）
3. QEMU を起動する。KVM が使えなければ TCG（ソフトウェア実行）に切り替わる

`cargo run -- <引数>` の引数は QEMU に渡り、既定の `-serial stdio` の代わりになる。

## 8. 検証

`scripts/test-qemu.sh` が QEMU を画面なしで2回起動する。

| 起動 | 確かめること |
|---|---|
| 通常 | 30秒以内にシリアルへ `boot ok` が出る。画面を保存し、決めた座標の色と文字の形が期待どおりである。セグメントレジスタと GDT の大きさが自前の GDT のものである |
| `panic-test` 機能 | 描画の後にわざとパニックし、内容がシリアルに出る。再起動せず、CPU が `hlt` で停止している |

`no_std`・`no_main` のため、`cargo test` は使わない。
