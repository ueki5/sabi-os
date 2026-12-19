# sabi-os

Rust で作る自作 OS。今は UEFI から起動し、ブートサービスを終了したあと、画面とシリアルに出力して停止するところまでできる。

## 環境

- Rust：rustup で管理する。版・ターゲット・部品は `rust-toolchain.toml` に書いてある
- QEMU と OVMF：`flake.nix` の devShell で入れる。初回だけ `direnv allow` を実行する（direnv を使わないときは `nix develop`）
- リンカー：proc-macro のビルドにホストの gcc を使う

## 使い方

```bash
cargo run                # ビルドして QEMU で起動する（シリアル出力は端末に出る）
cargo run -- -display none -serial stdio   # 画面なし。「--」の後は QEMU の引数
scripts/test-qemu.sh     # 起動・描画・パニック処理の自動検証
cargo fmt --check && cargo clippy -- -D warnings
```

カーネルは最後に `hlt` で止まるので、QEMU はウィンドウを閉じるか、端末の Ctrl+C で終える。

## 構成

- `src/main.rs`：エントリ、`ExitBootServices`、パニック処理
- `src/framebuffer.rs`：点・矩形・文字の描画
- `src/serial.rs`：COM1 への出力
- `scripts/run-qemu.sh`：QEMU の起動（`cargo run` の runner）
- `scripts/test-qemu.sh`：自動検証。ログと画面は `target/qemu-test/` に残る

## ドキュメント

設計の記録とロードマップは [docs/](docs/README.md) にある。
