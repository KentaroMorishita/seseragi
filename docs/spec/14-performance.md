# 14. 性能モデルと最適化境界

## 14.1 目的

Seseragiは抽象化を減らして速さを得るのではなく、意味を保ったまま不要な実行時層を消去できる
言語を目指します。本章では、sourceから予測できるコスト、backendが消去してよい抽象、最適化が
越えてはならない意味論上の境界を定めます。

「zero-cost」は、すべてのprogramが手書きJavaScriptと同じ速度になるという保証ではありません。
Seseragiでは次の限定した意味で使います。

> その抽象が要求する意味を手で直接実装した場合と比べ、抽象を選んだことだけを理由とする実行時の
> allocation、dispatch、検査をrelease backendが残さずに済むこと。

実行時間、memory量、JITの最適化結果はhost、入力、service実装に依存するため、言語semanticsとして
特定の数値を保証しません。公式backendの性能退行は14.12のbenchmarkとprofileで管理します。

## 14.2 三種類の保証

性能に関する記述を次の三種類に分けます。

1. **意味論上の保証**: 評価回数、評価順序、stack safety、collectionの計算量など、実装が守る規則。
2. **消去可能性**: runtimeから取り除いても意味が変わらない抽象。実装はその余地を壊してはなりません。
3. **quality of implementation**: specialization、inlining、fusionなど、同じ意味をより少ない仕事で実行する品質。

意味論への適合と性能profileへの適合は別に判定します。遅いが正しいbackendは言語へ適合できますが、
公式release backendを名乗るには14.11のprofileを満たさなければなりません。

## 14.3 観測可能性とas-if rule

3.1の値、左から右の一回評価、Effectの実行順、typed failure、defect、cancellation、finalizer、Streamの
demand、Signal transaction、DOM event順は観測可能です。最適化後も同じ結果と順序を持たなければ
なりません。

値の参照同一性、ADTやrecordのhost object shape、trait dictionaryの有無、closureや中間collectionの
allocation自体は観測できません。backendは、観測可能な意味とforeign ABIを保つ限り自由に表現を
変更できます。

実時間とmemory exhaustionは実装や負荷で変わるため、最適化前後で同一になるとは限りません。ただし、
compilerは逐次Effectを自動並列化したり、cancellation checkpointを越えて処理を移動したり、resourceの
acquire / release範囲を変えたりしてはなりません。速くなった結果としてtimeoutとの競争結果が変わる
ことと、happens-before関係を変更することは区別します。

## 14.4 抽象化のcost class

標準的な抽象を、sourceから予想すべきcost classへ分類します。

| class                | 代表例                                                      | source上のcost expectation                               |
| -------------------- | ----------------------------------------------------------- | -------------------------------------------------------- |
| erased               | type alias、型引数、newtype境界、`$`、pipeline、`effect fn` | 抽象自体はruntime workを要求しない                       |
| static evidence      | trait constraint、deriving、operator overload               | compile時に選択し、generic codeではdictionaryが残りうる  |
| value representation | ADT、tuple、record、Array、List                             | 値、tag、要素、必要な構造を保持する                      |
| closure              | lambda、partial application、高階関数                       | captureが必要ならclosureと保持期間を持ちうる             |
| proportional work    | `map`、`filter`、`reduceUntil`、Show、JSON、SSR             | 入力、出力、または短絡位置に応じて処理する               |
| runtime graph        | Effect、Stream、Signal、Fiber、DOM mount                    | scheduling、queue、subscription、cleanupの管理costを持つ |
| boundary conversion  | foreign binding、Bytes変換、`.d.ts` adapter                 | safety contractに必要な検査やcopyを持ちうる              |

classは個々のoperationの正確な計算量を置き換えません。標準ライブラリは、非自明なoperationについて
worst-case、expected、amortizedの別、allocation、storage sharing、入力保持を公開API文書へ記載します。
共通の記号、callback cost、strict result、到達不能なuser valueの保持規則は10.2に従います。

## 14.5 消去されるsurface abstraction

次はruntimeで独立した意味を持ちません。

