# 5. 失敗・Effect・副作用

## 5.1 純粋な式

通常のSeseragi関数は、引数だけから結果を計算します。外部状態の読み書き、時刻、乱数、
console、network、filesystemは通常の値を返す関数として公開できません。

回復可能な副作用と非同期処理は `Effect<R, E, A>` で表します。純粋性はannotationではなく、
利用する値の型によって保たれます。

## 5.2 Maybe

```seseragi
type Maybe<A> =
  | Nothing
  | Just A
```

`Maybe<A>` は、値が存在しないこと自体が正常な場合に使います。失敗理由が必要な場合は
`Either<E, A>` を使います。

`maybeValue ?? fallback` はMaybe専用のfallback構文です。

```seseragi
let displayName = cachedName ?? requestedName ?? "anonymous"
```

左operandは `Maybe<A>`、右operandは `A` で、結果は `A` です。右結合かつ短絡評価で、
`Just value ?? fallback` はfallbackを評価せずvalueを返し、`Nothing ?? fallback` だけがfallbackを
評価します。上の連鎖は `cachedName ?? (requestedName ?? "anonymous")` と解釈します。

`??` をEither、nullableなforeign値、通常値へoverloadしません。Eitherは `withDefault`、
foreign nullableは境界でMaybeへ変換してから扱います。

## 5.3 Either

```seseragi
type Either<E, A> =
  | Left E
  | Right A
```

Eitherは評価済みの同期結果です。`Left` と `Right` のどちらも通常の値で、生成時に追加の
計算は起きません。

## 5.4 Effect

`Effect<R, E, A>` は、環境 `R` を要求し、`E` で失敗するか `A` で成功する、遅延された
計算です。

```text
R: 必要なserviceを表すstructural record
E: 回復可能なerror
A: success値
```

```seseragi
alias AppEnv = {
  httpClient: HttpClient,
  clock: Clock,
}

alias App<A> = Effect<AppEnv, AppError, A>
```

Effectはcoldです。作っただけでは実行しません。同じEffectを二度実行すると計算も二度
実行します。

### `effect fn`

`effect fn` はEffectを返す関数を読みやすく宣言する糖衣です。`effect fn` には、契約をsourceへ
明示するcontract formと、bodyからEffect契約を推論するcompact inferred formがあります。

#### contract form

最後のparameterの後に`-> 型`でsuccess型を書いた `effect fn` はcontract formです。parameterが
なければ、名前の直後に`-> 型`を書きます。contract formでは、
sourceに書かれたsignatureをpublic contractとして扱います。`with`、`fails`、`where` は
contract formの中でだけ書けます。このversionでは、`with` や `fails` だけを書いてsuccess型を
推論する中間形はありません。

```seseragi
effect fn greet name: String -> Unit
with Console
fails ConsoleError =
  println $ `hello ${name}`
```

これは次の正規型を持ちます。

```seseragi
fn greet name: String
  -> Effect<{ console: Console }, ConsoleError, Unit> = ...
```

surfaceの戻り型 `Unit` はEffectのsuccess型です。`with`はenvironment requirement、`fails`は
failure型を表します。`with`を省略すると `{}`、`fails`を省略すると `Never` です。body自体は
対応するEffect型を持たなければならず、通常値を暗黙にEffectへ持ち上げません。

contract formではbodyの各operationが要求するenvironment fieldを`with`がすべて含み、field名・
optional性・canonical field型が一致しなければなりません。未使用の追加requirementは許容します。
bodyのsuccess型は宣言した戻り型とcanonicalに一致する必要があります。ただし、必ず失敗するbodyの
success `Never`はbottom型として宣言successへwideningできます。これらの不一致は宣言側と原因となる
body operation / resultの両spanを持つcompile errorです。

この省略規則はcontract formだけに適用します。たとえば `-> Unit` を書いて `with` と `fails` を
省略した場合、その関数の型は `Effect<{}, Never, Unit>` です。bodyからenvironmentやfailureを
推論して補いません。

#### compact inferred form

success型、`with`、`fails`、`where` を一切書かず、parameter listの直後にbodyを書く `effect fn` は
compact inferred formです。どちらのformでも、parameterどうしは`->`でつなぎます。`->`の次が
`名前: 型`ならparameterの続き、型だけならsuccess型です。

