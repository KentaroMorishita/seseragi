# 8. `.d.ts` からのbinding生成

## 8.1 目的

`.d.ts` converterは、TypeScript declarationをSeseragiの型そのものへ翻訳するものでは
ありません。TypeScript moduleを呼ぶためのforeign binding候補と、変換できなかった理由を
生成するtooling contractです。

変換の原則は次のとおりです。

1. 意味を保てる型だけを自動変換する。
2. 表現できない型を `Any` や通常のSeseragi型へ黙って弱めない。
3. TypeScript固有の値は `Js.*` boundary typeまたはforeign opaque typeに残す。
4. purity、throw、side effectを `.d.ts` から推測しない。
5. 生成結果と未変換項目を機械可読reportへ必ず出す。

source frontend、共通IR、Seseragiへの変換、runtime接続の責務は
[18章](18-semantic-interop.md)に従います。本章はTypeScript向けの具体的な
変換方針を定義します。

## 8.2 入力とsymbol解決

converterは、entry `.d.ts`、compiler options、package resolverを入力としてTypeScriptの
programとsymbol tableを構築します。import、re-export、declaration merging、module
augmentationをTypeScriptの名前解決後のsymbolとして読みます。

生成対象はentry moduleがexportするsymbolだけです。transitive dependencyの内部symbolは、
公開signatureから参照される場合だけopaque foreign typeとして取り込みます。

読むのはentryのfile 1つです。`export * from` や `export { v } from` のようにほかのfileから公開するもの、
`export =`、`declare module "m"` の中身は変換せず、Warningを出してreportに残します。

ambient global declarationは既定で無視します。global bindingを生成するには対象symbolを
明示選択しなければなりません。

## 8.3 出力

一回の変換は次を生成します。

- `.ssrg` foreign binding module
- 元symbol、元source location、選択した変換ruleを記録するmetadata
- warningとerrorを含むconversion report
- 手作業が必要なoverload、unsupported type、effect classificationの一覧

生成fileは入力 `.d.ts` と設定が同じなら決定的でなければなりません。symbolはexport名、
source module、signature順で安定sortします。

生成fileを直接編集する運用は前提にしません。手書きadapterは別の `.ssrg` moduleに置き、
生成bindingをimportします。

生成先は `seseragi.toml` のgenerated rootです。手書きadapterは `gen/<module-path>` でbindingを
importします。source rootへ生成fileを置かず、package export mapから直接公開しません。

生成binding blockは `pub foreign` とし、raw boundary型を利用する手書きadapterからimport
できるようにします。applicationの公開APIはraw bindingをre-exportせず、adapterを公開します。

## 8.4 primitive typeの変換

| TypeScript  | 生成するSeseragi型 | 備考                      |
| ----------- | ------------------ | ------------------------- |
| `boolean`   | `Bool`             |                           |
| `string`    | `String`           | 境界でUnicode妥当性を検査 |
| `number`    | `Float`            | 既定。Intはsymbol override |
| `bigint`    | `BigInt`           | 任意精度を保持            |
| `never`     | `Never`            |                           |
| `unknown`   | `Js.Unknown`       | decoder必須               |
| `object`    | `Js.Object`        | field access不可          |
| `null`      | `Js.Null`          | boundary限定              |
| `undefined` | `Js.Undefined`     | boundary限定              |

`void` は関数の戻り値なら `Unit`、それ以外では `Js.Undefined` にします。`any` は既定で
変換errorです。明示的なunsafe optionを有効にした場合だけ `Js.Unknown` へ変換し、symbolごとに
warningを残します。

TypeScriptの`string`は長さ制約を表せないため、converterは`Char`を自動生成しません。Charを要求するAPIは
手書きadapterまたはsymbol overrideでCharを指定し、7.6のUnicode scalar一個の境界検査を生成します。
TypeScriptの`number`だけからIntとFloatを区別できないため、既定はFloatです。Intを要求するsymbol / parameter /
resultはoverrideでIntを指定し、finite / integral / safe integer検査とnegative-zero正規化を行うhost number
adapterを生成します。TypeScriptの`bigint`は既定で`std/big-int`のBigIntへ変換し、Intへは変換しません。

## 8.5 nullabilityとoptional

nullish unionだけは特別に変換します。