- type aliasと型parameterはruntime descriptorを要求しない。
- newtypeのwrap / unwrapはvalidation、copy、user codeを実行せず、参照identityも作らない。
- `$` とpipelineは1.6の関数適用へ展開され、operator objectを作らない。
- `effect fn`はEffect型を読みやすくする宣言糖衣で、追加のEffect layerを作らない。
- `do`は4.12のbind列と同じ意味で、do block専用のruntime objectを作らない。
- derivingはcompile時に通常のinstance実装を生成し、runtime reflectionでfieldを列挙しない。

newtypeをforeignへ公開するopaque ABI wrapper、debug instrumentation、runtime codecなど、別の契約が
明示的に要求する境界処理はこの消去規則の例外です。境界を越えた後のSeseragi内部表現にまでwrapperを
持ち込む理由にはできません。

## 14.6 関数、curry、trait

複数parameterの関数は意味上curriedですが、すべての段階を個別のhost closureとして実装する必要は
ありません。既知の関数へ引数が十分に与えられ、中間の部分適用結果が観測されない呼び出しは、backendが
multi-argument direct callへlowerできます。引数はsource順に一度だけ評価します。

部分適用した関数値が残る場合、未適用argumentと必要なcaptureを保持するclosure costを持ちえます。
captureしないlambdaは共有して構いません。closureの参照identityは観測できません。
local functionは参照する前方のlexical bindingだけをcaptureし、使わないbindingや後続bindingをclosure
environmentへ保持する必要はありません。local rec groupは相互参照を実装する共有environmentを持ちえます。

trait instanceは型検査時に一意に決まります。具体型が分かるcall siteはdirect callまたはspecialized codeへ
変換できます。別moduleのgeneric関数、first-class function、separate compilation境界ではdictionaryを
保持して構いません。runtime tag、constructor名、object shapeからinstanceを再探索してはなりません。

monomorphizationはcode sizeを増やすため、すべてのgeneric callへ強制しません。backendはcall頻度、code size、
別module境界を考慮してdictionary共有とspecializationを選べます。同じpublic ABIと意味を保つ限り、この
選択はprogramから観測できません。

## 14.7 data、collection、fusion

ADTはvariantを判別する情報を必要としますが、nullary constructorの共有、tagの整数化、payloadのunboxed化を
許します。record、tuple、structのfield layoutはforeign ABIを除き観測できません。不変性は毎操作で全体copyを
要求する意味ではなく、安全なstructural sharingとcopy-on-writeを許します。

Arrayはstrict・contiguous、Listはpersistent linked listという9.3の契約を保ちます。Arrayの中間結果を返す
`map`や`filter`は意味上strictです。ただし、中間値が他から参照されず、callbackの回数・順序・defectと最終結果が
同じなら、次のようなpipelineを一回の走査へfusionできます。

```seseragi
values
  |> map normalize
  |> filter isValid
  |> reduce initial combine
```

fusionはcallbackを省略、複製、並列化してはなりません。中間collectionが名前へbindされる、複数回使われる、
または各段の結果がEffectやforeign境界へ渡る場合は、その観測可能な使用を保ちます。Stream fusionはさらに
demand、buffer、overflow、cancellation、finalizerの境界を保たなければなりません。
`reduceUntil`をfusionする場合、`Done`を返した要素より後のsourceやcallbackを評価してはなりません。

## 14.8 recursionとstack safety

module-levelとlocalの直接self tail callは一定のhost call stackで実行できなければなりません。backendはloopまたはtrampolineへ
lowerします。tail positionは関数の最終式、`if`のtail branch、`match`のtail arm、tail blockの最終式を再帰的に
含みます。finalizer登録や未完了の後処理を越える呼び出しはtail positionではありません。

この同期loop / trampolineの保証はpure functionの直接self tail callに限ります。`effect fn`の末尾再帰は、各Effectを解決した
後にruntimeの実行継続が次のcallを選ぶtail edgeであり、pure function向けの同期loopへlowerしてはなりません。effect-aware
loweringが導入されるまで、Effect再帰のhost stack safetyはruntimeの`flatMap` / continuation側で担保します。

