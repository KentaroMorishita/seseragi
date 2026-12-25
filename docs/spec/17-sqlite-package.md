# SQLite application package

本章は標準ライブラリではない公式package `seseragi/sqlite` の公開契約を定める。
SQLiteの単一connection、file / memory database、parameter binding、transaction、busy failureを
保持し、PostgreSQLや将来のdatabase packageと万能な`Database` APIへ統合しない。

## 17.1 identityとrequirement

applicationはmanifestで`seseragi/sqlite`へdependencyを宣言し、export rootをimportする。
packageの`Sqlite`型をEffect requirementの`sqlite` fieldへ置く。

```seseragi
import * as sqlite from "sqlite"

pub effect fn main -> Unit
with sqlite: sqlite.Sqlite
fails sqlite.Error =
  // ...
```

version付きnominal identity `seseragi/sqlite@VERSION::lib::Sqlite`はProvider解決時だけ
stable service identity `seseragi/sqlite::Sqlite`へ投影する。package SemVerとProvider
Contract versionは独立で、application sourceはprovider identityやentry moduleを指定しない。

## 17.2 databaseとparameter

`Sqlite`、`Database`、`Transaction`、`Row`、`Value`、`Decoder<A>`、
`TransactionProgram<A>`はopaqueである。`openMemory busyTimeoutMillis`はconnection所有の
in-memory databaseを開く。`openFile FileConfig`はfilename、readOnly、create、
busyTimeoutMillisを明示する。filenameはprocess Providerのpath境界で解釈し、working directoryや
symlinkを言語仕様から推測しない。portableな`std/path`型が利用可能になるまではraw Stringである。

`Statement`はSQL textと`Array<Value>`を分離する。値は`textValue`、`intValue`、
`floatValue`、`boolValue`、`bytesValue`、`nullValue`から構築し、SQL文字列へ暗黙補間しない。
BoolはSQLite integer 0 / 1へ写像する。`floatValue`の値は、小数部がなくてもSQLiteの実数として渡す。
`query`は全logical rowをsnapshot copyし、`execute`は非負のchangesとSeseragi Int範囲内の
lastInsertRowIdを返す。

SQLiteが受け取れない値や、一部だけが実行される文は、実行せずに`DriverFailure`とする。

- `sql`は、ちょうど1つの文でなければならない。後ろの空白、コメント、`;`は書ける。空のSQLと、NULを含むSQLも
  失敗する。
- `values`の数は、文が受け取るparameterの数と同じでなければならない。
- NaNは渡せない。無限大は渡せる。
- `openFile`は、空のfilename、`:memory:`、NULを含むfilename、`readOnly`と`create`がともに`True`の
  設定を受け付けない。
- busyTimeoutMillisは、0以上2147483647以下でなければならない。

`execute`で追加した行のrowidがSeseragi Int範囲外のときは、行を追加した後に`DriverFailure`となる。
SQLiteは、行を追加しない文の後も前のrowidを返す。そのため、範囲外のrowidが前と同じときは失敗せず、
lastInsertRowIdを0とする。消した行を同じrowidで追加し直したときも、この扱いになる。

## 17.3 row decode

RowはJSONではない。`string`、`int`、`float`、`bool`、`bytes`は列名から
`Decoder<A>`を作る。`Decoder`は`Functor`と`Applicative`のinstanceを持ち、複数列は
`<$>`と`<*>`で通常のcurried constructorへ合成する。

```seseragi
fn person id: Int -> name: String -> active: Bool -> Person =
  Person { id: id, name: name, active: active }

fn personDecoder -> sqlite.Decoder<Person> =
  person
  <$> sqlite.int "id"
  <*> sqlite.string "name"
  <*> sqlite.bool "active"
```

`Applicative.pure`はrowを読まずに値を返すDecoderを作る。`<*>`は同じrowに対して左から順に
Decoderを評価し、最初のdecode failureを返す。missing column、型不一致、Seseragi Int範囲外は
`RowDecodeFailure RowDecodeError`となる。範囲外の整数や無限大がrowにあっても、その列を読まなければ
失敗しない。`float`は範囲外の整数も最も近いFloatとして読み、無限大は型不一致とする。ProviderがContract外の値を返した場合はtyped decode
failureではなくprovider boundary defectである。Bytesはbind時とresult時にcopyする。

