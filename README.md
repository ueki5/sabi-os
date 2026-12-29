# sabi-os

Rust で作る自作 OS。今は UEFI から起動し、ブートサービスを終了したあと、画面とシリアルに出力し、タイマー割り込みで起動してからの秒数を数えるところまでできる。

## セットアップ

### 先に必要なもの

| もの | 用途 |
|---|---|
| Nix（flakes を有効にする） | QEMU と OVMF を `flake.nix` の devShell で入れる |
| direnv と nix-direnv | フォルダに入ると devShell を読み込む（使わないときは `nix develop`） |
| rustup | `rust-toolchain.toml` に書いた版・ターゲット・部品を、初回のビルド時に自動で入れる |
| gcc | proc-macro のビルドに使うリンカー |
| python3 | `scripts/test-qemu.sh` が画面の照合に使う |

dotfiles を使うPCでは、Nix を入れたあと、`hm-mgr switch` で direnv が、`dev-setup` で rustup と gcc が入る。

### clone から起動確認まで

```bash
git clone git@github.com:ueki5/sabi-os.git
cd sabi-os
direnv allow            # 初回だけ。QEMU と OVMF が入る
scripts/test-qemu.sh    # 初回は Rust も入る。「すべて成功」と出れば準備完了
```

初回は、展開後の大きさで QEMU に約 1.5GB、Rust に約 1.6GB を使う。

### KVM

`/dev/kvm` を読み書きできないときは、TCG（ソフトウェア実行）に切り替わって遅くなる。KVM を使うには、ユーザーを `kvm` グループに加えてログインし直す。

```bash
sudo usermod -aG kvm $USER
```

## 使い方

```bash
cargo run                # ビルドして QEMU で起動する（シリアル出力は端末に出る）
cargo run -- -display none -serial stdio   # 画面なし。「--」の後は QEMU の引数
scripts/test-qemu.sh     # 起動・GDT と TSS・描画・スクロール・タイマー・パニック処理・CPU 例外の表示の自動検証
cargo fmt --check && cargo clippy -- -D warnings
```

カーネルは終了せず、割り込みを待ち続けるので、QEMU はウィンドウを閉じるか、端末の Ctrl+C で終える。

## 構成

- `src/main.rs`：エントリ、`ExitBootServices`、パニック処理
- `src/gdt.rs`：自前の GDT への切り替えと、TSS・専用スタックの登録
- `src/interrupts.rs`：自前の IDT と CPU 例外の表示
- `src/apic.rs`：Local APIC の設定と、タイマーの較正・開始
- `src/timer.rs`：タイマー割り込みの回数と秒数
- `src/console.rs`：画面への文字出力とスクロール（`println!`）、右上の秒数の表示
- `src/framebuffer.rs`：点・矩形・文字の描画
- `src/serial.rs`：COM1 への出力
- `src/port.rs`：I/O ポートの読み書き
- `scripts/run-qemu.sh`：QEMU の起動（`cargo run` の runner）
- `scripts/test-qemu.sh`：自動検証。ログと画面は `target/qemu-test/` に残る
- `scripts/check-screen.py`：保存した画面の照合と文字の読み取り（`test-qemu.sh` から呼ぶ）

## ドキュメント

設計の記録とロードマップは [docs/](docs/README.md) にある。