保証範囲は、引数がすべて適用された同じ名前付き関数への直接呼び出しです。module-level / local、generic / non-generic、
`if` / `match` / pure blockの最終式を同じ規則で扱います。引数式は再帰前に左から右へ一度ずつ評価し、すべての新しい
引数値を得てから次のiterationへ移ります。

相互再帰、部分適用されたself call、lambdaやcallbackの内側からの呼び出し、再帰結果へ演算を加えるnon-tail recursionには
一定stackを保証しません。Effect continuation、resource finalizer、`await`後の処理を残した呼び出しもtail positionでは
ありません。これらのstack exhaustionはdefectです。標準Effectの長いbind列、
`reduceUntil` / `forEachUntil`を含む標準の逐次走査、Streamの長時間consumer、Signal notification queueは、
入力件数に比例してhost call stackを増やしてはなりません。

## 14.9 Effect、Stream、Signal

Effectはcoldな計算、error channel、environment、cancellation、resource scopeを表すためruntime管理を必要とします。
実装は入れ子のhost Promiseとclosureだけへ素朴に展開する必要はなく、typed instruction、interpreter、trampoline、
specialized loopを使えます。

`map`、`flatMap`、`provide`、`mapError`の連鎖は、次を保つ範囲でまとめられます。

- Effectを構築しただけでは実行しない。
- 各user functionをsource順に一度だけ呼ぶ。
- typed failure、defect、cancellationを混同しない。
- cancellation checkpointとfinalizerのLIFO・exactly-onceを保つ。
- environment serviceのscopeを越えてlookupを移動しない。

Monad transformerは、基礎Monadと追加channelが表すcaseを保持する必要があります。transformerを選んだだけで
同じ意味の余分なwrapperを重ねる必要はありませんが、Maybe / Either / Stateなど各layerの分岐やstate伝播まで
zero-costになるとは保証しません。

Signalは一transactionにつき影響するderived nodeを高々一度再計算する5.13の保証を持ちます。compilerは
transactionをまたいで更新をdropまたはmergeしてはなりません。subscriberを持たないderived graphの解放、
Streamのbackpressure、queueのboundednessは性能最適化ではなくresource semanticsです。

通常値のmemory回収方式はbackend固有で、deterministic destructorやobject到達不能時のuser callbackを
言語semanticsにしません。file、socket、subscription、DOM listenerなどのresourceはGCへ委ねず、5.11のscopeと
finalizerで解放します。closure、slice、structural sharingが大きなbacking storageを保持しうるAPIは、その保持条件と
明示copy operationを標準ライブラリ文書へ記載します。memory exhaustionは5.10のdefectです。

## 14.10 HTMLとDOM

Htmlは不変値で参照identityを公開しないため、closedなstatic subtreeのhoist、同じnormalized propの共有、
SSR bufferへの直接出力を許します。event message、closure、Signal snapshotなどrenderごとに変わる値をcaptureする
subtreeを、静的だと推測して共有してはなりません。

DOM runtimeは13.8〜13.10の`DomMount` ownership、transaction中間値の非公開、focus / selection / IME、listenerと
subscriptionのlifetimeを保ちます。`DomContent`のstatic DOMはbindingを持たず、leaf publicationは指定されたtext、
attribute、value、checked、styleのsinkだけを比較・更新し、structural publicationは指定regionのchildrenと入れ子resource
だけを更新します。region外node identity、focus、listenerを更新都合で壊しません。stable `Signal<Html>` publicationごとの
whole-tree reconciliationやkeyed virtual treeを唯一のperformance modelにしません。「最小編集回数」は同値な更新計画が
複数あるため言語保証にしません。

一transactionのstable publicationだけを反映し、`Signal.distinct`が止めた同値publicationはDOM writeを発生させません。
binding callbackが到達しても現在sinkと同値ならwriteを省けます。profile、backend最適化、instrumentationはdependency、
event order、region cleanup範囲を変えてはなりません。`bindRegion`のkeyed direct childrenはregion-local sibling
identityだけを持ちます。reconciliationはdirect childrenを線形にindexし、retained nodeを期待順へ必要な場合だけmove
します。whole-tree minimum edit、global component identity、keyからのhidden state生成へ拡張しません。