```text
T | null                -> Js.NullOr<T>
T | undefined           -> Js.UndefinedOr<T>
T | null | undefined    -> Js.UndefinedOr<Js.NullOr<T>>
```

optional parameterとoptional propertyは `Js.UndefinedOr<T>` です。通常のSeseragi APIへ公開する
手書きadapterで、7.8の関数を使って `Maybe<T>` へ変換します。converterが `Maybe` へ直接変換しないのは、
`null` と「propertyが存在しない」をraw boundaryで区別できるようにするためです。

## 8.6 collection、tuple、object

```text
readonly T[] / ReadonlyArray<T> -> Array<T>
readonly [A, B]                 -> (A, B)
T[] / Array<T>                  -> Js.MutableArray<T>
Uint8Array                      -> Bytes
Uint8Array<ArrayBuffer>         -> Bytes
Uint8Array<ArrayBufferLike>     -> Bytes
```

mutable arrayを不変Arrayとして参照共有しません。`Js.MutableArray<T>` からsnapshotを取る
明示関数は `Effect<{}, Js.Error, Array<T>>` を返します。

Uint8Arrayはgenerated wrapperが呼び出しの両方向でcopyするBytes bindingを生成します。Node Bufferや
ArrayBuffer、DataView、ほかのtyped arrayを名前の類似だけでBytesへ変換しません。設定で明示選択した
adapterがない場合は未解決の外部型として `SES-F0110` Error で変換を止めます。

要素が1つ以下のtupleは `SES-F0101` Errorです。Seseragiのtupleは要素を2つ以上持つためです。

mutable tuple `[A, B]` は不変の `(A, B)` へ自動変換しません（`readonly [A, B]` だけを対象にします）。
明示 adapter または `Js.Unknown` への承認済み fallback が必要です。

readonly object typeとreadonly interfaceは、すべてのpropertyが変換可能でcall/construct/index
signatureを持たない場合、設定によりSeseragi recordへsnapshot変換できます。既定では
foreign opaque typeとして生成します。

mutable property、setter、index signatureを持つobjectはopaqueです。

## 8.7 function

TypeScript function signatureは、値parameter順を保ったSeseragiのcurried foreign function
候補へ変換します。

```typescript
export declare function format(value: number, digits: number): string;
```

```seseragi
pub foreign "typescript" from "number-format" {
  task fn format value: Float -> digits: Float -> String
}
```

通常のTypeScript functionは既定で `task fn` にします。`.d.ts` はpurity、同期throw、I/Oを
表現しないためです。userがsymbol単位でpure保証を承認した場合だけ `pure fn` を生成します。

rest parameterは、`readonly T[]` でも `T[]` でも `...name: Array<T>` にします。hostは要素を1つずつ引数として
受け取り、配列そのものは受け取らないためです。tupleのrest parameterのように配列でないものは
`SES-F0101` Errorです。

parameter名は、Seseragiの名前として使えるなら、そのまま使います。1.9に挙げた語、`_`、`$el`、大文字で始まる名前だけを
8.17の規則で変えます。変えた名前が同じfunctionのほかのparameterやmethodの `self` と重なる場合は、
`<readableStem>__<hash8>` にします。parameter名はhostの呼び出しに影響しないので、変えてもWarningを出しません。binding設定では
元の名前を使います。

戻り型が `Promise<T>` または `PromiseLike<T>` なら必ずtask modeとし、success型を `T` に
します。同期throwとrejectionはどちらも `Js.Error` です。`Promise<T> | undefined` のようなnullish unionも、
同じようにawaitした後の型にします。戻り型以外のPromise（parameter、配列やtupleの要素、callbackのparameter）は、
誰もawaitしないので `Js.Promise<T>` です。

function型のparameterは既定で `Js.Callback<Args, Result>` にします。callbackがPromiseLikeを返すなら `Result` を
`Js.Promise<A>` に、callbackのparameterが省略可能ならその型を `Js.UndefinedOr<A>` にします。rest parameterを持つcallbackは、hostが
要素を1つずつ渡すため型を書けず、`SES-F0101` Errorです。`.d.ts` だけではcallbackを
同期的に一度だけ呼ぶのか、保持・再入・非同期呼び出しするのか判別できないためです。
userがcallback contractを承認したsymbolだけ、通常のSeseragi関数型へ変換できます。

## 8.8 overload

