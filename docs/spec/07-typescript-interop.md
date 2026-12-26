# 7. TypeScript interop

## 7.1 境界の原則

TypeScript interopは、TypeScriptの型システムをSeseragiへ持ち込む機能ではありません。
TypeScript moduleの値を、明示したcalling conventionと変換規則でSeseragiの型付き境界へ
接続する機能です。

interopは次を保証します。

- Seseragi内部の型意味論はTypeScript compilerに依存しない。
- `null`、`undefined`、throw、Promise rejectionは境界で可視化する。
- TypeScriptのoverloadや高度な型を推測で一つのSeseragi型へ潰さない。
- importした関数もSeseragi側ではカリー化関数として見える。

## 7.2 foreign module

TypeScript / JavaScript moduleはforeign blockでbindします。

```seseragi
foreign "typescript" from "calendar-lib" {
  opaque type Date

  pure fn format date: Date -> pattern: String -> String
}
```

foreign blockは既定でmodule-privateです。生成bindingや他module向けのraw interop moduleは
`pub foreign` と書き、block内の名前を公開できます。個々のmemberだけを選択公開する場合は
private foreign blockを手書きの `pub fn` / `pub alias` で包みます。

`from` のspecifierはTypeScript host resolverへ渡します。relative specifierはbinding fileから、
bare specifierは `seseragi.toml` の `[foreign.typescript]` とhost package resolverから解決します。
単独の `.ssrg` fileのrun / buildでは、明示した元source fileのparent directoryをhost adapterの
rootとします。relative foreign moduleと、そこからliteral import / re-export / dynamic import / requireで
参照されるhost fileだけを専用directoryへstageします。元directory全体をcopyせず、process artifactは
元sourceを削除して移動しても実行できます。生成moduleのESM scopeとhostのpackage type scopeを分け、
hostの最も近い `package.json` からは必要な `type` だけを保存します。

単独fileのhost importは、明示したfile pathとsource parent内の依存に限ります。bare package、computed
specifier、source root外のfile、symlink aliasやextensionを推測するpathは `SES-F0203` で拒否し、package
resolver / 明示した別のasset policyを要求します。存在しないtask-load hostはunusedならloadせず、実行時は
従来の `Js.Error` / ModuleLoad境界で失敗します。

load identityはspecifier文字列ではなくresolverが返すexact host module identityです。異なるrelative spellingや
re-export pathが同じidentityへ解決される場合も、一runtime内で一moduleとして扱います。

resolved host moduleごとに、全foreign blockを合わせてload modeを決めます。

- pure function / value / constructor / method / propertyが一件でもあれば**pure-load**。
- opaque typeとtask memberだけなら**task-load**。

pure-loadでは、対象moduleとそのtransitive host dependencyの評価が同期的・非throw・決定的で、外部状態を観測も
変更もしないことをbinding authorが保証します。runtimeはSeseragi dependencyの初期化順でhost moduleを一度評価し、
exportをbindしてから、そのmoduleを参照するtop-level pure expressionを評価します。保証違反はbinding defectです。

task-loadでは、Seseragi moduleのimportと初期化だけでhost moduleを評価しません。最初のtask memberを実行した時点で
lazy loaderを開始し、成功後に対象exportを呼びます。同じidentityへの並行した初回callは一つのloadを共有します。
loadのsuccessまたはfailureはruntime中memoizeし、後続callでmodule initializerをretryしません。load failureは
phaseをModuleLoadとして保持する`Js.Error`です。

host module load自体にportableなcancellationはありません。待機中のforeign Taskがcancelされた場合、そのcallerは
cancellationを観測しますが、共有loadは継続して結果をmemoizeできます。load成功後にtask memberを呼び始めている場合の
cancellationは7.11と各bindingの明示contractに従い、推測でhost operationをcancelしません。

別foreign blockのtask memberだけを見てlazy-loadと判断してはなりません。同じresolved identityにpure memberがあれば
module全体がpure-loadです。module初期化にside effectや失敗がある場合、そのidentityへpure memberを宣言できず、
すべてtask memberとしてbindしなければなりません。

foreign blockのlocal名は通常のimportと同じmodule scopeへ入ります。export名が異なる場合は
文字列で指定します。

```seseragi
foreign "typescript" from "legacy-lib" {
  pure fn parseDate text: String -> Js.Nullable<Date> = "parse_date"
  pure value libraryVersion: String = "VERSION"
}
```

`= STRING` は現在のforeign namespaceにある一つのexactなown property keyです。`.`、`[`、`#`などをpath separatorと
して解釈せず、`"metrics.count"`はその文字列全体をkeyとするmemberだけを指します。prototype chainやdefault export
内部を暗黙探索しません。

nested host namespaceはforeign block内のcontextual `namespace`で表します。

```seseragi
pub foreign "typescript" from "analytics" {
  namespace metrics = "Metrics" {
    task fn count values: Array<Float> -> Float

    namespace format = "Format" {
      task fn label value: Float -> String
    }
  }
}
```

local namespace名はmodule aliasと同じlower-nameです。`= STRING`を省略するとlocal spellingをhost keyに使い、指定時は
caseを含めexactに一致させます。namespaceは任意段数nestでき、各段を一つのown property lookupとして扱います。
`metrics.count`と`metrics.format.label`はSeseragiのqualified nameであり、任意値のfield accessではありません。
namespace外からnested memberをunqualifiedに参照できず、named import / re-exportは6章の公開namespace規則に従います。

