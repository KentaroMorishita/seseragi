# 3. データ・式・パターン

## 3.1 評価規則

Seseragi は strict evaluation です。関数の本体は適用時に評価し、引数は左から右へ
一度だけ評価します。Effectの中身だけは実行境界まで評価しません。

値の同一性は観測できません。参照同一性を比較する演算子はありません。

## 3.2 let とブロック

```seseragi
let result = {
  let x = load input
  let y = normalize x
  y
}
```

ブロックは1個以上のlocal declarationと省略可能な最後の式、または最後の式一つを持ちます。local
declarationは`let`、`fn`、`effect fn`、`rec` groupです。最後の式の値を返し、declarationだけの
ブロックは`Unit`を返します。完全に空の`{}`はempty record literalなので、何もしないUnit blockは
`{ () }`と書きます。`let`のscopeは、その直後からblockまたはmoduleの末尾までです。外側のscopeにある
名前は、内側のblock、lambda、match armなどでshadowできます。同じblockやmoduleで同じ名前を二度bindすると
`SES-N0002`です。

local functionは宣言位置でclosureをbindingし、自身のbodyと後続block itemをscopeにします。bodyは
parameter、宣言より前のlexical binding、自身の名前をcaptureでき、後続bindingをcaptureできません。
local `rec` groupはgroup前のbindingと全member名を共有するclosure groupを一度構築します。function宣言
自体はuser codeやEffectを実行しません。`pub`、type、alias、struct、trait、impl、instance、operator、
foreign declarationはblock内へ置けません。

```seseragi
fn sumPositive values: List<Int> -> Int = {
  fn loop total: Int -> rest: List<Int> -> Int =
    match rest {
      `[] -> total
      `[head, ...tail] ->
        if head < 0 then total else loop (total + head) tail
    }

  loop 0 values
}
```

destructuring let も pattern を使いますが、反駁可能な pattern は使えません。

```seseragi
let (x, y) = point
let { name, age } = user
```

### 3.2.1 Binding共通規則

値をpatternへ渡して名前を導入する処理をBindingと呼びます。top-level / blockの`let`、
`do let`、`do`の`<-`、`match` arm、comprehension generator、effectful `for`は同じ
Pattern typingを使います。構文ごとの差は入力型、scope、反駁可能なpatternを許すかどうかだけです。

| 構文 | Patternへの入力型 | bindingのscope | refutable pattern |
| --- | --- | --- | --- |
| top-level / block `let` | RHSの型。注釈があれば注釈をexpected typeとする | RHSの後からmodule / block末尾 | 禁止 |
| `do let` | pure RHSの型 | 後続do itemからdo末尾 | 禁止 |
| `do`の`pattern <- value` | Monadのpayload型 | 後続do itemからdo末尾 | 禁止 |
| `match` arm | scrutineeの型 | 同じarmのguardとbody | 許可 |
| comprehension generator | Iterableの要素型 | 後続clauseとresult式 | 不一致要素を除外 |
| effectful `for` | Iterableの要素型 | body | 禁止 |

RHS、monadic expression、scrutinee、generator sourceはそれぞれ定められた位置で一度だけ評価します。
tuple、record、struct、constructor、Array、Listを入れ子にしても、分解のために入力式を再評価しません。
入力値を得てpattern全体の照合が成功した後、nested bindingをsource順に同時に導入します。照合が失敗する
構文では、一部の名前だけがscopeへ入った状態を観測できません。

bindingは外側のlexical scopeにある名前をshadowできますが、同一pattern内で同じ名前を二度導入できません。
Bindingの入力式から、そのBindingで導入する名前は参照できません。`match` guardとbody、およびgeneratorの
後続clauseはpattern bindingを参照できます。

型注釈は単一名ではなくpattern全体へのexpected typeです。Pattern typingは入力型から各nested bindingの型を
再帰的に導出し、一つの`TypedPattern`、symbolごとのtyped binding、refutability、diagnosticを返します。
compiler、Typed HIR、Analysis、LSPはこの結果を共有し、surfaceごとにbinding型を再推論しません。編集中の
recoveryで入力型を確定できないbindingはresolverのsymbol identityとscopeを保ち、型を`unknown`として扱います。
回復用のholeを確定した公開型や実行時表現として採用してはなりません。

### 3.2.2 Patternのirrefutability