```seseragi
pub effect fn greet name: String =
  println $ `hello ${name}`

effect fn greetFrom name: String -> place: String =
  println $ `hello ${name} from ${place}`
```

compact inferred formは、sourceを軽くするための表記です。このformではcontract formの
`with`省略 = `{}`、`fails`省略 = `Never` という規則を適用しません。代わりにbodyの型
`Effect<R, E, A>` から、environment `R`、failure `E`、success `A` を推論します。

推論結果はsourceへ書き戻しませんが、typed artifact、module interface、generated interfaceでは
正規Effect型として明示します。

```seseragi
pub fn greet name: String
  -> Effect<{ console: Console }, ConsoleError, Unit>
```

したがって、compact inferred formで公開された関数もpublic APIは暗黙になりません。artifact diffで
`R`、`E`、`A` の変化を検出でき、package boundaryやentry pointの互換性判定は正規Effect型に対して
行います。

compact inferred formのbodyもEffect型を持たなければなりません。通常値を暗黙にEffectへ持ち上げません。
bodyが通常値や型holeへしか解決できない場合はdiagnosticを出し、`Effect<R, E, A>` が期待されることと、
contract formで明示するか `succeed` / `fail` / 標準Effect APIを使うことを案内します。

Environment `R` はrequirement recordのmergeとして推論します。body内の各Effectから必要fieldを集め、
同名fieldが同じ型なら一つに正規化します。同名fieldが異なる型ならcompile errorです。標準serviceの
canonical field名で衝突する場合も同じ規則に従い、同じservice型を複数roleで要求したい場合は
contract formまたは明示的なEffect型でfield名を与えます。

Failure `E` は雑に自動unionしません。compact inferred formでも、複数の回復可能failureをcompilerが
勝手に合成して新しいerror型にすることはありません。

- 非`Never` failureが0種類なら `Never`
- 非`Never` failureが1種類ならその型
- `Never` は必要なfailure型へwideningできる
- 非`Never` failureが複数種類ならcompile error

複数failureを扱うprogramは、`AppError` のようなADTを定義し、`mapError` や `recover` で明示的に
寄せます。方針として、dependencies are inferred; failures are designedです。

success `A` は通常の型推論で決まります。branchやdo blockのresultが複数ある場合、それらが一つの
success型へ合流できなければcompile errorです。`A` もmodule interfaceへ明示されます。

compact inferred formをcontract formへ機械的に展開しても実行意味論は変わりません。違いは、契約を
sourceで固定するか、artifactで固定するかだけです。release buildや公開packageでは、generated
interface上の正規Effect型をAPI review対象にします。

推奨するdiagnosticは次の通りです。

- `effect fn` compact bodyがEffect型でない: Effectを返す式が必要であることを示す。
- `with`、`fails`、`where` がsuccess型なしで現れた: contract formではsuccess型から書くか、
  compact inferred formではsignature clauseをすべて消すよう案内する。
- environment field衝突: field名、両方の型、発生元spanを示し、明示field名またはcontract formを提案する。
- failure型が複数ある: 各failure型と発生元spanを示し、ADT + `mapError` / `recover` で寄せることを提案する。
- success型が合流しない: 通常のbranch / do resultの型不一致として報告する。

conformanceでは、compact inferred formを少なくともTokenStream、LosslessCst、SurfaceAst、
ModuleInterface、ResolvedAst、TypedHir、TypedInterface、SemanticDiagnostics、CoreIr、TypeScriptIr、
GeneratedModuleまで固定します。ModuleInterfaceはbodyを読まないshallow public surface、TypedInterfaceは
typed bodyから推論した公開contractです。positive fixtureは推論された `R` / `E` / `A` がtyped artifactと
TypedInterfaceに現れることを確認し、diagnostic fixtureはbody非Effect、environment衝突、
複数非`Never` failureを別caseとしてSemanticDiagnosticsに固定します。

parameterを書かない宣言にも1.4の匿名Unit parameter規則を適用します。

```seseragi
effect fn initialize -> Unit = succeed ()
```

この型は `Unit -> Task<Unit>` であり、呼び出しは `initialize ()` です。