namespace path lookupは各foreign call、constructor、property、value readの直前にrootから行います。task-load moduleでは
module load成功後かつTask実行中にだけlookupし、module importやTask構築時には行いません。segmentが存在しない、own
propertyでない、途中segmentがobject / functionでない、最終memberが要求call kindと一致しない場合はtask memberを
`Js.Error`のBindingLookup phaseで失敗させます。getter throwも同phaseで元causeを保持します。pure memberを含む
identityは従来どおりpure-loadで、lookupとgetterが同期的・非throw・決定的であることもbinding authorの保証です。

namespace functionはproperty callの暗黙receiverを渡さず、top-level functionと同じ`this = undefined`で呼びます。
receiverが必要なhost operationは`method fn`と明示receiverを使います。opaque typeだけのnamespaceはruntime lookupを
要求しません。`pure value`はpure-load binding初期化時にpathとmemberを一度読み、変換後の不変値を再利用します。
root moduleのload mode、single-flight、failure memoizationはnested memberを平坦化した全体で決めます。

### generic foreign call のcodec

foreign functionとopaque typeは型parameterを保ちます。

```seseragi
pub foreign "typescript" from "schema-api" {
  opaque type Schema<A>
  task fn make<A> value: A -> Schema<A>
  task fn read<A> schema: Schema<A> -> A
}
```

`Schema<String>` と `Schema<Bool>` は異なる型です。runtimeではどちらも同じhost object identityを
保持し、型argumentを理由にobjectのcopyやrecord化をしません。opaque型の生成brandは型argumentの
静的な関係だけを保ち、host objectへpropertyを追加しません。

現在のgeneric foreign呼び出しは、compilerがcall siteで全型parameterを具体的なrank-1の
`Unit`、`Bool`、`Char`、`String`、`Int`、`Float`へ確定できる場合に限ります。
compilerはその型の既存foreign codecを内部の引数としてwrapperへ渡します。この引数はhost functionへ
渡さず、hostからの戻り値も同じcodecで検査します。たとえば`read<String>`がnumberを返せば、task
callは`Js.Error`で失敗します。型argumentを消して任意値を通すことはしません。

型が確定した関数の変数への保存と部分適用にも、このcodec選択を保持します。未確定のgeneric
forwarding、構造型やhigher-kindedな型parameterを必要とする呼び出しは、生成前に
`SES-F0102` / `foreign.generic-codec-policy-required`で拒否します。この範囲外を利用するには明示した
別の境界policyが必要です。生成raw bindingのgeneric signature自体を特定の型へ書き換えません。

## 7.3 foreign call mode

foreign関数は `pure` または `task` のどちらかを必ず指定します。

### pure

```seseragi
pure fn clamp value: Float -> min: Float -> max: Float -> Float
```

binding authorは、対象が同期的・決定的・非throw・外部状態を観測も変更もしないことを
保証します。戻り値がStringやIntなどへ安全に変換できることも保証に含みます。違反は
binding defectです。戻り値の型を `Js.Promise<A>` にすると `SES-F0001` です。

### task

```seseragi
task fn readFile path: String -> String
task fn fetchJson url: String -> Js.Unknown
```

宣言された最後の型はsuccess値です。hostが返すPromiseは待つので、`Js.Promise<A>` ではなく `A` と書きます。
`Js.Promise<A>` と書くと `SES-F0001` です。Seseragiから見える型は自動的に次へなります。

```text
readFile  : String -> Effect<{}, Js.Error, String>
fetchJson : String -> Effect<{}, Js.Error, Js.Unknown>
```

adapterは関数呼び出し時の同期throwと、戻り値がPromiseLikeならrejectionを捕捉します。
同期値なら即座に成功したEffectへ変換します。Effectをrunするまで対象関数は呼びません。
task-load moduleでは同じEffect error channelがmodule load failureも扱います。`Js.Error` metadataは
ModuleLoad、BindingLookup、SynchronousThrow、PromiseRejectionを区別し、diagnosticとcross-language stackでphaseを
失いません。

## 7.4 arityとcurry

foreign関数の宣言はSeseragiの通常構文を使いますが、adapterはすべての値引数を集めてから
TypeScript関数を一度だけuncurried callします。

```seseragi
pure fn slice text: String -> start: Float -> end: Float -> String
```

`slice "hello" 1.0 4.0` はhost上で `slice("hello", 1, 4)` を一度呼びます。`slice "hello"`
はhostを呼ばず、残り二引数を待つSeseragi関数です。

## 7.5 境界型

TypeScript backendは次の型をforeign宣言内とinterop moduleで提供します。

```text
Js.Unknown
Js.NullOr<A>
Js.Nullable<A>
Js.UndefinedOr<A>
Js.Promise<A>
Js.Error
Js.Object
Js.Number
Js.String
Js.Null
Js.Undefined
Js.MutableArray<A>
Js.Callback<Args, Result>
```

