# 12. Parser・formatter・language server契約

## 12.1 目的

compiler、formatter、language serverは、同じsourceを異なる構文として解釈してはなりません。
特にcustom operator、generic delimiter、編集中の不完全なsourceがあっても、file全体を読める
共通のsyntax pipelineを使います。

この章は特定のparser libraryや内部class構成を要求しません。要求するのは、各段階の入力、
決定できる情報、error recovery後も保つ意味です。

## 12.2 共通syntax pipeline

sourceは概念上、次の順で処理します。

1. raw scan: triviaを含むtoken列を作る。
2. header scan: import、re-export、operator headerを集める。
3. module interface resolution: dependencyの公開名とoperator fixityを解決する。
4. lossless CST parse: 括弧とoperand順を保った構文木を作る。
5. fixity resolution: flat operator chainを結合規則に従って式treeへ変換する。
6. name resolutionとtype checking。

compiler、formatter、language serverは少なくとも1から5まで同じ規則を共有します。型検査結果を
使ってtoken境界やoperatorの結合を変更してはなりません。

## 12.3 raw operator token

raw scannerはcustom operatorの宣言やimportを参照しません。operator文字が連続する部分を一つの
raw operator runとして読み、spelling、前後の空白、source rangeを保存します。

run全体が `->`、`<-`、`|>`、`>>=`、`<$>`、`<*>`、`??`、`:=` などの固定tokenと完全一致する
場合だけ、固定tokenとして分類します。それ以外はcustom operator候補です。run全体が `//` なら
comment開始、`.`、`..`、`..=`、`...` のいずれかと完全一致する場合はdot/range系tokenです。
`<.>` のようにdotを含むより長いrunはcustom operator候補のままです。

隣接したoperatorを別々に書く場合は空白で区切ります。たとえば乗算の右operandを負にする式は
`a * -b` と書きます。`a*-b` を `a * -b` へ推測して分割しません。

型構文内の `<` と `>` はdelimiterです。nested generic末尾の `>>` は型parserが二つの
`>` delimiterとして扱えます。`<` と `>` だけからなるcustom symbolを禁止するため、expression
との意味衝突はありません。

## 12.4 header scanとmodule interface

header scanは関数本体や値の式をparseせず、次だけをerror recovery付きで集めます。

- importとre-exportのmodule specifier
- top-level operator宣言のsymbol、fixity、precedence
- 公開operatorの型scheme

private operatorも宣言module自身のfixity tableへ入り、`pub operator`だけがmodule interfaceへ
入ります。operatorのfixityとprecedenceは公開APIの一部です。変更すると、そのoperatorをimport
するmoduleの構文解決をinvalidateします。

operatorはtop-levelでのみ宣言でき、宣言位置より前でも同じ意味で使えます。local scope、条件分岐、
型推論結果によってfixityを変えられません。import cycleは禁止されるため、dependency interfaceは
有限の順序で解決できます。

## 12.5 flat operator chainとfixity resolution

CSTはcustom operatorを見つけても、scannerや初期parse中に左右へ結合しません。次の式は、まず
operandとoperatorをsource順に保つflat chainとして読めます。

```seseragi
a <+> b <*> c
```

module interface解決後、standard operatorとscope内のcustom operatorを一つのfixity tableへ入れ、
precedenceとassociativityから式treeを一意に作ります。shunting-yard、Pratt parser、別のalgorithmの
どれを使っても構いません。

次の場合はコンパイルエラーです。

- custom operator候補がscopeのoperator namespaceに存在しない。
- 同じsymbolが複数importされ、aliasでも解消されていない。
- 非結合operatorを括弧なしで連鎖する。
- 同じprecedenceで異なるassociativityのoperatorを括弧なしに混ぜる。
- operandが不足している。

括弧は常に明示的な結合境界です。fixity resolutionは括弧を越えて式を組み替えません。
operator overloadのinstance選択はこの後の型検査で行い、parse treeを変更しません。

## 12.6 不完全なsource

language server用parseは、次を含んでもfile末尾までCSTを構築します。

- 閉じていない括弧・block・String
- operandが片側だけのoperator
- 書きかけのimport、型parameter、関数signature
- 未解決または書きかけのcustom operator宣言

欠けた箇所にはsource rangeを持つerror nodeまたはmissing tokenを置きます。未知のoperatorも
spellingを失わないnodeとして残します。一つの未知operatorを理由に、後続するtop-level宣言を
同じ式へ吸収してはなりません。

dependency interfaceが一時的に取得できない場合、language serverはoperator chainをflatなまま
保持できます。最後に成功したinterfaceを補助表示へ使っても構いませんが、それを最新sourceの
確定結果として報告してはなりません。compilerの通常buildは未解決interfaceやerror nodeを
受理しません。

## 12.7 language server

language serverはsource fileを実行せず、module interface metadataとsourceから情報を得ます。
operator symbolの定義移動、hover、completion、semantic tokenはoperator namespaceを使います。

open documentごとにshared Analysis APIのsnapshotを一つ保持し、diagnostic、hover、completion、
signature help、definition、quick fix、semantic tokenを同じrevisionから返します。hoverはsymbol identity、
推論型、完全signature、部分適用後の残parameterを表示し、completionはlexical scope内のvisible symbolと
compiler-owned標準Referenceを使います。`alias.`のmember completionは、そのaliasが指すmoduleだけを
候補にします。signature helpのactive parameterは、カーソルがある引数のparameterです。
引数の後に空白があり、カーソルがその先にあるときは、次に書く引数のparameterです。全部の引数がそろった後は
signature helpを出しません。hoverは、引数の上では引数の型を返し、外側の呼び出しのsignatureを返しません。

definitionはresolverのsymbol identityとdefinition rangeを使い、source text検索で同名bindingを推測しません。
single-file adapterでdependency fileを開けないimport memberは、そのdocument内のimport bindingへ移動して
出所を示します。

文書を編集する quick fix は、診断にその文書の版に対応する修正案がある場合だけ返します。
一つの修正案に含まれる編集はすべてまとめて返し、一部だけを適用してはなりません。