`with Console` は標準serviceが宣言するcanonical requirement名を使う糖衣で、ここでは
`{ console: Console }` へ展開します。標準serviceにcanonical名がない場合や、同じservice型を
複数要求する場合は `with primary: Database, replica: Database` のようにfield名を明示します。

field名を省略して書けるserviceは、10章の表にある標準serviceだけです。

- 標準serviceの名前は、importしなくても `with` に書けます。`with clock.Clock` のようにmodule名を付けた名前や、
  importやaliasで付けた別名も書けます。どの書き方でも、field名は標準serviceのもの（`clock`）です。
- 見つからない名前は、その位置の `SES-N0001` です。moduleにない名前は `SES-N0104` です。
- `Int` のようにserviceでない型や、自分で定義した型は、その位置の `SES-E0001` です。自分で定義したserviceには
  field名を書きます。

`effect fn` は型表記だけの糖衣であり、Effectの評価・実行境界を変更しません。

### effectful `for`

`for pattern <- values { body }` は、Iterableを `iterate` の順に逐次処理するEffect式です。

```seseragi
for user <- users {
  println $ user.name
}
```

patternはirrefutableでなければなりません。bodyは `Effect<R, E, Unit>`、式全体も
`Effect<R, E, Unit>` です。これは `forEach (\pattern -> body) values` へdesugarします。
空collectionは何もせず成功し、最初のfailureで停止します。`break`と`continue`はありません。
parallel実行へ自動変換せず、必要な場合は `forEachParallel` を明示します。
無限Iterator由来のIterableでは終了しません。非同期・時間的な値の列にはIterableではなくStreamを
使います。

要素を飛ばす場合はbody内で条件分岐し、実行するEffectまたは`succeed ()`を返します。途中で走査全体を
成功終了する場合は10.11の`forEachUntil`を使い、`Continue`または`Break`を通常のsuccess値として返します。
これはtyped failure、defect、cancellationではなく、lambdaや別Fiberから非局所的に脱出するcontrol transferも
導入しません。

## 5.5 environment requirement

`R` は必要なservice fieldだけを持つrecord型です。Effectを合成すると、各計算が要求する
fieldの和集合がblock全体のrequirementになります。同名fieldは同じ型でなければなりません。
Effectの第一型引数がrecord型でなければwell-formedness errorです。
serviceが存在するかどうかを実行時に曖昧化しないため、environment requirementにoptional record fieldを
使えません。optional capabilityはMaybeを返す明示service operationとして設計します。

型引数を通して渡すenvironmentにも、同じ規則を使います。宣言が型引数 `R` を `Effect` や `Stream` の
environmentに使うとき、その `R` に渡す型もenvironmentです。たとえば
`struct Job<R> { run: Effect<R, Never, Int> }` に対する `Job<Int>` と `Job<{ seed?: Int }>` は、
型引数を書いた位置の `SES-E0001` です。関数とmethodに明示する型引数と、別のmoduleで宣言した型や関数でも同じです。

```seseragi
fn program id: UserId
  -> Effect<{ httpClient: HttpClient, clock: Clock }, AppError, Report> =
  do {
    user <- loadUser id
    now <- clock.now ()
    pure { user, generatedAt: now }
  }
```

`Effect<R1, E, A>` は、`R2` が `R1` の全fieldを同じ型で持つ場合、
`Effect<R2, E, A>` が必要な位置へrequirement wideningできます。これはEffectの `R` だけに
認める規則で、一般のgeneric型のvarianceではありません。

environmentは `Effect.provide` で渡します。余分なfieldを持つrecordもrecord width subtypingで
利用できます。service取得は `Effect.service` を使い、global singletonを暗黙参照しません。

genericなEffect / Streamのrequirementへ別serviceを加える公開signatureは、2.6のrestricted
requirement merge `R & { service: Service }` を使います。これはruntimeでrecordを結合するoperationではなく、
必要field集合をcompile時に正規化する型表現です。

## 5.6 error channel

`E` は回復可能な失敗です。Effectを同じdo blockで合成するにはerror型を揃えます。
異なるerror型は `mapError` でapplicationのADTへ明示変換します。任意のunion error型を
compilerが自動生成することはありません。

唯一、`Effect<R, Never, A>` は回復可能なfailureを生成できないため、必要な位置で
`Effect<R, E, A>` へ暗黙にfailure wideningできます。これによりRefやSignalなどの
`Task<_>` をfallibleなEffectと同じdo blockで合成できます。`Never` 以外のerror型同士には
このcoercionを適用せず、common unionも推論しません。

