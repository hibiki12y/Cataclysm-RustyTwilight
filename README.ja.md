# Cataclysm: Rusty Twilight

[English](README.md) · [한국어](README.ko.md) · [開発ガイド](docs/README.md)

Rusty Twilight は、Cataclysm: Bright Nights のゲームデータとルールを引き継いだ Rust 版です。
端末、ブラウザー、SDL2 のタイル画面で同じセーブデータを使用できます。

## 起動方法

Rust と Cargo をインストールし、リポジトリのルートで実行します。
標準機能は Rust 1.75 以降に対応しています。SQLite を含む機能には Rust 1.89 以降が必要です。

```sh
cargo run --release --locked -- --campaign --lang ja_JP --save twilight.json
```

端末は UTF-8 で、幅 56 桁、高さ 21 行以上に設定します。
日本語のゲームデータを表示するには、[翻訳カタログ](lang/README.md)をローカルに用意してください。
画面の一部は英語または韓国語です。

## ブラウザーで遊ぶ

```sh
cargo run --release --locked -- --web --lang ja_JP --save twilight.json
```

端末に表示される URL を同じ端末のブラウザーで開きます。既定のアドレスは
`http://127.0.0.1:8080/` です。サーバーを直接インターネットに公開しないでください。
同じセーブファイルを複数のプロセスから同時に書き換えないでください。

**U** でシナリオや職業、開始地点を選んでキャラクターを作成します。**P** でブラウザーに保存した
プリセットを読み込み、**R** でランダムに作成したキャラクターを編集できます。
**D** は既定のシナリオ、**O** はランダムなシナリオですぐにプレイを始めます。
既存のセーブを上書きする場合は確認画面が表示されます。同じコマンドで再起動し、**L** で続きを遊べます。

[公開ゲストロビー](https://crt.dream-journey.io/)では、アカウント登録やログインは不要です。
誰でも観戦できます。ブラウザーのセッションごとに最大 4 人のキャラクターを一時保存できます。
同じブラウザーで **L** を押すと再開できます。プレイヤーが切断してから 30 分後、またはサーバーの
再起動時に一時セーブが削除されます。**Delete temporary saves** を押すと、そのセッションのすべての
一時セーブが削除されます。共用端末では、ブラウザーに保存したプリセットも個別に削除してください。
サーバーを運用する場合は、[ゲストロビーの設定手順（韓国語）](docker/guests/README.md)を参照してください。

## タイル画面で遊ぶ

Debian または Ubuntu では、SDL2 と画像、フォント、音声の開発パッケージを用意します。

```sh
sudo apt-get install libsdl2-dev libsdl2-image-dev libsdl2-ttf-dev libsdl2-mixer-dev
cargo run --release --locked --features graphics -- --graphics --lang ja_JP
```

## 互換性とライセンス

[互換性テスト](tests/data/bn/README.md)は、旧エンジンで記録した結果を参照します。
以前の C++ 版は[保存したコミット](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69)で確認できます。
ゲームには CC BY-SA 3.0 が適用されます。各コンポーネントの条件は [LICENSE.txt](LICENSE.txt) を参照してください。
