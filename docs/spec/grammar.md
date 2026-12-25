# Appendix A. 文法要約

この EBNF は構文の骨格です。優先順位、型付け、名前解決、網羅性は各章の規則が
優先します。`NEWLINE` は declaration と block item の区切りとして `;` と同等です。

```ebnf
module          = { [ "pub" ], import-decl }, { top-decl } ;

import-decl     = "import", import-items, "from", STRING, terminator
                | "import", "*", "as", lower-name, "from", STRING, terminator ;
import-items    = "{", [ import-item, { ",", import-item }, [ "," ] ], "}" ;
import-item     = name, [ "as", name ]
                | "operator", custom-operator,
                  [ "as", custom-operator ] ;

top-decl        = decl-modifiers, let-decl
                | decl-modifiers, fn-decl
                | decl-modifiers, effect-fn-decl
                | decl-modifiers, [ "opaque" ], type-decl
                | decl-modifiers, [ "opaque" ], newtype-decl
                | decl-modifiers, alias-decl
                | decl-modifiers, [ "opaque" ], struct-decl
                | decl-modifiers, trait-decl
                | decl-modifiers, custom-operator-decl
                | impl-decl
                | instance-decl
                | decl-modifiers, foreign-decl
                | rec-group ;
decl-modifiers  = [ "pub" ], [ deprecation-clause ] ;
deprecation-clause = "deprecated", STRING, [ "since", STRING ] ;

let-decl        = "let", pattern, [ ":", type ], "=", expr, terminator ;
fn-decl         = "fn", lower-name, [ type-params ], [ fn-params ],
                  "->", type, [ constraints ], fn-body ;
fn-params       = parameter, { "->", parameter } ;
parameter       = lower-name, ":", type-atom ;
fn-body         = "=", expr, terminator ;
effect-fn-decl  = "effect", "fn", lower-name, [ type-params ],
                  [ fn-params ], effect-fn-contract, fn-body ;
effect-fn-contract = [ "->", type, { effect-clause } ] ;
effect-clause   = effect-requirements | effect-failure | constraints
                  (* どの順でも書ける。同じ節は一度だけ *) ;
effect-requirements = "with", capability, { ",", capability }, [ "," ] ;
capability      = type | lower-name, ":", type ;
effect-failure  = "fails", type ;

type-decl       = "type", upper-name, [ type-params ], [ deriving-clause ], "=",
                  variant, { variant }, terminator ;
newtype-decl    = "newtype", upper-name, [ type-params ], [ deriving-clause ],
                  "=", type, terminator ;
alias-decl      = "alias", upper-name, [ type-params ], "=", type, terminator ;
variant         = "|", upper-name, [ type ] ;
struct-decl     = "struct", upper-name, [ type-params ], [ deriving-clause ],
                  "{", [ struct-field, { ",", struct-field }, [ "," ] ], "}" ;
struct-field    = lower-name, ":", type ;
record-type-field = lower-name, [ "?" ], ":", type ;
deriving-clause = "deriving", upper-name, { ",", upper-name } ;

trait-decl      = "trait", upper-name, type-params, [ constraints ],
                  "{", { trait-method }, "}" ;
trait-method    = [ deprecation-clause ], "fn", lower-name,
                  [ type-params ], [ fn-params ],
                  "->", type, [ constraints ], terminator ;
impl-decl       = "impl", [ type-params ], type, [ constraints ],
                  "{", { impl-member }, "}" ;
impl-member     = [ "pub" ], [ deprecation-clause ],
                  ( fn-decl | overload-decl ) ;
instance-decl   = "instance", [ type-params ], type, [ constraints ],
                  "{", { fn-decl }, "}" ;
overload-decl   = "operator", standard-operator, "self",
                  "->", parameter, "->", type, fn-body ;
custom-operator-decl = "operator", [ type-params ], fixity, INTEGER,
                       custom-operator, fn-params, "->", type,
                       [ constraints ], fn-body ;
fixity          = "infixl" | "infixr" | "infix" ;
constraints     = "where", constraint, { ",", constraint }, [ "," ] ;
constraint      = type-name, type-args ;
foreign-decl    = "foreign", STRING, "from", STRING,
                  "{", { foreign-member }, "}" ;
foreign-member  = [ deprecation-clause ], foreign-member-body ;
foreign-member-body = "opaque", "type", upper-name,
                  [ type-params ], terminator
                | foreign-call
                | "pure", "value", lower-name, ":", foreign-type,
                  [ "=", STRING ], terminator
                | foreign-namespace ;
foreign-namespace = "namespace", lower-name, [ "=", STRING ],
                  "{", { foreign-member }, "}" ;
foreign-call    = ( "pure" | "task" ), [ foreign-call-kind ], "fn",
                  lower-name, [ type-params ], [ foreign-params ],
                  "->", foreign-type, [ "=", ( STRING | foreign-release ) ], terminator ;
foreign-call-kind = "constructor" | "method" | "property" ;
foreign-params  = foreign-param, { "->", foreign-param }, [ "->", rest-parameter ]
                | rest-parameter ;
foreign-param   = lower-name, ":", [ callback-lifetime ], type-atom ;
callback-lifetime = "during-call" | "until-settled" | "retained" ;
foreign-release = "release", lower-name, [ ( "method" | "function" ), STRING ] ;
rest-parameter  = "...", lower-name, ":", type-atom ;
rec-group       = "rec", "{", recursive-fn, { recursive-fn }, "}" ;
recursive-fn    = fn-decl | effect-fn-decl ;

expr            = open-expr | assignment-expr ;
open-expr       = if-expr | match-expr | do-expr | for-expr | lambda ;
if-expr         = "if", expr, "then", expr, "else", expr ;
match-expr      = "match", match-subject, "{", { match-arm }, "}" ;
match-subject   = expr (* `{` で始まる式は括弧で囲む *) ;
match-arm       = pattern, [ "when", expr ], "->", expr, terminator ;
lambda          = "\\", lambda-param, { lambda-param }, "->", expr ;
lambda-param    = ( lower-name | "_" ), [ ":", type-atom ] ;
block           = "{", local-decl, { local-decl }, [ expr ], "}"
                | "{", expr, "}" ;
local-decl      = let-decl | fn-decl | effect-fn-decl | rec-group ;
do-expr         = "do", "{", { do-item, terminator }, expr,
                  [ terminator ], "}" ;
do-item         = pattern, "<-", expr
                | "let", pattern, [ ":", type ], "=", expr
                | expr ;
for-expr        = "for", pattern, "<-", expr (* `{` で始まる式は括弧で囲む *), block ;

primary         = literal | generic-name | operator-reference
                | tuple | array | list | record
                | struct-value
                | block | "(", expr, ")" ;
array           = "[", [ expr, { ",", expr }, [ "," ] ], "]"
                | "[", expr, "|", comprehension-clauses, "]" ;
list            = "`[", [ expr, { ",", expr }, [ "," ] ], "]"
                | "`[", expr, "|", comprehension-clauses, "]" ;
record          = "{", "}"
                | "{", record-explicit-start,
                  { ",", record-item }, [ "," ], "}"
                | "{", lower-name, ",",
                  [ record-item, { ",", record-item }, [ "," ] ], "}" ;
record-explicit-start = lower-name, ":", expr | "...", expr ;
record-item     = lower-name, [ ":", expr ] | "...", expr ;
struct-value    = constructor-name, [ type-args ], "{",
                  [ struct-item, { ",", struct-item }, [ "," ] ], "}" ;
struct-item     = lower-name, [ ":", expr ] | "...", expr ;
comprehension-clauses = comprehension-clause,
                        { ",", comprehension-clause } ;
comprehension-clause = pattern, "<-", expr | expr ;
generic-name    = name, [ type-args ] ;
operator-reference = "(", referencable-operator, ")" ;
referencable-operator = arithmetic-operator | comparison-operator | ":"
                     | ">>=" | "<$>" | "<*>" | custom-operator ;
application     = postfix, { postfix } ;
postfix         = primary,
                  { ".", name, [ type-args ] | "[", expr, "]" } ;
assignment-expr = low-application-expr, [ ":=", assignment-expr ] ;
low-application-expr = pipeline-expr, [ "$", application-rhs ] ;
application-rhs = open-expr | low-application-expr ;
pipeline-expr   = fallback-expr,
                  { ( ">>=" | "<$>" | "<*>" | "|>" ), fallback-expr } ;
fallback-expr   = operator-expr, [ "??", fallback-expr ] ;
operator-expr   = unary-expr, { infix-operator, unary-expr } ;
infix-operator  = arithmetic-operator | comparison-operator | ":"
                | range-operator | "&&" | "||" | custom-operator ;
unary-expr      = ( "!" | "-" | "*" ), unary-expr | application
                | open-expr (* 演算子の右側だけ *) ;

pattern         = "_" | pattern-literal | lower-name | struct-pattern
                | constructor-name, [ pattern ]
                | "(", pattern, ")"
                | "(", pattern, ",", pattern, { ",", pattern }, ")"
                | record-pattern
                | array-pattern | list-pattern ;
pattern-literal = [ "-" ], INTEGER | CHAR | STRING | "True" | "False" | "()" ;
record-pattern  = "{", [ pattern-fields ], "}" ;
struct-pattern  = constructor-name, "{", [ pattern-fields ], "}" ;
pattern-fields  = pattern-field, { ",", pattern-field }, [ "," ] ;
pattern-field   = lower-name, [ "?" ], [ ":", pattern ] ;
array-pattern   = "[", [ pattern-items ], "]" ;
list-pattern    = "`[", [ pattern-items ], "]" ;
pattern-items   = pattern, { ",", pattern }, [ ",", rest-pattern ], [ "," ]
                | rest-pattern, [ "," ] ;
rest-pattern    = "...", ( lower-name | "_" ) ;

tuple           = "(", expr, ",", expr, { ",", expr }, ")" ;

type            = function-type ;
function-type   = requirement-merge-type, [ "->", function-type ] ;
requirement-merge-type = type-atom, { "&", type-atom } ;
type-atom       = type-name, [ type-args ]
                | "(", type, ",", type, { ",", type }, ")"
                | "{", [ record-type-field, { ",", record-type-field }, [ "," ] ], "}"
                | "(", type, ")" ;
type-params     = "<", kind-param, { ",", kind-param }, [ "," ], ">" ;
type-args       = "<", type-arg, { ",", type-arg }, [ "," ], ">" ;
kind-param      = upper-name, [ "<", "_", { ",", "_" }, ">" ] ;
type-arg        = type | type-constructor ;
type-constructor = type-name
                 | type-name, "<", constructor-arg,
                   { ",", constructor-arg }, [ "," ], ">" ;
constructor-arg = type | "_" ;
foreign-type    = type ;
type-name       = upper-name
                | lower-name, { ".", lower-name }, ".", upper-name ;
constructor-name = upper-name
                 | lower-name, { ".", lower-name }, ".", upper-name ;

literal         = INTEGER | FLOAT | CHAR | STRING | TEMPLATE_STRING
                | "True" | "False" | "()" ;
name            = lower-name | upper-name ;
lower-name      = LOWER_IDENTIFIER ;
upper-name      = UPPER_IDENTIFIER ;
arithmetic-operator = "+" | "-" | "*" | "/" | "%" | "**" ;
comparison-operator = "==" | "!=" | "<" | "<=" | ">" | ">=" ;
range-operator  = ".." | "..=" ;
standard-operator = "+" | "-" | "*" | "/" | "%" | "**" | "==" ;
custom-operator = OPERATOR_TOKEN ;

terminator      = NEWLINE | ";" ;
```

`LOWER_IDENTIFIER` と `UPPER_IDENTIFIER` は1.1のUnicode identifier規則を先頭文字の大小で分けた
tokenです。`OPERATOR_TOKEN` は1.8の文字集合・予約token除外規則に従います。INTEGER、FLOAT、CHAR、
STRING、TEMPLATE_STRINGのtoken境界とescapeは1.2に従い、負号は数値tokenではなくunary operatorです。

## 構文上の確定事項

- 通常の関数適用は空白適用だけです。
- 関数 parameter は `->` でつなぎ、関数型も同じ構文です。
- parameterを省略した関数宣言は匿名Unit parameterを一つ持ちます。
- `&`を含むtypeはparse後に2.6のrequirement位置制限を検査します。
- `_` を含む型引数は、型構築子を受け取る位置にだけ書けます（2.10）。
- tupleの式・型・パターンと、`deriving` には、末尾の `,` を書けません。
- `rec` の中の関数には、`pub` も `deprecated` も付けられません。
- `if` は必ず `else` を持ちます。
- ADT variant は `|` で始めます。
- newtypeは型名と同名の一引数constructorを導入します。
- pipeline は `|>` です。
- method は `value.method arg` です。
- block は braces で囲み、インデントに意味はありません。
- `{}` はempty record、`{ expression }` はblockです。単一field shorthand recordは `{ x, }` と
  trailing commaを付けます。
- record/struct valueはfield shorthandとspreadを持ちます。struct spreadの個数・位置は3.5、
  recordの上書き順は3.7に従います。
- record/struct patternのfieldはshorthandを持ちますが、spreadは持ちません。