`recover` はfailure channelだけを扱います。defectとcancellationは捕捉しません。

### 決まらない `R` と `E` の既定値

generic関数の呼び出しで、値引数からも期待型からもEffectやStreamの `R`・`E` が決まらない
場合は、2.12の手順5により、`R` は `{}`、`E` は `Never` に決まります。どちらも5.5と5.6の
wideningで任意のrequirementとfailureへ広げられる最小の型なので、決めた後のEffectやStreamは、
serviceやfailureを必要とする他のEffectと同じdo blockで合成できます。

```seseragi
import * as stream from "std/stream"

pub effect fn main = do {
  // fromArray の R・E は {}・Never に、runFold の結果は Effect<{}, Never, Int> になる
  total <- stream.runFold 0 (\a: Int -> \b: Int -> a + b) (stream.fromArray [1, 2])
  println (show total)
}
```

success型 `A` にはこの既定値はありません。`A` が決まらない呼び出しは、2.12の曖昧な呼び出しです。
同じ型変数が `R` や `E` の位置と、success型などwideningしない位置の両方に現れる場合も同じです。
ただし、`fromEither (Right 1)` のように、渡した値がどの型にもなれるときは、`E` は `Never` に
決まります。詳しい条件は2.12で定めます。

## 5.7 Task

環境serviceを要求しないEffectをTaskと呼びます。

```seseragi
alias Task<A> = Effect<{}, Never, A>
```

Taskは独立した実行意味論、型identity、runtime ABIを持たない透明aliasです。`Task<_>` に対する
Functor、Applicative、Monad操作は `Effect<{}, Never, _>` のinstanceです。environmentは不要でも
回復可能なfailureを持つ計算は `Effect<{}, E, A>` と書きます。

```seseragi
fn loadProfile id: UserId -> Effect<{}, HttpError, Profile> =
  do {
    user <- fetchUser id
    fetchProfile user
  }
```

## 5.8 順次・並列実行

`flatMap`、`>>=`、do blockはsource順に逐次実行します。式を並べただけでは並列になりません。
並列実行は `Effect.parallel` で明示します。

parallelの結果順、failure選択、cancellationは標準ライブラリ契約に従います。並列化により
外部操作の順序が変わるため、compilerが逐次Effectを自動並列化してはなりません。

## 5.9 実行境界

Effectを実行する操作は通常のSeseragi codeへ公開しません。hostは `main`、test runner、
callback adapterなどの明示された境界でだけEffectを実行します。

実行時にhostはenvironmentを一度組み立て、`R` の全serviceを満たすことを型検査済みwrapperで
保証します。entry pointの `R` にあるserviceをhost targetが提供できない場合、packageの
実行準備をコンパイルまたは起動前に拒否します。Effect実行中にservice lookupを失敗させません。

## 5.10 defect

回復可能な失敗と、program継続を保証できないdefectを区別します。

defectの例:

- 整数overflowとzero division
- compilerまたはruntimeの内部不変条件違反
- memory exhaustion
- safe wrapperの契約に違反したforeign値

defectはEitherやEffectのfailure channelへ暗黙変換されません。通常codeからcatchできません。
入力や外部失敗として想定できるものをdefectにしてはなりません。

`std/effect`の`die message`は、実行時に指定したStringを持つdefectで停止するcoldなEffectを返します。
messageの式はEffect構築時に一度評価し、保存したEffectを実行するたびに新しいdefectを生成します。
型は`Effect<{}, Never, Never>`で、`recover`、`mapError`、`attempt`は捕捉しません。
登録済みfinalizerは5.11の規則で実行し、scopeの終了後にdefectを再送出します。

## 5.11 cancellationとresource

Effectはcooperative cancellationを持ちます。hostがcancellationを要求すると、未完了のEffectは
子Effectへ伝播し、登録されたfinalizerをLIFOで一度だけ実行します。

resourceは `Effect.bracket acquire use release` またはscopeへ登録する `acquireRelease` で扱います。
`release` はsuccess、failure、cancellationのすべてで実行します。acquireが成功してからfinalizer登録が
完了するまでのhandoffはcancellationに対してatomicで、その隙間でresourceを失いません。