overload setを一つのunion関数へ変換しません。各signatureを独立候補としてreportへ出し、
user設定でlocal名と採用signatureを選びます。

```text
parse(text: string): Node
parse(bytes: Uint8Array): Node
```

は例えば `parseText` と `parseBytes` へbindできます。選択がないoverload setはbindingを
生成せずerrorにします。implementation signatureが `.d.ts` に存在しても公開overloadで
なければ候補にしません。

## 8.9 generic declaration

TypeScriptのfirst-order generic function、type alias、interfaceは、すべての型parameterが
`Type` kindとして扱え、bodyとconstraintが対応subset内ならSeseragiの型parameterへ変換します。

```typescript
export declare function first<T>(values: readonly T[]): T | undefined;
```

```seseragi
task fn first<A> values: Array<A> -> Js.UndefinedOr<A>
```

### 型の別名

別名が次のどれかを表すとき、別名そのものの型は生成しません。別名を使う場所には、その中身を直接書いたときと同じ型を
生成します。型引数を取る別名には、渡された型を当てはめます。

- `string` や `number` などの基本の型
- `Promise`、配列、tuple、function、nullish union
- ほかの型や別名の名前

```typescript
export type Url = string;
export type Reply<T> = Promise<T>;
export declare function load(url: Url): Reply<string>;
```

```seseragi
task fn load url: String -> String
```

次の別名には `opaque type` を生成します。

- オブジェクト、literalのunionなど、上に挙げていないものを表す別名
- 中身に8.12などの変換できない型を含む別名
- 自分自身を参照する別名
- 設定fileの `symbols` に項目がある別名。設定は、生成する型に対して働きます

中身に置き換えた別名は、reportに残します。

### 型parameterの名前とconstraint

型parameterの名前は `A` から順に付けます。生成する型と同じ名前は、その型を隠すので飛ばします。

parameter順、arity、出現位置を保ちます。default type argumentは自動適用せず、defaultを
展開したbindingか全引数を持つbindingのどちらを生成したかmetadataへ記録します。

`extends` constraintは、対応するSeseragi traitへ明示mappingが設定されている場合だけ
`where` constraintへ変換します。構造的constraintを名前が似たtraitへ推測変換しません。

## 8.10 classとenum

classはforeign opaque typeを生成し、公開constructor、method、propertyを7.10のbinding候補へ
変換します。private/protected memberは生成しません。generic classはfirst-order型parameterを
持つopaque typeにできます。

TypeScript enumはforeign opaque typeとして生成します。module evaluationがpureなら各memberをforeign valueとして
bindできます。task-load moduleではmember取得がmodule loadを必要とするため自動value bindingを生成せず、task getterの
hand adapter requiredとしてreportします。enumの値は、hostの数や文字列のまま受け渡します（7.10）。数値enumをInt、文字列enumをStringへ弱めません。

## 8.11 unionとintersection

自動変換するunionはnullish unionだけです。それ以外は次の扱いです。

- string/number literal union: opaque foreign typeを生成する。module evaluationがpureなら、存在するexported constantも
  foreign valueとして生成できる。hostの値は文字列や数のまま受け渡す（7.10）。
- discriminated object union: opt-in時だけdecoder付きSeseragi ADT adapterを生成する。
- その他のunion: `Js.Unknown` への明示fallbackを要求し、既定ではerror。

intersectionは、readonly object intersectionを正確にfield mergeでき、同名field型が一致する
場合だけrecord snapshot候補へ変換できます。それ以外はopaqueまたはerrorです。

union/intersectionのmemberを捨てたり、最初のmemberを採用したりしません。

## 8.12 対応しないTypeScript型

次は自動変換しません。

- conditional type
- mapped type
- `infer`
- `keyof` とindexed access type
- template literal type
- recursive conditional type
- polymorphic `this`
- variadic tuple type
- higher-rank generic callback
- unique symbolを使う公開演算
- call signatureとmutable propertyが混在するobject

converterはunsupported型を含む最小source span、symbol path、型の表示、fallback候補を診断へ
出します。`Js.Unknown` fallbackは設定でsymbolごとに承認しなければ生成しません。

## 8.13 discriminated unionのopt-in変換

すべてのmemberが同じliteral discriminator fieldを持ち、残りが変換可能なreadonly fieldなら、
converterはSeseragi ADTとruntime decoder/encoderを生成できます。