nameと`_`はirrefutableです。tuple、record、structはnested patternがすべてirrefutableなら
irrefutableです。閉じた型のconstructorが一つだけで、payload patternもirrefutableなconstructor patternも
irrefutableです。これにはnewtypeのconstructor patternを含みます。

Array / Listは固定要素を持たずcollection全体をrestへ渡す`[...rest]` / `` `[...rest] ``だけが
irrefutableです。`()` は `Unit` 型の唯一の値なので irrefutable です。それ以外の literal、複数constructorを持つADTのconstructor、固定要素を持つArray / List patternは
refutableです。patternと入力型の形、tuple arity、field、constructor payload、collection要素型が一致しない場合は
Pattern typingのdiagnosticとし、利用surfaceが別の型を推測して受理してはなりません。

## 3.3 条件式

```seseragi
if score >= 80 then "pass" else "retry"
```

条件は必ず `Bool` です。`else` は必須で、両 branch は同じ型でなければなりません。
片方が `Never` の場合はもう片方の型になります。

## 3.4 ADT

ADT は有限個の variant を持つ nominal 型です。

```seseragi
pub type LoadState<A, E> =
  | Idle
  | Loading
  | Loaded A
  | Failed E
```

constructor は同名の値を module scope に導入します。

- `Idle: LoadState<A, E>`
- `Loaded: A -> LoadState<A, E>`
- `Failed: E -> LoadState<A, E>`

複数 payload は tuple 一つで表し、constructor 自体は常に一引数です。

```seseragi
type Shape =
  | Point
  | Circle Float
  | Rect (Float, Float)
```

## 3.5 struct

struct は名前付き field を持つ nominal product 型です。

```seseragi
pub struct User {
  id: UserId,
  name: String,
}

let user = User { id, name: "Aki" }
let renamed = User { ...user, name: "Mio" }
```

生成時は全 field が必要です。同名変数による field shorthand を使えます。spread は
同じ struct 型の値を一つだけ先頭に置けます。後続 field が値を置き換えます。

`User { id }` の `id` は `id: id` のshorthandです。spreadなしでは全fieldを一度ずつ指定し、
spreadありでは指定しなかったfieldを元のstructから引き継ぎます。spread式を最初に一度評価した後、
明示field式をsource順に一度ずつ評価します。直接書くfield名の重複、複数spread、先頭以外のspreadは
compile errorです。

通常の公開struct fieldは宣言moduleの外からも読み取れます。表現を隠す型は `opaque struct`
と公開smart constructorを使います。

## 3.6 newtype

newtypeは「同じ表現だが意味の違う値」を、structのfield boilerplateなしで表します。

```seseragi
newtype UserId deriving Eq, Ord, Hash, Show = Int

let id = UserId 42
let raw = match id {
  UserId value -> value
}
```

constructor名は型名と同じです。constructor適用は内部値を一度だけ評価してwrapし、patternは
内部値をbindします。field access、record spread、struct updateはnewtypeに使えません。

型、constructor、patternを公開する規則と、`opaque` による表現隠蔽は6.4に従います。

## 3.7 record

record は名前を持たない structural product 型です。

```seseragi
let point = { x: 1, y: 2 }
let moved = { ...point, x: point.x + 1 }
```

直接指定するrecord field名は一意でなければなりません。複数spreadを左から右に適用でき、後続の
fieldが前の値を置き換えます。同じfieldの型を変更する更新は、新しいrecord型を作ります。

record itemはsource順に一度ずつ評価します。`{ x: value }` は明示field、`{ x, }` は
`{ x: x }` のfield shorthand、`{ ...base, x: value }` はspreadと上書きです。直接書く同名fieldは
重複できませんが、spread間の重複と後続の明示fieldは後勝ちです。spread operandはrecordでなければ
なりません。

optional fieldのpresenceはrecord valueの一部です。spreadはpresenceも左から右へ引き継ぎ、後続の明示fieldは
必ずpresentなrequired fieldとして上書きします。spreadがコピーするのは、operandの型に現れるfieldだけです。
optional fieldをspreadし、同じ名前のfieldが前にあるときは、不在なら前の値を残します。結果のfieldは、前が
requiredならrequired、optionalならoptionalです。2つの型が違い、後続のrequired fieldも上書きしなければ、
結果の型が決まらないのでSES-T0101です。optional fieldを持つ期待型に対してfieldを省略しても式を評価せず、
runtime fieldを追加しません。optional accessはpresentなら `Just value`、absentならNothingです。

```seseragi
alias Props = { id?: String, children: String }