`bracket`、`ensuring`、`onCancel` のfinalizerは、scopeには登録しません。そのEffectを抜けるときに、内側から順に
実行します。success、typed failure、defect、cancellationのどれで抜けても同じ順です。scopeに登録したresourceと
child Fiberは、本体のfinalizerがすべて終わってから閉じます。このため、`bracket` の `use` の中で `acquireRelease` した
resourceや `fork` したFiberは、`release` の後に閉じます。それらが `bracket` の値を使うときは、`use` の本体を
`scoped` で囲みます。
hostが作るroot scopeと `scoped` が作るlexical scopeは同じresource規則を使います。Provider Contractの
`kind: resource` operationも成功handleを現在scopeへ登録し、root cancellationだけの別registryへ
所有権を逃がしません。明示closeとscope finalizerが重なるresourceはidempotentに一度だけcloseします。

finalizer実行中は新しいcancellationを保留し、各finalizerを完了させてから観測します。finalizerはtyped
failureを持てず、close処理の回復可能な失敗を内部で処理して `Never` errorへ変換する必要があります。
finalizerがdefectで停止しても残りのfinalizerをLIFO順に試み、すべての終了後に最初のdefectを再送出して
後続defectをdiagnosticへ添付します。元Effectのtyped failureよりfinalizer defectを優先します。
finalizerが永久に完了しなければscope終了も完了しません。

cancellationは `E` の値ではありません。Effectのsuccess / typed failure / cancellationを値として観測する
resource callbackには `EffectExit<E, A>` を渡します。

### scheduler fairness

Effect runtimeはcooperative schedulerを使います。core APIはFiber priorityを公開せず、runnable Fiberは
FIFO queueへ入ります。継続的にrunnableなFiberは、ほかのFiberがcheckpointへ到達し続ける限り
最終的に再実行されます。
これをweak fairnessとします。wall-clock時間や実行step数の均等性は保証しません。

async wait、`yieldNow`、Queue / Deferred / Semaphoreの待機、sleep、I/O境界はcheckpointです。
cancellationもcheckpointで観測します。Effectを作らない長時間のpure計算や無限loopは自動preempt
されず、ほかのFiberをstarveさせられます。そのような計算は明示的に分割して `yieldNow` を挟みます。

待機が完了した後に取り消しを要求されたFiberは、待機の結果を受け取って再開し、次のcheckpointで取り消しを観測します。
`fork` などで始まったばかりのFiberも同じで、最初のcheckpointまで動きます。
checkpointに着く前に終われば、その成功またはfailureがFiberの結果です。

- checkpointになる操作は、取り消しを観測したら始まりません。Queueの値は減らず、`println` は何も出力しません。
- ほかのFiberの終了を待ち始めるときにも、取り消しを観測します。
- resourceの解放が終わっただけでは、取り消しを観測しません。
- `interrupt` は、checkpointに着く前に終わるFiberの終了も待ちます。Fiberが成功やfailureで終わっても、`interrupt` は成功します。
- checkpointに着かないまま動き続けるFiberには上限を設け、上限を超えたら、その場で取り消しを観測してよいこととします。
  上限の大きさは保証しません。
- 取り消しが待機の完了より先なら、待機は取り消しで終わります。`take` は値を取らず、`offer` の値はQueueに入りません。

scheduler turnは、Fiberごとの実行の区切りです。Fiberは、終わるかcheckpointに着くまで、同じ
turnの中にいます。checkpointから再開すると、新しいturnに入ります。

別々のFiberのturnは、checkpointから再開した順で比べます。checkpointを通った回数では比べません。

- 再開したFiberは、それまでに始まったどのturnよりも後のturnに入ります。
- 別々のFiberが同じturnにいるのは、`fork`・`race`・並列実行などで始まったFiberがturnを引き継いだときと、
  ほかのFiberの終了を待って、そのturnに入ったときだけです。同じ回数だけ `yieldNow` を呼んでも、同じturnにはなりません。

次の規則で、turnの範囲を決めます。

- `Ref` の操作、`succeed`、`fail`、`map`、`flatMap` はcheckpointではありません。何回続けても同じturnです。
- 待たずに済んだQueue / Deferred / Semaphoreの操作は、checkpointではありません。すでに完了している
  Deferredの `await` や、空きのあるQueueへの `offer` がこれに当たります。