Html treeのallocationが実測上支配的になった場合も、component hook、mutable virtual node、暗黙memoizationを
言語へ追加する前に、static hoist、reactive leaf binding、structural region、arena、specialized renderer、incremental
builderをbackend / libraryで検証します。release profileやbenchmark実装から逆に言語semanticsを決めません。

## 14.11 build profile

すべてのprofileは同じ言語semanticsを持ちます。

`seseragi build`と`seseragi run`は`--profile development|release`を受け付けます。
選択順はCLI指定、root manifestの`[build].profile`、既定の`development`です。
選択したprofileは依存moduleを含む一つのcompile graph全体へ適用し、同じgraph内の混在を拒否します。
CLIによるprofile上書きはlockfileを書き換えません。manifest自体を編集した場合は、通常のcontent digest契約に従って明示的に`seseragi lock update`します。targetは従来の`[run].target`で選び、`[build]`へ重複定義しません。
`generated-module.json`とprocess / webの`.seseragi-build.json`は選択した`profile`を記録します。

```toml
[build]
profile = "release"
```


- development profileはdiagnostic、読みやすいgenerated code、source map、instrumentationを優先できる。
- release profileはdead code elimination、newtype erasure、direct call lowering、inlining、specialization、fusion、
  static data hoistを適用できる。

profileによってtyped failure、evaluation order、integer semantics、resource lifetime、foreign ABIを変えては
なりません。debug instrumentationは値identityをuserへ公開せず、無効時のprogram meaningへ影響しません。

公式TypeScript release backendの最低profileは、少なくとも次を満たします。

- type alias、型引数、pureなnewtype wrap / unwrapだけを理由とするruntime objectを生成しない。
- `$`、pipeline、`effect fn`、do notation専用のruntime objectを生成しない。
- pureなdirect self tail recursionをhost loopまたはtrampolineへlowerする。
- `effect fn`のtail edgeはEffect実行継続へ残し、pure TCO loopを適用しない（effect-aware loweringが導入されるまで）。
- Effect / Streamの長い逐次chainをhost stack overflowさせない。
- source mapで最適化後のfailureとdefectを元sourceへ対応づける。

aggressive inlining、全面monomorphization、すべてのcollection fusion、最小DOM patchは最低profileに含めません。

## 14.12 検証とbenchmark

性能設計は次の三層で検証します。

1. semantic differential test: development / releaseで同じvalue、Effect trace、diagnostic originを確認する。
2. shape test: typed IRまたはgenerated module snapshotで、消去対象、tail loop、dictionary、fusion候補を確認する。
3. benchmark: wall time、allocation、throughput、latencyを同一toolchainとhost versionで継続計測する。

shape testは内部IRのnode名やserializationを公開ABIにしません。fixtureはcanonical symbolと、次のsemantic
predicateを指定します。backendは任意のIRでpredicateを証明でき、証明できない場合はshape failureにします。

- `newtype-erased`: 指定symbol内で、newtypeのwrap / unwrapだけを理由とするallocation、tag、brand検査、runtime callが
  release outputに残らない。foreign ABIやvalidationを伴う明示境界は対象外です。
- `surface-sugar-erased`: 指定symbol内で、`$`、pipeline、`effect fn`、`do`そのものを表すruntime objectやdispatchが
  release outputに残らない。desugar後の関数callやEffect instructionは消去対象ではありません。
- `self-tail-loop`: 指定した直接自己再帰関数のすべてのtail edgeが、入力件数に比例してhost call stackを増やさない
  loopまたはtrampolineへlowerされる。非tail edgeがあるsymbolには成立しません。

predicateは「最適化を試みた」というcompiler eventではなく、release outputの性質です。source spellingやpass名を
照合せず、dead code eliminationでsymbol全体が消えた場合も、fixture runnerは検査用rootとしてsymbolを保持してから
判定します。新predicateは意味とfalse positive条件を本節へ追加してからfixture schemaへ加えます。