```typescript
type Event =
  | { readonly type: "created"; readonly id: string }
  | { readonly type: "deleted"; readonly id: string };
```

概念上、次へ変換します。

```seseragi
type Event =
  | Created { id: String }
  | Deleted { id: String }
```

これはzero-cost type aliasではなく境界変換です。decoderは未知のdiscriminator、欠落field、
不正field型を `DecodeError` として返します。

payloadのfieldの型には、standardの `JsonDecode` と `JsonEncode` が必要です（10.9）。`number`（`Float`）、`null` や `undefined`
とのunion、`unknown` のfieldがあると、converterは `SES-F0101` Errorで止まります。

hostはこのADTの値を持たないため、変換したunionを受け取るか返すfunctionは、そのままではbindできません。converterは
`SES-F0101` Errorで止まります。そのparameterか戻り値を `Js.Unknown` に承認するか、手書きadapterを使います。

## 8.14 declarationの更新

再生成時はsymbol metadataで対応を追跡します。

- 互換な追加は生成bindingを更新する。
- export削除、parameter変更、型変更はbreaking diagnostic。
- 手書きadapterが参照する生成名を黙ってrenameしない。
- unsupportedへ変化したsymbolは古いbindingを残さず、生成失敗として扱う。

conversion reportは前回との差分を `added`、`changed`、`removed`、`unsupported` へ分類します。

## 8.15 converter設定file

`seseragi.toml` の `[foreign.typescript].bindings` はpackage root内のUTF-8 TOML fileを指します。設定fileは
schema versionとentryごとの変換判断を持ちます。

```toml
schema = 1

[entries.watcher]
declaration = "host/watcher.d.ts"
specifier = "watcher"
output = "watcher"
evaluation = "task"

[entries.watcher.symbols."watch".callbacks."listener"]
lifetime = "retained"
invocation = "sync"
concurrency = "serialized"
release = "return-disposer"

[entries.watcher.symbols."Event".union]
discriminator = "type"

[entries.watcher.symbols."Event".union.variants]
"user-created" = "UserCreated"
"user-deleted" = "UserDeleted"
```

entry keyは設定file内で一意なASCII lower kebab-case IDです。declarationはpackage root内のentry `.d.ts`、
specifierは生成foreign blockからhost resolverへ渡すmodule specifier、outputはgenerated rootからのmodule pathです。
declarationとoutputはabsolute path、`.` / `..` segment、backslashを許しません。同じdeclaration、specifier、outputを
別entryへ重複させず、entryはIDのUTF-8 byte順で処理します。

`seseragi dts convert` は全entry、`--entry ID` は指定entryだけを変換します。成功時はoutputに対応する
`<output>.ssrg`、`<output>.binding.json`、`<output>.report.json` をgenerated rootへatomic replaceします。
binding metadataはinput / setting digest、generator identity / version、host module exact identity、各generated symbolの
source spanとruleを持ちます。reportはschema versionとadded / changed / removed / unsupported / warningをsymbol identity順に
持ちます。Errorが一件でもあればそのentryの三fileを一つも更新せず、ほかのentryも既定では処理を続け、command全体は
exit code 1です。設定・resolver・I/O errorは2、全entry成功は0です。

`evaluation`は`task`または`pure`で、既定は`task`です。`pure`はentry moduleとtransitive host dependencyの
評価が7.2のpure-load保証を満たすというbinding authorの承認です。symbolを`pure fn`へ承認するにはmoduleも`pure`で
なければなりません。`.d.ts`だけからこの値を`pure`へ変更しません。

task-load moduleのexported value、enum member、getterは、module評価なしに値を取得できないためpure valueへ自動変換
しません。明示的なtask getterとして安全にbindできるcalling conventionがない場合はhand adapter requiredとして
reportします。opaque typeとtask function bindingは生成できます。

symbol keyは各entry内でTypeScript checkerが解決したexport pathで、overloadはmetadataのstable signature IDを追加して指定します。
未知key、未知enum value、存在しないsymbol / parameter、同じ判断の重複はconversion Errorです。globやsource順indexで
symbolを指定せず、declaration追加で別symbolへ設定がずれないようにします。設定digestはgenerated metadataと
lockfileへ記録します。

## 8.16 callback lifetime設定

callback parameterは設定なしではJs.Callbackのraw bindingだけを生成します。通常のSeseragi function型へ変換する
にはlifetimeを次から選びます。

