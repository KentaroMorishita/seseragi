# 開発状況

このページは、Seseragi のいまの実装状況を、コンパイラーの開発に参加する人向けにまとめたものです。
言語の使い方は[ドキュメントサイト](https://seseragi-docs.vercel.app/)、言語の決まりは[言語仕様](./spec/README.md)、
これからの予定は[ROADMAP](./ROADMAP.md)を見てください。

最終更新: 2026-12-12

## ひと目で

| 部分 | 状況 |
| --- | --- |
| 言語仕様 | 全章の初稿があります。実装しながら直しています |
| TypeScript ターゲット | 日常的に使える状態です。README とドキュメントサイトに載せた機能はすべて動きます |
| ネイティブターゲット（Rust） | 開発中です。公式サンプル24本のうち、画面を持たない18本すべてが動きます。HTTP のクライアントとサーバー、Server-Sent Events、WebSocket のクライアントとサーバーは動きます |
| CLI | `run`・`build`・`dev`・`test`・`format`・`lint` などが使えます |
| エディター | VS Code 拡張と LSP があります |
| Playground | ブラウザで書いて実行できます。Tour もあります |

## TypeScript ターゲット

コンパイラーは Rust で書かれていて、TypeScript を生成します。生成したコードは Bun・Node.js・ブラウザで動きます。

使える主な機能は次のとおりです。

- ADT、struct、レコード、newtype、パターンマッチ（網羅性の検査つき）
- ジェネリクス、型クラス（trait と instance）、`deriving`
- `Maybe`・`Either`・Effect と `do` 記法、型で表した失敗
- Signal と、Signal を使った Web UI
- モジュール、パッケージ、ロックファイル
- TypeScript の関数を呼ぶ `foreign` と、`.d.ts` からの binding 生成

仕様10章の標準モジュールは、TypeScript ターゲットで使えます。仕様と実装の細かなずれは、[#1274](https://github.com/KentaroMorishita/seseragi/issues/1274) の子 Issue で追っています。

## ネイティブターゲット

TypeScript ターゲットと同じプログラムを、Bun や Node.js なしで動くネイティブバイナリにする作業を進めています。
全体の進み具合は [#809](https://github.com/KentaroMorishita/seseragi/issues/809) で追っています。

`seseragi run`・`build`・`dev` に `--target native` を付けると、ネイティブでビルドして実行できます。

ネイティブで使えるもの:

- 言語機能（M1）: 公式サンプルが使う機能すべて
- CLI ツールに要るもの（M2）: ファイル・プロセス・テキスト・正規表現・日時・テストなど
- 並行処理（M3）: Fiber と Deferred、Effect の race・parallel・並行 traverse、Effect の service と provide、`std/queue`、`std/semaphore`、Stream の作成・変換・終端操作と zip・merge・buffer
- HTTP（M3）: `std/http` のクライアントと multipart、`std/http/server` のサーバー（listen・serveOnce・close、Stream で返すレスポンス）、`std/sse` の Server-Sent Events（イベントの組み立てと符号化、HTTP のイベントからの読み取り、Stream で返すレスポンス）、`std/websocket` のクライアント（ws の接続、テキストとバイト列の送受信、サブプロトコル、close）、`std/websocket/server` のサーバー（listen・closeServer）

### 外部の Rust 実装とデータベース

ネイティブでは、依存パッケージに含まれる Rust 実装（プロバイダー）を選べます。
[外部プロバイダーの試験例](../crates/seseragi-cli/tests/native_external_provider.rs)で、次の操作を確認できます。

- SQLite と Postgres は、外部実装を通してクエリを実行し、結果の行を読み取り、トランザクションを扱えます。Postgres では接続プールとカーソルも使えます。試験例はメモリ上で動くテスト用の実装を使います。
- 時刻・乱数・ファイル操作では `Clock`、`TimeZones`、`Entropy`、`Random`、`FileSystem` 、通信では `HttpServer`、`WebSocketClient`、`WebSocketServer` の外部実装を選べます。
- 子プロセスの `runCaptured`、`runInherited`、`runStreaming` は、外部実装でも使えます。外部実装が `runStreaming` の入力ストリームに対応していなければ、`main` の前に終了コード 2 で止まります。

外部の `HttpClient#exchange` は未対応です。リクエスト本文や子プロセスの標準入力をストリームとして外部実装に渡すため、[Rust ABI に `Attachment` を追加する予定です（#1106）](https://github.com/KentaroMorishita/seseragi/issues/1106)。

既定のクライアントは `https://` と `wss://` に未対応です。ランタイムに通信路だけを登録することはできません。[TLS 対応（#1438）](https://github.com/KentaroMorishita/seseragi/issues/1438)では、入力ストリームの受け渡しと HTTP の値の変換を実装した後、ツールチェーンに同梱する公式プロバイダーに切り替えます。証明書の検証では既定で同梱の認証局だけを信頼します。

### 外部関数とコールバック

ネイティブでは TypeScript や JavaScript のモジュールを読み込みません。
`foreign` で宣言した関数を使うには、`seseragi.toml` の `[foreign.native]` に橋渡しをする Rust クレートを指定します。
使うメンバーに橋渡しの設定がなければ、ビルド時にエラーになります。

ホストのオブジェクトはハンドルを通して操作できます。コールバックを呼べるのは、橋渡しをする関数が戻るまでです。
呼び出し後もホストがコールバックを保持する宣言（`until-settled`・`retained`）は、TypeScript ターゲットでだけ使えます。native ターゲットへの対応は[#1695](https://github.com/KentaroMorishita/seseragi/issues/1695)で進めています。
詳しくは[仕様 7.16](./spec/07-typescript-interop.md#716-native-ターゲットの-foreign)と[外部関数の試験例](../crates/seseragi-cli/tests/native_foreign_bridge.rs)を参照してください。

### 公式サンプルの状況

`examples/samples` の24本を、ネイティブでビルドして、期待する出力と比べた結果です。

| 状況 | 本数 | 内容 |
| --- | --- | --- |
| 動く（TS と出力が一致） | 18 | 画面を持たないサンプルすべて。`std/web/html` で HTML を文字列にする html-components を含みます |
| ブラウザー専用（ネイティブの対象外） | 6 | `std/web/dom` で画面を動かすサンプル。TypeScript ターゲットが担当します |

### TS とネイティブの一致を確かめる方法

- `examples/spec/fixtures/rust-backend/` の fixture は、Bun・Node.js・ネイティブの出力を、同じ期待値と比べています
- 型の付いたプログラムをランダムに作って両方で実行し、結果を比べる差分テストがあります（`crates/seseragi-cli/tests/differential.rs`）

## 開発用ツール

| ツール | 状況 |
| --- | --- |
| CLI | `new`・`run`・`build`・`dev`・`lock update`・`test`・`benchmark`・`format`・`lint`・`doc --test`・`dts convert` |
| LSP | 同じコンパイラー本体で、エディター上にエラーを表示します |
| フォーマッター | `seseragi format` で整形できます。スタイルの設定はありません |
| VS Code 拡張 | GitHub Releases の VSIX からインストールできます。LSP を同梱しています |
| Playground | コンパイラーを WASM にしてブラウザで動かしています。Tour と公式サンプルを開けます |

## 関連する文書

- [IMPLEMENTATION](./IMPLEMENTATION.md): コンパイラーの内部構成
- [変更に合わせて実行するチェック](./SCOPED_CHECKS.md): 変更に応じてどのチェックを実行するか
- [RELEASE](./RELEASE.md): リリースの手順
- [SPEC_COVERAGE](./SPEC_COVERAGE.md): 仕様で決まっている機能と、採用しないと決めた機能の一覧

## このページの直し方

マイルストーンを閉じたとき、または公式サンプルの数や動く本数が変わったときに直します。サンプルの本数は、`seseragi run --target native` で実際に実行した結果から書きます。
