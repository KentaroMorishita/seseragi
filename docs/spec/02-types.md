# 2. 型システム

## 2.1 基本性質

Seseragi は静的型付きです。すべての式は実行前に型を持ち、型検査に失敗した
プログラムは実行されません。

型推論は Hindley-Milner 型推論を基礎とし、次を加えます。

- nominal な ADT、struct、newtype
- immutable record の structural typing
- trait constraint
- `Never` からの底型 coercion

暗黙の `Any` はありません。型を確定できない場合は `Unknown` に逃がさず、注釈を
要求します。

## 2.2 組み込み型

| 型       | 意味                          |
| -------- | ----------------------------- |
| `Int`    | 正確なsafe integer            |
| `Float`  | IEEE 754 binary64             |
| `Bool`   | `True` または `False`         |
| `Char`   | Unicode scalar value 一個     |
| `String` | Unicode scalar value の不変列 |
| `Unit`   | 唯一の値 `()` を持つ型        |
| `Never`  | 値を一つも持たない型          |

`Never` は任意の型が要求される位置で使えます。`Unit` と `Never` は異なります。
`Int`の値域は`-9007199254740991..9007199254740991`で、TypeScriptのsafe integerと一致します。
`Int`にはnegative zeroがなく、`Float`および`BigInt`との暗黙変換もありません。

## 2.3 型構築子

```text
Maybe<A>          欠如する可能性のある値
Either<E, A>      Eで失敗したかAで成功した同期的な結果
Effect<R, E, A>   environment Rを要求し、Eで失敗しうる遅延計算
Task<A>           Effect<{}, Never, A>の透明alias
Array<A>          不変の連続列
List<A>           不変の連結リスト
Range<A>          Aの有限な順序付きrange。range literalはRange<Int>
Signal<A>         読み取り専用の時間変化する値
MutableSignal<A>  更新可能なsource Signal
(A, B, ...)       tuple
{ x: A, y: B }    record
A -> B            関数
```

型引数の区切りは `,` です。関数型は右結合なので `A -> B -> C` は
`A -> (B -> C)` です。

型引数は再帰的に任意の型を取れます。`Array<Array<Int>>`、`Array<Maybe<Int>>`、
`Map<String, Array<Maybe<Int>>>`はいずれも一つの型です。末尾の`>>` / `>>>`は型構文内では
複数の`>` delimiterであり、expressionのoperator tokenとして扱いません。各段階の型構築子kindと
引数個数を独立に検査します。

## 2.4 型注釈と推論

関数 parameter と公開宣言には型注釈が必要です。非公開 `let` の型は推論できます。
関数の戻り型は必須です。これは module API と再帰関数の意味を安定させるためです。

```seseragi
fn add x: Int -> y: Int -> Int = x + y

let count = 3
let label: String = "ready"
```

型 parameter は宣言名の直後に書きます。

```seseragi
fn identity<A> value: A -> A = value
```

## 2.5 多相性

Seseragi は let-polymorphism を持ちます。型parameterを明示した宣言と、`let` で束縛した
非再帰的な値は型schemeとして一般化され、利用するたびに新しい型へinstantiateされます。

```seseragi
let identity = \value -> value

let number = identity 42
let text = identity "hello"
```

`identity` の型schemeは `forall A. A -> A` です。`forall` は仕様上の表記であり、
source syntaxではありません。

Seseragiの値は不変で、外部状態を持つ計算は `Effect` の内側に閉じるため、通常の
`let` にvalue restrictionは設けません。再帰groupだけはgroup内でmonomorphicに検査し、
group全体の検査後に一般化します。

## 2.6 nominal 型と structural 型

ADT、struct、newtypeはnominalです。field構成や内部表現が同じでも別の型は互換ではありません。

record は structural です。record `R1` は、`R2` が要求する全 field を同じ型で持つとき
`R2` の subtype です。field は不変なので、この width subtyping は読み取りに対して
安全です。