- ホストの手元にある値を読むだけの操作は、checkpointではありません。`Clock` の `now`、`Random` と
  `Entropy` の操作、processの引数や環境変数の読み取りがこれに当たります。
- 子Fiberは、`fork` したFiberと同じturnで始まります。
- ほかのFiberの終了を待つ操作は、それだけではcheckpointになりません。待ったFiberが終わったturnが
  自分のturnより後なら、そのturnに入ります。Fiberを取り消して終了を待つときは、取り消しの後始末が
  checkpointに着いた場合だけ、新しいturnに入ります。

`race`、`timeout`、並列実行のように、先に終わったFiberで結果を決めるAPIは、同じturnで終わるFiberの間に
優先順位を持ちます。優先順位の低いFiberが先に終わったときは、優先順位の高いFiberが同じturnか、それより前の
turnの中にいる間だけ、終わるのを待ちます。

- 待っている間に終わったら、優先順位の高いFiberの結果を選びます。
- checkpointに着いたら待つのをやめ、先に終わったFiberの結果を選びます。
- 優先順位の高いFiberが先に終わったときは、待たずにその結果を選びます。

どちらのFiberが先に終わったかは、終わったturnで比べます。Streamやscopeを閉じる処理は、checkpointに
着かなければ、時間がかかっても順番に影響しません。

このため、同じturnで終わるFiberの間では、turnの中の処理の数は結果に影響しません。checkpointに着かないまま動き続けるFiberには上限を設け、
上限を超えたら待つのをやめてよいこととします。上限の大きさは保証しません。

同時に動いているFiberが、それぞれの処理を経て `yieldNow` に着く順番は保証しません。着くまでの処理の数で
変わることがあり、再開する順番と、それで決まる結果も変わります。ただし、`race` や並列実行が同時に始めた
Fiberが、どれも最初の操作として `yieldNow` を呼ぶときは、入力順に再開します。
結果を決めたいときは、`yieldNow` の回数に頼らず、`Deferred` やFiberの終了を待ってください。

```seseragi
effect fn viaRef -> Int = do {
  r <- refs.make 1
  refs.get r
}

// どちらも最初のturnで終わるので、leftの1を選ぶ
effects.race (viaRef ()) (succeed 2)

// leftはyieldNowの後のturnで終わるので、rightの2を選ぶ
effects.race (do { effects.yieldNow (); viaRef () }) (succeed 2)

// どちらも最初にyieldNowを呼ぶので入力順に再開し、leftの1を選ぶ
effects.race
  (do { effects.yieldNow (); succeed 1 })
  (do { effects.yieldNow (); succeed 2 })
```

同じscheduler turnで複数Fiberをrunnableにするoperationは、入力順またはwaiter登録順でqueueへ
追加します。runtimeのthread数が違っても、仕様で定めたresult順、failure選択、resource解放順を
変えてはなりません。上で保証しないとした、`yieldNow` に着く順番で決まる結果は、これに含みません。

resource解放順の保証は一つのscope内のLIFOと、APIが明示した親子順に適用します。独立したsibling Fiberの
finalizer同士にglobal orderはなく、並行に進められます。resultを返す前に全sibling cleanupを待つAPIでも、各finalizerの
外部操作順をinput index順へ直列化したことにしません。programはsibling finalizer間の順序へ依存してはなりません。

### Fiber supervision

すべてのFiberはroot `main` scopeまたは最も内側の `scoped` resource scopeに所属します。`fork` は
現在scopeのchildを作り、unscoped daemon Fiberを作りません。

hostからprocess shutdownが要求された場合も、root `main` scopeへのcooperative cancellationとして
開始します。通常のscope終了と同じくchildとfinalizerを待ちます。grace period超過または二回目の
termination signalによるforced terminationだけはこの保証外で、10.14の規則に従います。

scope終了時は未完了childすべてへcancellationを要求し、各childのfinalizer完了を待ってから、登録したresourceを
解放してscopeを閉じます。すべてのchildへ要求してから待つので、childのfinalizerはほかのchildの終了を待てます。
parentのsuccess、failure、cancellationのどの場合も同じです。childのtyped failureは
Fiberに保存され、`join` しない限りparentのerror channelへ暗黙伝播しません。test runtimeは
未観測failureをdiagnosticにできますが、programのtyped resultを変更しません。