## 17.4 transactionとresource

`transactionExecute`と`transactionQuery`はcoldな`TransactionProgram<A>`を作る。
`transaction database program`は実行時に`BEGIN IMMEDIATE`を開始する。

`TransactionProgram`は`Functor`、`Applicative`、`Monad`のinstanceを持つ。`do`で複数の文をつなぎ、
前の文の結果を次の文で使える。

```seseragi
// 残高が足りるときだけ引き出し、引き出せたかを返す
fn withdraw id: Int -> amount: Int -> sqlite.TransactionProgram<Bool> = do {
  found <- sqlite.transactionQuery (selectBalance id) (sqlite.int "balance")
  match arrays.get 0 found.rows {
    Just balance ->
      if balance >= amount then
        (\_ -> True) <$> sqlite.transactionExecute (subtractBalance id amount)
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
書き込んだ後に、programの結果で変更を取り消すには`transactionEither database program`を使う。

```seseragi
transactionEither<E, A> database: Database
  -> program: TransactionProgram<Either<E, A>>
  -> Either<E, A>
```

- programが`Right value`を返したら、`COMMIT`して`Right value`を返す。
- programが`Left reason`を返したら、`ROLLBACK`して`Left reason`を返す。これは成功であり、`Error`ではない。
- `Left`を返すのは、変更が残らないと言えるときだけである。
  SQLiteの`ROLLBACK`が失敗したときは`Error`とする。connectionが一つで、変更が残らないと言えないためである。
- ほかの規則は、下の`transaction`と同じである。

```seseragi
// 引き出した後の残高が負なら、引き出しを取り消す
fn withdrawChecked id: Int -> amount: Int
  -> sqlite.TransactionProgram<Either<String, Int>> = do {
  _ <- sqlite.transactionExecute (subtractBalance id amount)
  found <- sqlite.transactionQuery (selectBalance id) (sqlite.int "balance")
  match arrays.get 0 found.rows {
    Just balance ->
      if balance < 0 then pure (Left "insufficient")
      else pure (Right balance)
    Nothing -> pure (Left "no such account")
  }
}
```

`transactionThen first second`は`flatMap (\_ -> second) first`と同じである。

`transaction`は次の規則に従う。

- program successでは`COMMIT`後に成功値を返す。
- typed failureでは`ROLLBACK`完了後に元のfailureを返す。
- defectまたはcancellationでもmasked cleanupで`ROLLBACK`し、cancellationを`Error`へ変換しない。
- transaction中は親Databaseへの直接query / executeを拒否する。
- programの文がtransactionを終わらせたとき（`COMMIT`、`ROLLBACK`、`INSERT OR ROLLBACK`の失敗など）は、
  `DriverFailure`とし、後の文を実行しない。Databaseはその後も使え、`close`できる。
- 明示close、scope cleanup、Provider shutdownはactive transactionを先にrollbackし、Databaseを一回だけ閉じる。

SQLite driverは同期operationを実行するため、開始済みの一つのdriver callを途中でinterruptできない。
cancellationはoperationの前後で観測し、取得済みresourceを解放してlate resultをapplicationへ渡さない。

## 17.5 failure、target、将来のstream

`Error`はlock contentionを保持する`BusyFailure DriverError`、その他の回復可能なdriver errorを
保持する`DriverFailure DriverError`、application decodeの`RowDecodeFailure RowDecodeError`からなる。
DriverErrorはoperation、driver code、messageを保持する。17.2の決まりに合わない入力は`DriverFailure`である。malformed envelope、別Providerのhandle、
Contract外valueはdefectである。

canonical Contractは`seseragi/sqlite::Sqlite@1.0`である。TypeScript Provider
`seseragi/runtime-sqlite#bun`はBun組み込み`bun:sqlite`をwrapし、`bun-process`だけを対象にする。
TypeScript Providerへは、小数部のないFloatを`{ tag: "Float", value: number }`として渡し、Intと区別する。
Int範囲外の整数の列は、Providerがbigintで返す。
browser targetではentry評価前に`SES-K0201 provider.missing`となる。

本章はCursorやStreamを公開しない。`std/stream`完成後に、SQLite row demandとstatement lifetimeを
明示できる場合だけ追加する。現在の全row queryをPromise列や擬似Streamへ読み替えない。