```seseragi
fn nameOf value: { name: String } -> String = value.name

let user = { id: 1, name: "Aki" }
let name = nameOf user
```

record field の型に対する暗黙の depth subtyping はありません。

record fieldはrequiredまたはoptionalです。`{ id?: String }` はidが存在すればStringであるrecord型で、field access
`value.id` の型は `Maybe<String>` です。optional fieldは `{ id: Maybe<String> }` と同じ型ではありません。後者は
field自体が必ず存在するため、値がNothingでもoptional accessなら `Just Nothing` と区別できます。

record `R1` が `R2` のsubtypeである条件は次です。

- R2のrequired fieldはR1にもrequiredとして存在し、型が同じ。
- R2のoptional fieldはR1で不在、optional、requiredのいずれでもよく、存在する場合の型が同じ。
- R1だけが持つ追加fieldは無視する。

したがって `{ children: String }` と `{ id: String, children: String }` はどちらも
`{ id?: String, children: String }` のsubtypeです。optionalからrequiredへのsubtyping、field型のdepth
subtypingは行いません。record literalが持つfieldは通常requiredとして推論し、期待型にないoptional fieldを
Nothingで挿入したことにはしません。

R1 が持たない optional field を R2 が持つとき、R1 の値を R2 の値として使うと、その field は不在です。
値を作った record がその名前の field を持っていても、R1 の型に現れない field は見えません。

```seseragi
fn widen r: { y: Int } -> { x?: String, y: Int } = r

let x = (widen { x: 1, y: 2 }).x // Nothing
```

### closed structural record

通常のrecord型はstructuralで、width subtypingにより余分なfieldを持つ値も利用できます。
`closed structural record` はこのsubtypingを無効にする型ではなく、host境界でrequirementの全fieldを
有限かつ静的に列挙できるrecord型を意味します。

closedであるためには、alias展開後に次を満たさなければなりません。

- 最上位がrecord型で、free type variableや未解決のrow remainderを持たない。
- field名とfield型がすべて確定し、同名fieldがない。
- Effect / Streamのhost requirementとして使うrecordにはoptional fieldがない。
- 再帰aliasや未解決constraintを通してfield集合が変化しない。

Seseragiはsource syntaxとしてrow variableを持ちませんが、generic aliasやinference途中の型を
entry pointへ残さないことをclosed requirementとして明示します。hostが実際に渡すrecordは
width subtypingにより余分なfieldを持って構いません。余分なfieldはmainのrequirementには含まれず、
mainから参照もできません。

### requirement merge

Effect / Streamをgenericに合成し、元のrequirementへserviceを加えるため、第一型引数の中だけで
`R & S` をrequirement mergeとして使えます。

```seseragi
alias Timed<R, E, A> =
  Effect<R & { clock: Clock }, E, A>
```

operandはrequired fieldだけを持つstructural record型、またはこの位置からrecord requirementと分かる
型parameterでなければなりません。optional field、nominal struct、通常値型はmergeできません。mergeは
両operandのfield和へcompile時に正規化し、同名fieldの型が同じなら一fieldにまとめ、違えば
`SES-E0001`です。`R & {}`はRと同じで、同じfield型に対して結合順序と括弧は結果を変えません。

`&`は一般intersection型を作らず、値constructor、field access、runtime tagを持ちません。Effect / Streamの
第一型引数以外で使うと`SES-T0501`です。genericなRはrow remainderではなく一個の完全なrecord型を表し、
entry pointではmerge正規化後のfield集合がclosedでなければなりません。

## 2.7 関数型と curry

複数 parameter の関数宣言は、単一 parameter 関数の入れ子です。

```seseragi
fn add x: Int -> y: Int -> Int = x + y
```

の型は `Int -> Int -> Int` で、`add 1` の型は `Int -> Int` です。
parameter は左から右へ bind されます。

parameterを一つも書かない宣言は、名前のないUnit parameterを一つ持ちます。

```seseragi
fn clock -> Instant = ...
```

