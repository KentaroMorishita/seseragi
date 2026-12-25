# D1 package

この章は、公式 package `seseragi/d1` を定めます。Cloudflare Workers の上で、D1 データベースを使うための package です。標準ライブラリではありません。

値、行、decoder の書き方は `seseragi/sqlite`（17 章）と同じです。違いは次の2つです。

- program は接続を開きも閉じもしません。データベースはホストが渡します。
- 途中に処理をはさむ transaction はありません。まとめて取り消す単位は `batch` です。

## 使い方

```seseragi
import { D1, Error, Statement, execute, intValue, textValue } from "d1"
import * as effects from "std/effect"

pub effect fn addOrder id: Int -> name: String -> Int with d1: D1 fails Error = do {
  saved <- execute (Statement {
    sql: "insert into orders(id, name) values (?, ?)",
    values: [intValue id, textValue name],
  })
  effects.succeed saved.changes
}
```

field 名は `d1` です。ホストも同じ名前でデータベースを渡します。一つの Runtime で使えるデータベースは一つです。

```js
const runtime = await create({ bindings: { d1: env.DB } })
```

使えるのは、`--host-target workers` の Host Embedding（11.14）だけです。ほかの target には provider がなく、`SES-K0201` でビルドを止めます。

## 操作

| 関数 | 結果 |
| --- | --- |
| `query statement decoder` | 行を decoder で読んだ `QueryResult<A>` |
| `execute statement` | `changes` と `lastInsertRowId` |
| `batch statements` | 文と同じ順の `BatchResult` の一覧 |
| `batchRows decoder result` | `BatchResult` の行を decoder で読んだ `Either` |

- `batch` は文を順に実行します。すべて成功するか、すべて取り消します。行を返す文も入れられます。
- 空の一覧を渡した `batch` は、データベースを呼ばずに空の一覧を返します。
- `sql` には文を一つだけ書きます。複数の文は `batch` に渡します。
- `lastInsertRowId` は、rowid が安全な整数の範囲を超えると 0 です。
- 送った文は途中で取り消せません。Effect を取り消しても、D1 の応答を待ちます。`execute` と `batch` は、取り消した後でも成功していることがあります。

## 値

- 値は SQL の `?` に渡します。SQL の文字列へ埋め込みません。
- `NaN` と無限大は渡せません。文を送る前に `DriverFailure` で失敗します。`batch` では、どの文も実行しません。
- `Bool` は 0 と 1 で保存します。
- D1 は、渡した数値をすべて `REAL` として扱います。`INTEGER` の列へ書けば整数になります。型のない列や式では実数のままです。
- 安全な整数の範囲を超える `INTEGER` を `int` で読むと、`IntOutsideRange` で失敗します。`float` で読むと、近い値に丸められます。
- 一つの行に同じ名前の列があると、最後の列だけが残ります。SQL で別名を付けてください。

## 失敗

- `DriverFailure` は、D1 が返した失敗です。`operation`、`code`、`message` を持ちます。
  - `code` は、`SQLITE_CONSTRAINT_NOTNULL` のような SQLite の番号の名前です。D1 が示さないときは `D1_ERROR` です。
  - `batch` のどの文が失敗したかは、D1 が知らせないので分かりません。
- `RowDecodeFailure` は、行が decoder と合わないことを表します。`batchRows` は同じ理由を `Left` で返します。

## Provider

Contract は `seseragi/d1::D1@1.0` です。Workers の provider は `seseragi/runtime-workers#d1` で、manifest に Binding の種類 `cloudflare-d1` を書きます（15.63）。