- `Js.Unknown` はdecoderで検査するまで通常値として操作できない。JSONの値は `json.fromUnknown` で読む（10.9）。
- `Js.NullOr<A>` は `A | null` の境界表現。
- `Js.Nullable<A>` は `Js.UndefinedOr<Js.NullOr<A>>` のconvenience alias。二つは同じ型で、診断は展開した形を表示する。
- `Js.UndefinedOr<A>` は `A | undefined` の境界表現。
- `Js.Promise<A>` はraw Promiseで、通常コードではTaskへ変換する。
- `Js.Object` はfieldを直接読めないopaque object。
- `Js.Number` と `Js.String` は検査前のhost primitive。
- `Js.Null` と `Js.Undefined` はそれぞれのhost singleton。
- `Js.MutableArray<A>` はhostとidentityを共有する可変array。
- `Js.Callback` はhost callback ABIを表すopaque値。

境界型から通常型への暗黙変換はありません。

## 7.6 primitive変換

| Seseragi | TypeScript境界 |
| -------- | -------------- |
| `Bool`   | `boolean`      |
| `Char`   | `string`       |
| `String` | `string`       |
| `Float`  | `number`       |
| `Int`    | `number`       |
| `BigInt` | `bigint`       |
| `Unit`   | `undefined`    |
| `Never`  | `never`        |
| `Bytes`  | `Uint8Array`   |

CharはUnicode scalar一個を表すJavaScript stringへ写像し、入力時にscalar数が一個であることと
unpaired surrogateを含まないことを検査します。TypeScriptの`string`からCharを自動推論しません。
通常の`String`はUnicode scalar列として、unpaired high/low surrogateをcodec境界の両方向で拒否します。
valid surrogate pair、NUL、BOM、空文字列を含む有効な文字列は正規化・置換せず保持します。
collection/recordやcallback/taskの内側でも同じ検査を行います。検査前のraw carrierである
`Js.String`はhost stringをそのまま保持し、通常の`String`とは区別します。
`Int` はsafe integer範囲のhost `number`へ写像します。foreign入力は`typeof value === "number"`、finite、
integral、`Number.isSafeInteger`の順に検査し、hostの`-0`をSeseragiの`0`へ正規化します。出力もsafe integer
であることを検査して通常の`number`を返します。`Float`もhost型は`number`ですが、Intとの選択はbindingの
Seseragi型または8.4のconverter設定で決まり、値から推論しません。
`Float` は `typeof value === "number"` だけを検査し、`NaN`、無限大、`-0` を両方向でそのまま渡します。
`BigInt` は`std/big-int`の任意精度整数で、host `bigint` と値を保って相互変換します。Intとの暗黙変換や
同一adapterの共有は行いません。
BytesとUint8Arrayは10.8の規則により両方向でcopyし、mutable viewを共有しません。

## 7.7 collectionとrecord

- `Array<A>` は境界で `ReadonlyArray<Ts(A)>` と相互変換する。hostの配列の穴は `undefined` として検査する。
- `Bytes` は境界で `Uint8Array` と相互変換し、必ずsnapshot copyする。
- `List<A>` は自動変換しない。`Array` を経由する明示関数を使う。
- tupleは同じ長さのreadonly tupleへ変換する。
- recordはreadonly objectへfieldごとに変換する。
- optional record fieldはTypeScriptのreadonly optional propertyへ変換し、absentとpresentを保持する。
- structとADTはforeign引数へ暗黙変換しない。明示adapterまたは生成ABIを使う。

TypeScript objectは可変でありうるため、foreign objectをSeseragi recordとして参照共有
しません。入力時にsnapshotを作り、出力時に新しいobjectを作ります。

native optional record fieldのabsentはpropertyを生成しません。presentなfieldの値がMaybeや
Js.UndefinedOrであってもpresenceを別に保持します。raw `.d.ts` optional propertyは8.5のとおり既定では
Js.UndefinedOrへ変換し、missingとexplicit undefinedを推測でnative optional fieldへ統合しません。

## 7.8 optional、nullable、rest

raw foreign bindingのoptional parameterは `Js.UndefinedOr<A>` と宣言します。
`Js.Undefined` はargumentの省略ではなく `undefined` 一個へ変換し、host functionのarityを
保ちます。通常のSeseragi APIでは手書きadapterが `Maybe<A>` を受け、raw型へ変換します。
末尾argumentを本当に省略する必要があるAPIには、引数数ごとに別bindingを定義します。

境界型と `Maybe<A>` は、次のPrelude関数で明示的に変換します。

```text
Js.nullableToMaybe    : Js.Nullable<A> -> Maybe<A>
Js.nullOrToMaybe      : Js.NullOr<A> -> Maybe<A>
Js.undefinedOrToMaybe : Js.UndefinedOr<A> -> Maybe<A>
Js.maybeToNullOr      : Maybe<A> -> Js.NullOr<A>
Js.maybeToUndefinedOr : Maybe<A> -> Js.UndefinedOr<A>
```

hostの `null` と `undefined` はそれぞれ一つだけなので、`Just` の中身が `null` か `undefined` なら、境界を往復すると
`Nothing` になります。たとえば `Just ()` を `Js.maybeToUndefinedOr` へ渡すと `undefined` です（7.6）。

rest parameterは次の形で末尾に一つだけ宣言できます。

```seseragi
pure fn join separator: String -> ...parts: Array<String> -> String
```

adapterは `parts` をhost callの末尾へspreadします。`join ", " ["a", "b"]` はhost上で
`join(", ", "a", "b")` を一度呼び、`join ", " []` は `join(", ")` を呼びます。

- Seseragiから見た型は通常の引数と同じく `String -> Array<String> -> String` です。
- rest parameterの型は `Array<A>` です。それ以外の型は `SES-F0001` です。
- rest parameterだけを持つ関数も宣言できます（`pure fn max ...values: Array<Float> -> Float`）。
- methodでは受け手の後に書きます。propertyには書けません。

