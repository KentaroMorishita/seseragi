# 1. 字句・構文・演算子

## 1.1 ソーステキスト

ソースは UTF-8 です。改行は LF と CRLF を受理し、意味上は同じです。識別子は
Unicode XID_Start で始まり、後続に Unicode XID_Continue または `'` を持てます。
キーワードは ASCII で、大文字と小文字を区別します。

ファイルの先頭に BOM（U+FEFF）が1つあるときは、無視します。診断の行と列は、BOM を除いて
数えます。`seseragi format` は BOM を取り除きます。

```seseragi
let userName = "Aki"
let 次の値 = 42
let account' = update account
```

`//` から行末まではコメントです。演算子の直後でも同じで、`=// 説明` は `=` とコメントです。
ブロックコメントはありません。

## 1.2 リテラル

- `42`, `-42`: `Int`
- `3.14`, `-0.5`: `Float`
- `True`, `False`: `Bool`
- `'a'`, `'\u{03BB}'`: `Char`
- `"text"`: `String`
- `` `hello ${name}` ``: 型安全な `String` template
- `` `[1, 2] ``: `List<Int>` のような List literal
- `()`: `Unit`

負号は数値リテラルの一部ではなく前置演算子です。数値リテラルは型classでoverloadせず、
integer literalは`Int`、decimal pointまたはexponentを持つliteralは`Float`です。

Intは次の綴りを受理します。

- decimal: `0`または0以外のdigitで始まる10進数。例: `42`, `1_000_000`
- binary: `0b` / `0B`とbinary digit。例: `0b1010_0110`
- octal: `0o` / `0O`とoctal digit。例: `0o755`
- hexadecimal: `0x` / `0X`とhexadecimal digit。例: `0xFF_00`

`_`は同じ基数のdigit二つの間にだけ一個置けます。先頭、末尾、prefix直後、連続する`_`は
許可しません。decimalの先頭0は値0だけに許し、`00`や`01`は拒否します。base prefixを持つ
literalには少なくとも一つdigitが必要です。suffixとhexadecimal Floatはありません。

Floatはdecimalだけです。`1.25`、`6.022e23`、`1.0e-9`を受理し、小数点を持つ場合は
両側にdigitを要求します。exponentは`e` / `E`、optionalな`+` / `-`、一つ以上のdecimal
digitからなります。各digit列の`_`規則はIntと同じです。したがって`1.`、`.5`、`1e`は
拒否します。NaN と無限大に数値リテラルはありません。
`std/float` の `nan ()` で NaN、`positiveInfinity ()` で正の無限大、`negativeInfinity ()` で負の無限大を取得します。

Int literalの値は0から`Number.MAX_SAFE_INTEGER`と同じ`9007199254740991`までです。負号は
別のunary operatorなので、Int全体の値域は`-9007199254740991..9007199254740991`です。
これを一つでも越えるliteralは、負号の直後にある場合も範囲外として拒否します。Float literalは正確なdecimal値を
IEEE 754 binary64へround-to-nearest, ties-to-evenで変換します。有限な綴りがinfinityへ
overflowする場合は拒否し、zeroへunderflowする場合はその符号を保つzeroになります。
`-0.0`はunary minusによってnegative zeroです。

数値tokenは最長一致です。baseに存在しないdigit、壊れたseparator、未完のexponentを、短い
有効tokenと後続tokenへ分割して受理しません。不正な綴りまたは範囲外は`SES-P0203`です。
整数演算はラップせず、safe integer範囲外になった時点でruntime defectとして停止します。
Intはnegative zeroを持たず、演算結果がhostの`-0`になる場合は`0`へ正規化します。

backtick の直後が `[` なら List literal、それ以外なら template String と字句解析します。

template内の `${expression}` は任意の式を一度だけ評価し、その型 `A` に対する
`Show<A>` instanceで文字列化します。instanceが存在しない場合はコンパイルエラーです。
評価は左から右で、template全体は純粋な `String` です。

```seseragi
let message = `user: ${user}, score: ${score}`
```

これは概念上、文字列断片と `show user`、`show score` の連結へ展開されます。ただし展開は
意味の定義であり、同じ結果と評価順序を保つ限り、backendは中間文字列を作らない実装を
選べます。format placeholder専用の書式言語、可変長引数、暗黙のI/Oはありません。

String は Unicode scalar value の列です。添字アクセスは提供せず、文字・grapheme・
byte のどれを扱うかを標準ライブラリ関数で明示します。

### 1.2.1 Char、String、templateのescape

Char literalはsingle quoteで囲み、escapeを復号した結果がUnicode scalar value一個でなければ
なりません。`'é'`は一個ですが、`'e\u{0301}'`は二個なので`SES-P0202`です。surrogate code pointは
Unicode scalarではなく、CharにもStringにも入りません。

identifierを走査中の`'`は1.1に従ってidentifier末尾の一部です。それ以外の位置の`'`がChar literalを
開始します。したがって`account'`は一つのidentifierで、Charを引数へ渡す場合は`classify 'a'`のように
通常の空白適用で分けます。lexerは`account'`のapostropheを後続のChar開始として再解釈しません。

Char、double-quoted String、templateで共通して使えるescapeは次です。

| escape     | 結果                       |
| ---------- | -------------------------- |
| `\\`       | backslash                  |
| `\n`       | line feed U+000A           |
| `\r`       | carriage return U+000D     |
| `\t`       | horizontal tab U+0009      |
| `\0`       | null U+0000                |
| `\u{H...}` | 1〜6桁のhex Unicode scalar |

delimiterのescapeはcontextごとに`\'`、`\"`、`` \` ``です。異なるdelimiterのescape、`\xNN`、
octal escape、名前付きUnicode escapeは受理しません。`\u{}`、6桁を超える値、`0x10FFFF`を超える値、
surrogateは`SES-P0201`です。

double-quoted StringとCharにはraw line terminatorを置けません。delimiter、backslash、
U+0000〜U+001F、U+007Fはraw textとして置かず、定義済みescapeを使います。templateはraw LFを
含められ、sourceのCRLFは1.1に従ってLF一個と同じ値になります。templateのraw `` ` `` とbackslashは
escapeし、raw `${`はinterpolationを開始します。二文字のliteral `${`は`\${`と書きます。
`$`単独はescape不要です。

未定義escapeは`SES-P0201`で、primary rangeはbackslashからescape末尾までです。閉じていないliteralは
`SES-P0001`、Charの復号結果が一個でない場合はliteral全体を`SES-P0202`にします。formatterは意味を
変えるescape変換を行わず、sourceに書かれた有効なescapeと数値spellingを保持します。

## 1.3 レイアウト

改行とインデントは、ブロックの境界を決めません。ブロックは `{` と `}` で囲みます。
宣言や式の区切りには改行または `;` を使えます。括弧内では改行を自由に置けます。

括弧外でも、行末の演算子が右辺を必要とするときは、次の行に式が続きます。
また、空白やコメント、空行を読み飛ばした先が `|>`、`$`、`+`、`<=` など、
式の先頭に置けない中置演算子なら、前の式が続きます。

一方、`-`、`*`、`!` は前置演算子としても使えます。前の式が完結していれば、
行頭のこの三つは新しい式を始めます。引き算や掛け算を改行して書くときは、
`-` や `*` を前の行の末尾に置きます。

次の例では、`+ 2` は前の行の `10` に続きます。`-1` は `+` の右辺ですが、
`-n` は新しい式を始めます。

```seseragi
do {
  let total = 10
    + 2
  let n = total +
    -1
  -n
  |> show
  |> println
}
```

`do` の中では、次のように `<-` や `=` の直後でも、`|>` の直前でも改行できます。

```seseragi
do {
  input <-
    readLine ()
    |> mapError StdinFailure
  let parsed =
    input
    |> parseInput
  parsed
  |> fromEither
}
```

`;` は常に明示的な区切りです。継続行の判定にindent幅は使いません。

formatter は 2 spaces を標準表現としますが、インデント幅は構文の意味を持ちません。

## 1.4 関数適用

通常の関数適用は空白で書き、左結合です。

```seseragi
add 1 2
map toString values
```

`add 1 2` は `(add 1) 2` です。`f(x, y)` という複数引数呼び出し構文はありません。
括弧は式のグループ化、tuple、Unit にだけ使います。

明示型引数はcallee名へ空白なしで続けます。`identity<String> value` は型適用、
`identity < value` は比較です。

演算子の両側には空白を書きます。`left<+>right` や `( <+> )` も同じ意味で読み、formatterが
`left <+> right` と `(<+>)` に直します。ただし、記号の並びは最も長く読みます。右側が前置の
`-`・`!`・`*` で始まるときは空白が必要です。`5 <+> -2` を空白なしで書くと `<+>-` という
一つの演算子になります。`5 * -3` や `1 .. -1` も同じです。

情報を受け取らない関数は、名前のないUnit parameterを省略して宣言できます。

```seseragi
fn clock -> Instant = ...
```

意味上は名前のない `Unit` parameterを一つ持ち、関数の型は `Unit -> Instant`、呼び出しは
`clock ()` です。`Unit` は型、`()` はその唯一の値です。formatterも名前のないUnit parameterを
上の省略形で出力します。

## 1.5 method 呼び出し

`value.method arg` は `Type.method value arg` へ解決される糖衣構文です。

```seseragi
account.deposit 1000
```

method は動的 dispatch ではありません。receiver の静的型と、対応する `impl` から
一意に名前解決します。`value method arg` という空白だけの method 構文はありません。

## 1.6 パイプラインと低優先順位適用

```seseragi
value |> normalize |> validate
show $ expensiveComputation input
```

- `x |> f` は `f x`。
- `f $ x` は `f x`。
- `|>` は左結合。
- `$` は右結合で、Signal更新 `:=` を除くすべての二項演算子より優先順位が低い。

`|` 単独は ADT variant と comprehension の区切りに使い、pipeline には使いません。

`$` は通常の関数適用と同じ型付け・評価を持つ、括弧削減のための固定構文です。

```seseragi
show $ normalize $ load input
render $ values |> map toView
consume $ if ready then cached else build ()
```

それぞれ次と同じ意味です。

```seseragi
show (normalize (load input))
render (map toView values)
consume (if ready then cached else build ())
```

`f $ g $ x` は `f $ (g $ x)` と解析します。左辺を一度評価し、次に右辺を評価して、一引数の
関数適用を一度行います。`$` 自体は評価を遅延せず、Effectを実行せず、関数を複数引数で
呼び出す仕組みにもなりません。左辺が関数型でない場合は通常の関数適用と同じ型エラーです。

`$` の直後では改行でき、右辺に `if`、`match`、`do`、lambdaを括弧なしで置けます。`$` は
overload、再定義、`($)`による関数値化ができません。compilerは型検査前に通常applicationへ
desugarしても、同じ制約を直接生成しても構いません。

## 1.7 演算子

優先順位は高い順に次のとおりです。同じ段の演算子は、明記がなければ左結合です。

|  段 | 演算子                                       | 結合       |
| --: | -------------------------------------------- | ---------- |
|   9 | field / method `.`, index `[]`               | 左         |
|   8 | 関数適用                                     | 左         |
|   7 | `!`, unary `-`, signal read unary `*`        | 右         |
|   6 | `**`                                         | 右         |
|   5 | `*`, `/`, `%`                                | 左         |
|   4 | `+`, `-`, list cons `:`                      | `:` のみ右 |
|     | range `..`, `..=`                            | 左         |
|   3 | `==`, `!=`, `<`, `<=`, `>`, `>=`             | 結合不可   |
|   2 | `&&`                                         | 左         |
|   1 | <code>&#124;&#124;</code>                    | 左         |
|   0 | Maybe fallback `??`                          | 右・短絡   |
|  -1 | `>>=`, `<$>`, `<*>`, <code>&#124;&gt;</code> | 左         |
|  -2 | `$`                                          | 右         |
|  -3 | signal set `:=`                              | 右         |

比較演算子を連鎖できません。`a < b < c` はエラーで、`a < b && b < c` と書きます。
range の `..` と `..=` は段 4 と段 3 の間で、`+`・`-`・`:` より弱く、比較演算子より強く
結合します。`1..n + 1` は `1..(n + 1)`、`1..3 == r` は `(1..3) == r` です。custom operatorの
優先順位は段の整数なので、この位置には置けません。
`&&`、`||`、`??` は短絡評価します。それ以外の二項演算子は左operand、右operandの順に
評価します。`??` の型とfallback規則は5.2に従います。

二項の算術・比較・cons・型クラスoperatorは、括弧で囲むと通常のcurried function値として
参照できます。

```seseragi
let add = (+)
let total = numbers |> reduce 0 (+)
```

overloadされたoperator referenceの型は期待型とtrait constraintから決めます。候補が一意に
ならなければ型注釈が必要です。短絡評価する `(&&)` と `(||)`、pipeline、`$`、Signal用operator、
prefix operatorは関数値として参照できません。

## 1.8 custom operator

userlandは二項infix operatorをtop-levelで定義できます。

```seseragi
pub operator<A> infixr 5 <+>
  left: A -> right: A -> A
where Semigroup<A> =
  append left right
```

この宣言は、次を同時に定義します。

- symbol `<+>`
- 右結合 `infixr`
- 優先順位 `5`
- 型scheme `forall A. Semigroup<A> => A -> A -> A`
- operator本体

`left <+> right` は `(<+>) left right` へdesugarします。`(<+>)` は通常のcurried function値として
参照・部分適用できます。

fixityは `infixl`、`infixr`、`infix` のいずれかです。`infix` は非結合で、同じoperatorを
括弧なしに連鎖できません。優先順位は0から8の整数で、値が大きいほど強く結合します。
関数適用とpostfix accessより強いcustom operatorは作れません。

operator symbolはASCIIの次の文字を2文字以上組み合わせます。

```text
! $ % & * + - . / : < = > ? @ ^ | ~
```

標準operator、`->`、`<-`、`..`、`...`、`//`、`??`、`:=` は予約済みで再定義できません。
`//` を含むsymbolと、`...` で始まるsymbolも、コメントやspreadと区別できないため宣言できません。
prefixとpostfixのcustom operatorはありません。

型内の単独`&`はEffect / Stream requirement mergeを表すcontextual tokenです。値のinfix operatorでも
一般intersection型でもなく、2.6と5.5で許可する位置にだけ書けます。custom operatorは2文字以上なので、
単独`&`と競合しません。

`<<`、`>>`、`>>>` のように `<` と `>` だけからなるsymbolはgeneric delimiterと衝突するため、
custom operatorとして宣言できません。

custom operatorは値namespaceとは別のoperator namespaceに入り、明示importします。

```seseragi
import { operator <+> } from "./semigroup"
```

同じsymbolを二つscopeへ導入すると曖昧エラーです。同じ優先順位で異なるfixityのoperatorを
一つの式に混ぜる場合は括弧が必要です。operator宣言はmodule interfaceのpre-scanで収集する
ため、source内の宣言位置より前でも使えます。

raw scannerは宣言済みoperatorを参照せず、operator文字列をlosslessに保持します。header scan、
module interface解決、flat operator chain、fixity resolutionの共通手順は
[Parser・formatter・language server契約](./12-tooling.md)に従います。

標準operatorの型別overloadはcustom operator定義ではなく、standard trait instanceまたは
struct内の `operator` 糖衣で行います。

## 1.9 予約語

次は予約語です。

```text
do effect else fails False fn for if let match pub rec then True when where with
```

次の語は、決まった位置でだけ特別な意味を持ちます。それ以外の位置では、値、引数、field、methodなどの
名前に使えます。

```text
as alias deprecated deriving foreign from impl import infix infixl infixr instance newtype opaque operator struct trait type
```

```seseragi
struct Event { type: String, from: Int }

fn describe event: Event -> String = {
  let type = event.type
  `${type} from ${event.from}`
}
```

波括弧の外では、行の先頭にある `alias`、`deprecated`、`foreign`、`impl`、`import`、`instance`、`newtype`、
`opaque`、`operator`、`struct`、`trait`、`type` は、いつも宣言を始めます。丸括弧の中でも同じです。名前として
使うときは、前の語と同じ行に書くか、`{` と `}` の中に書きます。

`where` は型の直後で制約の始まりになり、次の引数やfieldの名前と区別できないため、予約語です。

`constructor`、`method`、`property`、`value`、`pure`、`task`、`namespace` はforeign block内だけでkeywordに
なるcontextual keywordです。`since` はdeprecated clause内だけのcontextual keyword、`self` はimpl methodの
第一parameter位置でだけ特別な意味を持ちます。

型名、constructor、trait 名は大文字、値、関数、field、module alias は小文字から
始めることを要求します。`_` は wildcard で、名前として参照できません。

## 1.10 optional record field marker

record型のfield名直後に置く `?` は、そのfieldが値に存在しなくてもよいことを表すcontextual markerです。

```seseragi
alias Props = {
  id?: String,
  children: String
}
```

`id? : String` や `id ? : String` とは書かず、formatterは `id?: String` に正規化します。`?` はこの位置と
record patternのoptional query位置でだけ単独tokenになり、expressionでは単独operatorとして使えません。
optional markerはstruct field、function parameter、ADT payloadへ直接付けられません。
