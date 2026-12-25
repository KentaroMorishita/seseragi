# PostgreSQL application package

本章は標準ライブラリではない公式package `seseragi/postgres` の公開契約を定める。
全databaseを一つの`Database`型へ統合せず、PostgreSQLのparameter、row、transaction、
cursorの意味を保つ。wire protocolとhost driverはpackage APIではなくProvider実装の責務である。

## 16.1 identityとrequirement

applicationはmanifestで`seseragi/postgres`へdependencyを宣言し、export rootをimportする。
packageの`Postgres`型をEffect requirementの`postgres` fieldへ置く。

```seseragi
import * as postgres from "postgres"

pub effect fn main -> Unit
with postgres: postgres.Postgres
fails postgres.Error =
  // ...
```

version付きnominal identity `seseragi/postgres@VERSION::lib::Postgres`はProvider解決時だけ
stable service identity `seseragi/postgres::Postgres`へ投影する。package SemVerとProvider
Contract versionは独立であり、application sourceはprovider identity、entry module、host packageを
指定しない。

## 16.2 opaque resourceと値

`Postgres`、`Pool`、`Transaction`、`Cursor`、`Row`、`Value`、`Decoder<A>`、
`TransactionProgram<A>`はopaqueである。applicationはprovider handle、checked-out connection、
driver row、JavaScript objectを構築・検査・serializeできない。

`Config`は`connectionString: String`と正の`maxConnections: Int`を持つ。
`openPool`はcold Effectであり、成功したPoolをcurrent resource scopeへ登録する。明示的な
`closePool`とscope cleanupはidempotentで、transactionとcursorを接続より先に閉じる。

provider `seseragi/runtime-postgres#pg`は、切れた接続をpoolから外し、次の操作のために新しい接続を開く。
切れた接続を使っていた操作だけが`DriverFailure`になる。

`Value`は`textValue`、`intValue`、`floatValue`、`boolValue`、`bytesValue`、`nullValue`から
構築する。`Query`はSQL textと`Array<Value>`を分離する。値をSQL文字列へ暗黙補間する経路は
存在しない。parameterなしの場合は`emptyValues ()`を用いる。`floatValue`にはNaNと無限大も渡せる。

次の入力は、PostgreSQLへ送らずに`DriverFailure`とする。

- 空のSQLと、NULを含むSQL
- 空の`connectionString`と、NULを含む`connectionString`
- 1以上2147483647以下でない`maxConnections`と、`fetch`の`limit`

`Query`のSQL textは1つの文でなければならない。`;`で区切った複数の文は、PostgreSQLがどれも実行せずに拒み、
`DriverFailure`になる。

## 16.3 query resultとrow decode

`query pool query decoder`は`Effect<{ postgres: Postgres }, Error, QueryResult<A>>`を返す。
`QueryResult<A>`はdecoded `rows: Array<A>`、非負の`rowCount: Int`、PostgreSQL command tagの
`command: String`を持つ。

RowはJSONではない。`string`、`int`、`float`、`bool`、`bytes`は列名から
`Decoder<A>`を作る。`Decoder`は`Functor`と`Applicative`のinstanceを持ち、複数列は
`<$>`と`<*>`で通常のcurried constructorへ合成する。

```seseragi
fn person id: Int -> name: String -> active: Bool -> Person =
  Person { id: id, name: name, active: active }

fn personDecoder -> postgres.Decoder<Person> =
  person
  <$> postgres.int "id"
  <*> postgres.string "name"
  <*> postgres.bool "active"
```

decoderは、PostgreSQLの列の型を次のように読む。

| decoder | 読める列の型 |
| --- | --- |
| `int` | `smallint`、`integer`、`bigint`、`oid`。`real`と`double precision`も、値が整数なら読める |
| `float` | `real`、`double precision`、`smallint`、`integer`、`bigint`、`oid`。NaNと無限大も読める |
| `bool` | `boolean` |
| `bytes` | `bytea` |
| `string` | `text`などの文字列、`bigint`、上にないすべての型 |

`real`と`double precision`の値が整数でないとき、`int`は`IntOutsideRange`になる。

`numeric`、日時、`json`、配列など上にない型を`string`で読むと、PostgreSQLが返す文字列のままになる。
日時の書式は、接続の`DateStyle`などの設定に従う。ほかの型で読むには、SQLで`price::float8`のように変換する。
decoderが読まない列は、どの型でも行のdecodeに影響しない。

`Applicative.pure`はrowを読まずに値を返すDecoderを作る。`<*>`は同じrowに対して左から順に
Decoderを評価し、最初のdecode failureを返す。missing column、型不一致、Seseragi Int範囲外は
`RowDecodeFailure RowDecodeError`であり、JSON decoderのfield semanticsやtagged ADT wire形式を
流用しない。ProviderがContract外のclass instance等を返した場合はtyped decode errorではなく
provider boundary defectである。

## 16.4 transaction

`transactionQuery query decoder`はcold `TransactionProgram<QueryResult<A>>`を記述する。
`transaction pool program`を実行したときだけconnectionをcheckoutして`BEGIN`する。

`TransactionProgram`は`Functor`、`Applicative`、`Monad`のinstanceを持つ。`do`で複数の文をつなぎ、
前の文の結果を次の文で使える。