この型は `Unit -> Instant` です。`Unit` は型、`()` はその唯一の値で、呼び出しは `clock ()`
です。parameter名を使わないこと以外は通常の一引数関数と同じです。

### 関数型の部分型

関数 `A2 -> B2` は、次の両方を満たすとき `A1 -> B1` として使えます。

- `A1` の値を `A2` として使える。引数の向きは逆になります。
- `B2` の値を `B1` として使える。

関数が受け取るのは `A1` の値なので、`A2` が `A1` にない項目を必要とする関数は使えません。

```seseragi
fn first f: ({ y: Int } -> String) -> String = f { y: 1 }
fn whole f: ({ x: String, y: Int } -> String) -> String = f { x: "a", y: 1 }

fn name r: { x: String, y: Int } -> String = r.x
fn count r: { y: Int } -> String = show r.y

let a = whole count // 使える。余分な x は読まない
let b = first name  // 型エラー。x を渡さない
```

関数型が入れ子のときは、引数へ入るたびに向きが入れ替わります。

総称関数の型引数は、期待する結果の型と引数から決めます。ある決め方で引数が合わなくても、すべての引数が
合い、結果を期待する型として使える決め方が引数のどれかから得られるなら、それを使います。

```seseragi
fn both<A> f: (A -> String) -> g: (A -> String) -> a: A -> String = f a + g a

let c = both count name { x: "a", y: 1 } // A は { x: String, y: Int }
```

配列とリストのリテラルに関数を並べるときも、すべての要素が合う関数型が要素の中にあれば、それを要素の型に
します。

## 2.8 型の同一性と coercion

Seseragi に一般的な暗黙変換はありません。

- `Int` と `Float` は別の型。`toFloat` を明示する。
- `A` は自動で `Maybe<A>` や `Either<E, A>` にならない。
- struct は同じ field の record にならない。
- newtypeは内部表現の型へ暗黙にunwrapされず、内部表現から暗黙にwrapされない。
- `Js.Nullable<A>` は `Maybe<A>` にならない。境界関数を使う。

一般の型に許される暗黙coercionは、`Never` から任意型へのcoercionと、recordのwidth
subtypingと、それに従う関数型の部分型（2.7）だけです。EffectとSignalが持つcapability固有のcoercionは2.19と5章で明示します。

## 2.9 再帰

moduleまたはblockの名前付き関数とtype宣言は再帰できます。`fn` の戻り型は、再帰するかどうかに関係なく必須です。
`effect fn` は結果の型を省けます。ただし、型を省いた関数だけを通って自分の結果に頼る場合は、その輪の中の
少なくとも1つに結果の型を書きます。`[loop]` のように、呼び出さずに値として置くだけなら要りません。
通常の `let` は自身を参照できません。moduleのtop-levelの関数は互いにscopeに入っているため、
`rec` groupなしで相互再帰できます。`rec` groupはtop-levelにも書けて、関連する関数をまとめるだけです。
top-levelのgroupには `pub` などの修飾子を付けられず、memberはmodule内からだけ参照できます。
直接のself tail callは14.8に従い一定のhost call stackで実行します。相互再帰とnon-tail callには
同じ保証を適用しません。

```seseragi
rec {
  fn even n: Int -> Bool = if n == 0 then True else odd (n - 1)
  fn odd n: Int -> Bool = if n == 0 then False else even (n - 1)
}
```

block内の通常の`fn` / `effect fn`は、自身のbodyと宣言後のblock itemから参照できます。後続のlocal
functionはscopeに入っていないため、相互参照にはlocal `rec` groupが必要です。rec groupの全member名は
group全体とgroup後のblock itemでscopeに入り、group前では参照できません。group内では既存規則どおり
monomorphicに検査し、group全体の検査後に明示型parameterを一般化します。

## 2.10 kindと型構築子

通常の値が持つ型のkindは `Type` です。kindは次で構成します。

```text
Kind = Type | Kind -> Kind
```

型parameterは通常 `Type` kindです。`M<_>` と書いたparameterは `Type -> Type` kindの
型構築子を受け取ります。型構築子parameterは関数、ADT、struct、alias、trait、implで
宣言できます。