let minimal: Props = { children: "hello" }
let named: Props = { id: "app", children: "hello" }
let missing = minimal.id
let present = named.id
```

braceの曖昧性を避けるため、`{}` は型 `{}` のempty recordでありUnitではありません。
`{ expression }` はblockです。単一shorthandの
recordだけはtrailing commaを必須とし、`{ x, }` と書きます。colon、top-level comma、spreadを持つ
braceはrecordです。formatterは単一shorthandのtrailing commaを削除しません。

## 3.8 tuple、Array、List

```seseragi
let pair = ("answer", 42)
let numbers = [1, 2, 3]
let names = `["Aki", "Mio"]
```

- `(A, B, ...)` は固定長 tuple。1 要素 tuple はありません。
- `[a, b]` は `Array<A>`。
- `` `[a, b] `` は `List<A>`。
- `head : tail` は List の cons で、右結合。

literalの要素は同じ型でなければなりません。空literalの要素型は期待型から決めます。
期待型がない `let empty = []` と ``let empty = `[]`` は要素型を決定できないため、型注釈が
必要です。

Arrayはstrictに全要素を保持する不変の連続列で、indexによるrandom accessを提供します。
Listは`Empty`と`Cons A (List<A>)`からなる不変のpersistent linked listです。先頭へのconsと
tail取得を定数時間で行えます。runtime表現は観測できず、backendは意味を保つ別表現を
選べます。

ArrayとListは別の型で、暗黙変換しません。変換は `std/array` の `toList` と `std/list` の
`toArray` を使います。
`array[index]` の型は `Maybe<A>` です。indexは`Int`で、負のindexと範囲外indexは `Nothing` になります。
添字の`[`はreceiverの直後に置きます。`f [1]`は従来どおりArrayを引数に渡す関数適用です。
receiver、indexの順にそれぞれ一度だけ評価します。
Listにはindex構文を提供しません。

Array patternは `[first, second, ...rest]`、List patternは
`` `[first, second, ...rest] `` と書きます。patternは先頭から照合し、`rest` は元と同じ
collection型です。restを持たないpatternは長さも完全に一致しなければなりません。
先頭patternの照合は指定要素数に比例します。Arrayの`rest`は残りのArrayを作るため残要素数に比例し、
Listの`rest`は既存tailを共有するため指定要素数に比例します。このため、Arrayを
`[head, ...tail]`で最後まで再帰する処理は二乗時間、Listを`` `[head, ...tail] ``で再帰する
処理は線形時間です。大量のArray走査には`reduce`などの標準Collection APIを使います。

## 3.9 range と comprehension

`start..end` は終端を含まず、`start..=end` は終端を含む `Range<Int>` です。step は常に
1 で、start が end より大きい range は空です。降順には標準ライブラリ関数を使います。

```seseragi
let arraySquares = [n * n | n <- 1..=10, n % 2 == 0]
let listSquares = `[n * n | n <- 1..=10, n % 2 == 0]
```

`[expression | ...]` はArray、`` `[expression | ...] `` はListを返します。generatorとguardを
左から右へ処理し、複数generatorは左側を外側とする入れ子です。generator sourceの型 `C` と
要素型 `A` には `Iterable<C, A>` instanceが必要です。sourceのcollection型と結果のcollection型は
独立しており、暗黙のArray/List変換を意味しません。

generator clauseは `pattern <- source`、guard clauseはBool式です。patternが一致しない要素は
そのgeneratorから除外されます。各source式は、それを囲む外側generatorの一要素につき一度、
左から右に評価し、`iterate` が返す順序で走査します。comprehension自体はpureで、Effectを
generator sourceにできません。

各generatorはsourceを一度評価して `iterate` を一度呼び、`next` が `Nothing` を返すまで
`Just (value, rest)` のvalueを順にpatternへ照合します。この展開規則により、user-defined
IterableでもArray/List/Rangeと同じcomprehension semanticsになります。

## 3.10 match と pattern

```seseragi
match state {
  Idle -> "idle"
  Loading -> "loading"
  Loaded value -> show value
  Failed error when retryable error -> "retry"
  Failed _ -> "failed"
}
```

pattern は literal、binding、`_`、constructor、tuple、record、struct、Array、List を
入れ子にできます。同じ pattern 内で同じ名前を二度 bind できません。

```seseragi
let { name, age: years } = userRecord
let User { id, name: displayName } = user

match response {
  { status: "ok", value } -> Just value
  { status: _, value: _ } -> Nothing
}
```