型の不一致や必要な instance の不足を説明できる場合は、修正案がなくても
[12.14](#1214-type-inference-explanation) の説明用の操作を返します。
この操作も `kind` は `"quickfix"` ですが、`edit` は含まず、`command` で
`seseragi.explainDiagnostic` を指定します。

semantic tokenはshared symbol occurrenceをLSPの標準token typeへ写像し、TextMate
tokenの字句境界を越えてはなりません。

clientがnegotiationしたUTF-8 / UTF-16 / UTF-32でrequest positionとresponse rangeを相互変換します。line外、
UTF-8 scalar途中、UTF-16 surrogate pair途中のpositionは別の文字へ丸めず、そのrequestだけをnullまたは空結果に
します。不完全・unknownなsourceでもserver processを停止せず、得られたAnalysis queryだけを返します。

ただし、`textDocument/inlayHint` では、始点が文書の先頭 `(0, 0)` で、終点の行が最終行より後にある場合に限り、
終点を文書末として文書全体のインレイヒントを返します。文書の途中から始まり、最終行より後で終わる範囲には
空配列を返します。始点または終点が、存在する行の行末を越えた列や、UTF-8 の文字の途中、UTF-16 の
サロゲートペアの途中を指す場合も空配列を返します。

namespace aliasのmember completionはmodule interfaceの型・値・constructor・trait・公開namespaceを
contextに応じて提示します。同じspellingが型namespaceと値namespaceにある場合もsymbol identityを
混同せず、definition、rename、reference検索は参照位置のnamespaceに属するsymbolだけを更新します。
local functionは親functionのdocument symbolへnestし、definition、reference、renameは3.2のlexical scopeだけを
対象にします。rec groupのmemberは互いのreferenceを解決し、group外の同名bindingと混同しません。

local operator header、import一覧、dependency interfaceのいずれかが変わった場合、そのfileと
依存するopen documentのfixity resolutionを更新します。変更のないfunction bodyだけを編集した
場合、dependency全体のheader scanをやり直す必要はありません。

unknown operatorやambiguous fixityがあっても、識別子、型、後続宣言のnavigationを可能な範囲で
提供します。一次diagnosticは原因のoperatorへ置き、同じ原因から生じた型errorをcascadeとして
抑制できます。

## 12.8 formatter

formatterはlossless CSTと解決済みfixityを入力にします。custom infix operatorの両側には空白を
一つ置きます。改行しても結合が変わる場合は括弧を補い、意味を変えてはなりません。

unknown operator、ambiguous fixity、missing operandを含む範囲は、tokenを削除・並べ替えせず、
安全に整形できる周囲だけを整形します。formatter独自のoperator precedenceを持ちません。

formatterはexplicitなlayout optionとしてline widthを受け取れます。optionを省略した場合のdefaultは88です。
以下で保持すると定めた改行が同じなら、同じtoken列・構文構造・layout optionは同じbytesへ収束しなければなりません。line widthはlayout preferenceであり、
parse、name resolution、型、評価、ABIを変更しません。project manifestによるstyle設定は導入しません。

- UTF-8、LF、file末尾newline一つ。trailing whitespaceと末尾の余分な空行を除く。
- indentは2 spaces、tabをindentへ出力しない。目標line widthはoptionが指定するsource column数、未指定時は
  88であり、token、URL、長い
  Stringを壊してまで強制しない。
- `{}` は空block / recordだけに使う。一行へ収まるstruct declaration、record、Array、List、tupleは一行、
  宣言全体を含めて指定widthを超えるgroupはitemごとに改行する。親groupがmultilineでも、width内の子groupは
  一行へ保つ。formatterはcommaを合成・削除せず、`{ value, }` のcommaはrecord / block判別に必要なので保持する。
- itemが一つの `()` / `[]` が複数行のblockまたはgroupを含み、改行がその中だけにあるときは、括弧を中身に付けて
  `f (do {` と `})` のように置き、括弧の分のindentは加えない。その外でも改行が必要なら、括弧の内側の両端で改行し、
  中身を一段下げる。commentを含むgroupには適用しない。
- block・`do`・`for`・`rec`・`trait`・`instance`・`impl`・`foreign`の本体は、波括弧の間に改行があるとき、`{` の直後と `}` の直前でも改行する。
  結果の式だけを持つブロック、`do`、`for` の本体では、`{` の直後か `}` の直前の改行と、式を整えたあとに残る改行だけを数える。
  たとえば、`{ x + 1 }` で `+` の直後だけに改行があっても、幅に収まれば一行にする。
  `match`の本体は、`{` の直後に改行があるとき、または改行で区切ったarmがあるときに同じ形にする。
  どちらもない`match`（armが一つのものや、armを`;`だけで区切ったもの）は、最初のarmを `{` と同じ行に残し、
  `}` の前の改行も入力のまま残す。一行へ書かれ、widthに収まるものは一行のままにする。
- function signature、constraint、effectのwith / failsは指定widthを超える場合、parameterとclauseの
  意味境界で改行する。
- `= do {`、`= match ... {`、`= {`は収まる限り同じ行へ置く。長いsignatureを意味境界で折ってもRHS openerが
  収まらない場合だけRHSを一段継続indentへ置く。impl / instanceのmember間は空行一つ、trait / foreignの
  bodyless memberは一行ずつ配置する。
- pipelineは一行へ収まれば一行、複数行ではsourceを先頭に置き、各 <code>&#124;&gt;</code> を同じindentで
  新しい行の先頭に置く。`$` は右辺がif / match / do / lambdaまたは長い式の場合だけ直後で改行できる。
- 通常applicationは既存delimiter内またはleading operatorで結合を維持できる位置だけで折る。delimiter外の物理改行が
  別expressionになる場合はtokenを挿入せず、長いStringやURLと同様にwidth超過を許して意味を保持する。
- import、declaration、match arm、record fieldのsource順を変更しない。unused importを削除しない。
- top-level declaration間は空行一つ。連続したline commentとattached doc commentを対象から離さない。
- optional record field / query markerはfield名へ空白なしで付け、`id?: String`、`{ id? }` と出力する。
- String、number、custom operatorのspellingは、構文上必要なescape修復を除いて保持する。
- sourceに書かれた任意の物理改行はcanonical outputを決めない。同じtoken列・構文構造・layout optionは、
  改行位置やintra-line whitespaceに関係なく同じbytesへ収束する。ただし、上記の本体の規則で保持する改行と、
  block item、match arm、ADT variant、attached commentの構造上の境界は保持する。

同じoptionでformatを二回適用したbytesは一回目と同じでなければなりません。format後に再parse・fixity resolutionしたtreeは、
source rangeとtriviaを除いてformat前と同じです。range formatはrangeと交差する最小の完全CST nodeだけを対象にし、
declaration途中を独自grammarで整形しません。error node内はindent修復だけを許し、tokenの追加・削除・移動を
行いません。

LSPは `textDocument/rangeFormatting` を公開し、negotiated position encodingでrequestとTextEditを変換します。
selectionがnodeの途中から始まる場合は、それを含む最小の完全nodeまで拡張します。複数のtop-level declarationに
またがる場合は、交差するdeclarationごとに選択し、間のtriviaや未選択declarationを保持します。共有document layoutの
同じtokenに対応する部分だけを使い、共通prefix / suffixを除いたTextEditを返します。node先頭が行頭のindentだけに
続く場合、そのindentも対象です。error / missing nodeは変更せず、正常な周辺nodeは独立に整形できます。
空白だけのselectionや不正なpositionはeditを返しません。source parserの構造が変わる候補も採用しません。

## 12.9 最低conformance case

compilerとlanguage serverは、少なくとも次を同じ結合結果として扱います。

- operator宣言より前での利用
- 明示importしたoperatorの利用
- 同じprecedenceの左結合・右結合・非結合operator
- standard operatorとcustom operatorの混在
- nested genericの末尾 `>>`
- unknown operatorを含む不完全なfileの後続宣言
- dependency側のfixity変更後の再解決
- grammarで使うkeywordと1.9のreserved/contextual keyword分類の一致
- `{}`、`{ value }`、`{ value, }`、`{ field: value }` のrecord/block判別
- record/struct valueとpatternのfield shorthand、およびvalue側だけのspread
- block内のlocal function、self recursion、local rec group、forward reference rejection
- Effect / Stream requirement内の単独`&`と、値位置でのinvalidな単独`&`

## 12.10 syntax highlight

syntax highlighterはproject全体の型検査がなくても、comment、String、number、keyword、delimiter、
固定operator、custom operator候補をlexical tokenから分類できなければなりません。importと
module interfaceが得られる場合、language serverのsemantic tokenで型、constructor、関数、trait、
operator declarationとoperator referenceを追加分類します。

lexical highlightとsemantic highlightでtoken境界を変えてはなりません。unknown operatorも一つの
operator tokenとして表示し、複数の既知tokenへ推測分割しません。不完全なStringやcommentの
色付けが後続file全体へ漏れないrecovery caseをconformance testに含めます。

## 12.11 playground

playgroundは専用の簡易parserやruntime semanticsを持ちません。compiler frontend、formatter、
diagnostic、実行hostを再利用し、CLIと同じsourceへ同じ結果を返します。browserなどhost targetの
差はservice providerで表し、言語構文の分岐にしません。

現行compilerで実行できるplayground sampleは `examples/samples/<stable-slug>/` を正本とします。
各directoryはmetadata、source、guide、必要ならStdinと期待出力を所有し、Playgroundとnative CLIの
検証が同じsourceを読みます。中央のimport map、全体通し番号、別copyを手作業で保守してはなりません。
生成manifestにはsource fileと内容hashを記録し、schema違反、重複id、欠落file、prerequisite cycle、
stale生成物をbuild前に検出します。`examples/spec/lessons/` は完成仕様を学ぶdesign curriculumであり、
未実装surfaceをPlaygroundへ公開するためのcopy元にはしません。

現行実装を順に学ぶcanonical Tourは `examples/tour/curriculum.json` を正本とします。各lessonの順序、
初出topic、前提lesson、出力mode、既存sampleとの対応をここで管理し、design curriculumやDiscover用の
Recipe / Showcaseと混同しません。Tour lessonのsourceは現行compiler・CLI・WASMで実行できるものだけを
公開し、未実装surfaceを教材都合のshimや別parserで補いません。

## 12.12 languageとしての最低surface

仕様example一つを「対応済み」とするには、少なくとも次が同じsourceに対して成立する必要が
あります。

- parseとtype check
- format後の再parseで同じ意味を保つ
- CLIまたは対応hostでの実行
- language serverのdiagnostic、hover、definition、completion
- lexicalおよびsemantic syntax highlight
- playgroundでの読み込みと実行

compilerだけが受理する構文、またはplaygroundだけが変換して受理する構文を言語機能の完成とは
扱いません。

`examples/spec/COVERAGE.md` は規範的な意味を追加する文書ではなく、各仕様機能を上の検証surfaceへ
結びつけるindexです。学習上複雑なnegative caseやmulti-file caseは `examples/spec/fixtures/` に置き、
lessonへ網羅性の都合だけで無関係な構文を詰め込んではなりません。

## 12.12.1 shared Analysis API

editor、language server、Playground、将来のtoolは、parserや型検査をsurfaceごとに再実装せず、同じfrontendが
生成する一つの`AnalysisDocument`を問い合わせます。最低限のqueryは`diagnostics`、`symbolAt(position)`、
`typeAt(position)`、`callableAt(position)`、`visibleSymbols(position)`、`definitionOf(position)`、
`completionAt(position)`、`standardLibraryCatalog`です。positionとrangeはcompiler内部ではUTF-8 byte offsetとし、
UTF-16などへの変換はadapter境界でだけ行います。scalar境界でないpositionを暗黙に別文字へ移動してはなりません。

symbolとcallableは表示名だけで同一視せず、canonical identity、module、definition range、型parameter、値parameter、
結果型、where constraintを保持します。部分適用されたcallableは元の完全signatureに加え、残っているparameterを
返します。local binding、parameter、pattern binding、lambda、do binding、式にも、Typed HIRから得られる型とscopeを
対応付けます。definitionとvisible symbolはresolverのsymbol / scope graphを正本とし、source text検索で推測しません。
top-level / block `let`、`match`、`do let`、monadic bind、comprehension、effectful `for`のpattern bindingは、
3.2の共通Pattern typingが生成した同じ`TypedPattern`とbinding型を参照します。adapterがpatternを再走査して
型を推測したり、nested bindingを一律`unknown`へ置き換えたりしてはなりません。

`completionAt(position)`はcall argumentやnested expressionへ伝播した期待type documentを返します。期待型が
structural recordの場合は、すでに記述済みまたはspreadから得たfieldを除外し、残るfield名、required / optional、
fieldごとの期待型を候補にします。generic callableでは同じcallの既存argumentと期待resultから型parameterを置換し、
部分適用では未適用parameterの契約を保ちます。semantic diagnosticがある編集中sourceでも、compileの停止契約を
緩めずAnalysisだけがrecovery Typed HIRを保持できます。閉じdelimiterが欠けたcompletion requestはadapterが一時的な
recovery snapshotを作って問い合わせ、document本体や公開diagnosticを書き換えてはなりません。

標準ReferenceはUI内の手書き一覧ではありません。compilerが型付けに使うPrelude callable、trait method、Effect
operation、operator、および10.2のcanonical registryで `available` なstandard module interfaceから生成し、
identity、category、kind、signature、constraint、説明を返します。`contract-only` moduleはReferenceへpublic
exportが存在するように表示しません。説明文はcompiler-owned metadataとして一箇所に置きます。sample catalogの学習用metadataはReferenceの代替に
しません。

analysisはparse、link、resolve、type checkまでのpure frontend operationです。lowering、TypeScript生成、Effect実行、
DOM mountを行いません。不正なsourceでも共通diagnosticと標準Referenceを返し、型やsymbolのqueryは得られた範囲だけを
返します。editorが非同期にanalysisする場合、document revisionを照合し、古い結果で新しいdocumentを上書きしては
なりません。

## 12.12.2 shared type document

型表示は`TypedType`やmodule interfaceをsurfaceごとに直接文字列化せず、次の情報を持つ共通type documentへ
変換してからrenderします。

- source-facing nameと、imported typeではcanonical identity
- nominal application、type variable、higher-kinded type constructorとarity
- 右結合functionを保ったcurried parameter列
- tuple、required / optional fieldとopen / closedを持つstructural record
- unknown / recovery type
- type parameter、trait constraint、constraintのcanonical identity

plain / Markdownは同じdocumentを入力とし、layoutはcompact / multilineから選びます。compactはsource-likeな
一行表記、multilineはtype argument、tuple element、record field、constraintをsource順のまま2 spacesを既定に
indentし、複数行delimiterではtrailing commaを付けます。function parameterにfunction型を置く場合と、
function型をgeneric argument、tuple element、record fieldへ入れる場合は括弧を付け、意味をprecedenceへ
依存させません。Markdown compactはinline code、Markdown multilineは`seseragi` fenced blockです。

HKTは`F<_>`、unknown / recovery typeは`unknown`と表示します。rendererはcanonical identityを表示文字列へ
混ぜませんが、documentには保持し、definitionや比較をsource spellingだけへ依存させません。Analysis、
diagnostic、LSP、Playgroundへの接続は同じdocumentを利用し、各surfaceが独自に型構造を再構成しません。

## 12.12.3 type display surface

compiler diagnosticはplain compactを使い、function、record、nested genericを抽象語だけへ潰しません。Analysisは
symbol、expression、callableの型をtype documentとして保持し、公開するcompact文字列とLSP向けmultiline文字列を
同じdocumentから生成します。WASMのanalysis responseは、Playgroundで使用するcompact文字列を返し、同じ構造を
type occurrenceごとに重複serializeしません。

LSP hoverはmultiline、completion detailとsignature helpはcompactを使います。hoverのMarkdown code fenceは
multiline plainを囲むだけで、型構造を再解釈しません。Playground tooltipとReferenceはanalysis responseの
compact表示をそのままsyntax highlightし、別の型pretty printerを持ちません。partial applicationでは全parameterの
型とremaining parameterの型を同じcallable documentから導出します。unknown / recovery typeを含む場合も
`unknown`を表示し、hover、completion、Referenceはpanicしません。

LSPはclient capabilityが示す順序からhover、completion documentation、signature documentationごとにMarkdown
またはplaintextを選びます。Markdownを選んだhoverだけが`seseragi` code fenceを持ち、plaintext fallbackは同じ
multiline内容から装飾を除いた文字列です。completion documentationはdetailと同じcompact表記を先頭に置き、
signature helpのlabelはmarkup capabilityによらずplain compactとします。

## 12.13 diagnostic contract

compiler、formatter、package resolver、binding generator、language serverは共通のDiagnostic data modelを
使います。一件のdiagnosticは少なくとも次を持ちます。

```text
code: stable diagnostic code
severity: Error | Warning | Information | Hint
message: human-readable summary
primary: source URI and UTF-8 byte range
labels: zero or more related source ranges with messages
notes: zero or more source-independent explanations
helps: zero or more concrete next actions
fixes: zero or more versioned text edit groups
expectedType / actualType: type mismatchの場合のuser syntaxによる型表示
typeDifference: 構造化された型差分（差分が確定できる場合）
```

compiler内部は分類・fixture互換性のため `messageKey` を保持できますが、これは公開messageではありません。
CLI、LSP、Playgroundは共通modelの `message` を表示し、`messageKey` を見出し、tooltip、本文へ露出しません。
`typeDifference`は共通type document同士を比較して作り、rootの`expectedType` / `actualType`と、source順の
`entries`を持ちます。各entryはrecord field、function parameter / result、type argument、tuple elementからなる
構造化path、`missing-record-field` / `extra-record-field` / `field-optionality` / `type-mismatch`等のkind、
そのpathにおけるexpected / actual typeと共通messageを持ちます。recordのmissing / extra field、functionの
parameter / result、nested genericの内側の相違をroot型の再掲だけへ潰してはなりません。unknown / recovery typeを
含むpairでは推測した差分を公開せず、一次のparse / resolution diagnosticだけを保ちます。

LSPはlabelsをrelated informationへ変換し、notes、helps、fixes、expectedType / actualType、typeDifferenceをdiagnostic dataへ
保存します。Playgroundは同じlabelsと型差分をcardとして表示し、primary rangeからeditorへ移動できます。
fieldの綴りがvisible field集合の一つへ十分近い場合だけ、そのfield rangeを置換するfixを提供します。

codeは `SES-P####`（parse / fixity）、`SES-N####`（name / module）、`SES-T####`（type / trait）、
`SES-E####`（Effect / resource）、`SES-K####`（package / manifest）、`SES-F####`（foreign / binding）、
`SES-L####`（lint）、`SES-I####`（compiler invariant）のいずれかです。番号は4桁で、一度公開したcodeを別の
原因へ再利用しません。messageの改善や翻訳は互換性対象ではなく、toolはcodeで判定します。codeの削除・分割は
release noteへ記録し、同じlanguage major内では旧codeから新codeへのalias metadataを提供します。

初期core registryは次です。より詳細な原因を追加するときも既存codeの意味を広げません。

| code      | severity | 意味                                        |
| --------- | -------- | ------------------------------------------- |
| SES-P0001 | Error    | token / grammarを回復不能な位置で拒否       |
| SES-P0002 | Error    | parserのnesting / work上限を超えた          |
| SES-P0101 | Error    | scopeに存在しないcustom operator            |
| SES-P0102 | Error    | operator fixityが曖昧または両立しない       |
| SES-P0201 | Error    | literalに未定義または不正なescapeがある     |
| SES-P0202 | Error    | Char literalがUnicode scalar一個でない      |
| SES-P0203 | Error    | 数値literalの綴りまたは値域が不正           |
| SES-N0001 | Error    | nameを解決できない                          |
| SES-N0002 | Error    | 同じscope / namespaceでnameが重複           |
| SES-N0101 | Error    | import / re-exportが曖昧                    |
| SES-N0102 | Error    | private symbolをmodule外から参照            |
| SES-N0103 | Error    | module import graphが循環                   |
| SES-N0104 | Error    | module specifierまたはexportを解決できない  |
| SES-N0201 | Error    | top-level値の初期化順違反または循環         |
| SES-T0001 | Error    | standard `todo` placeholderが残っている     |
| SES-T0101 | Error    | expected typeとactual typeが一致しない      |
| SES-T0201 | Error    | required trait instanceが存在しない         |
| SES-T0202 | Error    | trait instanceがambiguous                   |
| SES-T0203 | Error    | supertraitが直接または間接に循環            |
| SES-T0301 | Error    | matchがnon-exhaustive                       |
| SES-T0302 | Error    | 到達不能なmatch arm                         |
| SES-T0303 | Error    | match coverageのsource complexity上限を超過 |
| SES-T0401 | Error    | derivingとexplicit instanceが重複           |
| SES-T0501 | Error    | requirement mergeを許可されない型位置で使用 |
| SES-T0502 | Error    | trait instanceを`impl`で宣言                |
| SES-T0503 | Error    | inherent `impl`のtargetまたは`self`が不正   |
| SES-T0504 | Error    | `impl`でoverloadできないoperatorを宣言      |
| SES-T0505 | Error    | `impl operator`のsignatureが標準traitと不一致 |
| SES-T0601 | Error    | 型またはtype aliasの型引数arityが宣言と一致しない |
| SES-T0602 | Error    | type aliasが直接または間接に循環            |
| SES-T0603 | Error    | 公開する宣言のsignatureがprivateな型かtraitを参照 |
| SES-T0604 | Error    | 型引数のkindが宣言したparameterと一致しない |
| SES-T0605 | Error    | newtypeが直接または間接に自分自身を含む     |
| SES-T0606 | Error    | 値の型の位置に型の穴 `_` を書いた           |
| SES-T0701 | Error    | void HTML elementへchildrenを指定            |
| SES-T0702 | Error    | standard HTML tagのrequired propが欠落       |
| SES-E0001 | Error    | Effect requirementまたはfailure型が不一致   |
| SES-K0001 | Error    | manifest / lockfileが不正または不一致       |
| SES-K0101 | Error    | manifest schemaまたは値が不正               |
| SES-K0102 | Error    | lockfileが欠落またはmanifestと不一致        |
| SES-K0103 | Error    | 未宣言の直接dependencyをimport              |
| SES-K0104 | Error    | dependency package identityが宣言と不一致   |
| SES-K0105 | Warning  | releaseのbuildで`hash_seed`を固定           |
| SES-K0200 | Error    | provider catalogが不正                       |
| SES-K0201 | Error    | required serviceのproviderが存在しない       |
| SES-K0202 | Error    | compatible providerが複数あり選択不能        |
| SES-K0203 | Error    | providerが選択targetに対応しない              |
| SES-K0204 | Error    | Provider Contract versionが不適合             |
| SES-K0205 | Error    | provider backend / ABI versionが不適合        |
| SES-K0206 | Error    | providerのruntime feature / host package不足  |
| SES-K0207 | Error    | transitive provider requirementが衝突         |
| SES-K0208 | Error    | explicit / default providerが候補として不可視 |
| SES-K0209 | Error    | provider target extensionと選択targetが不一致 |
| SES-K0210 | Error    | runtime package identity / digestが不一致     |
| SES-K0211 | Error    | compilerがrequired provider featureを未対応   |
| SES-K0212 | Error    | provider conformance profile / resultが不適合 |
| SES-F0001 | Error    | foreign ABIへ安全に変換できない             |
| SES-F0100 | Error    | `.d.ts` を構文解析できない                  |
| SES-F0101 | Error    | `.d.ts` の型を安全に変換できない            |
| SES-F0102 | Error    | binding設定がsymbol shapeと一致しない       |
| SES-F0103 | Error / Warning | generated binding metadataがstale（`dts convert` の再変換 report では Warning） |
| SES-F0104 | Error / Warning | TypeScript公開ABIを生成できない（設定名衝突は Error、未生成 export は Warning） |
| SES-F0105 | Error    | projection policyが不正、またはadapterを生成できない |
| SES-F0106 | Error    | 生成先のfileが編集済みか別の持ち主で、出力できない |
| SES-F0110 | Error    | 外部の型にbindingもruntime ABIもない        |
| SES-F0201 | Error / Warning | runtime linkageの契約・設定・package解決に失敗（`dts convert` の変換報告では Warning） |
| SES-F0202 | Error / Warning | runtime ABI / deliveryが解決済み宣言と一致しない（`dts convert` の条件付き generic delivery 通知および変換報告では Warning） |
| SES-L0101 | Warning  | standard HTML / SVG props literalの未知field |
| SES-L0201 | Warning  | deprecated symbolを参照                     |
| SES-L0301 | Warning  | 局所pattern bindingに解決済み参照がない     |

tableのcodeが十分具体的でない場合はlabels / notesで詳細を示し、message差だけのためにcodeを増やしません。
最初のhuman-readable gateはunresolved name、arity、expected / actual type mismatch、missing trait instance、
missingまたは近似field、Effect必須位置のpure value、non-exhaustive match、parserのexpected token / expressionです。
これらは共通payloadのfixtureで固定し、surfaceごとにmessageを再構成しません。

source rangeは0-based・end-exclusive UTF-8 byte offsetです。CLIのline / column表示は1-based Unicode scalar、
LSP境界ではclientがnegotiationしたUTF-8 / UTF-16 / UTF-32 position encodingへ変換します。診断に関わる処理で変換不能なmid-scalar
positionを受け取った場合は直前のscalar boundaryへ丸めずrequest errorにします（`selectionRange` などのエディタ補完要求は 12.7 に従い `null` または空結果を返します）。generated sourceのdiagnosticは
source mapで元のSeseragiまたはforeign declarationへ戻し、生成fileだけをprimaryにしません。

Errorはbuildまたは要求されたcode generationを失敗させます。Warning、Information、Hintは既定では成功statusを
変えません。`--deny-warnings` はWarningをprocess failureへ昇格しますが、diagnostic自身のseverityとcodeは
書き換えません。syntax / name / type errorをlintへ降格できません。formatterの安全に整形できない範囲はError、
未整形のまま保持できる範囲はWarningです。

同一runのdiagnostic順はcanonical source URI、primary start byte、end byte、severity、codeの順です。同じroot
causeから生じる型errorはprimary diagnosticのrelated noteへ畳み、error node一つから後続declarationすべてへ
cascadeさせません。最大件数で打ち切る場合は `SES-I0001` ではなく専用のInformation diagnosticを最後に一件出し、
元error件数を隠しません。

machine-readable出力はschema version、tool version、language version、Unicode version、diagnostic配列を持つJSON
です。未知fieldをreaderは無視し、schema majorが違う場合は拒否します。text edit fixは対象document version、
UTF-8 range、replacementを持ち、version不一致ならLSP / CLIとも適用しません。一つのfix groupはall-or-nothingで、
overlapするeditを含めません。

公式 `seseragi lint <source.ssrg|package>` はcompilerと同じlinked analysisと上記diagnostic payloadを使い、
lowering・code generation・実行をしません。packageではroot packageの全source moduleを対象にし、dependencyは
型解決に使いますがdependency自体のlint warningは出しません（compiler errorは隠しません）。
packageを渡したときの対象に、test directoryとbenchmark directoryのmoduleは入りません。その中のfileを渡すと
そのfileを、directoryを渡すとその中の全moduleを対象にします。importした先のmoduleには、lint warningを出しません。
packageのどのmoduleにも当たらないfileは、package外のfileと同じく単独で調べます。このため、相対importは解決できず
Errorになります。package内のそれ以外のdirectoryを渡すと、packageを渡したときと同じ対象になります。
textと `--diagnostic-format json` は同一diagnosticの投影で、いずれもstderrに出します。既定のWarningはexit 0、
`--deny-warnings` 指定時のWarningはseverityを変えずexit 1、compiler Errorは常にexit 2です。
`SES-L0301` はblock / do内の局所pattern bindingに解決済み参照が一つもない場合だけ出し、名前が `_` で始まる
意図的な非使用と、そのmoduleにcompiler Errorがある場合は出しません。初期化式の削除が常に安全とは限らないので
自動fixは提供しません。formatterの書式、compilerのcorrectness、lintのauthoring guidanceは重複発行しません。
LSPのpublishDiagnosticsも同じlinked analysisのcompiler診断とdeterministic lint診断を使い、開いたsourceの
versionに合わせて更新・消去します。local packageではroot packageのsource moduleだけをlint対象とし、
dependency moduleに新たなlint warningを出しません。CLI JSONとLSPのcode、severity、source range、
message keyは同じ診断事実から投影し、editor専用ruleを別実装しません。

### 根拠を示せるlintの規則と、助言の扱い

lintは、書き方についての警告です。共有の`AnalysisDocument`は、名前の解決で決まった宣言の同一性と、型をつけた
中間表現から、書き方についての事実を作って保持します。CLIとLSPは、文書の版が変わるたびに、この同じ解析の結果を
使います。エディターだけの規則の実装や、生成したTypeScriptを調べる処理はありません。モジュールにErrorが一つでも
あれば、そのモジュールのlintはすべて出しません。コンパイラーのWarningは、自分のコードと優先度を保ちます。
lintがフォーマッターの処理として暗黙に動くことはありません。

| 規則 | 出す条件（根拠を示せるもの） | 根拠 |
| --- | --- | --- |
| SES-L0301 | ブロックや`do`の中で、パターンで名前を付けた値が使われていない。名前が `_` で始まるものを除く | 解決した名前の同一性と、参照がないこと |
| SES-L0302 | 明示的に書いた値・型・モジュールのimportに、解決した参照がない | importの同一性。再公開、残している型固有のメンバー、型検査で選ばれたinstanceを持つモジュールのimport（6.5）は除く |
| SES-L0303 | 非公開の宣言が、自分の宣言の外から参照されていない | 公開範囲、同一性、ソースの範囲。自分自身の再帰呼び出しは外からの使用に数えない |
| SES-L0304 | 実行するまで動かないEffectを持つ名前が、使われていないか `_` のパターンである | 型をつけたEffectの結果と、解決した名前の使用 |
| SES-L0305 | 実行したEffectが、標準の `std/signal::Subscription` を捨てている | 表示名ではなく、名前で区別される標準の資源の同一性 |
| SES-L0306 | `if` の条件が、型をつけたBoolのリテラルである | リテラルの値と、選ばれることのない分岐 |
| SES-L0307 | 公開した関数の、標準の `MutableSignal<A>` の引数が、標準の読み取りの直接の呼び出しだけで使われている | 一つに解決した引数の同一性。すべての参照の範囲が、証明した読み取りの引数の範囲と一致する。中身の型 `A` が完全に同じ |

どの規則もWarningです。どれも自動の修正を持ちません。削除すると、初期化、モジュールの読み込み、インスタンスの
有無、型検査の根拠、コメントに影響することがあるからです。また、Effectを実行するかどうかや、資源の寿命を選ぶには、
書いた人の意図が必要です。JSONの診断は、追加の `lint` オブジェクトを持ちます。中身は `ruleId`、
`category: deterministic`、`confidence: proven`、`fixSafety: non-fixable`、`nonFixableReason` です。
`related` は、具体的な理由とUTF-8のバイトの範囲を持ちます。LSPは同じオブジェクトを `data.lint` に保ち、範囲
だけを、取り決めた位置の数え方へ変換します。同じ名前については、捨てたEffectや資源の警告を、使われていない
ローカルの名前の警告より優先します。`main` は入口として扱います。公開した宣言と `_` で始まる宣言は、使われて
いない非公開の宣言の対象から除きます。使われていないimportの診断は、削除しても安全だとも、不要なコードとして
消せるとも主張しません。

`SES-L0307` が証明するのは、この公開した関数の実装が使う入力の能力だけです。引数への参照はすべて、ラムダや
ブロックの中の関数の外で、標準の `std/signal::read` に直接渡す変数でなければなりません。前置の `*source` も、
同じ型をつけた標準の呼び出しです。標準として解決したimportの別名と型の別名は対象に含みます。似た名前の、
利用者が作った型や関数は含みません。読み取りが一つ以上あり、中身の型が完全に一致することが必要です。
`_` で始まる引数は、わざと対象から外します。別名を付ける、ほかの呼び出せる値へ渡す、Signalを保存したり返したり
する、書き込む、変更を計画する、クロージャーに取り込む、対応の取れない参照やあいまいな参照がある、のどれかが
あれば、この最初の証明は成り立ちません。読み取りとクロージャーへの取り込みが混ざっている場合も成り立ちません。
コンパイラーのエラーがあれば、モジュール全体のlintを出さない規則はそのまま保ちます。

根拠には、引数の名前の正確な範囲、公開した宣言の範囲、読み取りの呼び出しの範囲、解決した使用の完全な件数を
含めます。標準の読み取りは、一方向で中身の型が同じ `MutableSignal<A>` から `Signal<A>` への変換を通して値を
受け取ります。ほかの持ち主は、まだそのSignalを変更できます。これは深い不変性や寿命についての主張ではありません。
助言の内容は、公開した呼び出せる値の約束を確かめたうえで `Signal<A>` を検討することです。公開した関数の型を
変えるには、使う側と互換性についての意図が必要です。そのため、型注釈を自動で書き換える編集も、API全体の互換性
の約束も提供しません。

設計についての助言は、ビルドを失敗させる規則ではなく、別のレビューの方針です。候補の例と、退ける条件は
次のとおりです。

| 候補 | レビューに必要な根拠 | 誤検出として退ける例 |
| --- | --- | --- |
| Bool・String・特別な値の代わりに、分野の型を使う | 分野の状態の移り変わりが繰り返され、場合がはっきり分かれている | 普通の条件判定、自由な文章、外部で決まった通信の形式 |
| 同じ形の位置で渡す引数が長く並ぶ約束 | 同じ分野の引数が4つ以上あり、呼び出し側で入れ違いが実際に起きている | 数学のベクトル、外部の関数との約束、名前つきの包み |
| 広すぎるEffectの要求、ホストとの境目が混ざっている | 解決した操作と、呼び出し側から見える、より狭い能力の約束 | 互換性や間接的な操作のために、わざと残している能力 |
| 上の直接の読み取りの規則を超える、公開した `MutableSignal` | 使う側、別名、ホストによる変更、持ち主についての完全な根拠 | 使う側が変更しうる、未知のホストのコード、コールバックへの漏れ |
| 古いセレクターによる結びつけ | 描画をまたいで、同じ論理的な対象、同一性、寿命であることの証明 | 動的なセレクター、複数の一致する要素、わざと外部が持つDOM |

これらの候補の確からしさは `review-required` で、自動の修正はありません。名前、引数の数、ローカルな書き込みが
ないことだけを根拠に、決まった警告にしてはいけません。候補を規則に上げるには、ソース、解決と型の根拠、助言の
文案、反例を一つの例として示す必要があります。今の標準の例の集まりは、上の退ける例に対して、設計の警告を
わざと一つも出しません。これにより、証明できる意味の事実と好みの問題を分け、コンパイラーやCIが、確率的な
外部のレビューに依存しないようにします。


## 12.14 type inference explanation

通常のtype diagnosticは「期待型」「実型」「両者を要求した最小のsource span」を先に表示します。内部の型変数ID、
dictionary名、unification stackをそのままuserへ出しません。generic constraint failureは、要求されたtrait、具体型、
constraintの導入元、検討したが不適合だったvisible implを区別します。

`--explain <diagnostic-id>` とLSPのexplain commandは、型推論を再実行せず保存済みconstraint graphから次をsource順に
返します。

1. expressionへfresh型を割り当てた箇所
2. application、annotation、operator、patternから生じたconstraint
3. generalize / instantiateしたlet binding
4. trait candidateの探索とreject理由
5. 最初に両立しなかったconstraint pair

trace nodeはstableなrun-local ID、source range、rule name、input / output typeを持ちます。同じsource・dependency
interface・compiler versionでは同じ順序です。型はuser syntaxでpretty-printし、alpha-equivalentな型変数名を
出現順 `a`, `b`, `c` へ正規化します。error recovery由来の仮型は `<unknown>` と表示し、確定型に見せません。

合うinstanceがないときは、要求されたconstraintと、検討した候補をtrace nodeにします。候補のoutput typeには、合わなかった
引数か、足りないconstraintを書きます。このmoduleで宣言した候補はその宣言を、ほかの候補はconstraintの導入元を
source rangeにします。候補が多いときは近いものだけを並べ、残りは件数で示します。

多相な名前の使用が期待型か実型を決めたときは、宣言で一般化した型と、使用箇所で具体化した型もtrace nodeにします。具体化の
input typeは一般化した型です。型parameterを決めた引数かfieldの値も並べます。型引数を書いた使用では、これを省きます。
宣言がこのmoduleにないときは、一般化のtrace nodeを出しません。

LSPのexplain commandは `workspace/executeCommand` の `seseragi.explainDiagnostic` です。引数は次のobject一つです。

| field | 内容 |
| --- | --- |
| `uri` | 開いている文書 |
| `id` | その文書の診断の ID |
| `version` | `id` を得たときの文書の版。省略すると今の版を使う |

結果は `id`、`uri`、`nodes`、`text` を持ちます。`nodes` は上の順のtrace nodeで、それぞれ `id`、`rule`、`range`、
`inputTypes`、`outputType` を持ちます。`text` は同じ内容を表示用にした文字列です。文書とworkspaceは変えません。

- `version` が今の文書と違えば `ContentModified`（-32801）で断ります。編集後の同じ ID は、別の診断を指すことがあるためです。
- ID がないか、保存した制約がない診断なら `RequestFailed`（-32803）で断ります。
- 説明できる診断には、このcommandを呼ぶcode actionを出します。

## 12.15 exhaustive match fix

non-exhaustive matchはErrorで、専用codeと不足constructorの一覧を持ちます。LSP code actionは型宣言順に不足armを
追加し、各bodyをcompile errorになるplaceholder `todo "handle Constructor"` にします。ADT constructorはqualified
name、BoolはFalse / True、Maybe / Eitherはstandard constructor、有限tuple / record patternは既存armから必要な
深さだけ展開します。Int、Stringなど無限domainにconstructor列挙fixを出しません。

再帰型や大きな有限domainもpatternの構造に沿って検証します。source patternの複雑さが解析上限を超えた
場合は`SES-T0303`を報告し、網羅性を証明できたとはみなしません。patternを簡略化するかmatchを分割して
再検証します。

既存のcatch-all `_` または変数patternがある場合はnon-exhaustive errorではありません。guard付きarmだけでは
constructorをcoverしたとみなさず、fixはunguarded armを追加します。`_ -> todo ...` 一件を追加する別fixを提供して
もよいですが、安全性を隠すためpreferred fixにはしません。edit位置は最後のarmの後、closing braceの前で、既存
commentとformatterのtrailing delimiter規則を保ちます。

## 12.16 document commentとAPI document

`///` は直後のdeclarationへ付くdocument comment、`//!` はmodule document commentです。どちらもlexicallyは
line commentで、raw scannerがordinary `//` と区別してtextとrangeを保持します。module commentはshebangを
使わないsourceの先頭、importより前にだけ置けます。declarationとの間にblank lineまたは別declarationがある
`///` はattachedせずordinary commentとして警告します。連続行は一つのMarkdown documentへ結合します。

document bodyはCommonMarkを基準にheading、paragraph、list、table、link、inline code、fenced code blockを
扱います。raw HTMLとscriptはescapeし、生成documentで実行しません。`[User]`、`[module.Name]`、
`[(<+>)]` のようなcode linkはdeclaration位置のnamespaceで解決し、曖昧・非公開・不存在ならWarningです。
public declarationからprivate symbolへのlinkは公開documentで解決成功にしません。

API document generatorはmodule docs、public declarationのsignature、constraint、deriving / instance / impl、source link、
document commentをmodule interface metadataから生成します。型やdefaultをcommentから再parseしません。
`impl` blockの説明は、その型の項目に出します。`instance`とその中の宣言の説明は、そのinstanceの項目に出します。
同じ
interface、comment、tool versionから生成するHTMLとJSON search indexはbyte単位で決定的です。private APIは
明示option時だけ含め、public documentのlink identityへ混ぜません。

fenced blockのinfo stringは次を予約します。

- `seseragi`: parseとtype checkする。実行しない。
- `seseragi run`: deterministic test serviceで実行し、block内の `// Expected stdout:` とbyte単位比較する。
- `seseragi compile_fail SES-T####` のようにcategoryを含むcodeを書くと、compileが失敗し、指定codeを
  少なくとも一件含むことを要求する。
- `seseragi no_test`: syntax highlightだけ行い、doc test対象外であることを明示する。

fenced blockの範囲はCommonMarkの規則で決めます。`~~~`や4つ以上の`` ` ``で始まるblock、listや引用の中のblockも
同じように扱います。info stringの最初の語が`seseragi`で、残りが上のどれとも合わないblockは、testせずWarningに
します。

doc testはdocumented moduleと同じpublic namesをunqualifiedに参照できるsynthetic moduleとしてcompileしますが、
private nameへの参照は拒否します。各blockは独立し、前blockのbindingを引き継ぎません。run blockはnetwork、real
filesystem、real clock、global randomを既定で持たず、必要serviceをfixtureで明示提供します。doc test failureは
元comment rangeをprimaryとするdiagnosticになり、generated wrapper pathをuserへ要求しません。

`seseragi doc` はpackageの公開API documentを生成し、既定ではpackage rootの`dist/doc`へHTMLとJSON search indexを
directory単位でatomic replaceします。`seseragi build`は、出力directoryに`seseragi doc`が作った`doc` directoryだけが
あるとき、その出力directoryを置き換えてよいものとして扱います。buildは出力directory全体を置き換え、`doc`を
新しい出力へ引き継ぎません。artifact manifest（14.13）は公開するfileをすべて列挙するためです。`--include-private`は同じpackage内のprivate APIも別scopeで含めます。
`--test`は全testable fenced blockを生成前に実行し、一件でも失敗すれば既存outputを更新しません。
run blockのtargetはCLIの`--target`、`test.target`、`run.target`の順で選び、run blockが存在するのにすべて
省略されていれば実行前にtarget selection errorです。checkとcompile_fail blockだけならtargetを要求しません。

test block IDは`<canonical-module-path>::<declaration-name>#<ordinal>`です。module commentはdeclaration名を
`<module>`、`impl`の説明は`<impl Box<A>>`、`instance`の説明は`<instance Show<Box<A>>>`のように、宣言の先頭の型を
sourceの書き方で書いた名前にします。ordinalは、同じmoduleの同じ名前を持つtestable blockを上から1始まりで
数えます。`no_test`は数えません。reportは
canonical module path、source declaration順、ordinal順で、次のstable lineをstdoutへ出します。run blockのcaptured
stdoutは期待値比較にだけ使い、成功reportへ混ぜません。

```text
PASS math::add#1 check
PASS math::add#2 run
PASS math::add#3 compile_fail SES-T0101
3 passed; 0 failed
```

failure lineは`FAIL <id> <mode>`で、対応diagnosticをstderrへ続けます。exit codeは全block成功が0、test failureが1、
package / option / document生成前compile errorが2、compiler invariant違反が70、host cancellationが130です。testable
blockが0件でもdocument生成は成功し、`0 passed; 0 failed`を出します。`--test`なしの成功はstdoutへreportを出しません。

## 12.17 test runner

`seseragi test`は11.7のtest treeを実行します。filterは正規表現ではなくfull nameに対するcase-sensitiveな
Unicode scalar substringです。`--filter TEXT`は一致するcase、`--exact FULL_NAME`は完全一致一件を選び、
両方は同時指定できません。選択結果が0件なら成功扱いにせずexit code 2です。

`--jobs N`は正の並列case数で、既定値はmanifestに従います。caseは独立したenvironmentとroot resource scopeで
実行します。完了順にかかわらずreportはcanonical discovery orderで出し、caseのConsole / Logger captureを
他caseへ混ぜません。runner cancellationでは実行中caseをcancelしてfinalizerを待ち、未開始caseを開始しません。
timeout後はcancellationを要求し、`cleanup_grace_ms`までfinalizerとchild Fiberを待ちます。期限を見る条件は
10.18と同じです。超過時はcaseをleak
failureとして記録してisolated test runtimeを破棄します。このforced teardownだけは未完了finalizerを保証せず、
通常programのresource semanticsとして利用できません。

既定text reporterはcolorを除いた次のstable lineをstdoutへ出し、durationを含めません。

```text
PASS module::suite::pass-case
PASS module::suite::other-case
SKIP module::suite::skip-case -- reason
FAIL module::suite::fail-case
2 passed; 1 failed; 1 skipped
```

failure detailとassertion diffは、対応するFAILの後にstderrへ出します。defectには、起きたsourceの
`file:line:column`を付けます。module初期化中のdefectも同じです。captured Console / Loggerは、空でなければ
PASSしたcaseのものもstderrへ出します。
parallel実行でもstderr blockはdiscovery orderです。TTY colorは許しますが、redirect時とsnapshot reporterでは
ANSI sequenceを出しません。

test commandのprocess-capable targetにおけるexit codeは次です。

| 結果                                                      | code |
| --------------------------------------------------------- | ---: |
| 選択した全caseがpassまたはskip                            |    0 |
| assertion、typed failure、timeout、leak、defectが一件以上 |    1 |
| manifest / compile / discovery error、選択case 0件        |    2 |
| runner自身のcompiler invariant違反                        |   70 |
| host cancellation                                         |  130 |

case failureがあっても残りcaseを既定で実行します。test caseはprocessを直接終了できず、runnerは各caseの
finalizer完了後にだけsummaryとexit codeを確定します。signalを持たないtargetは同じ分類をhost resultとして返します。

Ctrl-Cなどでrunnerを止めると、実行中のcaseを取り消し、そのfinalizerの完了を待ちます。取り消したcaseは
`interrupted`を理由とするFAILとして表示し、まだ始めていないcaseは始めず、結果にも数えません。

## 12.18 deprecation metadata

公開APIの移行案内はdocument comment内の慣習や汎用annotationではなく、閉じたdeprecation clauseで表します。

```seseragi
/// 古いwire formatを読む互換入口です。
pub deprecated "Use decodeUser instead" since "0.3.0"
fn decodeLegacy text: String -> Either<DecodeError, User> =
  decodeUser text
```

clauseは`pub`の後、declaration keywordの前に置きます。top-levelのnamed declaration、trait method、inherent
impl member、foreign memberに付けられます。instance member、local declaration、import、re-export、field、
ADT constructor、rec group全体には付けられません。messageは空でないString、optionalなsinceはSemVerの
canonical versionでなければcompile errorです。metadataは型、名前解決、visibility、ABI、評価を変えません。
汎用 `@annotation` / `#[attribute]` syntaxやmacro expansionをこのclauseから導入しません。

deprecated symbolを参照すると、declaration自身のbody内を除き `SES-L0201` Warningを参照位置へ出します。
message、since、declarationへのrelated locationを添え、同じsource expressionから同じsymbolへの参照には一件だけ
出します。importだけでは未使用symbolのWarningを出さず、re-exportはそのpublic APIを新しく公開する参照なので
Warningを出します。deprecated trait methodのinstance実装自体には出さず、method callに出します。
`--deny-warnings` の扱いは12.13と同じです。

module interfaceはdeprecationのmessage、since、source locationを保持します。LSPはcompletionとdocument symbolへ
deprecated tag、semantic tokenへdeprecated modifier、hoverへmessageとsince、reference diagnosticへ
DiagnosticTag.Deprecatedを付けます。rename、definition、completion filteringからsymbolを消しません。API documentの
HTMLはsignature直前へdeprecation noticeを表示し、JSON search indexは `deprecated: { message, since? }` を持ちます。
同じmetadataをgenerated bindingとsource mapでも保存します。

`.d.ts` converterはdeclarationへ直接付いたJSDoc `@deprecated` のtextをmessageとしてこのclauseへ変換できます。
JSDocだけからsinceを推測せず、converter設定に明示mappingがない限り省略します。foreign hostのdeprecated metadataが
取得できない場合に名前やversionから推測してはなりません。

## 12.19 stable tool optionとtarget capability query

CLI optionはcommandごとの文字列慣習だけでなく、machine-readableなschemaを持ちます。
`seseragi options --json` はUTF-8 JSON一件をstdoutへ出し、少なくとも次を含みます。

```text
schema: option schema major
toolVersion: compiler distribution version
languageVersion: accepted language version
unicodeVersion: shared Unicode data version
commands: command name順のarray
  name: stable command id
  options: option id順のarray
    id: stable kebab-case id
    flags: accepted CLI spellings
    value: Boolean | Integer | Float | String | Enum | Path
    enumValues: Enumの場合のclosed values
    repeatable: occurrenceを複数許すか
    default: target / manifest選択前のdefaultまたはnull
    manifestKey:対応するcore manifest keyまたはnull
    stability: Stable | Experimental
```

`commands`には、そのversionのCLIが実際に受け付けるoptionだけを載せます。targetとの組み合わせで後から拒否するoptionは載せ、
未知optionとして拒否するものは載せません。`flags`は同じ意味で使えるすべての綴りです。

`--target`の値はcommandごとに違います。`run`は`process | native`、`build`は`process | web | wasm | native`、
`dev`は`web | wasm | native`を受け付けます。
`run --target native`は生成した実行ファイルを起動し、標準入出力と終了コードを引き継ぎます。
`build --target native`は既定で`dist/program`（Windowsでは`program.exe`）を生成し、
`--out-dir`で出力先を変更できます。生成したRustソースと実行情報も同じディレクトリへ置きます。
`dev --target native`はファイルまたはパッケージを監視し、変更時に`.seseragi/dev`へ再ビルドします。
ビルドに失敗しても直前の出力を保持し、修正後に再試行します。`--host`、`--port`、`--open`はweb専用です。
`run --target native` では、`--random-seed` でその実行に限り `std/random` の乱数の種を指定できます。
省略するとパッケージの `[run].random_seed` を使い、設定がなければ `entropy` を使います。
`run --target native` は `--hash-seed`、`--signal-mode`、`--shutdown-grace-ms`、
`--diagnostic-format json`、`--deny-warnings` を受け付けません。
`build --target native` は `--source-map` を受け付けません。
`run`は`--`より後ろの引数をすべて、そのままの順でプログラムへ渡します。プログラムは`std/process`の
`arguments ()`で受け取ります。`--`より後ろは`--help`や`--target`も含めてseseragiのoptionとして読みません。
`process`と`native`は同じ値を渡します。

`run`・`build`・`dev`にpackageの中の`.ssrg` fileを渡すと、そのfileを含むpackageを対象にします。渡せるfileは、
`run`では`[run].entry`のmodule、`build`と`dev`では`[run].entry`、`[exports]`、`[web.programs]`のmoduleです。
それ以外のfileは、使われないまま別のprogramを動かすことになるので、何も出力・実行せずexit code 2で止めます。

`run`で動かすプログラムの作業ディレクトリは、packageではそのpackageのディレクトリ、packageに属さないsource fileでは
commandを呼んだディレクトリです。生成物を置く場所は、プログラムから見える作業ディレクトリに影響しません。
作業ディレクトリにある`.env`や`bunfig.toml`は読みません。プログラムが受け取る環境変数は、commandを呼んだprocessのものです。

schema 1でstableなcompiler共通optionは `target`、`profile` (`development | release`)、
`diagnostic-format` (`text | json`)、`deny-warnings`、`locked` です。`locked` は `run` と `build` にあり、lockfile が欠落・古い・manifest と不一致な場合に更新せず、出力も実行もせずに終了コード 1 で止めます。package に属さない source file では使えず、exit code 2 です。buildはさらに `emit`
(`javascript | library | embedding | declarations | interface | none`) を持ちます。`javascript` は通常の JS 出力、`none` は検査のみで成果物を出しません。`library` は `[exports]` の module を TypeScript から呼ぶための JavaScript と宣言を出します（7.12）。`[exports]` があり `[run]` がない package では、`emit` を省略したときも `library` になり、`declarations` は `library` の宣言だけを出します。`library` は process target 専用で、`target` にほかの値を指定すると失敗します。`embedding` は Host Embedding の実行できる JavaScript 一式、`declarations` はその TypeScript 宣言、`interface` は Host Embedding の公開関数の一覧（JSON）だけを出します（11.14）。この三つは `run.exports` を持つ package で使い、web target では exit code 2 とします。`host-target` (`bun-process | node-process | workers`) は `embedding` を実行するホストを選び、ほかの `emit` と併用すると exit code 2 とします。native の target は `embedding` だけを受け付け、Rust のホストが使う crate を出します。`host-target` とは併用できません。wasm の target は `emit` を受け付けません。formatは `check`、`stdin-file`、
`range-start-byte`、`range-end-byte`、`diagnostic-format` を持ちます。rangeは両端を同時に指定し、
0-based end-exclusive UTF-8 byteです。CLI / manifestにはformatterのindent、line width、quote、trailing commaを
変更するstyle optionを公開せず、12.8のlayout optionを省略したdefault 88を生成します。

docは`test`、`include-private`、`output`を持ちます。outputはpackage root内のdirectory pathで、absolute pathと
`..` segmentを拒否し、既定値は`dist/doc`です。

Stable optionのid、値型、意味を同じlanguage major内で別用途へ再利用しません。flag spellingを置き換える場合は
一つのmajorの間deprecated aliasとしてschemaへ残します。Experimental optionは先頭を `experimental-` とし、
generated artifact metadataへ値を記録します。未知option、値型不一致、closed enum外はcommand開始前のexit code 2
です。environment variableやtarget adapterが同名optionを暗黙注入してschemaから隠してはなりません。

`seseragi target capabilities TARGET --json` はapplicationをcompile・実行せず、target adapterのbuild-time
metadataを返します。schema 1は次を持ちます。

```text
schema: 1
target: { id, adapterVersion, runtimeFamily, runtimeVersion }
services: canonical service name順のarray
  { name, availability: Required | Optional | Unavailable, details }
features: stable feature idからBoolまたはclosed Stringへのobject
```

TARGETは`process`、`web`、`native`です。`adapterVersion`と`runtimeVersion`は、どちらもtoolchainのversionです。
hostに入っているBunやbrowserのversionは調べません。`runtimeFamily`は、`process`と`web`が`javascript`、`native`が
`native`です。

標準service nameは少なくとも `childProcesses`、`clock`、`console`、`entropy`、`fileSystem`、`http`、
`logger`、`process`、`random`、`stdin`、`webDom` です。detailsはserviceごとのJSON objectで、processならsignalsと
gracefulShutdown、fileSystemならatomicReplaceとsymlink、httpClientならstreaming、webDomならhydration、
runtimeならthreadsを表せます。`http`はHttpClientです。HttpServer、WebSocket、TimeZones、Navigation、Storage、
Postgres、Sqliteも、それぞれ`httpServer`、`webSocketClient`、`webSocketServer`、`timeZones`、`navigation`、`storage`、
`postgres`、`sqlite`の名前で答えます。

toolchainが提供するserviceは`Required`です。Contractだけがあり、依存packageのproviderを選ぶ必要があるserviceは
`Optional`です。`foreign.pure-load`と`foreign.task-load`は、foreign "typescript"のhost moduleを読み込めるかを表します。
`runtime.wasm`は、`web.programs`のprogram WASMを実行できるかを表します。

標準feature idは `foreign.pure-load`、`foreign.task-load`、
`source-map.cross-language`、`runtime.threads`、`runtime.wasm` です。未知fieldは無視し、schema major不一致は
拒否します。array順とobject key順はUTF-8 byteの辞書順で、同じadapter metadataからbyte単位で同じJSONを返します。

未知target、adapter load failure、schema不一致はdiagnostic JSONをstderrへ出してexit code 2、成功は0です。
capability queryはhostの現在権限やnetwork到達性をprobeせず、「build artifactが要求可能なservice」を答えます。
compilerはentry pointのclosed requirementをこのmetadataと照合し、Requiredはhostが必ず提供、Optionalは
adapter configurationで提供可否を確定、Unavailableはbuild errorにします。source codeからcapability queryを
呼んでtargetごとに型や意味を分岐するcompile-time reflectionは提供しません。差異はmanifest target、module境界、
Effect service providerで明示します。

## 12.20 公開surfaceの教材routingとcoverage

Playgroundの利用者向け入口は次の三つです。Playgroundは自由に編集・実行するworkspace、Tourは唯一の順序付き
学習経路、Discoverは目的からRecipe / Showcaseを探す順不同のcatalogです。Learnを独立したnavigationやcatalog名には
せず、学習を案内するときも明示的にTourへ導きます。desktopとmobileは表示方法が異なっても、この三つの意味と
routingを変えません。

Playgroundの初期workspaceはcanonical `hello-world` sampleを直接使うStarter-firstです。Blankは空の`main.ssrg`を
持つsample metadataなしのworkspaceとして別に作成・復元でき、Resetは現在のBlankまたはsampleへ戻します。
New blank、Reset、sample selectionは別操作とし、dirty fileを確認なしに破棄しません。

新しい公開surfaceを追加するときは、compiler fixtureの追加とは別に、利用者向けの反映先を次から一つ以上選びます。

- 初見の利用者が後続概念を理解する前提になる場合は、canonical Tourへ追加する。`requiredTopics`へtopicを登録し、
  一つのlessonだけで初出させ、直前lessonとのprerequisiteを保つ。
- 既習概念を目的別に組み合わせる実用例はRecipeへ追加し、Discoverの対応groupへ一度だけ配置する。
- 複数の公開surfaceを統合した完成例はShowcaseへ追加し、Discoverの対応groupへ一度だけ配置する。
- APIのsignature、型、制約を調べる入口はcompiler由来のReferenceへ反映する。
- 既に利用できるsurfaceの法則、内部意味論、設計判断を任意に掘り下げる内容はDeep Diveへ送り、
  canonical Tourのrequired topic、prerequisite、progressへ含めない。

Minimal / GuidedはWeb UI例の説明量を表すfacetであり、navigationや教材種別ではありません。FeaturedはDiscover内の
Recipe / Showcaseだけを対象に最大8件とし、Discover group順とgroup内sample順で表示します。選定・更新手順と
desktop / mobileの導線は`apps/playground/INFORMATION_ARCHITECTURE.md`を正本とします。

Tour本編とDeep Diveの判定、Generic / Trait、Signal、Web UI、Applicationの分類、教材surface間の
責務境界は`examples/tour/deep-dive-boundary.md`を正本とします。

Tourへ入れない未実装surfaceは`excludedDesignSurfaces`へtopicとmodule importを記録します。parser、semantics、lowering、
runtime、fixtureが接続される前に除外を解除しません。Tour generatorはlesson ID、順序、prerequisite、必須topicの一意な
初出、canonical content、sample audit、除外moduleを検証します。

`examples/spec/COVERAGE.md`はcompiler fixtureと意味論の網羅性、`examples/tour/curriculum.json`は教材で説明する概念の
網羅性を管理します。Tourで実行できることはcompiler fixtureの代わりにならず、fixtureが存在することだけで教材へ
説明済みとはみなしません。

## 12.21 Playground virtual workspace

browser Playgroundのfile状態は、file source、folder、entry file / module、active file、open / dirty file、展開folder、
Explorerの表示・幅を一つのvirtual workspace modelで管理します。single-file sampleも特別扱いせず、cleanな
`main.ssrg`だけを持つworkspaceとして読み込みます。

workspace pathはrootからの相対pathで、separatorは`/`だけを使います。absolute path、末尾separator、重複separator、
`.` / `..` segment、NULを受理しません。file / folderのcreate、rename、deleteは入力stateを変更せず、全検証後の新しい
stateを返します。失敗時にpathやtab参照の一部だけを変更しません。

folder renameは配下のfile / folderに加え、entry、active、open、dirty、expandedの各参照を同時に更新します。entry fileの
module名はrename後のpathから再計算し、entry fileを削除した場合はentryを未選択へ戻します。active file削除後はopen順の
右隣、左隣、残存fileのpath順先頭の優先順位で次のactive fileを選びます。

## 12.22 Playground project compiler boundary

Playgroundはbrowser専用compilerを持たず、schema 1のJSON requestでvirtual packageをWASMへ渡し、native CLIと同じ
manifest parser、project graph、link、型解析、TypeScript loweringを利用します。package requestは`manifest` bytesと
`files: [{ path, source }]`を持ち、
各pathは12.21の正規化済み相対pathかつ`.ssrg`で終わらなければなりません。logical module identityはpathから一意に決まり、
package identityはmanifestから決まり、generated ESM pathは同じmodule pathの`.js`として計画します。catalog/guide用の
`sample.json`はpackage semanticsを所有しません。

project compile responseはdependency順のgenerated module群、entry moduleとその`main`契約、file別diagnosticを返します。
project analysis responseはfileごとのanalysis documentを返し、local import先のpublic symbol・typeも同じlink済みidentityで参照
できます。diagnostic artifactはsource rangeを保持し、graph・specifier errorもworkspace pathと、該当importがある場合はそのrangeを
返します。missing moduleは`SES-N0104`、cycleは`SES-N0103`で拒否します。

Formatはworkspace requestと対象pathを受けますが、書き換えるのは指定fileだけです。single-file Playgroundは
ephemeral manifestと`main.ssrg`一つのschema 1 requestを組み立てる互換adapterとして、同じproject
compile・analysis・format境界を利用します。旧`entry` requestはschema 1移行期間のfallbackであり、project sampleの
正本として使用しません。

## 12.23 spec project fixtureのroleとavailability

multi-file spec fixtureは、期待する検証種別`phase`と現行実装状態`availability`を別々に持ちます。`phase`は
`compile`、`diagnostic`、`run`、`test`、`convert`、`tooling`のいずれかです。`availability`は通常product routeの
自動test evidenceを持つ`current`、または規範contractが実装前である`contract-only`です。directoryやexpected artifactの
存在だけをcurrent implementationの証拠にしてはなりません。

各fixtureは責任を持つrunnerを宣言します。`current`へ昇格する変更は、通常のCLI、project loader、WASM project boundaryの
いずれかでfixture root/sourceを直接使うevidenceを同時に追加し、planned/synthetic runnerをcurrent evidenceにできません。
negative diagnostic fixtureは期待codeとsource rangeを固定し、別の未接続errorで成功扱いにしません。coverage生成とCI selectionは
このinventoryを読み、`contract-only`を実装済み件数へ含めません。

repository自身をeditor workspaceとして開く場合、tool設定はinventoryから生成したcontract-only source集合を通常language documentと
file watcherから外せます。この除外はrepository開発用のprojectionでありLSP semanticsではありません。fixture rootを単独projectとして
開いた場合は通常のmanifest/source解析を行い、LSPへrepository名やfixture directoryを特別扱いとして埋め込みません。

## 12.24 Playground Explorer

PlaygroundのExplorerは12.21のworkspace modelを直接表示・更新するtree panelです。folderをfileより前にpath順で表示し、
展開folderの子だけを次levelへ表示します。file選択はそのfileをactiveかつopenにして同じeditorへ読み込み、active fileをtreeと
editor headingの両方で示します。Explorerを閉じた場合はeditorがcode領域を全て使い、mobileではExplorerをeditor上のdrawerと
して表示してfile選択後に閉じます。

headerはNew File、New Folder、Collapse All、Closeを提供します。作成・renameはtree内のinputで行い、Enterで確定、Escapeで
取消します。名前は一つのpath segmentに限定し、Seseragi fileは`.ssrg` suffixを必須とします。duplicate pathやinvalid nameは
inputを保ったままpanel内のlive statusへ表示します。non-empty folderのdeleteは配下item数とsubtree削除であることを明示して
確認した後、12.21のatomic deleteを実行します。

tree itemは`tree` / `treeitem` role、level、folder展開状態、active file選択状態を公開します。上下矢印、Home / Endで移動し、
右矢印で展開または最初の子へ移動、左矢印で折り畳みまたは親へ移動、Enter / Spaceで選択、F2でrename、Deleteでdelete、
Escapeでpanelを閉じます。panel幅はpointerまたはkeyboardで180pxから480pxの範囲に変更し、localStorageへ保存します。
mobileのCode / I/O切替は、I/O選択時にExplorerとeditorを含むcode workspace全体を、Code選択時にI/O panel全体をlayoutから
外します。非選択側の内容やExplorer状態は破棄せず、再選択時にそのまま復元します。

## 12.25 Playground editor tabs

Explorerまたはtabからfileを開くと、そのpathをworkspaceの`openFiles`へ一度だけ追加し、`activeFile`と選択中tabを一致させます。
tabはopen順に横scrollし、active tabを常に表示範囲へ移動します。open fileが一つだけの場合はtab stripを隠し、panel headingの
file名とdirty markerだけを表示します。renameはfile / folder配下のtab pathを同時に置き換え、deleteは対象tabを除去して
右、左の順で次のactive tabを選びます。

editorの変更はkeystrokeごとにactive workspace fileへ反映し、そのfileをdirtyにします。dirty tabを閉じてもsourceとdirty
stateはworkspaceに残り、再度開けば編集済みsourceを表示します。sourceを破棄する操作はfile / folder delete、sample reset、
別projectの読込です。dirty tabを閉じる際はこの非破棄規則を確認dialogで明示します。

PlaygroundはCodeMirror viewを一つだけ保持します。open fileごとの`EditorState`とscroll位置を退避し、tab切替時にselection、
undo history、scrollを復元します。tabを閉じたfileの退避stateは解放します。live analysis requestはsourceに加えてworkspace pathを
identityとして持ち、active pathまたはsourceが変わったrequestの結果を現在のeditorへ適用しません。

## 12.26 Playground workspace execution

Run、live analysis、Formatは12.22のproject requestをworkspace modelから毎回組み立て、single-fileとmulti-fileで同じWASM
境界を使います。RunはExplorerで明示されたentry fileからproject graphをcompileし、dependencyを含むgenerated module群を
browser内へstageしてからentryの`main`契約を実行します。相対importはgenerated `.js` pathを基準にworkspace内だけで解決し、
console、stdin、DOM、failure rendererはsingle-file実行と同じruntime serviceを利用します。entry fileを削除したprojectは、
Explorerで別fileをentryへ指定するまで実行しません。

live analysisはactive file、entry、全file pathとsourceを一つのrevisionとして扱います。active fileのanalysis documentをhover、
type、completionへ渡し、全fileのdiagnosticをpath付きcardとして表示します。editor markerはactive file分だけを表示し、
diagnostic cardを選ぶと対象fileをopenしてUTF-8 byte rangeをeditorのUTF-16 rangeへ変換して選択します。新しいrevisionが
scheduleされた後に完了した古いanalysis、compile、Format結果はUIへ適用しません。

Formatはworkspace全体を解析してlocal importを解決しますが、更新するのは開始時にactiveだったfileだけです。Reset projectは
現在のsampleから作ったproject全体へ戻し、追加file、folder、tab、dirty state、entry変更を破棄します。current fileだけを
初期化する操作として扱いません。

## 12.27 Playground HTML Preview fullscreen

PlaygroundとTourのHTML Previewは同じfullscreen controllerを利用します。Fullscreen APIが利用可能な場合はPreviewを含む
Output surfaceをnative fullscreenへ移し、APIが未対応、拒否、またはfullscreen状態へ遷移しなかった場合は
`position: fixed`の疑似全画面へ切り替えます。失敗を無視して元のlayoutへ留めません。

nativeと疑似全画面はいずれもsafe area内にClose操作を常時表示します。疑似全画面はEscapeでも閉じ（Preview内のprogramがEscapeを処理した場合を除きます）、表示中だけ背後のpage
scrollを停止します。切替ではOutput surfaceやiframeを再作成・移動せず、Preview document、interactive session、iframe内の
scroll位置を保持します。sandbox、CSP、referrer policyは通常表示と同じです。

Preview iframeのsandboxは`allow-scripts allow-forms`だけを持ちます。same-origin、popup、top navigationは許可せず、
`form-action 'none'`、`base-uri 'none'`を維持します。
Text表示中はHTMLを読み込みません。実行用の文書だけがローカルのバンドルを評価できます。

実行後のHTML出力は別の文書で表示します。プログラムの出力に含まれるスクリプトは実行しません。
通知用のトークンがない場合は、`script-src 'none'`ですべてのスクリプトを禁止します。
PlaygroundとTourは描画のたびに新しいトークンを発行し、これをCSPのnonceとして使います。
実行を許可するのは、外部リンク（HTTP、HTTPS）の選択と未処理のEscapeキー入力を
親画面に伝えるためにPlaygroundとTourが挿入するスクリプトだけです。

HTTP / WebSocketと外部HTTPS画像は初期状態では拒否し、Runのときの確認、またはPreviewの上の知らせで、
利用者がAllowを選んだ場合だけ許可します。答えはCancelも含めて、例・workspace・Tour lessonごとにこのブラウザへ
保存します。codeを変えても残り、SettingsのNetwork accessで一つずつ取り消せます。共有source linkのcodeは
毎回新しいworkspaceで開くので、以前の許可は適用しません。通常のPreview内link navigationまで遮断するoffline保証はありません。
DOMを必要としないprogramは専用Workerへ移し、10秒の期限で停止します。DOM programの同期loop / 関数には計算量監視を入れ、
監視を回避できるforeign JavaScriptとの併用はPreviewでは拒否します。compiler Workerの応答期限は15秒です。
Storageはworkspaceごと（Tourはlessonごと）の領域を使い、共有source linkのstdinと保存slotも元workspaceから分離します。
これらの制限はブラウザ全体のheap quotaや全native処理の強制中断を保証しません。境界と残る制約は
[`docs/threat-model.md`](../threat-model.md)に記載します。

外部画像を示すcanonical sampleは、検索結果やrandom endpointではなく固定photo IDを含むHTTPS URLを使います。
各画像は空でない内容説明の`alt`と正の`width` / `height`を持ち、host所有の`aspect-2-1`、`h-auto`、`w-full`、
`object-cover`でaspect ratioとcontainer内表示を保ちます。取得失敗時も同じ領域でaltが読み上げ可能でなければ
なりません。

Tourでは、デスクトップを含むすべての画面幅で、章とレッスンの目次を初期状態では閉じておきます。
レッスンの「Contents」を押すと、画面上部のバーを残したまま、目次をコースマップとして重ねて表示します。
モバイルでは、画面上端の安全領域と上部バーの高さを考慮し、バーの下から画面の下端までを覆います。
表示中は背後のレッスンとエディターをスクロールさせません。

「Contents」ボタンの `aria-expanded`、コースマップのモーダルダイアログとしての状態、現在のレッスンの
`aria-current`、各レッスンの完了状態をアクセシビリティツリーに公開します。
Tab キーでフォーカスを移動すると、コースマップ内を循環します。
閉じるボタンまたは Escape キーで閉じると、背景のスクロール位置を元に戻し、「Contents」ボタンにフォーカスを戻します。
レッスンを選ぶと、コースマップを閉じてそのレッスンの先頭に移動し、見出しにフォーカスを移します。