```seseragi
alias StateT<S, M<_>, A> = S -> M<(A, S)>
```

kindのhole `_` は型parameter宣言と型構築子の部分適用にだけ使え、値の型には残せません。
kindが一致しない適用はコンパイルエラーです。

型宣言は名前とarityを持つ型構築子を導入します。

```seseragi
type Maybe<A> =
  | Nothing
  | Just A

struct Pair<A, B> {
  first: A,
  second: B,
}
```

このとき `Maybe` のkindは `Type -> Type`、`Pair` のkindは
`Type -> Type -> Type`、`Maybe<Int>` と `Pair<Int, String>` のkindは `Type` です。

通常の型位置では、すべての型引数を与えなければなりません。`Maybe` や
`Pair<Int>` は値の型ではありません。型構築子kindが要求される引数では、`Maybe` および
`Either<E, _>` のような部分適用を許可します。

型引数の個数またはkindが宣言と一致しなければコンパイルエラーです。余分な型引数を
無視したり、不足した引数を `Unknown` で補ったりしません。

## 2.11 型parameterのscope

型parameterのscopeは、宣言の型parameter list直後から宣言末尾までです。内側の宣言で
同名の型parameterをshadowingできません。同じlist内で名前を重複できません。

```seseragi
fn map<A, B> f: (A -> B) -> values: List<A> -> List<B> = ...
```

`A` と `B` はparameter型、戻り型、constraint、関数本体内の明示型注釈で参照できます。
scope内では型parameterが同名のmodule型より優先されます。

型parameter名は大文字から始めます。宣言されていない大文字名を型parameterとして
推測しません。型名としても解決できなければ未定義型エラーです。

## 2.12 generic関数

明示的な型parameterを持つ関数は、そのparameterを量化した型schemeを導入します。

```seseragi
fn const<A, B> first: A -> second: B -> A = first
```

型schemeは `forall A B. A -> B -> A` です。call siteでは次の順にinstantiateします。

1. 各型parameterをfreshな推論変数へ置換する。
2. 値引数の型から制約を集める。
3. 呼び出し式に期待型があれば、戻り型からも制約を集める。
4. trait constraintを解決する。
5. まだ決まらない型変数のうち、wideningの最小値を持つものは、その最小値に決める。
6. それでも未解決の型変数が残れば、曖昧な呼び出しとしてエラーにする。ただし、値引数の値が
   どの型にもなれる型変数は、constraintに現れない限りエラーにしない。

手順5は、値引数をすべて渡した呼び出しにだけ適用します。型変数がsignature
（parameter型、戻り型、constraint）に現れる位置がすべて、同じ最小値からwideningできる
位置であれば、その型変数を最小値に決めます。最小値はその位置に必要などの型へも
wideningで広げられるので、決めた後の値は、より広い型を必要とする場所でも使えます。

wideningの最小値を持つ位置は、5章で定める次の二つだけです。

| 位置 | 最小値 | 規則 |
| --- | --- | --- |
| EffectとStreamのenvironment requirement `R` | `{}` | 5.5 requirement widening |
| EffectとStreamのfailure `E` | `Never` | 5.6 failure widening |

このEffectやStreamは、parameter型か戻り型そのもの、またはそこからtupleの要素と
関数型の戻り型だけをたどって届くものに限ります。値をwideningできるのはその位置だけ
だからです。次の位置にあるEffectやStreamの `R`・`E` は最小値を持ちません。

- 一般の型構築子の型引数（`Maybe<Effect<{}, E, Int>>`、`Array<...>` など）
- recordのfield
- 関数型のparameter
- constraintの引数
- EffectとStreamのsuccess型

型変数が一つでも最小値を持たない位置に現れる場合は、手順6の対象になります。

### 値引数の値がどの型にもなれる場合

`Right 1` は、失敗の型が何であっても同じ値です。`Nothing` の要素型も同じです。このように、
constructorの型parameterがpayloadからも期待型からも決まらない値（2.14）を渡したときは、
残った型変数を次のように扱います。