## 7.9 overload

TypeScript overloadは自動dispatchしません。一つのforeign名へ、選択したoverloadごとに
異なるlocal名を付けます。

```seseragi
foreign "typescript" from "formatter" {
  pure fn formatText value: String -> String = "format"
  pure fn formatNumber value: Float -> String = "format"
}
```

複数signatureを一つにunion化したり、呼び出し時にTypeScript checkerへ選択を委譲したり
しません。

## 7.10 class、constructor、method、property

foreign classはopaque typeとしてbindします。

```seseragi
foreign "typescript" from "db-client" {
  opaque type Client
  opaque type Rows

  task constructor fn newClient url: String -> Client = "Client"
  task method fn query self: Client -> sql: String -> Rows = "query"
  pure property fn clientName self: Client -> String = "name"
}
```

- constructorは `new ExportedClass(...args)` を呼ぶ。
- methodは第一引数をreceiverにし、hostの `receiver[name](...args)` を呼ぶ。
- propertyは追加引数を持たず、hostの `receiver[name]` を読む。
- `task` modeはthrow、Promise、getter effectをTaskへ閉じる。
- `pure` method/propertyは7.3のpure保証を満たす場合だけ使える。

opaque foreign objectのidentityはhost object identityです。ただしSeseragiにidentity比較は
公開しません。同じobjectをmethodへ渡すことはできます。

opaque typeの値は、オブジェクトとは限りません。TypeScriptのenumやliteralのunionのように、文字列や数を表すhostの型も
opaque typeになります。実行時の検査は `null` と `undefined` だけを拒否し、ほかの値は変えずに受け渡します。hostが
`null` や `undefined` を渡しうる場合は、`Js.NullOr<T>` などを型に書きます。オブジェクトだけを受け取りたい場合は
`Js.Object` を使います。

## 7.11 callback

同期pure callbackだけは自動adapterできます。

```seseragi
pure fn mapValues callback: (String -> String) -> values: Array<String>
  -> Array<String>
```

hostが宣言より多い引数でcallbackを呼んだ場合、余分な引数は捨てます。`values.map(callback)` は
callbackを `(value, index, array)` で呼びますが、上の宣言では `value` だけを渡します。宣言より少ない
引数で呼んだ場合は、`Unit` 引数であっても暗黙に `undefined` を補わず runtime defect です。
host が `callback()` のように引数なしで呼ぶ API には、host 側で `callback(undefined)` と渡すか、
`Js.Callback` と手書き adapter を使ってください。

callbackを呼べるのは、寿命を書かなければforeign functionが戻るまでです。hostがその後も呼ぶ場合は、
引数の型の前に寿命を書きます。

| 書き方 | callbackを呼べる期間 |
| --- | --- |
| なし、または `during-call` | foreign functionが戻るまで |
| `until-settled` | `task` が返すPromiseLikeがsettleするまで |
| `retained` | 解除Taskを実行するまで |

```seseragi
foreign "typescript" from "./events.mjs" {
  opaque type OnRegistration
  task fn on listener: retained (String -> Unit) -> OnRegistration
  task fn off registration: OnRegistration -> Unit = release on method "unsubscribe"
  task fn each visit: until-settled (String -> Unit) -> Unit
}
```

- 寿命はforeign functionの引数にだけ書けます。型の一部ではなく、一般の関数型には付きません。
- 寿命を書けるのは関数型の引数だけです。`until-settled` と `retained` は `task` にだけ書けます。
- `retained` を持つtaskの戻り値は登録です。同じblockまたはnamespaceで宣言した、型parameterのない
  `opaque type` にします。同じmoduleのforeign blockでは、hostがその型の値をprogramへ渡すところを、ほかに
  作れません。戻り値、`value`、callbackの引数と、それらの中にある `Array` やrecordなどを調べます。
- `retained` を持つtaskには、同じblockまたはnamespaceに解除Taskがちょうど1つ必要です。解除Taskは登録を
  1つ受け取り、`Unit` を返します。

これらに反する宣言は `SES-F0001` です。

解除Taskは `= release 登録するtaskの名前` と書きます。host側の解除方法はその後ろに書きます。

| 書き方 | host側の解除 |
| --- | --- |
| `= release on` | 登録時にhostが返した関数を引数なしで呼ぶ |
| `= release on method "off"` | 登録時にhostが返した値のmethod `off` を引数なしで呼ぶ |
| `= release on function "off"` | host export `off` に、登録時にhostが返した値を渡す |

解除Taskは、先にcallbackを呼べなくしてからhost側を解除します。2回目以降はhostを呼びません。1回目が
失敗していれば、同じ失敗を返します。登録をほかのforeign functionへ渡すと、hostは自分が返した値を受け取ります。

期間を過ぎた呼び出しは、Seseragiの関数を実行せずに `CallbackReleasedError` になります。callbackの戻り型が
`Js.Promise` なら同じerrorでrejectし、それ以外ではthrowします。

別のmoduleの宣言や型parameterを通ってhostから戻った値は、型が同じでも登録ではありません。解除Taskに渡すと
hostを呼ばずに失敗し、`Js.Error` になります。

