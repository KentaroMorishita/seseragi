# ロードマップ

このページは、Seseragi のこれからの予定を、コンパイラーの開発に参加する人向けにまとめたものです。いまの状況は [STATUS](./STATUS.md) を見てください。

残っている作業は、GitHub の各マイルストーンと関連する Issue で確認できます。

## いまの目標

TypeScript ターゲットで使える言語機能と標準ライブラリを、ネイティブターゲットでも同じように使えるようにします。
生成したネイティブバイナリは、Bun・Node.js・TypeScript のランタイムなしで動きます。利用者に Rust の所有権のような注釈を書かせることはしません。

ブラウザの UI は、これからも TypeScript ターゲットが担当します。ネイティブで GUI を作る予定はありません。

全体の進み具合は [#809](https://github.com/KentaroMorishita/seseragi/issues/809) で追っています。

## マイルストーン

| マイルストーン | ゴール | 状況 |
| --- | --- | --- |
| [M1 言語機能と公式サンプル](https://github.com/KentaroMorishita/seseragi/milestone/1) | Web UI 以外の公式サンプルがすべてネイティブで動き、`seseragi run --target native` が使える | 完了 |
| [M2 CLI ツールが書ける](https://github.com/KentaroMorishita/seseragi/milestone/2) | ファイル・プロセス・テキスト・正規表現・日時・テストなどがネイティブで使える | 全 Issue 完了 |
| [M3 サーバーと並行処理](https://github.com/KentaroMorishita/seseragi/milestone/3) | HTTP・WebSocket・Effect の並行処理・Stream がネイティブで使える | 全 Issue 完了。既定のクライアントの TLS 対応は別途進行中 |
| [M4 WASM と外部連携](https://github.com/KentaroMorishita/seseragi/milestone/4) | Seseragi プログラムを WASM で動かせる範囲を広げ、ネイティブで外部関数やデータベースを使えるようにする | 進行中。Rust を介した `foreign` の呼び出しと、SQLite・Postgres の外部実装との接続に対応 |

## 現在の作業

[開発状況](./STATUS.md)に、ネイティブで使える機能と試験例をまとめています。
M4 で残る課題は、[外部の Rust 実装に入力ストリームを渡す方法（#1106）](https://github.com/KentaroMorishita/seseragi/issues/1106)と、[呼び出し後もホストが保持するコールバックの寿命管理（#1695）](https://github.com/KentaroMorishita/seseragi/issues/1695)です。

[HTTPS・WSS クライアントの対応（#1438）](https://github.com/KentaroMorishita/seseragi/issues/1438)では、ツールチェーンに同梱する公式プロバイダーで TLS を扱います。既定の実装を切り替える前に、Rust ABI で HTTP の値と送信本文を受け渡せるようにします。

### 完了した分野別の取りまとめ

| Issue | 分野 |
| --- | --- |
| [#811](https://github.com/KentaroMorishita/seseragi/issues/811) | 言語機能 |
| [#812](https://github.com/KentaroMorishita/seseragi/issues/812) | 標準モジュール |
| [#813](https://github.com/KentaroMorishita/seseragi/issues/813) | I/O・時刻・並行処理・provider |
| [#814](https://github.com/KentaroMorishita/seseragi/issues/814) | 外部ホストとの境目（`foreign`、callback、ハンドル） |
| [#815](https://github.com/KentaroMorishita/seseragi/issues/815) | program WASM と TypeScript の UI |
| [#817](https://github.com/KentaroMorishita/seseragi/issues/817) | CLI・LSP・開発の流れ |

## TypeScript ターゲットで続けること

ネイティブの作業と並行して、TypeScript ターゲットでも次を進めます。

- 点検で見つかった、診断・標準ライブラリ・文書の改善（[#1274](https://github.com/KentaroMorishita/seseragi/issues/1274)）
- TypeScript の既存コードや npm パッケージとの連携の拡充

## 進め方

- 機能ごとに、TypeScript とネイティブで同じ出力になることを fixture で確かめます
- 型の付いたプログラムをランダムに作って両方で実行する差分テスト（`crates/seseragi-cli/tests/differential.rs`）で、fixture に書いていない組み合わせのずれも探します
- CLI・LSP・Playground は同じコンパイラー本体を使います。言語の機能を足したら、これらからも同じように使えるようにします

## このページの直し方

マイルストーンを閉じたとき、または新しいマイルストーンを作ったときに、上の表を直します。Issue の番号を一覧として書き足すことはしません。