- 戻り型で、上の表の位置だけに現れるなら、その最小値に決める。parameter型の中では、
  表にない位置に現れてもよい。
- 決まらない型変数がconstraintに現れるなら、エラーにする。選ぶinstanceで結果が変わるためである。
  エラーは、型が決まらない引数を指す。演算子とtemplateの値も同じである。
- それ以外はそのまま残す。戻り型に残れば、`Right 1` と同じように、使う場所の型に決まる。

```seseragi
fn ok<E, A> x: Either<E, A> -> Bool = match x {
  Left _ -> False
  Right _ -> True
}

let accepted = ok (Right 1)          // True。失敗の型は決めなくてよい
let loaded = fromEither (Right 1)    // Effect<{}, Never, Int>

let shown = show (Right 1)           // エラー: Show<E> の E が決まらない
let fixed = show (Right<String, Int> 1)
```

引数の型が変数の型や関数の型parameterで決まっているときは、この規則の対象ではありません。
`queue.unbounded ()` の要素型のように、呼び出す関数が新しく作る型も対象ではなく、
手順6のエラーになります。

手順2で、複数の値引数が上の表の位置で同じ型変数を制約する場合は、どの引数もwideningで
広げられる最小の型に決めます。引数の順番は結果に影響しません。

- `R` は、各引数が要求するserviceの和集合になる。同名のserviceの型が違えばエラーになる。
- `E` は、`Never` でないfailureになる。`Never` でないfailureが二種類以上あればエラーになる。
- 型変数が最小値を持たない位置にも現れる場合は、その位置の型に決まる。

```seseragi
fn same<R, E> x: Effect<R, E, Int> -> y: Effect<R, E, Int> -> Effect<R, E, Int> = y

effect fn log -> Int with Console fails ConsoleError =
  println "log" |> map (\_ -> 1)

// どちらも R は { console: Console }、E は ConsoleError になる
let narrowFirst = same (succeed 2) (log ())
let wideFirst = same (log ()) (succeed 2)
```

do blockの `name <- value` では、`name` を使う後続の文からも `value` の型の制約を集めます
（4.13）。

曖昧な呼び出しのエラーは、型引数が決まらなかった呼び出し式を指します。明示型引数か、
戻り型を決める型注釈を加えると解消できます。その呼び出しの結果を使う後続の式は、
別のエラーとして報告しません。

```seseragi
import * as stream from "std/stream"
import * as queue from "std/queue"

// R と E は決まらないので {} と Never になる。型は Stream<{}, Never, Int>
let numbers = stream.fromArray [1, 2, 3]

effect fn makeQueue = do {
  q <- queue.unbounded ()            // エラー: 要素型 A が決まらない
  q2 <- queue.unbounded<Int> ()      // 明示型引数で決める
  pure q2
}
```

通常は型引数を省略します。必要なときだけ関数名の直後に明示します。

```seseragi
let inferred = identity 42
let explicit = identity<String> "hello"
```

明示型引数は宣言順に対応し、全個数を指定します。部分指定とnamed type argumentは
ありません。値引数または期待型と矛盾する明示型引数はコンパイルエラーです。

この規則は、Preludeの関数とmethodにも同じように働きます。値として参照するときも同じです。
methodの型引数は、`impl` の型parameter、method自身の型parameterの順に並べます。

```seseragi
succeed<{}, Never, Int> 1             // succeed<R, E, A>
job.swap<{}, { console: Console }>    // impl<R> Job<R> の swap<S>
```

型parameterが戻り型にしか現れない関数も宣言できますが、期待型または明示型引数が
なければ呼び出せません。

```seseragi
fn empty<A> -> List<A> = `[]