登録するtaskがhostの応答を待つ間にcancelされた場合は、すぐにcallbackを呼べなくします。hostが登録を
終えたら解除し、それからcancelを完了します。この解除が失敗したときは、programに失敗を受け取る場所がないため、
5.11のfinalizerと同じくdefectになります。登録が済んだ後の解除は、`Effect.bracket` などのresource APIで保証します。

callbackからTaskを実行する場合は、`Js.Callback` とresource APIを使う手書きadapterが必要です。callbackの寿命、
解除操作、cancellationをhostの型から推測しません。

## 7.12 TypeScriptからSeseragiを呼ぶ

公開Seseragi宣言にはTypeScript向けwrapperと `.d.ts` を生成できます。TypeScript ABIは
次のとおりです。

- 公開関数はuncurried functionとして公開する。
- `Int` と `Float` は `number`、`BigInt` は `bigint`。
- recordとtupleはreadonly TypeScript型。
- nominal structはreadonly objectと非公開 `unique symbol` brand。
- ADTは `tag` を持つdiscriminated union。
- `Maybe` と `Either` もADTとして公開し、nullやthrowへ暗黙変換しない。
- `Task<A>` は `Promise<A>`、`Effect<{}, E, A>` は `Promise<Either<E, A>>` として公開する。
- opaque型はconstructorとfieldを公開せず、brandされたopaque型として出力する。

```seseragi
pub fn add x: Int -> y: Int -> Int = x + y
```

は概念上、次のdeclarationを生成します。

```typescript
export declare function add(x: number, y: number): number;
```

wrapperはInt引数へfinite / integral / safe integer検査とnegative-zero正規化を適用してからSeseragi関数を
呼び、Int戻り値も同じsafe integer契約を検査して`number`として返します。検査不能な値をunchecked castしません。

environment requirementが残る `Effect<R, E, A>` はTypeScriptへ直接exportできません。
Seseragi側の公開wrapperでenvironmentをprovideし、Taskへ変換してからexportします。

### 出力の作り方

`seseragi build --emit library` は、`[exports]` に書いた module ごとに `<module>.js` と `<module>.d.ts` を出力します。
`[exports]` があり `[run]` がない package では、`seseragi build` だけで同じ出力になります。

```toml
[exports]
"." = "api"
```

```typescript
import { add } from "./dist/api.js"

add(1, 2) // 3
```

- 複数の名前が同じ module を指すときは、一つにまとめます。
- module が二つ以上あるときは、型の宣言を `library-types.d.ts` にまとめます。どの module から受け取った値も、同じ型として渡せます。
- 出力するファイルが、package のほかの出力と同じ名前になるときは、上書きせずに build を止めます。
- `pub import { … }` で再公開した package 内の関数も、その module の関数として出力します（6.7）。
- 型は、出力する関数が参照するものだけを宣言します。`impl` の method は出力しません。
- `Unit` だけを受け取る関数は、引数のない関数になります。
- 失敗しない `Effect` は、`Task` と同じ `Promise<A>` になります。

### 呼び出しの失敗

| 起きたこと | 同期の関数 | `Promise` を返す関数 |
| --- | --- | --- |
| 引数の個数や値が型に合わない | `HostValueError` を throw する | `HostValueError` で reject する |
| `Effect` の失敗 | - | `Left` で resolve する |
| defect や取り消し | throw する | reject する |

`HostValueError` の message は、合わなかった場所を示します。渡された値は載せません。

### 関数を受け取る関数

公開関数の引数が関数のとき、TypeScript の関数をそのまま渡せます。別名の先が関数の場合も同じです。

```seseragi
pub fn mapAll<A, B> convert: (A -> B) -> values: Array<A> -> Array<B> = ...
```

```typescript
export declare function mapAll<A, B>(convert: (argument0: A) => B, values: readonly A[]): readonly B[];
```

- `A -> B -> C` の関数は、引数を並べた `(argument0: A, argument1: B) => C` になります。Seseragi の中で引数を
  一部だけ渡した時点では呼ばず、引数がそろったときに呼びます。
- `Unit` だけを受け取る関数は、引数のない関数になります。`Unit` を返す関数の結果は `undefined` です。
- 関数であることは、公開関数を始める前に確かめます。返した値は呼ばれるたびに検査し、型に合わなければ
  `HostValueError` です。message には、関数を受け取った公開関数の名前が入ります。
- `A` そのものの値は検査できません。結果が型引数の関数に `async` の関数を渡すと、`Promise` がその型の値になります。
- 渡した関数が投げたエラーのオブジェクトは、そのまま呼び出し側へ届きます。オブジェクト以外を投げたときは、
  その値を `cause` に持つ `Error` が届きます。`Effect` の型付きの失敗にはなりません。

渡す関数は、同じ引数に同じ結果を返し、副作用を持たないものにします。これは呼び出し側の責任です。
呼ばれる回数と順序は決まっておらず、一度も呼ばれないこともあります。渡した関数の中から、同じ package の
公開関数を呼んでもかまいません。

Seseragi の側は、受け取った関数を値の中に保持できます。このため渡した関数は、別の公開関数の呼び出しや、
`Promise` が決着した後にも呼ばれることがあります。`HostValueError` と、渡した関数が投げたエラーも、
そのときの呼び出しで起きます。解放の手続きはありません。

次の関数は渡せません。その引数を持つ公開関数は、下の `SES-F0104` になります。

- `Effect` か `Task` を返す関数
- 引数に関数を持つ関数と、配列・record・`Maybe` などの中に関数を持つ関数
- 引数にだけ現れる型引数を持つ関数。ほかの引数か、渡す関数の結果にも現れれば使えます

