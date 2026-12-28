# sabi-os

Rust で作る自作 OS（UEFI / x86-64）。

使い方は `README.md`、設計と予定は `docs/` にある（目次は `docs/README.md`）。作業の前に、関係する次の文書を読むこと。

- `docs/architecture.md`：現在の実装の全体像
- `docs/roadmap.md`：これから作るものと順番、未定の課題

## コマンド

direnv が効いていないシェルでは `nix develop -c <コマンド>` で実行する。

```bash
cargo run                                          # QEMU のウィンドウで起動（閉じるまで終わらない）
scripts/test-qemu.sh                               # 画面なしの自動検証（ログと画面は target/qemu-test/ に残る）
cargo fmt --check                                  # 整形の確認
cargo clippy -- -D warnings                        # 静的検査
cargo clippy --all-features -- -D warnings         # 静的検査（検証用の機能をすべて有効にした版）
```

## 作業の進め方

機能の追加・変更は「1 step = 1 テーマ」で進める。step 番号は `docs/stepNNN.md` の連番の続き。

1. **ブランチ**：main から `stepNNN` ブランチを作る
2. **設計**：実装の前に `docs/stepNNN.md` に設計を書き、ユーザーの合意を得る。構成は次のとおり
   - 冒頭：背景と、変更後にできること
   - `0. 方針として確定した事項`：決定事項の表
   - `1. 考慮点`：検討した論点・代替案と、その結論の理由
   - `2. 実装`：変更するモジュール、使う CPU・UEFI の仕組み
   - `3. 検証`：`scripts/test-qemu.sh` に加える確認と、完了の条件
   - `4. スコープ外（将来の課題）`：見送った事項
3. **実装と検証**：上の「コマンド」のうち `cargo run` 以外をすべて通す。見た目が変わるときは、ユーザーに `cargo run` での目視も頼む
4. **ドキュメントの更新**（実装と同じコミットに含める）
   - `docs/architecture.md` を変更後の状態に合わせる
   - `docs/roadmap.md`：step の状態を更新し、見送った課題を「未定の課題」に追記する
   - `docs/README.md` の step 一覧に追加する
5. **コミット・PR**：日本語のコミットメッセージで、step の内容を1行で表す。コミットと PR の作成はユーザーの指示があってから行う
6. **マージ後**：main に切り替えて最新化する（`git switch main && git pull --ff-only`）。`stepNNN` ブランチは、あとから差分を見られるよう、ローカル・リモートとも削除しない（PR のマージ時も削除しない）

## ドキュメントの規約

- `docs/architecture.md` は**常に main の最新の状態と一致させる**。現在の実装を知りたいときはこれを正とする
- `docs/stepNNN.md` は、その step で決めたこととその理由の記録。**マージ後は書き換えない**。後の step で撤回したときだけ、撤回された step 文書の冒頭と `docs/README.md` の一覧に「stepMMM で撤回」と注記する
- CLAUDE.md には作業の進め方と規約だけを書き、設計・実装の説明は docs に書く
- ドキュメントは日本語で書く

## 設計の規約

- Rust は stable の 1.95.0 に固定する（`rust-toolchain.toml`）。nightly の機能は使わない。必要になったら、先に stable での代替を検討してユーザーに相談する
- QEMU と OVMF は `flake.nix` の devShell で入れる。apt や `~/dotfiles` には追加しない
- crate は必要になった step で追加する。短く書けるものは自作する
- `ExitBootServices` の後は、UEFI のブートサービス（コンソール出力、メモリ確保など）を使わない。出力は `println!`（画面とシリアル）で行い、画面の準備の前は `serial_println!` を使う
- 異常が起きたら、原因をシリアルに出して停止する。黙って止まったり再起動したりしないようにする

## コーディング・検証の規約

- コメントは日本語で書く
- `unsafe` には、安全である理由を `SAFETY:` コメントで書く
- 画面に出るメッセージは英語（ASCII）で書く。フォントに漢字が無いため
- 画面の色と座標は `scripts/check-screen.py` でも照合している。`src/main.rs` の描画や `src/console.rs` の文字の大きさと位置を変えたら両方直す
- `scripts/run-qemu.sh` の `kernel-irqchip=split` を外さない（理由は `docs/step000.md` の 1.4）
- flake は git の管理下のファイルしか見ない。flake から参照するファイルを増やしたら、先に `git add` する