`join` はchildのsuccessを返し、typed failureを呼び出し側のfailureにし、child cancellationなら
join中のFiberもcancellationされます。cancellationを値として調べる場合は `await` で `FiberExit` を
取得します。joinまたはawaitしているFiber自身がcancelされた場合は待機だけを解除し、target Fiberを
cancelしません。`interrupt` はidempotentで、対象へcancellationを要求しfinalizer完了まで待ちます。

## 5.12 Signal

Signalは時間とともに変化する値を、型付きのdependency graphとして表します。

```text
Signal<A>         読み取り専用のsignal
MutableSignal<A>  setできるsource signal。Signal<A>としても使える
```

`MutableSignal<A>` は `Signal<A>` へ暗黙に読み取り権限を落とせます。逆変換はできません。
これはSignal固有のcoercionで、一般のgeneric subtypingではありません。

生成、読み取り、更新、購読はruntime stateへ触るためEffectを返します。pure codeがSignalを
持つことはできますが、現在値を暗黙に読むことはできません。

```seseragi
fn make<A> initial: A -> Task<MutableSignal<A>>
fn read<A> signal: Signal<A> -> Task<A>
fn set<A> value: A -> signal: MutableSignal<A> -> Task<Unit>
fn update<A> f: (A -> A) -> signal: MutableSignal<A> -> Task<Unit>

fn planSet<A> value: A -> signal: MutableSignal<A> -> SignalChange
fn planUpdate<A> f: (A -> A) -> signal: MutableSignal<A> -> SignalChange
fn transaction changes: Array<SignalChange> -> Task<Unit>
```

`SignalChange` は `std/signal` が公開するstandard opaque typeです。異なるvalue型のchangeを同じArrayへ
安全に入れられますが、target signalやvalueを取り出すoperationは公開しません。

`set` と `update` はそれぞれ一件のtransactionです。複数sourceをatomicに変える場合は
`planSet` / `planUpdate` を適用したい順にArrayへ並べ、`transaction`へ渡します。同じsignalへのchangeは
Array順に適用し、planUpdateの関数はそれ以前にstagingされた値を受け取ります。

changeの関数評価中にdefectが起きた場合、またはcommit前にcancellationされた場合は、一件も公開せず
元の値を保ちます。全changeの計算成功後に一度だけcommitし、derived graphの再計算とsubscriber通知が
完了するまではcancellationを観測しません。transactionはI/Oや任意Effectを内包せず、Signal更新だけを
atomicにします。

## 5.13 derived Signal

derived Signalはpure関数で構築します。

```seseragi
fn map<A, B> f: (A -> B) -> source: Signal<A> -> Signal<B>
fn combine<A, B, C>
  f: (A -> B -> C) -> left: Signal<A> -> right: Signal<B> -> Signal<C>
fn constant<A> value: A -> Signal<A>
fn distinct<A> source: Signal<A> -> Signal<A>
where Eq<A>
fn switchMap<A, B>
  f: (A -> Signal<B>) -> source: Signal<A> -> Signal<B>
```

dependencyはmap/combineなどのconstructorから明示的に決まります。関数実行中のreadを追跡する
暗黙dependency trackingはありません。

更新はtransactionです。一つのsource更新に対して、影響するderived Signalをtopological
orderで高々一度再計算し、graph全体が安定してからsubscriberを呼びます。subscriberが一時的に
不整合な組み合わせを観測するglitchを許しません。

同じ値をsetしても既定では更新として通知します。重複除去は `std/signal` の `distinct` とEq instanceで
明示します。

SignalはFunctorとApplicative instanceを持ちます。Functorのmapは上の `map`、Applicativeのpureは
`constant`、applyはglitch-freeなcombineです。constantはsource dependencyを持たず、値を変更しません。

`distinct` はsourceの現在値を初期値とし、Eqで直前の公開値と等しい更新を通知しません。
`switchMap` はsource値ごとに `f` を一度評価し、選ばれたinner Signalだけをdependencyにします。
source更新時は旧innerを解除して新innerへ切り替え、安定した新innerの現在値を一度公開します。
この切替は同じtransaction内で行い、旧innerと新innerが混ざった値をsubscriberへ見せません。

