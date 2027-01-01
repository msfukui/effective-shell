# effective-shell

Bash と Zsh に Matrix 風の文字の雨と花火を追加する Rust 製のツールです。macOS と Linux（WSL2 を含む）で、半角カタカナが1列幅の UTF-8・256色対応端末を推奨します。

## インストール

Rust stable と Cargo を用意し、[crates.io](https://crates.io/crates/effective-shell) からインストールします。WSL2 では Linux 側で実行してください。

```sh
cargo install effective-shell
```

GitHub の開発版を使う場合は次のコマンドを実行します。

```sh
cargo install --git https://github.com/msfukui/effective-shell.git --locked effective-shell
```

## 起動

```sh
effective-shell bash
effective-shell zsh
```

どちらか一方を実行してください。引数を省くと SHELL を使います。終了は空のプロンプトで Ctrl+D または `exit` です。

起動用ファイルは実行ファイルに埋め込まれ、起動時に専用の一時ディレクトリに展開されます。対話型の非ログインシェルとして、普段の ~/.bashrc または元の ZDOTDIR にある .zshenv と .zshrc を読み込みます。

## Matrix（既定）

```sh
effective-shell --theme matrix bash
```

黒い背景で緑の濃淡がよく見えます。端末の背景色やプロファイル設定は変更しません。

- 文字を打つと、白い先端に緑の尾を引いた半角カタカナ・数字・記号が降ります。素早く入力すると列が増えます。下端で残りの行が足りない場合は上端から続きを描画します。
- 左右キーや Ctrl+A、Ctrl+E で文字が入れ替わる緑の残像、Backspace で逆向きの雨、Ctrl+U で行に沿ったノイズ、Tab で横方向のスキャンが出ます。
- コマンド確定後はプロンプトが戻ると画面全体に雨が降ります。`true` では毎回ランダムな位置から最大約0.65秒の時間差で雨が降ります。幅80列なら40〜48列に白い先端と緑の尾が現れ、それぞれ異なる速さで落ちます。`false` で赤いノイズ、`clear` で密度の高い雨が見られます。
- 操作が約3秒途切れると、暗い緑の列が時折降ります。コンボの文字表示はありません。

## Fireworks（従来の花火）

```sh
effective-shell --theme fireworks bash
```

両テーマとも bash を zsh に置き換えて使えます。

1. `echo hello` を入力して少し待ちます。カーソルから火花が散り、右上にカウント、入力が約1.35秒途切れると中央に ALL CLEAR と合計が出ます。
2. 左右キー、Ctrl+A、Ctrl+E で水色の残像を、Backspace や Ctrl+U で吸い込みを、Tab で光の波を確認できます。
3. 文字キーを押し続けると25・50・100文字で NICE!、GREAT!!、AWESOME!! が表示され、画面下部から6か所の噴水状の火花が左右に広がります。
4. `true` で緑、`false` で赤の花火が出ます。`clear` などの画面消去を検出すると噴水も出ます。
5. Vim を開くとシェル側の演出が止まります。Vim 内の演出には別途 effective-vim を使ってください。

## ビルドとテスト

リポジトリ直下で Rust と Cargo を使ってビルドできます。テストでは Python 3、Bash、Zsh、Vim も使います。

```sh
cargo build --release --locked
cargo test --locked
export EFFECTIVE_BINARY=target/release/effective-shell
python3 tests/shell.py
EFFECTIVE_THEME=fireworks python3 tests/shell.py
```


## 表示と入力について

- 起動時に端末からカーソル位置を取得し、起動前の出力（fortune など）が残っている行には演出を描きません。カーソル位置を取得できない場合と端末サイズ変更後は、次のプロンプトで表示位置を合わせるため画面を1ページ分スクロールします。
- 疑似端末の出力を vt100 で追跡し、カーソル位置を避けて文字の上に雨や花火を描きます。演出が通り過ぎると、元の文字・文字色・背景色・装飾を復元します。絵文字や特殊な制御シーケンス、フォントの文字幅によっては表示がずれる場合があります。
- 入力数はキー入力からの推定です。貼り付けや補完、IME では実際の文字数と異なることがあります。ブラケットペーストを検出した場合は次のプロンプトまで演出を止めます。
- コマンド確定時に入力演出を止め、シェルのプロンプトフックで再開します。入力のログは作りません。シェル自体の履歴設定は有効です。独自キーバインドやシェル拡張が開く入力欄の種類までは判別できません。

## License

[MIT](LICENSE) © 2027 msfukui