pattern fieldの `name` は `name: name` のshorthandです。record patternは指定fieldを持つ任意の
structural recordに一致し、指定しないfieldを無視します。struct patternはconstructor名でnominal型を
確定し、指定しないfieldを無視します。field patternがすべてirrefutableなら、対象型が確定した
record/struct patternもirrefutableです。pattern内にspreadは書けません。private/opaque fieldは
通常のvisibility規則に従い、参照できないmoduleからpatternに書けません。

optional query patternは `field?` または `field?: pattern` です。recordにfieldがあればJust、なければNothingを
対象patternへ渡します。`{ id? }` は `id: Maybe<A>` をbindするirrefutable shorthand、
`{ id?: Just value }` はpresentな場合だけ一致するrefutable patternです。required fieldにqueryを使うこともでき、
その場合は常にJustです。通常の`{ id }`をoptional fieldへ使うことはできません。struct patternはoptional queryを
持ちません。

guard は `Bool` です。guard 付き arm は網羅性に寄与しません。arm は上から評価し、
最初に pattern と guard が一致した arm の式を評価します。すべての arm の結果型は
一致しなければなりません。

`match` は必ず網羅的でなければなりません。到達不能な arm はコンパイルエラーです。
`match` の対象式および `for` の反復対象式が `{` で始まる場合、後続の本体 `{ ... }` との曖昧さを避けるため括弧で囲みます（`grammar.md` 参照）。

## 3.11 lambda

```seseragi
\x -> x + 1
\x: Int -> x + 1
\x y -> x + y
```

parameter型は文脈から推論できる場合に省略できます。`5 |> \n -> n + 1` のように、lambdaを
値へ直接適用するときは、値の型が文脈になります。複数parameterは最後の `->` の前へ
並べ、curried lambdaの入れ子へdesugarします。

```text
\x y -> body = \x -> \y -> body
```

parameterは左から右へscopeへ入り、後続parameterの型注釈とbodyから参照できます。

## 3.12 impl と method

```seseragi
impl User {
  fn displayName self: User -> String = self.name
}
```

`impl T` は nominal 型 `T` を定義した module にだけ書けます。method の第一 parameter
は `self: T` でなければなりません。同じ型に対する impl block は複数書けますが、
method 名は重複できません。

traitを満たす宣言は`impl Trait<T>`と書かず、4.3の`instance Trait<T>`を使います。
前者は`SES-T0502`です。

## 3.13 struct/newtypeのoperator overload

structとnewtypeは固定された標準operatorをoverloadできます。

```seseragi
struct Vector {
  x: Float,
  y: Float,
}

impl Vector {
  operator + self -> other: Vector -> Vector =
    Vector { x: self.x + other.x, y: self.y + other.y }

  operator * self -> scale: Float -> Vector =
    Vector { x: self.x * scale, y: self.y * scale }
}
```

`operator` 宣言は通常のinherent methodではなく、対応する標準trait instanceの糖衣です。
第一parameter `self` の型は囲むnominal型として補われます。

```text
operator + : Add<Vector, Vector, Vector>
operator * : Mul<Vector, Float, Vector>
```

利用できるbinary operatorは `+`, `-`, `*`, `/`, `%`, `**`, `==` です。`!=` は `==` の
否定として得ます。順序比較は一貫した全順序を必要とするため、個別operatorではなく
`Ord` instanceを実装します。

nominal型のoverload宣言では独自operator token、優先順位、結合性を宣言できません。
custom operatorは1.8のtop-level構文で別に定義します。operator解決はoperandの静的型で
行い、runtime dispatchはありません。

generic structでも宣言できます。

```seseragi
struct GenericVector<A> {
  x: A,
  y: A,
}

impl<A> GenericVector<A>
where Add<A, A, A> {
  operator + self -> other: GenericVector<A> -> GenericVector<A> =
    GenericVector { x: self.x + other.x, y: self.y + other.y }
}
```

同じtrait instanceを明示 `instance Add<...>` と `operator` 糖衣の両方で定義すると重複instance
エラーです。

newtypeでも同じ規則を使います。内部表現のoperator instanceはnewtypeへ自動継承されません。

```seseragi
newtype Score = Int

impl Score {
  operator + self -> other: Score -> Score =
    match (self, other) {
      (Score left, Score right) -> Score (left + right)
    }
}
```