semantic differential fixtureは同じlockfile、target、service scenario、inputを使い、developmentとreleaseを
それぞれ新しいruntimeで一回ずつ実行します。success / typed failure / defect / cancellationの分類とpayload、stdout、
stderr、exit code、target service operationの名前・引数・return・発生順を比較します。duration、generated address、
host stack frame、profile名など12章で非決定的と定義されたdiagnostic fieldは比較前に除きます。片方だけがtimeout、
resource leak、未消費service operationになる場合も不一致です。二つのprofileを同じruntimeで順番に動かしてglobal
cacheやmodule instanceを共有してはなりません。

benchmarkの絶対値は言語conformanceではありません。baseline、toolchain、warmup、input sizeを固定し、統計的な
退行をrelease quality gateとして扱います。最低benchmark suiteは次を含みます。

- saturated call、partial application、generic trait call、specialized trait call
- Arrayのmap / filter / reduce pipelineとList traversal
- 100,000段以上のEffect bindとself tail recursion
- Signal fan-out transactionとStream backpressure
- JSON encode / decode、SSR、Signal-driven reactive leaf / structural / keyed region / high-frequency leaf update
- BytesとTypeScript foreign境界の意図的copy

`seseragi benchmark` はbenchmark rootの `.ssrg` をcanonical module path順に列挙し、全moduleをcompileしてから
一件も実行せずdiscoveryします。正確に `pub let benchmarks: benchmark.Benchmark` を持つmoduleだけを対象にし、
full nameは `module::suite::case` です。`--filter` / `--exact`、case 0件、cancellation、resource teardownは
test runnerと同じ選択・ownership規則を使います。caseはcanonical discovery orderで実行し、同じprocess内で
caseを並列実行しません。

各caseはwarmup回をreportせず実行した後、calibrationで決めた反復回数を一sampleとしてmanifestのsamples回
測ります。sample値はbody一回あたりのnanosecondsで、monotonic clockの開始・終了とrunner loop overheadを含みます。
既定reportはmedian、median absolute deviation、minimum、maximum、sample count、iterations、input sizeを出します。
失敗したcaseは、失敗の種類と理由を出します。defectの理由には、起きたsourceの`file:line:column`を付けます。
失敗したcaseのConsole / Loggerの内容は、空でなければstderrへ出します。
case間でGCの実行を要求できず、runnerはGC availabilityをmetadataへ記録するだけで意味を補正しません。

`--save-baseline PATH` はschema 1のJSONをatomic replaceで保存します。baselineは少なくともlanguage / compiler / runtime
version、release profile、target adapter identityとversion、OS、architecture、CPU model、logical core count、
timer resolution、manifest benchmark設定、case full name、input size、iterations、全sample値とsummaryを持ちます。
source absolute path、timestamp、hostnameは比較identityへ含めません。同じcase名の重複や非finite値は保存しません。

`--baseline PATH` は同じschemaを読み、toolchain major、release profile、target adapter、OS、architecture、CPU model、
timer resolutionが一致しなければ比較を拒否します。caseの追加はnew、削除はmissingとしてreportし、既定では
regression failureにしません。同名caseのinput sizeが違う場合は比較不能です。current medianがbaseline medianに
`regression_threshold_percent` を加えた値を厳密に超えたcaseをregressionとします。thresholdはCLIでそのrunだけ
上書きできます。少なくとも一件のregression、case failure、invalid / incompatible baselineはexit code 1、
compile / discovery / option errorは2、成功は0です。machine-readable reportはbaselineと同じschema familyを使い、
caseをcanonical discovery orderで並べます。

実装のprocess runnerは`--target node`（`process` / `test-js` aliasも可）を受け取り、現在の実行adapterである
Bunとそのversionをmetadataへ記録します。`[build].profile` にかかわらずreleaseを使用し、lockを暗黙更新しません。
`--warmup`、`--samples`、`--minimum-sample-ms`、`--seed`、`--timeout-ms`、`--cleanup-grace-ms` はそのrunだけの設定です。
`--json` はcaptureをcase内に保持したreportを出力します。timeoutは各bodyと計測phaseの上限であり、cleanupには
別のgrace期間があります。calibration後に短すぎるsampleが出た場合は、それまでのsampleを破棄して反復数を増やします。

