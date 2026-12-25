# Seseragi 言語仕様

このディレクトリは Seseragi 言語の正本です。

仕様は、特定のコンパイラ実装、出力言語、ランタイムライブラリに依存しません。
実装がこの文書と異なる場合は、実装の挙動ではなくこの文書を基準にします。

## 仕様の読み方

- [開発状況――いま動くものと動かないもの](./STATUS.md)
- [ロードマップ――これからの予定](./ROADMAP.md)
- [仕様の章をまたぐ確認](./SPEC_AUDIT.md)
- [仕様索引・feature map・cross-cutting invariants](./spec/README.md)
- [仕様で決まっていること](./SPEC_COVERAGE.md)
- [コンパイラーの構成](./IMPLEMENTATION.md)
- [Local Web Getting Started](./GETTING_STARTED.md)
- [はじめての CLI ツール](./GETTING_STARTED_CLI.md)
- [言語の定義と設計原則](./spec/00-language.md)
- [字句・構文・演算子](./spec/01-syntax.md)
- [型システム](./spec/02-types.md)
- [データ・式・パターン](./spec/03-data-and-expressions.md)
- [型クラスとdo notation](./spec/04-type-classes.md)
- [失敗・Effect・Signal](./spec/05-effects.md)
- [Seseragiモジュール](./spec/06-modules-and-interop.md)
- [TypeScript interop](./spec/07-typescript-interop.md)
- [`.d.ts` からのbinding生成](./spec/08-dts-conversion.md)
- [標準ライブラリの契約](./spec/09-standard-library.md)
- [標準ライブラリsurface](./spec/10-library-surface.md)
- [packageとproject layout](./spec/11-packages-and-projects.md)
- [Parser・formatter・language server契約](./spec/12-tooling.md)
- [フォーマッターの整形規則](./FORMATTER_LAYOUT.md)
- [pure HTML treeとDOM renderer](./spec/13-web-ui.md)
- [性能モデルと最適化境界](./spec/14-performance.md)
- [Runtime Provider Contract](./spec/15-runtime-providers.md)
- [PostgreSQL application package](./spec/16-postgresql-package.md)
- [SQLite application package](./spec/17-sqlite-package.md)
- [外部型意味論の共通境界](./spec/18-semantic-interop.md)
- [D1 package](./spec/19-d1-package.md)
- [Runtime Provider authoring guide](./PROVIDER_AUTHORING.md)
- [Appendix A: 文法要約](./spec/grammar.md)

## 開発に参加する人向けの文書

- [リリースの手順](./RELEASE.md)
- [変更に合わせて実行するチェック](./SCOPED_CHECKS.md)
- [Issue の書き方](./ISSUE_GUIDE.md)
- [Showcase の品質の基準](./SHOWCASE_QUALITY.md)
- [実行環境の脅威モデル](./threat-model.md)
- [Rust バックエンドの設計と対応範囲](./architecture/rust-backend.md)
- [API ドキュメントの出力](./architecture/api-document.md)
- [見送った案と、その理由](./architecture/decisions.md)

`reviews/` には、Playground の Showcase を承認したときの記録と画面の画像だけを置いています。
各サンプルの `showcase-review.json` がこれを参照し、Playground のテストが中身を確かめます。

過去の作業の記録（Issue ごとのレビューや実験のメモ）は、ここに置きません。
以前に置いていた記録は、Git の履歴から読めます。

## 規範性

本文中の「〜である」「〜しなければならない」は規範です。「例」は規範を
説明するコードであり、例だけから別の規則を推測してはなりません。

仕様に書かれていない構文や暗黙変換は存在しません。将来の拡張候補はこの正本へ
混ぜず、採用時に意味・型付け規則・失敗条件を同時に追加します。

## 実行可能な設計example

刷新後の言語で自然に書けるべきprogramを [`examples/spec/`](../examples/spec/) に置きます。
これは現行compilerの対応状況ではなく、新実装のconformance targetです。意味が本文と衝突する
場合は本文を正とし、exampleと仕様を同じ変更で同期します。

## ドキュメントサイトの終了

2026-10-12のオーナー判断で、ドキュメントサイトの制作と公開を終了しました。
サイト実装、編集・設計資料、専用CIを撤去し、PR #780とDocs関連の未完了Issueを
クローズしています。旧サイトの再構築やroot domainへの切替は予定していません。
言語仕様は引き続き`docs/spec/`を正本とし、Playground、Tour、実行サンプルと
ローカル開発手順は継続します。過去のサイト検証記録は当時の履歴です。