let names: List<String> = empty ()
let numbers = empty<Int> ()
```

## 2.13 let-polymorphismとrank

非再帰的な `let` の右辺を推論した後、現在の型環境に現れないfree type variableを
すべて量化します。型schemeは識別子を参照するたびにfreshにinstantiateします。

top-level `let` の右辺が関数適用の場合も同じです。値引数と期待型から関数の型parameterを
instantiateし、飽和適用後の具体的な戻り型をbindingの型schemeへ保存します。例えば
`let wrapped = wrap 42` で `wrap<A>: A -> Maybe<A>` なら、`wrapped` は `Maybe<Int>` です。
この具体型は後続宣言の型検査とtrait evidence選択でも再利用します。戻り型だけに現れる型parameterが
未解決なら、具体型として保存したり暗黙に一つのnominal型へ固定したりせず、2.12の曖昧な呼び出しとして扱います。

右辺からtrait constraintが生じた場合、量化した型variableに依存するconstraintも型schemeへ
含めます。例えば `\x -> x + x` は概念上
`forall A. Add<A, A, A> => A -> A` です。環境だけに依存するconstraintは一般化しません。

多相性はrank-1です。関数parameter、record field、Array要素などへ多相な値そのものを
渡すhigher-rank polymorphismはありません。parameter型 `(A -> A)` の `A` は外側の
宣言で束縛された一つの型であり、呼び出すたびに変わる型schemeではありません。

## 2.14 generic ADT

generic ADTの各constructorは、ADTの全型parameterを量化した関数または値を導入します。

```seseragi
type Result<E, A> =
  | Failure E
  | Success A
```

導入される型schemeは次のとおりです。

```text
Failure : forall E A. E -> Result<E, A>
Success : forall E A. A -> Result<E, A>
```

constructorを使うたびに全parameterをfreshにinstantiateします。payloadから決まらない
parameterは、期待型、matchのcontext、または明示型引数で決めます。

```seseragi
let failed: Result<String, Int> = Failure "not found"
let empty = Failure<String, Int> "not found"
```

pattern内のconstructorはmatch対象の型引数をfieldへ代入します。
`Success value` を `Result<String, Int>` にmatchした場合、`value` は `Int` です。

再帰ADTでは、再帰位置に型引数を明示します。

```seseragi
type Tree<A> =
  | Leaf A
  | Branch (Tree<A>, Tree<A>)
```

## 2.15 generic struct

generic structの生成時はfieldから型引数を推論します。

```seseragi
struct Box<A> {
  value: A,
}

let inferred = Box { value: 42 }
let explicit = Box<String> { value: "hello" }
```

`inferred` は `Box<Int>`、`explicit` は `Box<String>` です。複数fieldから同じparameterに
異なる型制約が集まった場合はエラーです。field accessではreceiverの型引数を宣言fieldへ
代入するため、`Box<Int>.value` は `Int` です。

constructionの明示型引数はfieldと期待型による推論より優先し、宣言parameterと個数が
一致しなければなりません。nested型引数も通常の型構文として解決します。明示引数に
未解決の型holeが残る場合はbackendへ渡さず型診断で停止します。

struct updateとspreadでは元のstructと完全に同じ型引数を要求します。更新によって
`Box<Int>` を `Box<String>` に変えることはできません。

## 2.16 generic implとmethod

型parameterを含む型へmethodを定義するときは、`impl` 自身でparameterを束縛します。

```seseragi
impl<A> Box<A> {
  fn get self: Box<A> -> A = self.value