### 出力できない公開宣言

次の公開宣言があると、`SES-F0104` で build を止め、何も出力しません。

- environment が残る関数
- trait 制約を持ち、その trait の設定がないか、7.14 の対応範囲に入らない関数
- 上の「関数を受け取る関数」の範囲に入らない形で、引数か結果に関数の値を含む関数
- TypeScript が引数から型引数を推論できない関数
- 演算子
- `pub let` の値
- `pub import * as` で名前空間ごと再公開した値
- `pub foreign` の関数と値。型だけの block は止めません
- 標準ライブラリや foreign の値の再公開

## 7.13 ABI安定性

生成物内部のclosure、dictionary、ADT layoutはbackend実装詳細です。外部から利用できるのは
生成wrapperと `.d.ts` だけです。同じpublic signatureを保つ限り、内部表現を変更できます。

public signatureの型、parameter順、opaque性、ADT variantを変えることはTypeScript ABIの
breaking changeです。

## 7.14 generic public ABI

rank-1でconstraintを持たないpublic generic functionは、型parameterを同じ順のTypeScript genericとして
exportできます。

```seseragi
pub fn firstOr<A> fallback: A -> values: Array<A> -> A = ...
```

```typescript
export declare function firstOr<A>(fallback: A, values: readonly A[]): A;
```

ABI wrapperはAそのものをopaque host valueとしてpass-throughし、Array、tuple、record、Maybe、Eitherなど既知の
outer shapeだけを検査・copyします。TypeScript type argumentはruntimeに存在しないため、Aの値をinstanceof、tag、
typeofで検査したことにしません。Seseragiのparametricityにより、unconstrained functionはAを型固有に観測できず、
保持、並べ替え、返却、parametric callbackへの受け渡しだけができます。

次はdefaultでTypeScript export errorです。

- trait constraintを持ち、そのtraitの設定がないgeneric function
- higher-kinded、rank-2以上、existentialな型parameter
- Aのruntime codec、foreign opaque layout、mutable host identityを要求するsignature
- public型へ現れない型parameter、またはTypeScriptが推論できない配置だけに現れる型parameter

### trait の辞書を受け取る関数

trait 制約を持つ関数を公開するには、制約に書いた trait と、その上位の trait すべての設定を
`seseragi.toml` に書きます。設定のない制約を、名前の似た TypeScript の `extends` へ推測しません。

```toml
[tool.typescript-abi.traits."std/prelude::Eq"]
name = "EqDictionary"
methods = { eq = "equals" }

[tool.typescript-abi.traits."std/prelude::Ord"]
name = "OrdDictionary"
methods = { compare = "compare" }
```

- 表の名前は `<import のパス>::<trait 名>` です。パスはその package のソースに書く import と同じです。
  標準の trait は `std/prelude::Eq`、自分の package の trait は `self/api::Size`、依存 package の trait は
  `shapes::Area` のように書きます。再公開された trait は、元の宣言と同じ trait として扱います。
- `name` は辞書の TypeScript の型名です。
- `methods` は、その trait が宣言する method と TypeScript 名の対応です。trait の method は本体を
  持たないので、すべての method に書きます。上位の trait の method は、上位の trait の設定に書きます。

次の関数は、下の宣言になります。

```seseragi
pub fn largest<A> left: A -> right: A -> A
where Ord<A> = ...
```

```typescript
export type EqDictionary<A> = { readonly equals: (argument0: A, argument1: A) => boolean }
export type OrdDictionary<A> = EqDictionary<A> & {
  readonly compare: (argument0: A, argument1: A) => Readonly<{ tag: "Less" | "Equal" | "Greater" }>
}
export declare function largest<A>(ord: OrdDictionary<A>, left: A, right: A): A;
```

辞書は制約を書いた順に、元の引数より前に並びます。引数名が重なるときは、辞書の名前を変えます。
上位の trait がある辞書は、上位の method も持つ一つのオブジェクトです。`eq` と `compare` の結果が
食い違わないことなど、trait の法則を守るのは呼び出し側の責任です。

wrapper は次のように検査します。

- 関数を始める前に、辞書のすべての method を一度だけ取り出し、関数であることを確かめます。
- method が返した値は、呼ばれるたびに検査します。型に合わなければ `HostValueError` です。この誤りは
  message には公開関数の名前が入ります。関数の処理の途中でも起き、`Promise` を返す関数では `HostValueError` のまま reject します。
- method が `A` そのものを返すときは、その値を検査できません。
- method が投げたエラーのオブジェクトは、そのまま呼び出し側へ届きます。文字列などオブジェクト以外を
  投げたときは、その値を `cause` に持つ `Error` が届きます。

次の制約と trait は公開できません。

- 関数の型引数そのものでない型への制約（`Eq<Array<A>>` など）
- 型を受け取る型の trait（`Functor` など）
- 自分の型引数か制約を持つ method、`Effect` を返す method がある trait

次の設定は、`seseragi.toml` の誤りとして build を止めます。使わない設定も調べます。

- 見つからない trait、同じ trait への二つの設定
- trait にない method、名前のない method
- TypeScript の型名に使えない `name`、重なった `name`
- 一つの辞書の中で重なった method の名前