portable kernelは `@seseragi/runtime/benchmark-runner` の`runBenchmarks`です。browser hostはmonotonic clock、
AbortSignal、adapter/host metadataを渡し、追加serviceを必要とするbodyにはhost側でserviceを解決します。
CLIの`--target web`でbrowserを暗黙起動しません。process baselineとbrowser baselineは別の比較identityです。
`runtime/ts/fixtures/benchmark-quality/browser.ts` と実Chromium testがreactive leaf、coarse structural region、keyed
insert / move / remove、transaction、distinct skip、pointer-likeな連続attribute updateを別caseとして計測し、host所有の
mountを終了時に解放します。mount準備とunmountはこの更新計測のsampleに含めません。schema 1 binding traceで各caseの
write / equal-skip、mutation種別、node replacement 0の境界、cleanup後active subscription / listener 0を
machine-readableに固定します。
実browser testの合否は不安定な絶対wall timeではなくこの意味的thresholdを使い、wall timeの退行は互換baselineとmanifestの
`regression_threshold_percent`で判定します。
compiler境界の最低suiteは`benchmark-discovery/benchmarks/quality.ssrg`、runtime境界は
`runtime/ts/fixtures/benchmark-quality/portable.ts`です。絶対時間をtestの合否へ使わず、実行結果と計測契約を検証します。

最適化を要求するための`inline`、ownership、borrow、unsafeなどのsource annotationは現時点で追加しません。
profileとbenchmarkで解決できない実測上の問題があり、意味論上の必要性を説明できた場合だけ、独立した言語機能として
検討します。


## 14.13 production artifact manifest

`seseragi build`は両profile・両targetで、公開する出力directoryの直下に
`artifact-manifest.json`を生成します。`.seseragi-build.json`は既存directoryの
置換許可を判定する内部ownership markerであり、product manifestとは別です。
manifest生成に失敗したbuildは既存artifactを置換しません。

schema 1の型は `crates/seseragi-runtime/src/artifact.rs` のSerde modelを正本とします。
JSONのfieldはcamelCaseです。

| field | 契約 |
| --- | --- |
| `schema` | `1`。互換でない変更はschemaを上げる |
| `profile` / `target` | `development` または `release` / `process` または `web` |
| `entryModule` | compiler graphの論理entry module identity |
| `entry` | artifact rootからの実行entry相対path。process developmentは`entry.ts`、first-party releaseは`entry.js`、Webは`assets/app.js` |
| `provenance` | `compilerVersion`、実際にembeddedされたruntime packageの`runtimeVersion`、`buildId` |
| `generatedModules` | compilerが生成したmodule inventory。各要素は`module`、`exports`、`runtimeRequirements`、UTF-8の`typescriptBytes` |
| `files` | manifest自身を除く全公開fileの`path`、`bytes`、小文字hexの`sha256`。ownership marker、asset、mapも含む |
| `sizes` | `generatedTypescriptBytes`、`bundledJavascriptBytes`、`minifiedJavascriptBytes` |
| `sourceMap` | `{ "policy": "emit", "files": [...] }` または `{ "policy": "omit" }` |
| `runtimeRetention` | 解析未実施なら`null`。解析済みなら`module`とsemanticな`reasons`の配列 |

module inventoryはmodule identity順、exports / runtime requirementsは重複のない辞書順、
file inventoryは相対path順です。path区切りは`/`で、host絶対path、時刻、temporary staging
identityをmanifestへ書きません。`artifact-manifest.json`は予約pathであり、public assetとの
衝突はbuild errorです。symlink等の非regular fileをinventoryへ暗黙追従しません。

`buildId`はartifact identityです。`provenance.buildId`を空文字にしたschema modelを
field宣言順のcompact UTF-8 JSONへserializeし、そのSHA-256を小文字hexで記録します。
file digestを含むため出力内容の変更も反映します。同一source / lock / compiler / runtime /
実際のbundler toolchain / target / profile / assetsからのbuildは、source directory・出力先・
staging directoryによらず同じmanifestを生成します。未使用inputを含めたsource cache keyや
署名としての用途は保証しません。bundler versionを跨ぐbyte identityも保証しません。