- `during-call`: foreign functionがreturnする前だけ同期的に呼べる。
- `until-settled`: taskが返すPromiseLikeのsettleまで保持できる。
- `retained`: settle後も保持でき、明示release contractが必須。

invocationは `sync` または `promise` で、sync callbackはpure result、promise callbackはTask resultをhost Promiseへ
変換します。concurrencyは `serialized` または `parallel` です。serializedは前回callback Taskの完了まで次callを
queueし、parallelは同じresource scopeのchild Fiberとして並行実行します。`reentrant = false` がdefaultで、callback
実行中の同一registrationへの再入はhost側へCallbackReentrancyErrorを返します。

retained callbackのreleaseは `return-disposer`、`method:<name>`、`function:<export>` のいずれかです。converterは
symbol名に基づくopaque registration型、登録Task、idempotentなrelease Taskを生成し、手書きadapterが
Effect.acquireReleaseへ登録できるsurfaceを出します。`return-disposer` は元functionの唯一の戻り値がdisposerである
signatureだけに使えます。method / function releaseはregistration tokenを受け取れるsignatureでなければErrorです。
release情報がないretained callbackを通常function型に変換しません。release後のsync invocationはhostへ
CallbackReleasedErrorをthrowし、promise invocationは同errorでrejectします。Seseragi user codeを実行したり黙って
無視したりしません。

生成する宣言は7.11の書き方に従います。登録Taskの名前が `watch` なら、登録型は `WatchRegistration`、解除Taskは
`releaseWatch` です。これらがほかの生成名と重なる場合はErrorです。1つのfunctionが複数のretained callbackを持つ
場合、`release` の設定は同じでなければなりません。戻り値の型のmemberを解決できないとき、`method:<name>` は
Errorです。登録Taskには `result` を設定できません。`function:<export>` には、登録するfunctionと同じnamespaceの
functionを、最上位からの名前（例: `function:events.close`）で書きます。ほかのnamespaceのfunctionはErrorです。
`until-settled` と `retained` のparameterは、`.d.ts` で省略できても必須の引数として生成します。同じparameterに
`parameters` の型は設定できません。
`until-settled` と `retained` のcallback、またはinvocationが `sync` のcallbackがPromiseLikeを返す場合、生成する
callbackの戻り型は `Js.Promise<A>` です。

```seseragi
opaque type WatchRegistration
task fn watch listener: retained (String -> Unit) -> WatchRegistration
task fn releaseWatch registration: WatchRegistration -> Unit = release watch
```

引数のないcallback（`() => void`）は承認できず、`SES-F0102` Errorです。7.11のとおり、hostが `callback()` と呼ぶと
引数が足りないためです。host側で `callback(undefined)` と渡す手書きadapterを使います。

until-settledは元functionがPromiseLikeを返す場合だけ、invocation=promiseはcallback戻り型がPromiseLikeの場合だけ
選べます。設定と`.d.ts` shapeが一致しなければunsafe castを生成せずconversion Errorです。

during-call callbackがreturn後に呼ばれること、until-settled callbackがsettle後に呼ばれることはbinding contract
violationです。runtimeは同じreleased errorとして遮断し、diagnosticへsymbolとparameterを添付します。cancellationは
registrationをreleaseしてからforeign Taskを終了し、release failureは5.11のresource規則に従います。

## 8.17 generated naming

この節の「予約語」には、1.9の予約語に加えて、決まった位置でだけ意味を持つ語（`type`、`from` など）も含みます。
生成した名前を、版が変わっても保つためです。

TypeScript export / property / discriminator valueが、生成先namespaceで要求されるcaseの有効なSeseragi identifierで
予約語でもなければ、そのspellingを保ちます。それ以外はtype / class / ADT / variantをUpperCamelCase、value /
function / field / namespace aliasをlowerCamelCaseへ変換します。ASCII以外を削除して別名へ潰さず、word boundaryはASCII `-`、`_`、
spaceとlowercase-to-uppercase transitionだけを使います。