公開した関数が使う設定と、生成した compiler の版と、その二つの digest を `artifact-manifest.json` の
`typescriptAbi` に記録します。辞書の引数を足すことと、辞書の形を変えることは、TypeScript 側に直しが要る
変更です。

generic struct / ADTはすべてのfieldがexport可能で、type parameterが上のopaque leaf規則だけで使われる場合に
TypeScript generic readonly typeを生成できます。brandはtype constructorごとに一つで、type argumentごとに
新しいruntime brandを作りません。wrapperはouter tag / fieldを検査し、Aのleafは検査不能であることをgenerated
metadataへ記録します。

## 7.15 source mapとcross-language stack

TypeScript backendはECMAScript source map v3を生成し、user declaration・expression・patternのrangeを生成JSへ
対応づけます。`sourcesContent` を含め、source URIはpackage identityを基準にした
`seseragi://<package>/<module>` 形式とし、build machineのabsolute pathをartifactへ埋めません。foreign wrapper、
dictionary passing、do desugarなどcompiler生成frameも元source rangeまたはgenerated markerを持ちます。

runtime defectと未処理Js.Errorのstackはsource mapを適用してから表示します。既定表示はSeseragi user frameを
優先し、compiler-generated frameを畳みますが、foreign境界を消しません。TypeScript / JavaScript frameは
`[typescript]`、Seseragiから生成されたwrapperは `[interop]` と表示し、`--show-internals` で畳んだframeを展開
できます。host packageが有効なsource mapを提供する場合は元TypeScript sourceまでchainし、なければJS locationを
保持します。

task foreign callは同期throw / Promise rejectionを捕捉した時点のhost stackと、Taskを作ったSeseragi call siteを
causal chainとしてJs.Errorへ保持します。awaitやschedulerを越えても「どこで開始し、どこで失敗を観測したか」を
別frame groupで示します。stack text自体はABIではありませんが、frameのlanguage、package、module、source range、
generated flagを持つmachine-readable formをdiagnostic JSONへ出せます。

source mapが欠落・破損していても元errorを隠さず、unmapped frameとsource-map warningを出します。path traversalを
含むsource URI、artifact外のsourcesContent読込、network source map取得は行いません。
source mapは、hostのファイルの `sourceMappingURL` が指すdata URLか、同じpackageの中のファイルから読みます。
`sourceMappingURL` がなければ、JS locationのまま警告も出しません。警告は通常の文字表示だけに出します。JSON診断は
形を変えず、JS locationを持つframeをそのまま出します。
host stackにabsolute pathが含まれる場合、known package root内はpackage-relative URIへ変換し、それ以外はbasename
だけを既定表示します。machine path全体をdiagnostic artifactへ保存するには明示debug optionを要求します。
known package root内のhost source URIは `package://<package-name>/<relative-path>`、外部host packageは
`package://<host-package-name>/<package-relative-path>` です。package外でidentityを解決できないframeはuriをnullにし、
absolute pathやbasenameから偽のpackage identityを作りません。

`--diagnostic-format json` はcompile diagnosticだけでなく、未処理typed failureとdefectもstderrへ一行の
RuntimeDiagnostic JSONとして出します。schema 1はkeyを次の順で持ちます。

```text
schema: 1
kind: TypedFailure | Defect | Cancellation
phase: ModuleLoad | BindingLookup | SynchronousThrow | PromiseRejection | null
message: user-facing summary
groups: causal orderのarray
  role: Initiated | Thrown | Observed
  frames: outermostからinnermostのarray
    language: seseragi | typescript | interop
    function: source上のnameまたはnull
    uri: package-relative / seseragi URIまたはnull
    range: { start, end } またはnull
    generated: Bool
```

rangeは0-based・end-exclusive UTF-8 byteです。Initiatedはforeign Taskを作ったSeseragi call、Thrownはhostの
throw / rejection origin、Observedはawait / bind後にfailureを受け取ったSeseragi位置です。同じ位置ならInitiatedと
Observedを一groupへ畳んでObservedにします。通常表示で畳むinterop frameもJSONでは保持し、generated=Trueにします。
BindingLookupはwrapperがnamespace pathまたは最終member shapeを検証したgenerated interop frameをThrown groupへ
置き、lookup対象のhost property keyをmessageに含めます。getterがthrowした場合だけ元host frameを同groupへ続けます。
host stackに位置がない場合はuri / rangeをnullにし、架空のsource位置を生成しません。object keyとframe順は上の順、
末尾newline一つ、ANSIなしです。RuntimeDiagnostic自身のserialization failureで元failureを置き換えてはなりません。

## 7.16 native ターゲットの foreign

native ターゲットは TypeScript / JavaScript の module を実行しません。`foreign` block のメンバーは、
native 用のブリッジがあるときだけ native で使えます。

- program が使うメンバーにブリッジがなければ、build error です。error はそのメンバーの宣言の位置を指します。
  実行時の失敗にはしません。
- program が使わないメンバーには、ブリッジは要りません。使わないメンバーだけを持つ `foreign` block があっても、
  module は native で build できます。
- native は host module を読み込みません。pure-load の module（7.2）は、TypeScript ターゲットでは初期化のときに
  評価されますが、その評価は外から観測できない約束なので、読み込まないことで結果は変わりません。

### ブリッジ

ブリッジは、package の中の Rust クレートです。`seseragi.toml` の `[foreign.native]`（11.9）で、クレートと、
specifier ごとのクレートの公開関数を宣言します。