`generatedModules`は最終bundleのretention解析結果ではありません。bundlerが消したmoduleを
compiler inventoryから推測して取り除かず、後続のsemantic reachability / runtime retention
結果は専用fieldで追加します。既存fieldの意味を変えないoptional fieldはschema 1に追加可能で、
consumerは未知fieldを無視します。runtime reasonはbundler chunk IDや内部pass名ではなく、
意味上の必要性を表す拡張可能な文字列です。未知reasonを除去可能という意味で扱いません。

stage未実施のsizeは`null`で、実施して0 byteだった結果と区別します。現行Web buildの
`bundledJavascriptBytes`は実際の`assets/app.js`の長さで、bundleしないprocess buildでは`null`です。
minifyとruntime retention解析が未実施の場合、その成功をmanifestから主張しません。
source-map policyは現に配布するmapを記述し、`omit`の場合mapを必要とする配布契約はありません。
profileによってobservable semanticsを変えない14.11の契約を引き継ぎます。

## 14.14 application reachability

releaseの`build`は、解決済みcompiler IRのsource-import planを使って、entryの`main`と
entry contractが参照するfailure-display辞書をrootにした固定点到達解析を行います。
publicであるだけの関数・値、未使用import先、未使用private helperはrootになりません。
再exportはprovider/exportのedgeとして追跡し、再帰や循環edgeも各nodeを一度だけ訪問します。
これはmodule import cycleを言語として新たに許可するものではありません。

到達解析はemission前のapplication出力graphだけを変更し、frontend diagnostics・HIR・
LSP visibilityを変更しません。developmentは従来の生成形を保ちます。nominal typeと
そのconstructor群は表現を壊さない単位で保持し、選択辞書のbody・payload辞書・type参照を
追跡します。foreign moduleのload/initializer最適化は対象外で、そのmoduleのsurfaceと
依存edgeを保守的に保持します。外部side-effectをpureと推測しません。

manifestのoptional `reachability`は`roots`、`retained`、`eliminatedModules`、
`eliminatedDeclarations`を記録します。各retained要素は`module`、`declaration`、
`reason`を持ち、順序は論理identity順です。inspection metadataは残った関数を説明するだけで、
到達解析のrootにはしません。generated runtime importも到達codeに合わせて絞りますが、
辞書emitterの暗黙helperとtype-only requirementは保守的に残し、final runtime retentionとは
区別します。

dead declaration追加で、retained codeの生成byte数とretained inventoryは増えません。
eliminated countは実際の解析結果を反映し、emitするsource mapの`sourcesContent`は元sourceを
保存するため、debug mapのbyte数とartifact identityは変わり得ます。これをcode retentionの
増加と混同しません。canonical fixtureは`production-reachability`で、named再export、private
helper、self recursion、unused exported/private declaration、unused imported siblingを検証します。

## 14.15 official runtime retention

`runtime/ts/retention.json`はembedded runtime sourceを漏れなく分類します。
`pure-helper`、`startup-required-initializer`、`provider-resource-bootstrap`、
`entry-owned-behavior`を区別し、未知のembedded sourceを無条件pureにしません。
分類は必要性を説明する契約であり、module全体へ一律`sideEffects: false`を付けません。
純粋なtop-level `Object.freeze`とShow/Debug辞書factoryの呼出しには、使用されない結果を
除去できるannotationを付けます。実際のstartup呼出しやprovider生成を同じ扱いにしません。

`processHashSeed`はapplicationのdynamic importより前に呼び、各生成moduleの
`assertUnicodeVersion`はsource initializerより前に呼びます。これらをmetadataだけのrootに
置き換えません。timezone rulesの登録もinitializerとして扱います。minify/bundle後も
seed設定とentropy失敗がapplication評価より先であることを実行fixtureで検証します。