```seseragi
// 残高が足りるときだけ引き出し、引き出せたかを返す
fn withdraw id: Int -> amount: Int -> postgres.TransactionProgram<Bool> = do {
  found <- postgres.transactionQuery (selectBalance id) (postgres.int "balance")
  match arrays.get 0 found.rows {
    Just balance ->
      if balance >= amount then
        (\_ -> True) <$> postgres.transactionQuery (subtractBalance id amount) (pure ())
      else
        pure False
    Nothing -> pure False
  }
}
```

- `pure value`は、文を実行せずに`value`を返す。
- `flatMap f program`は、`program`が成功した後で`f`を呼び、その結果を同じtransactionで実行する。
  `program`が失敗したら`f`を呼ばない。
- `apply`は、左のprogramを先に実行する。
- `f`の中でdefectが起きても`ROLLBACK`する。
- 同じprogramを2回`transaction`に渡すと、2回実行する。

`transaction`は、programが`Left`や`Nothing`を値として返しても成功とし、`COMMIT`する。前の文の変更は残る。
書き込んだ後に、programの結果で変更を取り消すには`transactionEither pool program`を使う。

```seseragi
transactionEither<E, A> pool: Pool
  -> program: TransactionProgram<Either<E, A>>
  -> Either<E, A>
```

- programが`Right value`を返したら、`COMMIT`して`Right value`を返す。
- programが`Left reason`を返したら、`ROLLBACK`して`Left reason`を返す。これは成功であり、`Error`ではない。
- `Left`を返すのは、変更が残らないと言えるときだけである。
  接続が切れるなどして`ROLLBACK`に失敗しても、接続を閉じて`Left reason`を返す。`COMMIT`を送っていないので、
  変更は残らない。
- ほかの規則は、下の`transaction`と同じである。

```seseragi
// 引き出した後の残高が負なら、引き出しを取り消す
fn withdrawChecked id: Int -> amount: Int
  -> postgres.TransactionProgram<Either<String, Int>> = do {
  _ <- postgres.transactionQuery (subtractBalance id amount) (pure ())
  found <- postgres.transactionQuery (selectBalance id) (postgres.int "balance")
  match arrays.get 0 found.rows {
    Just balance ->
      if balance < 0 then pure (Left "insufficient")
      else pure (Right balance)
    Nothing -> pure (Left "no such account")
  }
}
```

`transaction`は次の規則に従う。

- program successでは`COMMIT`後にconnectionをreleaseして成功値を返す。
- typed failureでは`ROLLBACK`とreleaseを完了してから元のfailureを返す。`ROLLBACK`を送れないときは接続を
  閉じる。PostgreSQLは、接続が閉じたtransactionを取り消す。
- `COMMIT`が失敗したときは、接続を閉じて`DriverFailure`を返す。
- defectまたはcancellationでもmasked cleanupとして`ROLLBACK`とreleaseを行い、cancellationを
  `Error`へ変換しない。
- programの文がtransactionを終わらせたとき（`COMMIT`、`ROLLBACK`、`COMMIT AND CHAIN`など）は、
  `DriverFailure`とし、後の文を実行しない。その文が確定した変更は、失敗を返しても元に戻らない。
  Poolはその後も使える。
- programの文に`ROLLBACK AND CHAIN`を使ってはならない。`ROLLBACK TO SAVEPOINT`と区別できないため、
  Providerは見つけられない。
- commit / rollback / releaseは競合しても各transactionにつき一回だけ開始する。
- pool cleanupは未完了transactionをrollbackしてからpoolを閉じる。

applicationへraw `begin` / `commit` / `rollback` handleを公開しない。これらは
`seseragi/postgres::Postgres` Contractのoperationであり、package wrapperが上のresource規則へ
組み立てる。

## 16.5 cursor

`openCursor query pool`はPool配下のCursor resourceを取得する。`fetch limit decoder cursor`は
正の有限limit以下のrowだけをpullし、同じPostgreSQL decoderで`Array<A>`へ変換する。
`closeCursor`、scope cleanup、cancellation、pool closeはいずれもcursor close、checked-out
connection release、pool closeの順序を守る。

本章ではCursorを`Stream`であるとは扱わない。`std/stream`完成後だけ、同じfetch demandと
Cursor lifetimeを保つadapterを追加できる。現在のCursorをPromise列やunbounded bufferへ
読み替えてはならない。

## 16.6 failureとProvider境界

`Error`は回復可能なdriver failureを保持する`DriverFailure DriverError`と、application decodeの
`RowDecodeFailure RowDecodeError`からなる。DriverErrorはoperation、driver code、messageを保持する。
host throw / rejection、malformed envelope、invalid logical value、別providerのhandleはdefectであり、
driver messageから新しいtyped constructorを推測しない。

canonical Contractは`seseragi/postgres::Postgres@1.1`で、pool/query、transaction、cursorのoperationを
所有する。TypeScript Provider `seseragi/runtime-postgres#pg`は`pg`と`pg-cursor`をwrapし、独自wire
protocolを実装しない。driver packageはrelease artifactへbundleするが、application importと
lockfileのservice identityはbundle layoutに依存しない。