- クレートは、外部 provider のクレート（15.60、15.61）と同じ規則に従います。依存できるのは
  `seseragi-provider-abi` と、同梱した crates.io のクレートだけです。
- 公開関数は `seseragi_provider_abi::Provider` を返します。block の関数ごとに、メンバー名で one-shot の操作を
  登録します。constructor・method・property（7.10）も関数と同じく一つの操作です。
- program が使う関数の操作が登録されていなければ、program は `main` の前に終了コード 2 で止まります。
  そのブリッジを指すどの block にもない名前の登録も同じです。使わない関数は登録しなくてかまいません。
- いくつかの block（別の module の block も含みます）が、同じブリッジを指してかまいません。

### 呼び出し

- 引数は、宣言の順に一つの `Value::Array` にまとめて、一度だけ渡します（7.4）。引数のない関数には空の
  array を渡します。method と property では、受け手が最初の引数です。
- rest parameter（7.8）は展開しません。最後の要素に、一つの `Value::Array` として入ります。
- `pure` の関数は、呼んだ場所で結果を待ちます。成功以外の結果、または宣言の型に合わない成功値は binding defect
  です。
- `task` の関数は、Effect を run したときに呼びます。成功値は宣言の型で検査します。型付きの失敗は
  `Value::String` の message で返し、phase が SynchronousThrow の `Js.Error` になります。それ以外の失敗や
  provider の defect は defect です。

ブリッジを通る型は、今は `Unit`、`Bool`、`Int`、`Float`、`String`、`Bytes`、opaque type と、それらの
`Array` です。関数は、引数と結果がこれらの型の関数（callback）も受け取れます。それ以外の型を使う関数、
namespace の中のメンバー、値のメンバーを program が使うと、宣言の位置で build error になります。

### callback

関数型の引数は、ブリッジに貸す callback です。貸す期間は、宣言した寿命（7.11）で決まります。

- 引数の `Value::Array` で、callback の位置には、その呼び出しの callback の中での番号（0 から、`Value::Int`）が
  入ります。
- ブリッジは、`Call::callback` で得た callback を、`[番号, 引数の Value::Array]` の `Value::Array` で呼びます。
  callback の結果は `Reply::Value` で返ります。
- 寿命を書かない callback を呼べるのは、ブリッジの handler が返るまでです。TypeScript の host が、関数から返る前に
  callback を呼ぶのに当たります。callback の中から、別の `foreign` の関数を呼んでもかまいません。
- `until-settled` の callback を呼べるのは、`task` の操作が終わるまでです。`Completion::Pending` を返したときは、
  `Completer` で結果を渡すまでです。
- `retained` の callback を呼べるのは、解除 Task を実行するまでです。program が登録の値を手放しても、解除するまで
  呼べます。
- 寿命が終わった callback の呼び出しは、program の関数を実行せず、`Reply::Aborted` になります。返事を待っていた
  呼び出しも同じです。
- `pure` の関数では、handler は呼び出したスレッドで動きます。program は、そのスレッドの上で同期的に呼ばれた
  callback だけを実行します。別のスレッドからの呼び出しは `Reply::Aborted` になります。
- `task` の関数では、handler は別のスレッドで動きます。program は、callback の呼び出しを受け取ると、自分の
  スレッドでその callback を実行して答えます。handler はその答えを待ちます。
- callback の中で起きた defect は、callback を貸した呼び出しが終わったあと、その呼び出しの defect になります。
  `retained` の callback では、ブリッジに `Reply::Aborted` を返し、内容を標準エラーに出して、program を続けます。
  TypeScript の host が、callback の例外を受け取るのに当たります。

### 登録と解除

`retained` の callback を渡す関数と、その解除 Task（7.11）は、それぞれ一つの操作です。

- 登録の操作は、`Value::Handle` を返します。program は、それを登録型の値として持ちます。
- 解除の操作は、解除 Task の名前で登録します。引数は、登録の操作が返した handle だけです。成功値は
  `Value::Unit` です。`method` と `function` の指定は TypeScript の host の呼び方なので、ブリッジには渡しません。
- program は、callback を閉じてから解除の操作を呼びます。
- 解除の操作を呼ぶのは一度だけです。2回目からの解除 Task は、1回目と同じ結果になります。
- 登録の途中で取り消されると、program は callback を閉じて登録の操作の結果を待ち、登録されていれば解除してから
  終わります。登録の操作には取り消しを伝えません。登録の途中で、`retained` ではない callback が defect に
  なったときも、解除してから defect で終わります。
- 登録の関数を使う program では、解除 Task を使わなくても、解除の操作が登録されている必要があります。

### opaque type の値

型引数のない opaque type（7.10）の値は、ブリッジでは `Value::Handle` です。

- ブリッジは、自分が作った `HandleToken` を返します。program はそれを、その opaque type の値として持ちます。
- program がその値を引数に渡すと、ブリッジには同じ token が戻ります。複製ではありません。
- opaque type の値を受け渡せるのは、その型を宣言した block のブリッジとの間だけです。ほかのブリッジの関数の
  型に使うと、宣言の位置で build error になります。
- program がその値をどこからも参照しなくなると、runtime は token を手放します。ブリッジは、token が包んだ値の
  `Drop` で、その値が持つものを解放できます。TypeScript ターゲットで host object が回収されるのに当たります。
  手放す時点は、TypeScript の回収と同じく Seseragi のコードからは決まりません。