  fn map<B> self: Box<A> -> f: (A -> B) -> Box<B> =
    Box { value: f self.value }
}
```

`impl` parameterは対象型に現れなければなりません。method独自のparameterはmethod名の
直後で追加できます。receiver型から `impl` parameterを決定した後、method parameterを
通常のgeneric関数と同じ規則でinstantiateします。

## 2.17 generic alias

```seseragi
pub alias Named<A> = { name: String, value: A }
```

aliasは型へ別名を付けますが、新しいnominal型を作りません。`Named<Int>` は
`{ name: String, value: Int }` と同じ型です。

alias利用時は型引数の個数を検査し、宣言parameterを引数でcapture-avoiding substitution
してから型検査します。直接・間接を問わず、aliasの循環はコンパイルエラーです。
このarity検査はmodule-level宣言だけでなく、local `let` annotation、lambda annotation、local functionの
parameter・return type・constraintにも同じように適用し、record、tuple、function、generic typeの内側を再帰します。
arity不一致をrecovery型へ変換する場合も、元の利用箇所の診断を省略してはなりません。
値を区別したい場合はnewtype、struct、ADTのいずれかを使います。

alias右辺にはrecord、function、ADT、imported type、Effectを含む通常の型を記述できます。
型identityと互換性判定はaliasを再帰的に展開した正規型で行い、loweringとruntimeにはalias専用の
representationを残しません。一方、hover、completion、definition jumpなどのtoolingは宣言spanと
sourceで使われたalias名を保持します。

alias parameterも2.10の型構築子kindを持てます。`M<_>`を`M<A>`の位置で使った場合、call siteの
`Maybe`、`Either<E, _>`、user-definedまたはimported type constructorをcaptureを起こさず再適用します。
parameterが要求するkindとalias引数の残りarityは一致しなければならず、`M<_>`へ`Int`、
`Maybe<Int>`、bare `Either`を渡すことはできません。この展開も通常aliasと同じ正規型になり、
専用のruntime representationを導入しません。

private aliasはmodule interfaceへ公開しません。`pub alias`はtype parameterと展開後の型をinterfaceへ
保存し、import先でも同じ透明性を持ちます。ただし、展開先へprivateなstruct、ADT、newtypeが含まれる
public aliasは、そのprivate型をmodule外へ漏らすためコンパイルエラーです。

## 2.18 newtype

newtypeは値を一つだけ包むnominal型です。型名と同名のconstructorを自動で導入します。

```seseragi
newtype UserId deriving Eq, Ord, Hash, Show = Int
newtype Tagged<A> deriving Eq, Show = A
```

型schemeは次のとおりです。

```text
UserId : Int -> UserId
Tagged : forall A. A -> Tagged<A>
```

constructor patternは包んだ値を取り出します。newtypeはconstructorが一つだけなので、対象型が
一致するconstructor patternはirrefutableです。

```seseragi
fn raw id: UserId -> Int =
  match id {
    UserId value -> value
  }
```

newtypeと内部表現の間に暗黙coercionはありません。wrapにはconstructor、unwrapにはpatternを
使います。汎用の `coerce`、自動生成field、runtime type reflectionは提供しません。

newtypeは直接・alias経由・別newtype経由のいずれでも再帰できず、右辺はkind `Type` の型一つで
なければなりません。型parameterは右辺に現れなくても構いませんが、通常のinferenceで
決まらない利用箇所では明示型引数が必要です。

backendは、constructor適用、pattern match、trait instance、module visibilityから観測できる意味を
保つ限り、newtypeのruntime wrapperを消去できます。型検査上は常に別のnominal型です。

## 2.19 variance

すべてのuser-defined型構築子と標準collectionはinvariantです。`A` が `B` のsubtypeでも、
`Box<A>` は `Box<B>` のsubtypeではありません。variance annotationと自動variance推論は
ありません。

この規則はrecordのwidth subtypingと独立です。`SmallRecord <: LargeRecord` が成立しても、
`Array<SmallRecord> <: Array<LargeRecord>` は成立しません。必要な変換は `map` で明示します。

言語組み込みのEffect / Stream requirement widening、`Never` failure wideningと、
`MutableSignal<A>` から `Signal<A>` への読み取り権限のforgetful coercionだけは、各章で定義する
例外です。success型 `A` と、それ以外のerror型の組み合わせはinvariantです。

## 2.20 型消去と実行時表現

型parameterと型引数は実行時の値ではありません。`A` によるruntime分岐、型引数の
reflection、型ごとの暗黙specializationはありません。異なる型引数を持つ同じ型構築子の
値は、型検査では区別されますが、backendは観測可能な意味を変えない範囲で型消去または
monomorphizationを選べます。