## 5.14 `*` と `:=`

`*source` はSignalの現在値をsnapshotとして読む固定prefix operatorです。

```seseragi
do {
  current <- *count
  Console.println `count: ${current}`
}
```

`*source` は `Signal.read source` へdesugarし、`source: Signal<A>`または
`MutableSignal<A>`に対して型 `Task<A>` を持ちます。`A`を直接返すpureなdereferenceでは
ありません。したがって、通常のpure式でSignalの現在値が暗黙に変化することはありません。
二項の`*`は乗算のままで、prefix位置の`*`だけがSignal readです。

一回のreadは、実行時点で公開済みの値を返します。複数のreadを同じ`do`に
並べても、処理全体のsnapshotは固定されません。Effectのbindで処理を再開する
間に別のtransactionがcommitすると、後のreadは新しい値を読みます。
明示的なI/Oやsleepがなくても、複数readのatomicityを仮定してはなりません。

複数Signalの同じread時点で公開済みの値を組として使う場合は、`combine`またはApplicativeで
recordを返すderived Signalを構成し、そのSignalを一度だけ読みます。
取得した不変recordは後の更新で変わりません。新しい値が必要な時点で再度読みます。
一度取得したsnapshotは、後続の非同期処理や更新が終わるまでの排他制御にはなりません。

derived Signalの構成やreadだけで購読は始まりません。購読は5.15の`subscribe`で
明示します。同じ組を繰り返し読む処理では、derived Signalを再利用できます。
一度だけ読む場合も一時的に構成でき、購読していなければunsubscribeは不要です。
5.12のtransactionは複数の更新を一度にcommitする操作であり、任意のEffectを
包む読取り用transactionではありません。

`target := value` はMutableSignalだけに使える固定operatorです。

```seseragi
do {
  count := 1
  count.update (\current -> current + 1)
}
```

`target := value` は `Signal.set value target` へdesugarし、型は `Task<Unit>` です。
通常変数やstruct fieldへの代入には使えません。Signalの現在値を暗黙に読み込まないため、
現在値に基づく更新はatomicな `update` を使います。

## 5.15 subscribeとlifetime

```seseragi
fn subscribe<R, A>
  observer: (A -> Effect<R, Never, Unit>)
  -> signal: Signal<A>
  -> Effect<R, Never, Subscription>
fn unsubscribe subscription: Subscription -> Task<Unit>
```

subscribe成功時、observerを現在値で一度呼び、その後の更新を順番に通知します。同じSignalの
observerは登録順に実行し、一つのobserverの実行中に次の通知を重ねません。最初の呼び出しの間に
起きた更新も失わず、その呼び出しが終わってから順番に通知します。

`subscribe` は、最初の呼び出しと、それまでに届いた更新の通知が終わるとSubscriptionを返します。先に登録した
observerの実行中で、まだ届いていない更新は、`subscribe` が返った後に通知することがあります。

observerがSignalを更新した場合、その更新は現在transaction終了後の新しいtransactionへqueue
します。同期re-entrancyは発生しません。

observerはfailureを外へ残せません。fallibleな処理はobserver内でrecoverするか、SignalをStreamへ
変換してfailure channelを持つconsumerで処理します。defectが起きたobserverはruntimeの
defect policyに従って停止し、他のsubscriberへ通常failureとして伝播しません。

Subscriptionは `std/signal` が公開するstandard opaque typeで、idempotentにunsubscribeできます。
Effectのresource scopeへ登録したsubscriptionは
scope終了、failure、cancellationのいずれでも解除します。subscriberを持たないderived Signalは
dependency購読を解放できなければなりません。

SignalはFunctorとApplicative instanceを持ちますが、Monad instanceは持ちません。動的な
dependency切替はlifetime semanticsを伴うため、`switchMap` など名前付きresource operationで
明示します。

## 5.16 例外とalgebraic effect

Seseragiにthrow / catch / try構文はありません。外部例外はinterop adapterが捕捉し、
`Either<ForeignError, A>` または `Effect<R, ForeignError, A>` に変換します。

`perform` / `handle` によるalgebraic effect構文もありません。Effectのenvironment、typed error、
resource、cancellationと役割が重なる別のeffect systemを同時に導入しません。