first-party process releaseはruntimeを含む`entry.js`を生成し、staged runtime/sourceを配布物から
除去します。development processは`entry.ts`とstaged runtimeを保ちます。foreign host/packageの
bundlingはこの段階の対象外で、そうしたprocess buildは従来のstaged出力を保持します。
Webは既存の`assets/app.js`を使います。bundleを実施した場合、manifestは実際のbundler output
input evidenceで保持されたruntime sourceだけを列挙し、分類と`referenced-by-bundled-code`の理由を
記録します。読み込んだだけのinput一覧を保持結果に流用しません。未知runtime sourceはbuild errorです。

`provenance.bundlerVersion`はbundleを実施したtool version、未実施なら`null`です。
process bundleの実行entryはmanifestから読み、内部ownership markerも同じentryを指します。
compiler生成形・型の検査は配布bundleとは独立したcompiler-stage artifactへ適用します。

## 14.16 production bundle layout

Web/processは同じbundler invocation境界を使い、compilerが選択したsource graphとofficial
runtimeからapplication entryを生成します。first-party process releaseのentryは`entry.js`、
Webは`assets/app.js`で、現在の意味論に不要な任意chunk分割は追加しません。Web documentとpublic
assetは既存のpathを保ち、`runtime-notices.txt`は予約済みの配布fileとしてnoticeを保持します。

manifestのoptional `bundles`は、各出力の`path`、entryかどうかの`entry`、実際にそのbundleへ
codeを寄与した論理Seseragi `modules`を記録します。size/digestは同じpathの`files` entryと
対応づけます。compiler inventory、最終bundleへの寄与、runtime retentionを区別し、bundler
固有のchunk IDやinternal absolute pathをpublic identityにしません。bundlerのraw metafileは
staging内だけで消費して削除し、productへ公開しません。source-only/type-only moduleが最終
bundleで0 byteとなっても、これをcompiler reachabilityの失敗とは扱いません。

## 14.17 minification and source-map policy

releaseのfirst-party bundleはminifyを適用します。`bundledJavascriptBytes`は同じcompiler出力から
測定したminify前の長さ、`minifiedJavascriptBytes`は最終fileの長さです。developmentはminifyせず、
後者は`null`です。minify有無だけを変えた同一compiled programの実行とstartup順序を検証します。

`seseragi build --source-map emit|omit`でmap配布を明示できます。既定はdevelopmentがemit、
releaseがomitです。emitは外部`.js.map`とsourceMappingURLを生成し、bundle/minifierのJS→TS mapを
compilerのTS→Seseragi mapと合成します。sourceRootは空、application sourceは`seseragi://`の
論理identity、runtime/glueはそれぞれ`seseragi-runtime://` / `seseragi-generated://`で表します。
source contentはUTF-8を保持します。compiler mapがない生成glue位置を架空のSeseragi位置へ
割り当てず、mappingの粒度はcompilerの既存source-span契約に従います。

omitではcompiler/bundler mapとsourceMappingURLを配布しません。sourceから選択したruntime
診断境界はmap配布設定と独立して保持します。foreign process stagingのminifyは本契約の対象外です。


### 14.18 Production artifact regression gate

`bun run check:production` builds six first-party representative applications in
release/omit mode. It checks semantic shape independently from tolerant byte
budgets in `examples/spec/fixtures/production/budgets.json`: required startup
initializers, forbidden runtime modules, dead declarations/exports, bundle/module
provenance, source-map absence, complete file inventory and SHA-256 digests.
A repeated build in another output directory must reproduce the build identity.
The CLI regression adds an unused module and an unused math-backed export and
requires identical emitted files, sizes, and runtime retention. Mutation tests
prove missing initializers and shape violations fail the gate.

Budgets are upper limits, not exact-size snapshots; deterministic comparisons
apply within the same compiler/runtime/bundler environment. Current Web bundles
retain the shared browser provider dispatcher and its adapters, including the
timezone database. These are reachable bootstrap dependencies, not external npm
application dependencies. Their cost must remain visible until a separate
provider-specialization change proves safe removal. The gate does not substitute
for #342 compiler-stage semantic shape tests, which remain required.

The full and release source gates execute this lane. Reports under
`target/production-artifacts/report.json` include actual sizes, retained source
modules and runtime modules with reasons; generated outputs are not committed.
