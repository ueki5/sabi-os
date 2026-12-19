{
  description = "sabi-os の開発環境（QEMU と OVMF の版を固定する。Rust は rustup と rust-toolchain.toml で管理する）";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in
    {
      # リンカーはホストの gcc を使うので、C コンパイラを含まない mkShellNoCC にする
      devShells.${system}.default = pkgs.mkShellNoCC {
        # ホストと同じアーキテクチャだけの QEMU（全アーキテクチャ版より小さい）
        packages = [ pkgs.qemu_kvm ];

        # UEFI ファームウェア。scripts/ の起動スクリプトが参照する
        OVMF_CODE = pkgs.OVMF.firmware;
        OVMF_VARS = pkgs.OVMF.variables;
      };
    };
}