変換結果が空、先頭規則違反、予約語、または同じSeseragi namespaceでcollisionする場合、generatorは
`<readableStem>__<hash8>` を候補にします。stemが空ならtype系は `TsType`、value系は `tsValue` です。
stemが数字で始まるときは、その前に同じ語を付けます（例: `TsType1__<hash8>`）。生成する型の名前が、converterの書く
標準の型（`Array`、`BigInt`、`Bool`、`Bytes`、`Either`、`Float`、`Int`、`Maybe`、`Never`、`String`、`Unit`）と
同じときも、この候補を使います。
canonical symbol identityは
`<resolved-host-module-identity>::<TypeScript-checker-qualified-original-name>::<type|value|namespace>` です。
hash8は `utf8(symbol-identity) || 0x00 || utf8(public-export-path) || 0x00 || utf8(original-spelling)` を
SHA-256した先頭8 lowercase hexで、source順や隣接symbolに依存しません。alias exportではsymbol identityにalias前の
target、public-export-pathとoriginal-spellingにalias後の公開名を使います。自動fallback名はconversion Warningと
metadata mappingを必ず残します。collisionしたsymbolのうち、元の名前がその名前と同じものがあれば、それは名前を
保ち、ほかだけをfallback名にします。同じものがなければ、公開名の順で最初のものが名前を保ちます。型の参照も、
変えた後の名前を使います。設定fileでlocal名を指定した場合はfallbackを使わず、不正名・collisionをErrorに
します。

discriminated unionのvariant名はdiscriminator literalをUpperCamelCase化します。discriminator fieldはpayloadから
除き、decoder / encoderが元literalを検査・復元します。同じvariant名になるliteral、空literal、number / boolean
literalはfallback hash名または `[symbols.<path>.union.variants]` の明示名を使います。field名も同じ規則で、encoderは
metadataに保存した元property keyへ戻します。renameしてもwire keyを変更しません。

variantは1つのmoduleのconstructorなので、ほかのunionのvariantと同じ名前にもできません。decoderとencoderが使う
標準のconstructor（`True`、`False`、`Left`、`Right`、省略可能なfieldがあれば `Just` と `Nothing`）と同じ名前も
使えません。どちらもfallback名にします。設定で指定した名前ならErrorです。`decode<型名>` か `encode<型名>` が
ほかの生成名、`decodeJson`、`encodeJson` と重なるときもErrorです。

## 8.18 declaration mergeとnamespace export

converterは個々のdeclaration nodeではなくTypeScript checkerのmerged symbolを単位にします。interface mergeは
merge後のproperty / signature、function mergeは公開overload set、namespace augmentationは最終export tableを入力に
します。merge元file順をgenerated identityに使いません。

TypeScript namespaceは7.2のnested foreign `namespace` blockへ変換します。`namespace A.B` は、`A` の中の `B` です。host keyは元export spellingをexact stringで
残し、local aliasは8.17のlowerCamelCase規則を使います。namespaceの最終export tableを再帰的に変換し、type-only memberと
runtime memberを同じblock内へ置けます。source file配置やdirectory名からSeseragi module pathを捏造しません。

class / function / enumと同名namespaceがmergeしている場合、type / value側はUpperCamelCase / lowerCamelCaseの通常名、
namespace aliasはlowerCamelCaseを使います。同じTypeScript merged symbol identityをmetadataで共有しますが、Seseragiの
型・値・module alias namespaceへ別々に登録します。host上では同じroot own property keyを参照できます。

1つの公開名にいくつかの種類の宣言があるとき、binding設定の `symbols."Foo"` はfunctionを指します。functionが
なければ型を指します。ほかの宣言は、種類を付けて `symbols."Foo#type"`、`symbols."Foo#namespace"` と書きます。
`include` に公開名だけを書くと、その名前の宣言をすべて選びます。

classと同名のinterfaceは1つの型です。宣言の順に関わらず、classのconstructorとmemberを変換します。

同じSeseragi namespace内で二つのmerged symbolが同名になる場合、片方を上書きしたり最後のdeclarationを採用したり
しません。8.17のstable fallbackを生成してWarningにするか、設定された名前同士ならErrorです。type/valueの両方を
持つ一つのTypeScript symbolは一つのmetadata identityを共有しますが、別symbolをTypeScriptの名前が同じという理由で
mergeしません。

namespace re-export、`export *`、alias chainは最終target identityを保持します。同じtargetを複数pathからexportする
場合は各public pathのaliasを生成できますが、runtime binding本体は一つです。alias cycle、targetの異なる同名export、
case-insensitive filesystemで衝突するgenerated module pathはconversion Errorです。
