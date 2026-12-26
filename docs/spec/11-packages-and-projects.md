# 11. packageとproject layout

## 11.1 manifest

Seseragi packageのrootには `seseragi.toml` を一つ置きます。別名、`package.json` からの推測、
親directoryにある複数manifestのmergeは行いません。

最小のlibrary packageは次の形です。

```toml
[package]
name = "acme/validation"
version = "1.2.0"
language = ">=0.1.0 <0.2.0"

[exports]
"." = "lib"
"email" = "email"
```

実行可能packageは `run` を加えます。

```toml
[run]
entry = "main"
target = "process"
signal_mode = "cancel"
shutdown_grace_ms = 10000
hash_seed = "entropy"
random_seed = "entropy"
```

test commandの既定値はoptionalな`test` tableへ置きます。

```toml
[test]
target = "node"
jobs = 1
timeout_ms = 30000
cleanup_grace_ms = 5000
seed = 0

[benchmark]
target = "node"
warmup = 10
samples = 50
minimum_sample_ms = 100
regression_threshold_percent = 5.0
```

test targetはCLI指定、`test.target`、`run.target`の順に選び、すべてなければtest開始前にtarget selection errorです。
jobsとtimeout_msは正の整数、cleanup_grace_msは0以上の整数、seedはsigned 64-bit integerです。省略時は
jobs 1、timeout_ms 30000、cleanup_grace_ms 5000、seed 0です。
CLIの対応optionはmanifest値をそのrunだけ上書きし、manifestやlockfileを書き換えません。

benchmarkのwarmupは0以上、samplesは3以上、minimum_sample_msは正の整数、
regression_threshold_percentは0以上のfinite Floatです。省略時は順に10、50、100、5.0です。benchmark runnerは
各sampleがminimum_sample_ms以上になる反復回数をcalibrateし、同じcaseの全sampleでその回数を使います。
target selectionはCLI指定、`benchmark.target`、`run.target`の順で、すべてなければ開始前にerrorです。

`signal_mode` は `cancel` または `forward` で、省略時は `cancel` です。`cancel` はtermination signalを
root Effectのcancellationへ変換し、`forward` は `std/process.signals` へ渡します。
`shutdown_grace_ms` は0以上の整数で、省略時は10000です。cancel modeでだけ指定でき、0はcancellationを
要求した直後にforced terminationへ移る設定です。

grace periodはhostのmonotonic clockで測り、application environmentのClock serviceを要求・参照しません。
test hostはsignal入力とmonotonic timeを決定的に制御できなければなりません。

`hash_seed` は `"entropy"` またはsigned 64-bit integerで、省略時は `"entropy"` です。entropy modeは
hostのsecure entropyを要求します。integerは同じHash implementationで内部bucket配置を再現するための
test・benchmark用設定で、`release` profileの`build`で使うと警告（`SES-K0105`）の対象です。seedはMap / Setの反復順や
serialized dataを変えないため、通常testは固定seedへ依存してはなりません。

signalを持たないtargetで `forward` を選ぶこと、またはsignal / graceful shutdown capabilityを持たない
targetへこれらのkeyを明示することはmanifest errorです。target adapterは対応可否をbuild時に公開し、
runtimeで黙って無視しません。

`random_seed`は`"entropy"`またはsigned 64-bit integerで、省略時は`"entropy"`です。standard Random serviceを
main environmentへ提供するときのseedで、Map / Setのhash_seedとは別です。entropy modeを選んだtargetにsecure
entropyがなければapplication code開始前にtarget errorです。固定integerはsimulationの再現やdevelopment用で、
security用途へ昇格しません。Entropy service自身の出力を固定する設定はありません。

manifestはUTF-8のTOML 1.0です。未知のcore key、同じkeyの重複、型の違う値はerrorにします。
tool固有設定だけは `[tool.<tool-name>]` 以下に置けます。compilerは未知のtool tableを保持して
構いませんが、言語semanticsへ影響させません。

core top-level tableは `package`、`layout`、`exports`、`dependencies`、`foreign`、`provider`、
`providers`、`run`、`web`、`test`、`benchmark`、`tool`です。`provider`はprovider packageのartifact一覧、
`providers`はexecutable rootのexplicit selectionを表し、詳細は15章に従います。`package.name`、
`package.version`、`package.language` は必須で、それ以外は省略できます。

## 11.2 package identityとversion

`package.name` はASCII lowercaseのsegmentを `/` でつないだ名前です。各segmentは
`[a-z][a-z0-9-]*` に一致し、空segment、`.`、`..`、先頭・末尾の `-` を許しません。
先頭segmentの `std`、`self`、`gen` は予約済みで、package名とdependency keyに使えません。

`package.version` はSemVer 2.0.0のversion、`package.language` はこの言語versionに対する
SemVer rangeです。compilerのlanguage versionがrangeを満たさなければ、sourceを型検査する前に
errorにします。

rangeはexact version、`>`、`>=`、`<`、`<=`、`^`、`~` comparatorを持ち、空白はintersection、
`||` はunionです。wildcardとhyphen rangeは使いません。caretとtildeの上限は次で固定します。

```text
^1.2.3   = >=1.2.3 <2.0.0
^0.2.3   = >=0.2.3 <0.3.0
^0.0.3   = >=0.0.3 <0.0.4
~1.2.3   = >=1.2.3 <1.3.0
```

prerelease versionは、同じmajor/minor/patchのprereleaseをrange内で明示した場合だけ候補にします。

dependency graph内のpackage identityは次の組です。

```text
(package name, exact version, source identity)
```

source identityはregistry artifactのcontent digest、またはpath dependencyのcanonical pathです。
同名同versionでもsource identityが違うpackageを一つのgraphへ混在させた場合はdependency
confusion errorとし、自動で片方を選びません。

## 11.3 標準layout

layoutを省略した場合は次を使います。

```toml
[layout]
source = "src"
tests = "tests"
benchmarks = "benchmarks"
generated = ".seseragi/generated"
```

```text
seseragi.toml
seseragi.lock
src/
tests/
benchmarks/
.seseragi/generated/
```

各pathはpackage rootからの相対directoryです。absolute path、`..`、symlinkによるpackage root外への
escapeを禁止します。4 rootは互いに重複できません。

- source root: publish・build対象の通常module。
- test root: test commandだけがrootとして読み込むmodule。package exportにはできない。
- benchmark root: benchmark commandだけがrootとして読み込むmodule。package exportにはできない。
- generated root: toolが再生成するforeign binding。手編集を前提にしない。

source moduleのidentityは `package identity::path`、generated moduleは
`package identity::@generated/path`、test moduleは `package identity::@test/path`、benchmark moduleは
`package identity::@benchmark/path` です。
rootが違う同名fileを同一moduleとして扱いません。

relative importは現在moduleと同じroot内だけを移動でき、別rootへ `..` で横断できません。

## 11.4 module path

manifest内のmodule pathはrootからの相対pathを `/` 区切り・拡張子なしで書きます。

```text
main
http/client
bindings/date
```

空path、先頭 `/`、`.` / `..` segment、空segment、backslash、`.ssrg` suffixをmanifestでは
許しません。filesystemでは対応する `<path>.ssrg` 一件だけを解決し、directory indexや
拡張子候補を探索しません。

module pathはUnicode NFCへ正規化した形をidentityに使います。NFC正規化後に同じになる二つのfileを
同じrootへ置くことは禁止します。

case-insensitive filesystemでもmodule pathのcaseはsource spellingと一致しなければなりません。
caseだけ違う二つのmoduleを同じpackageへ置くことは禁止します。

## 11.5 export map

`exports` は公開specifier subpathからsource module pathへのmapです。

```toml
[exports]
"." = "lib"
"client" = "http/client"
"model/user" = "model/user"
```

package名が `acme/http` なら、上のmoduleはそれぞれ次でimportします。

```seseragi
import { request } from "acme/http"
import { Client } from "acme/http/client"
import { User } from "acme/http/model/user"
```

公開キー `.` はパッケージのルートを表します。それ以外の公開キーと import 時の公開名は、
モジュールパスと同じ規則で NFC に正規化して照合します。正規化後に同じになる公開キーを
複数宣言すると、公開先が同じでもマニフェストのエラー（`SES-K0101`）になります。

export targetは
source root内のmoduleだけに限ります。directory、test module、generated bindingを直接export
できません。generated bindingを公開APIに使う場合は、source rootに手書きadapterを置きます。
targetのmoduleがない場合や、fileとcaseが違う場合はmanifest errorです。

export mapにないpackage内部pathは、fileが存在しても外部packageからimportできません。
同じtargetを複数keyで公開することはできますが、module identityは一つです。

既存export keyの削除、別moduleへのremap、公開interfaceの非互換変更はpackageのbreaking change
です。新しいexport keyの追加は、それだけではbreaking changeではありません。

## 11.6 dependency

dependency keyはsource codeで使うbare import rootです。短縮形ではpackage名とimport rootが
同じです。

```toml
[dependencies]
"acme/http" = "^2.1.0"
"acme/json" = "~1.4.2"
```

別名または同じpackageの別versionを直接使う場合はlong formにします。

```toml
[dependencies]
"http" = { package = "acme/http", version = "^2.1.0" }
"http-v1" = { package = "acme/http", version = "^1.9.0" }
```

この場合は `http/client` と `http-v1/client` が別のpackage identityへ解決されます。resolverは
specifierのsegment prefixと一致する宣言済みdependency keyのうち最長のものをimport rootとし、
残りをexport subpathとして扱います。dependency keyを現在package名と同じにすることはできません。
宣言していないtransitive dependencyへ直接importできません。

開発中のlocal packageにはpath formを使えます。

```toml
[dependencies]
"http-local" = { package = "acme/http", path = "../http" }
```

pathは現在package rootを基準にcanonicalizeし、対象 `seseragi.toml` のpackage名と一致しなければ
なりません。対象versionと言語rangeも通常dependencyと同じように検査します。publishされる
manifestにpath dependencyを残すことはできません。

dependency versionはSemVer rangeです。range解決結果はlockfileのexact identityと一致しなければ
なりません。registry dependencyとpath dependencyは、解決後のidentity、公開interface、module
semanticsに同じ規則を使います。git URLやbranchをcore manifestのdependency sourceには使いません。

## 11.7 package内importとtest

package内から自身のpackage名とexport mapを使う公開self importを許可します。これは現在build中の
package identityへ解決し、dependency entryを要求しません。

package-privateなsource moduleは `self/` specifierで参照します。

```seseragi
import { parseHeader } from "self/internal/parser"
```

これはsource rootの `internal/parser.ssrg` へ解決します。source moduleとtest moduleだけが使え、
package外からは参照できません。export mapを通らないため、`self/` importによって名前が公開APIに
なることもありません。

test moduleはpackage名による公開self importと、`self/` によるprivate source importの両方を
使えます。test root間はrelative importできますが、通常sourceからtest rootをimportすることは
禁止します。

testからdependency、standard library、generated bindingをimportする規則は通常sourceと同じです。

test commandはtest rootの`.ssrg`をcanonical module path順に再帰列挙し、全moduleをcompileしてから一件も
実行せずdiscoveryします。`pub let tests: test.Test`を持つmoduleだけがtest treeを
公開し、持たないmoduleはhelperです。別名export、複数export、型が違うtestsはtestとして推測しません。

caseのfull nameは`module::suite::case`で、nested suiteはsegmentを`::`で追加します。nameとskip reasonは
空String、先頭・末尾のUnicode whitespace、`::`、C0 / DEL controlを含められません。同じfull nameが二件
あればdiscovery errorです。module順と各Test treeのsource順を合わせた順序がcanonical discovery orderです。

## 11.8 generated binding

generated rootのmoduleは `gen/` で始まるspecifierからだけ参照します。

```seseragi
import * as rawDate from "gen/date-fns"
```

これはgenerated rootの `date-fns.ssrg` へ正確に解決します。`gen` はmanifest dependency名に
使えない予約import rootです。sourceとtestはgenerated moduleをimportできます。generated moduleは
同じgenerated root内のrelative import、standard library、manifest dependencyをimportできますが、
`self/` とpackage名によるself importは使えません。生成層から手書きadapterへの逆dependencyを
防ぐためです。

`.d.ts` converterは出力module path、入力digest、設定digest、generator identityとversionをmetadataへ
記録します。同じgenerator、入力、設定の生成結果はbyte単位で決定的でなければなりません。
staleまたは欠落した生成物はbuild errorとし、build中にnetwork取得や暗黙再生成を行いません。
再生成は明示commandです。

## 11.9 foreign host input

TypeScript / JavaScript foreign moduleを使うpackageは、host resolverの入力をmanifestへ明記します。

```toml
[foreign.typescript]
resolver = "node"
manifest = "package.json"
lockfile = "bun.lock"
bindings = "seseragi.bindings.toml"
```

`manifest`、`lockfile`、省略可能な `bindings` はpackage root内のfileでなければなりません。`resolver` はtarget toolchainが
認識するhost resolver IDです。compilerはSeseragi dependencyとforeign host dependencyを混同せず、
foreign blockのbare specifierだけをこのresolverへ渡します。

host lockfileがない、manifestと不一致、同じspecifierが複数の実体へ解決される場合はbuild errorです。

`foreign` blockが裸のspecifierで使うhost packageについて、`bun.lock`と`package-lock.json`は中身も調べます。
次のどれかならbuild errorです。

- lockfileの構文が壊れている。
- host manifestの依存とlockfileの、どちらか一方にでも載っていない。
- lockfileに写された要求が、host manifestの要求と違う。
- lockfileの名前と版が、インストールされたpackageと違う。directoryやgitのように版が決まらない依存では比べない。

版が要求の範囲に入るかは、host package managerに任せます。ほかの形式のlockfileは、有無だけを調べます。

foreign moduleのexact identityとdeclaration digestも `seseragi.lock` へ記録します。これにより
`.d.ts` binding生成時とbuild時が同じhost moduleを参照していることを検証できます。

native ターゲットで `foreign` block のメンバーを使う package は、ブリッジ（7.16）を宣言します。

```toml
[foreign.native]
crate = "native"

[foreign.native.modules]
"./host.mjs" = "host"
```

- `crate` は、ブリッジの Rust クレートのディレクトリです。package root 内になければなりません。
- `modules` は、`foreign` block の specifier（書いたとおり）から、そのブリッジを返すクレートの公開関数への
  対応です。関数名は ASCII の Rust の識別子で、`fn` などの Rust のキーワードは使えません。
- クレートのファイルは package の content digest（11.11）に含まれます。Cargo の出力である `target/` は
  含みません。

runtime load cacheのkeyもこのexact identityです。specifierのaliasやre-export pathは別moduleを作りません。
generated binding metadataに記録したmodule evaluation modeと現在のconverter設定が違う場合はstale bindingとして
buildを拒否します。pure-load / task-loadの意味と同一identityを複数blockから参照する規則は7.2に従います。

## 11.10 executable entry

`run.entry` はsource root内のmodule pathです。`run.target`はexecutable projectの既定logical targetです。
現在のproduct commandは`process`、`web`、`wasm`を受理します。`wasm`はprogram WASMのlibraryを作るtargetで、
下の「program WASM library」に従います。conformance toolが専用logical targetを持つことはできますが、
Bun / Node / browser runtimeやprovider packageのidentityをここへ置きません。
entry moduleは6.11の公開 `main` を一つ持たなければなりません。

target IDとforeign resolver IDは `[a-z][a-z0-9-]*` に一致しなければなりません。

libraryとexecutableを兼ねるpackageは `exports` と `run` の両方を持てます。`run` を省略したpackageを
実行しようとするとerrorです。target固有optionは `[tool.<target>]` に置き、Seseragiの型やEffect
semanticsを変更できません。

`run`、`build`、`dev`、VS Code commandはproject layerの同じtarget resolverを使います。選択順は次です。

1. invocationの`--target`等の一時override
2. `run.target`のproject既定値
3. commandが複数targetを実装済みなら、compiled `main`のrequired capabilityから候補が一つに絞れる場合はそのtarget
4. command既定値（`run` / `build`は`process`、初期`dev`は`web`）

CLI overrideはそのinvocationだけに適用し、manifest、lockfile、sourceを書き換えません。`[build]`や`[dev]`をtarget既定値の
複製場所として追加しません。build markerはresolverが選んだlogical targetを記録し、provider selection metadataはそこから
toolchainが写像したadapter targetを記録します。将来command固有設定が必要になってもtarget selectionはこのresolverへ戻します。

required capabilityによるnarrowingは複数targetを実装済みのcommand（初期versionでは`build`）だけで行い、candidate targetから
明らかに不可能なtargetを除くだけでproviderを選びません。単一target commandはそのtargetを選んで共通target diagnosticを返します。
複数targetが成立する場合はcommand既定値が候補内ならそれを選び、既定値が候補外ならambiguity errorです。候補が0件なら
target selection errorです。明示targetは推論で置き換えず、非互換なら#207のrequired / selected / missing / compatible payloadを
持つ事前diagnosticを返します。logical target選択後にだけ15章のprovider resolverが具体adapter/provider artifactを選びます。

初期`run`は`process`だけ、初期`dev`は`web`と`wasm`だけを実行可能とします。未対応のcommand / target組み合わせは実行前に拒否し、
別targetへfallbackしません。`build`は両方を受理します。`web` buildはstatic browser application、`process` buildはCLIまたは
HTTP serverを含むprocess applicationであり、HTTP service要求だけからstatic Web appへ分類しません。

runnerは6.11のentry point規則に従い、entry moduleの公開 `main` を読み込み、匿名Unit値 `()` を
一度渡してEffect valueを得ます。Effect valueはtarget adapterが用意したroot resource scopeで実行し、
`main` のclosed environment requirementに必要なserviceだけを照合して供給します。actual host
environmentは追加serviceを持てますが、required fieldを欠く場合や型が合わない場合はrun前のhost
configuration errorです。

CLIの`run`と`build`は上記resolverの選択targetを使います。runnerはentry生成や一時directory作成より前に、
closed environment requirementを中央target registryと照合します。`process` targetがProvider選択なしで
直接提供するbaseline capabilityは`console`と`stdin`です。Clock、HTTP、filesystem等のProvider-backed
serviceは15章のresolution結果を同じenvironmentへ追加し、target builtin一覧へ重複登録しません。
`dom`等を要求するprogramは未提供serviceへ`undefined`を注入せず、required
capability、選択target、そのtargetのcapability、欠けたcapability、互換target contractをstderrへ出して
exit code 2で終了します。compile / manifest / target configuration errorは2、未処理typed failureは1、
実行開始後のgenuine runtime defectは70であり、target mismatchをruntime defectへ分類しません。

generated TypeScript moduleの公開 `main` はEffect valueを返すだけで、Promise化、throw化、process
exit、Consoleへの直接writeを行いません。stdout / stderr、exit code、typed failure表示、defect、
cancellation、signal処理はrunnerとtarget adapterの責務であり、10.14と6.11の規則に従います。

conformance runnerはsource path、absolute build path、host module cache pathを比較identityに含めません。
entry、runtime ABI major、required runtime feature、host service trace、stdout / stderr、exit分類を比較します。

### program WASM library

`run.target = "wasm"`のpackageは、`main`を実行するappではなく、`run.entry`の公開関数を
program WASMとして配るlibraryです。公開する関数は`run.exports`で選びます。書き方と型検査は
`[web.programs.<name>]`の`exports`と同じです（11.13）。

```toml
[run]
entry = "calculation"
target = "wasm"
exports = ["label", "validate", "sameText=same<String>"]
```

- `seseragi build`は、`--out-dir`（既定は`dist`）へ`program.wasm`、loaderの`program.mjs`、型宣言の
  `program.d.mts`、生成Rustと`program-wasm.json`を出します。profileは`--profile`、manifestの既定値の順に選び、
  値の形を同じprofileのTS targetに揃えます。
  `--source-map`は受け付けません。
- 出力先は、空か、前回の変更されていない出力だけを持つdirectoryでなければなりません。ほかのfileがあれば
  置き換えずにerrorにします。失敗したbuildは前の完成した出力を保持します。
- `seseragi dev`はdev serverを持たず、sourceとmanifestの変更を監視して`.seseragi/dev-wasm`へ作り直します。
  Web devの出力`.seseragi/dev`とは別のdirectoryなので、互いに置き換えません。
  `--host`、`--port`、`--open`は受け付けません。
- `seseragi run`は実行する`main`がないので、targetの選択時に拒否します。
- `run.target = "wasm"`では、`run.exports`が必須です。processの設定である`signal_mode`、
  `shutdown_grace_ms`、`hash_seed`、`random_seed`は書けません。instanceのMap／Setのhash seedは、
  loaderがhostの乱数から選びます。
- 別のtargetのpackageでも、`run.exports`を書いておけば`--target wasm`で同じlibraryを作れます。
  program WASMで扱えない関数が一覧にあれば、除外せずに診断を出して止めます。
- 同じinputからは同じbytesの`program.wasm`を作ります。

`--target wasm`と`run.target = "wasm"`だけがこのtargetを選びます。`main`のcapabilityから推論はしません。
複数のprogramをUIと一緒に配るWeb packageは、引き続き`[web.programs.<name>]`を使います。

### Web documentとpublic assets

entry packageはoptionalな `[web]` でdocument templateとstatic asset directoryを指定できます。

```toml
[web]
index = "web/index.html"
public = "public"
```

両fieldは独立に省略でき、省略時は既存のdefault documentを生成し、public fileをcopyしません。
暗黙の `public/index.html` overrideやpostbuild commandはありません。指定pathはpackage root相対で、
absolute path、`.`/`..`、空segment、backslashを許しません。`.git`、`.seseragi`、`node_modules`、
`dist` 以下を入力に指定できません。設定済みのfile/directoryがなければerrorです。

custom indexはUTF-8 HTMLで、`<head>`内に `<!-- seseragi:head -->`、`<body>`内に
`<!-- seseragi:entry -->` をそれぞれちょうど一つ置きます。builderが前者をgenerated CSSへのlink、
後者をgenerated module scriptへ置換します。applicationは生成pathを手書きせず、通常のmount先
`<div id="app"></div>` を用意します。title/meta/favicon等と他のdocument内容はそのまま保持します。
placeholder不足/重複はbuild errorです。HTML全般の意味検証はbrowserの責務です。

public directory内のregular fileを相対pathのUTF-8 byte順にWeb artifactへcopyします。空directoryは
出力契約に含みません。symlink（package内を指すものも含む）・特殊file・非UTF-8/NFC pathを拒否し、
ソースファイルと同じく、Unicode の小文字に変換してパスの衝突を検出します。

公開ディレクトリの直下では、次の名前をファイルにもディレクトリにも使えません。
大文字と小文字の違いは区別しません。

- `index.html`、`assets`
- `.seseragi-build.json`、`artifact-manifest.json`、`runtime-notices.txt`
- 開発サーバー用の `__seseragi_dev`

たとえば `public = "public"` の場合、`public/RUNTIME-NOTICES.txt` はエラーになります。
`public/docs/runtime-notices.txt` は使えます。

copyによる上書きやsource tree外のfile取り込みは行いません。失敗時は前回の成功buildを保持します。

この入力はpackage content digestに含みます。通常のbuildでは変更後に明示的なlock updateが必要です。
devは既存のeditable workspace契約に従い、HTML/public fileの追加・変更・削除も監視して同じWeb buildを
再実行します。devだけのcopy ruleは持たず、live reload script以外のdocument/assetsはproductionと同一です。
設定pathの変更はmanifest変更としてlock updateを要求します。path dependencyのWeb inputsをroot appへ
自動mergeしません。Playground virtual source compilationはfilesystem assetsの配信を所有しません。

## 11.11 lockfile

package managerはpackage rootへ `seseragi.lock` を生成します。lockfileは少なくとも、全packageの
exact identity、content digest、dependency edge、language version、標準ライブラリversion、runtimeが使う
IANA timezone databaseのexact release IDを固定します。

lockfileはUTF-8 / LFのTOML 1.0で、schema 1の形は次です。

```toml
schema = 1
language = "0.1.0"
standard_library = "0.1.0"
unicode = "16.0.0"
timezone_database = "2025b"
root = "acme/app@1.0.0#workspace:."

[[packages]]
id = "acme/app@1.0.0#workspace:."
name = "acme/app"
version = "1.0.0"
source_kind = "workspace"
source = "."
manifest_digest = "sha256:0123456789abcdef..."
content_digest = "sha256:0123456789abcdef..."
dependencies = [
  { import = "http", package = "acme/http@2.1.4#registry:default" },
]

[[packages]]
id = "acme/http@2.1.4#registry:default"
name = "acme/http"
version = "2.1.4"
source_kind = "registry"
source = "default"
manifest_digest = "sha256:..."
content_digest = "sha256:..."
dependencies = []
```

`source_kind` は `workspace | path | registry` のclosed enumです。workspace sourceはrootだけでsource `.`、
path sourceはrootから対象packageへの `/` 区切りrelative path、registry sourceはresolver設定が選んだstableな
registry IDです。absolute path、hostname、取得cache pathをlockfileへ書きません。pathは使用時にcanonicalizeし、
package root外も許しますが、同じrelative spellingとcontentからmachine非依存なidentityを作ります。

idは `<name>@<version>#<source_kind>:<source>` です。nameとversionは対象manifestと一致しなければならず、
rootはpackages内のworkspace entry一件を参照します。dependenciesのimportはroot manifestで宣言したdependency key、
packageはpackages内のidです。同じimport、id、package identityの重複はlockfile errorです。packagesはidのUTF-8 byte順、
dependenciesはimport順、TOML keyは上の順で生成します。

manifest_digestは対象 `seseragi.toml` のraw bytes、content_digestはmanifest、通常source、公開generated interface、
converter metadata、明示設定したWeb document/public file、Rustのprovider crateとvendorしたcrate（15.61）をpath順にlength-prefixしてSHA-256したlowercase hexです。lockfile自身、test / benchmark root、build
artifact、absolute path、mtimeはcontent digestへ含めません。foreign moduleはpackage entryのcontent digestにbinding
metadataとdeclaration digestを含め、host lockfile全体のraw pathを含めません。digest prefixは必ず `sha256:` です。

writerは上記canonical順と末尾newline一つで生成し、readerはTOML上のkey順を要求しません。未知keyは同じschema major
では無視しますが、未知schema major、必須key欠落、型違い、非canonical ID / digest、参照先のないedgeを拒否します。
manifest、source/Web content、converter metadata、toolchain version databaseのいずれかがlockと違えば `SES-K0102` で、
通常build中に書き換えません。

Provider選択は別lockfileへ分離せず、package entryの後ろに`[[providers]]`として固定します。
entryはservice / Contract、provider identity、runtime packageのexact version / source / digest、artifact digest、
backend ABI / target / entry、runtime feature、host packageのexact identityを持ちます。Provider選択順と意味は
15章に従い、packageと同様にmachine固有absolute path、cache path、hostnameを書きません。
Provider requirement、target、catalog artifact、host packageのいずれかが変わればlockfileはstaleです。

application buildとtestはlockfileを必須とし、manifestと不一致ならerrorにします。library publish時の
依存契約はmanifestのrangeですが、library自身のtestにもlockfileを使います。lockfile更新は明示commandで
行い、通常buildが勝手にversionを選び直しません。canonical CLI commandは
`seseragi lock update [package-path]`です。development runnerは同じexact graphとProvider選択を保持したまま
通常source contentの変更だけを許可し、manifest / dependency / Provider要件の変更はstaleとします。

## 11.12 workspace discovery

compiler、formatter、language server、playground toolは、対象fileから親directoryへ探索して最初の
`seseragi.toml` をpackage rootとします。そこで探索を止め、さらに外側のmanifestをmergeしません。

一つのeditor workspaceに複数package rootがある場合は、それぞれ独立したresolver graphを持ちます。
fileがどのrootにも属さない場合はstandalone syntax modeとしてparseとformatだけを行い、package import、
generated binding、型検査は未解決診断にします。

## 11.13 logical project inputとloader adapter

filesystem packageとbrowser virtual workspaceは別のproject semanticsではありません。どちらもmanifest、package
identity、source root内のmodule path、entry、module graph、source contentからなる同じlogical project inputへ
投影します。filesystem adapterはcanonical package rootと`seseragi.toml`、`src/`を読み、virtual adapterは同じ
manifest bytesとsource-root相対path/contentをmemoryから読みます。absolute filesystem pathはdiagnostic locationには
使えてもlogical package/module identityへ含めません。

virtual adapterもmanifest parser、module path canonicalization、relative/`self/`/`std/` import resolution、graph
validationを`seseragi-project`の正本から利用します。Playground metadataやsample catalogがpackage name、entry、target、
source treeを代用してはなりません。virtual workspace上の未保存sourceはadapterが渡す最新contentとして扱い、同じ
module identityを保ちます。

manifestを持たないsingle-file scratch workspaceは互換fallbackとしてtool-owned ephemeral manifestへ投影できます。
このfallbackはpackage dependency/importを推測せず、通常manifest packageと同じcompiler/linker pipelineを通します。

### pure program WASM assets

root Web packageは、optionalな`[web.programs.<name>]`でpure計算moduleと公開関数を選べます。
`module`はsource root内のcanonical module path、`exports`は空でない公開の選択の一覧です。
program名は小文字英字から始まる48字以内の英小文字・数字・`-`で、Windowsの予約device名は使えません。

`exports`の各要素は、次のどれかです。hostが見る名前は重複できません。
関数名と名前は、sourceの識別子と同じ規則で書きます（日本語の名前や末尾の`'`も使えます）。

| 書き方 | 公開するもの | hostが見る名前 |
| --- | --- | --- |
| `label` | 公開関数`label` | `label` |
| `label<Int>` | generic関数`label`を型引数`Int`で | `label` |
| `labelColor=label<Color>` | generic関数`label`を型引数`Color`で | `labelColor` |

型引数は、選んだmoduleのsourceと同じ書き方で、そのmoduleのimportの範囲で解決します。
型引数を付けた選択は、そのmoduleの末尾に`let <隠し名> = label<Int>`を足したのと同じ型検査を受けます。
隠し名には、そのmoduleのsourceに現れない名前が選ばれるので、moduleの定義やimportとは重なりません。
trait制約のinstanceは、sourceの呼出しと同じ規則で選ばれ、選べない場合はその行の診断になります。
同じ関数を複数の型引数で公開するときは、`名前=関数<型>`で別の名前を付けます。

```toml
[web.programs.calculation]
module = "calculation"
exports = ["label", "validate", "sameText=same<String>"]
```

`seseragi build --target web`は、共有loaderによる選択moduleのimport closureを先に検査し、
program WASM・typed loader・型宣言を生成します。UIのrun entry、package visibilityと
各moduleの初期化順は変えません。pure ABIの未対応bodyを未使用として削除してはなりません。
dependency packageのprogram設定は自動生成対象になりません。

UIのforeign TS bridgeは、生成された`@seseragi/programs/<name>`からloaderと型、
`programWasmPath`をimportできます。相対URLはdocumentのbaseから解決します。
生成virtual packageを通常のhost依存で上書きすることはできません。
同じcanonical ownerの明示設定と、生成済みのmodule／loaderのidentityに基づいてimportを検査します。

Web artifactは`programs/<name>/`を含み、`artifact-manifest.json`の`programs`へmodule・ABI・
loader／宣言／WASM／receiptの相対pathを、`files`へその実fileのbytesとSHAを記録します。
計算のbuild、UIのbundleとmanifestがすべて完了してから一括公開します。失敗時は前の完成artifactを保持します。

対応する境界は閉じたpure値codecと返却callbackです。Effect／Ref／host入力callback・trait制約のあるgeneric公開schemeは
含めません。trait制約のない型パラメータの値は、ホストの値をそのまま預かって返します。WASM source mapと一般Effect ABIは未対応です。

`seseragi dev`も同じproducerとUI compile／一括公開を使い、計算module・外側のpath dependency・
UI sourceの変更を監視します。development lockの既存のsource編集許可を使い、依存・provider・
host入力のlockを迂回しません。失敗した更新は、そのsessionの最後に完成したsiteとreload versionを保持します。

生成UIのloaderが作ったpure instanceは、手動disposeに加えてbrowser applicationの終了処理で閉じます。
watchの更新はfull-page reloadであり、TS UIのcancelとfinalizer・DOM・providerの終了を待ち、
残るinstanceと開始済みのloadを回収してからnavigateします。UI finalizerが旧callbackを使える順序を保ちます。
閉じたinstanceの保存callbackは拒否し、trap済みinstanceはretireとして扱います。
WASM内の一般Effectのunwind／cancel時のfinalizer保証を、このpure programのlifetimeへ含めません。
通常のtab終了でbrowserが非同期終了処理を待つ保証はなく、watch reloadと同じ完了保証はありません。

計算moduleの`program.wasm`だけが変わった更新では、pageを再読み込みせず、UIの状態を保ったまま
instanceを差し替えます。差し替えるのは、生成UI・loader・型宣言など`program.wasm`以外の配信fileが
前のbuildと同じときだけです。loaderは公開関数の型と名前を照合し、source上の位置は照合しないので、
関数の本体だけを直した更新はこの条件を満たします。

- 生成loaderで読み込んだinstanceの`exports`は、差し替え後は新しいinstanceを呼びます。
- 旧instanceが返したcallbackとEffect planは、旧instanceの上で動き続けます。
- 旧instanceは、それが返したcallback・Effect plan・実行中のrun・host要求がすべて終わってから閉じます。
- 新しいinstanceを作れなかった場合や、他のfileも変わった場合は、上のfull-page reloadを行います。

### Effect program WASM assets

同じprogram設定で、providerlessな閉じたEffectと、型付きのhost関数を引数に取る関数も選べます。
host関数は、source引数を一つ以上取り、`Effect<{}, E, B>`を返すhost Effect関数か、閉じた値を返す同期関数です。
それぞれ`seseragi-program-wasm-effect-v3`、`seseragi-program-wasm-host-effect-v3`を生成します。
host Effect関数は`A -> Effect<{}, E, B>`（引数は複数でも可）で、閉じた値codecの引数・成功値・失敗値に限ります。
同期関数は`A -> B`（引数は複数でも可）で、WASMはその場で呼び、throwやPromiseはinstanceをretireするDefectです。
同期関数の実行中にhostから同じinstanceを呼ぶことはできません。
source引数を適用する段階とcold Effectをrunする段階を保ち、hostのAbortSignalをsource arityへ加えません。
取消とasync disposeは開始済みhost operationとmasked finalizerの応答を待ちます。
両Effect ABIでは、既存の閉じたdataだけを保持する内部Refのmake／get／set／update／modifyを使い、
状態をcaptureしたcallbackを返せます。Ref自体は公開境界へ渡せません。
providerlessなEffect ABIでは、内部でFiber（fork・await・poll・join・interrupt・yieldNow）と
Deferredも使えます。Deferredの中身は閉じたdataに限り、Fiber・Deferred自体は公開境界へ渡せません。
どのFiberも進めないrunは、hostが取消すまで結果を保留します。host Effect ABIではFiber／Deferredを使えません。

Console（`with Console`）を要求するEffectも選べます。この場合はhost Effect ABIを生成し、
hostは`run(environment)`へTS targetと同じ形の`{ console }`を渡します。

- WASMはConsoleの操作ごとにrunを止め、loaderが渡されたConsoleを呼んで結果を戻します。
- `ConsoleError`は`{kind, message}`として受け渡します。
- acquireの途中とreleaseの中のConsole呼び出しは、取消で中断しません。
- 選んだ公開Effectが要求しないproviderを、内部の関数だけで使うことはできません。

Console以外のproviderを要求するEffect、非協調的なPromiseの強制終了、open rowは含めません。
型・結果・寿命の詳細は[Rust backendのEffect ABI](../architecture/rust-backend.md)に従い、
pure ABIの制限やtrap後のunwind保証と混同しません。

## 11.14 Host Embedding

任意のホストへ Seseragi プログラムを組み込む実行契約です。
provider の生成・寿命・所有の規則は 15.63 節で定めます。

### 三つの軸

実行形態は次の三つの軸で表します。

| 軸 | 値 |
| --- | --- |
| Backend | `TypeScript` / `Rust` |
| Host Target | 既存の adapter target 名（新しい名前空間は作らない） |
| Execution Mode | `Standalone`（runner が `main` を所有） / `Embedded`（host が Runtime を所有し公開関数の集合を出す） |

`Embedded` は logical target の名前にしません。
未対応の組み合わせは 11.10 と同じく実行前に拒否し、別の組み合わせへ fallback しません。
今の実装が受け付ける `Embedded` は、TypeScript backend の `bun-process`、`node-process`、`workers` と、Rust backend の `native-process` です。
browser は adapter の実装後に受け付けます。
Host Target はビルド時に一つ選びます。provider は、選んだ target のものだけを使います。

### 公開 API と公開関数の選び方

ホストへ公開する操作は `create`、`invoke`、`close` の三つです。
Runtime の内部は公開せず、型付き wrapper と不透明なハンドルだけを出します。

- 公開する関数は、manifest の `run.exports` に書きます。起点の module は `run.entry` です。書き方は 11.13 の `label`、`label<Int>`、`labelColor=label<Color>` と同じで、host から見た名前は重複できません。trait 制約のある generic 関数には型引数が必要です。ソース注釈は使いません。
- 一覧は program WASM と共用します。使えるかどうかは、選んだ出力ごとに検査します。扱えない関数が一覧にあれば、除外せずに診断を出して止めます。
- `run.exports` を書いても、`Standalone` のビルドは変わりません。従来どおり `main` だけを見ます。
- 7.12 から使うのは値の型の写像だけです（`Int` は `number`、ADT は `tag` 付き union。検査できない値を unchecked cast しません）。`Effect` を `Promise<Either<E, A>>` にする規則と、environment が残る `Effect` を公開できない規則は使いません。
- 7.12 の library export は変更しません。Host Embedding は別の面であり、公開関数の environment `R` は生成した Binding で満たします。ホストに内部の `R` や任意の service 実装を直接渡させません。
- wasm logical target の改名や統合は後続で行います。

### `invoke` の引数

`invoke(name, input, options)` の `input` は、引数の数によらず、引数順の readonly tuple です。

| 公開関数 | `input` の型 |
| --- | --- |
| `add x: Int -> y: Int -> Int` | `readonly [x: number, y: number]` |
| `named pair: (Int, String) -> Int` | `readonly [pair: readonly [number, string]]` |
| `now -> Int`（`Unit` だけを受け取る関数） | `readonly []` |

tuple のラベルは説明用です。引数の対応は位置で決まります。
関数が返す関数は引数に数えません。

### 実行できる出力

`seseragi build --emit embedding` は、ホストが import して使う JavaScript の一式を出力します（12.19）。`main` は不要です。

```js
import { create } from "./dist/host-embedding.js"

const runtime = await create()
const result = await runtime.invoke("add", [1, 2])
if (result.kind === "success") console.log(result.value)
await runtime.close()
```

- 入口は `host-embedding.js` です。同じ場所に `host-embedding.d.ts` も出します。
- `--host-target` で `bun-process`、`node-process`、`workers` のどれかを選びます。既定は `bun-process` です。選んだ target は `.seseragi-build.json` の `hostTarget` に記録します。
- import しただけでは何も起動しません。program の module は `create` が読み込みます。signal handler を登録せず、終了コードも変えません。
- environment は、公開関数が必要とする field の和です。`create` は field 名の順に service を作り、`close` は逆順に解放します。
- Binding は、まだ受け取りません。`bindings` に項目があれば、`create` が provider を作る前に失敗します。message には項目名だけを載せます。

次の場合はビルドを止め、何も書きません。診断は、該当する公開関数と field を示します。

| 場合 | code |
| --- | --- |
| 同じ field 名の service が、公開関数によって違う | `SES-K0101` |
| 選んだ target に、対応する provider がない | `SES-K0201` |
| provider が必要とする host package や runtime の機能が、選んだ target にない | `SES-K0206` |
| ホストに渡せない service を使う。標準入力（process に一つしかない）、browser の service、利用者が定義した型が当たる | `SES-K0203` |

公式の provider はどれも factory を持つので、同じ provider を使う Runtime を同時にいくつでも作れます。Runtime ごと、field ごとに別の instance を作ります（15.63）。
`Console`、`Logger`、`Process` はホストの process と共有し、`close` でも閉じません。

### Workers で動かす

`--host-target workers` の出力は、Cloudflare Workers の `fetch` などの処理から使います。
Node.js 互換の設定（`nodejs_compat`）は要りません。

```js
import { create } from "./dist/host-embedding.js"

export default {
  async fetch(request) {
    const runtime = await create()
    try {
      const result = await runtime.invoke("add", [1, 2])
      return Response.json(result)
    } finally {
      await runtime.close()
    }
  },
}
```

- Runtime はリクエストごとに作り、そのリクエストの中で閉じます。module の変数に残して、別のリクエストで使い回してはいけません。Workers は、あるリクエストで開いた接続や待ち時間を、別のリクエストから使うことを認めていません。
- 使える service は `Console`、`Logger`、`Clock`、`TimeZones`、`Random`、`Entropy`、`HttpClient`、`WebSocketClient` と、公式 package の `D1`（19 章）です。`Process` と標準入力は `SES-K0203`、そのほかの provider は `SES-K0201` で、ビルドを止めます。
- `Console` と `Logger` は、ホストの `console` へ1行ずつ書きます。標準出力がないので、改行のない文字列は、改行が来るか、`flush` か `close` を呼ぶまで残します。エラー出力と `Logger` は `console.error` を使います。
- Workers は、計算だけをしている間は時刻を進めないことがあります。`Clock` で測れるのは、`sleep` や通信を待った時間です。

### Rust のホストで動かす

`seseragi build --target native --emit embedding` は、ホストが依存に加えて使う Rust の crate を出力します。`main` は不要です。

```toml
[dependencies]
seseragi-acme_reports = { path = "reports/dist" }
```

```rust
use seseragi_acme_reports::{create, HostOutcome};

let runtime = create()?;
match runtime.invoke().total(vec![1, 2, 3]).await? {
    HostOutcome::Success(total) => println!("{total}"),
    HostOutcome::Failure(error) => eprintln!("{error}"),
    HostOutcome::Cancelled => {}
    HostOutcome::Defect(defect) => eprintln!("{defect}"),
}
runtime.close().await?;
```

- crate の名前は `seseragi-` に package の名前を続けたものです。`/` は `_` にします。package の名前には `_` を使えないので、違う package が同じ crate 名になることはありません。crate には、生成した compiler の版を記録します。
- 最適化などの profile はホストの Cargo が決めます。ただし `panic = "abort"` ではコンパイルエラーになります。defect を結果として返せないからです。
- 公開関数は `invoke()` が返す値の method です。Rust の予約語と同じ名前は `r#loop` のように書きます。`self`、`Self`、`super`、`crate` には後ろに `_` を付けます。`'` は `_` にします。変えた名前が重なるときは、後のものに `_2` からの番号を付けます。
- 引数と結果には、次の節の型を使えます。ほかの型を使う関数が `run.exports` にあれば、`SES-F0104` でビルドを止めます。

値の型は、次のように対応します。

| Seseragi | Rust |
| --- | --- |
| `Unit`、`Bool`、`Int`、`Float`、`Char`、`String` | `()`、`bool`、`i64`、`f64`、`char`、`String` |
| `Bytes`、`Array<A>` | `Vec<u8>`、`Vec<A>` |
| `Maybe<A>` | `Option<A>` |
| `Either<E, A>` | `Result<A, E>`。`Right` が `Ok` |
| 12個までの tuple | tuple |
| `struct` | 同じ名前の `struct` |
| `newtype` | 値を一つ持つ `struct` |
| ADT | 同じ名前の `enum` |

- `Float` は NaN と無限大もそのまま渡します。JavaScript のホストと違い、有限かどうかを検査しません。
- 失敗の型が `Never` なら、`std::convert::Infallible` になります。
- `struct`、`newtype`、ADT は、公開関数が使うものだけを crate の module `types` に宣言します。どれも `Clone`、`Debug`、`PartialEq` を実装します。型 parameter はそのまま Rust の型 parameter になります。
- 名前の付け方は method と同じです。違う module に同じ名前の型があれば、後のものに `_2` からの番号を付けます。
- constructor の値が record なら、`Box { width, height }` のように field を持つ variant にします。省略できる field は `Option` です。
- 型が自分自身を `Array` の外で含むときは、その場所を `Box` で包みます。
- constructor を持たない record は使えません。Rust に当たる型がないので、`struct` で宣言します。`type User = { ... }` のような別名も record です。
- 関数、opaque な型、上の表にない標準ライブラリの型、型 constructor を取る型 parameter、値に現れない型 parameter を持つ型も使えません。自分自身を `Nested<Array<A>>` のように違う型の引数で含む型も使えません。
- 入れ子が深すぎて変換できない引数と結果は defect になります。深く入れ子になった値をホストが作ったり捨てたりするときは、ホストの thread のスタックを使います。

呼び出しは、次のように動きます。

- method を呼ぶと、すぐに始まります。返った値を `await` するか、`wait()` で thread を止めて待ちます。特定の非同期 runtime は要りません。
- 結果は成功、失敗、取り消し、defect の4種類です。始められなかった呼び出しは、別の誤り `HostInvokeError` になります。閉じた後の呼び出しと、`Int` の範囲を超える値を含む引数がこれに当たります。
- 返った値を捨てると、取り消しを頼みます。最後まで動かすには `detach()` を呼びます。待ちながら別の場所で取り消すには、`canceller()` で得た値を使います。
- Runtime は専用の thread を一つ持ち、その Runtime の呼び出しをすべてそこで進めます。長い計算の間は、同じ Runtime のほかの呼び出しも取り消しも進みません。並列に計算したいホストは、Runtime を複数作ります。
- その thread の上で `wait()` を呼ぶと、止まらずに `HostInvokeError::RuntimeThread` を返します。
- Seseragi の関数の深い再帰は defect になります。

Runtime とホストの境目は、次のとおりです。

- `create` は top-level の値を評価し終えてから返ります。評価の途中で defect が起きると失敗します。Runtime は、同時にいくつでも、閉じた後にも作れます。ただし、package の provider を使う組み込みでは、同時に一つです（下を参照）。
- `close` は 15.63 の順で終わらせます。後始末を最後まで行うには、ホストの `main` が終わる前に `close()` の結果を待ちます。Runtime を捨てたときも同じ順で終わらせますが、待ちません。
- ホストのプロセスを終わらせず、signal handler を登録しません。
- defect は Rust の panic hook に表示しません。最初の `create` は、いまの hook を包んだものに一度だけ替えます。Runtime の thread 以外の panic は、元の hook へそのまま渡します。
- ホストの `Waker` が `wake` の中で panic しても、Runtime とほかの呼び出しは続きます。この panic は元の hook へ渡します。
- `Process`、標準入力、signal を使う関数があれば、`SES-K0203` でビルドを止めます。

HTTP と WebSocket の client、package が持つ native の provider（15.60）、`foreign` のブリッジ（7.16）を使うプログラムでは、出力の `crates/` に provider の crate も書き出します。

- provider の選び方は、`main` を持つプログラムと同じです。公開関数の environment から選び、`seseragi.toml` の `[providers]` があればそれに従います。
- crate の package 名は、組み込みの crate の名前で始めます（例 `seseragi-acme_reports-seseragi-native-clients`）。一つのホストが、同じ provider を使う組み込みをいくつも持てるようにするためです。ソースは変えません。
- ブリッジの crate も、下の規則では provider の crate と同じに扱います。プログラムのどの関数も使わないブリッジは出力しません。
- 違う package の crate でも、crate の名前が同じものは一緒に使えません。書き出すときにエラーになります。
- Runtime が終わると、解除していない `retained` の callback（7.16）を閉じます。その後の呼び出しは `Reply::Aborted` になります。解除の操作は呼びません。
- provider が使う crates.io の crate は、ホストの Cargo が解決します。最初のビルドには、ネットワークか、取得済みの crate が要ります。
- 版を決めるのはホストの `Cargo.lock` です。provider の `vendor/` と `Cargo.lock` は、書き出すときに 15.61 の検査をしますが、出力には入れません。
- provider の登録に失敗すると（15.58）、ホストのプロセスを終わらせず、`create` が失敗します。
- package の provider は、組み込みごとに、同時に一つの Runtime だけが使えます（15.63）。二つ目の `create` は失敗します。`close` が終わった後と、`create` が失敗した後は、新しい instance で作れます。Seseragi の HTTP と WebSocket の client にはこの制限がありません。
- 同じ provider でも、写しは組み込みごとに別の crate です。provider が `static` に持つ状態は共有されません。
- provider の `Cargo.toml` に `links` があると、同じ値を持つ crate を一つのホストに二つ入れられません。書き出すときに警告します。`#[no_mangle]` などで固定した記号名も重なりますが、こちらは警告しません。
- provider のテスト、benchmark、実行ファイル、開発用の依存は、ホストのビルドの対象にしません。`edition.workspace = true` のように workspace から値を受け継ぐ crate は、書き出すときにエラーになります。
- 書き出し直すと、前に書いた provider のファイルのうち、要らなくなったものを消します。`crates/` に Seseragi が書いていないファイルがあれば残します。Seseragi が書いたことのない `crates/` がすでにあれば、何も書かずにエラーになります。
- これらを使わないプログラムの出力に、`crates/` と crate への依存はありません。

### 宣言と一覧の出力

`seseragi build --emit declarations` と `--emit interface` は、公開関数の型だけを出力します（12.19）。
どちらも JavaScript を出しません。`main` は不要です。

**`declarations`** は、TypeScript の宣言を `host-embedding.d.ts` へ書きます。

- `create`、公開関数ごとの `invoke`、`close` と、公開関数が参照する型を宣言します。`embedding` が出す宣言と同じです。
- environment は、Binding を除いて宣言に現れません。environment だけが参照する型は書かず、TypeScript に写像できなくても止めません。
- struct と opaque 型には、7.12 の非公開 brand を付けます。newtype は、profile によらず `tag` を一つ持つ ADT として書きます。
- generic 関数は 7.14 のとおり TypeScript の generic にします。引数に現れない型 parameter があれば、型引数を選ぶ必要があります。
- 型を TypeScript に写像できない公開関数があれば `SES-F0104` で止め、何も書きません。関数の値、open record、引数の中の `Effect`、高階の型 parameter、写像を定めていない標準 library の型が当たります。
- `create` の `bindings` は、`D1` を使う field があるときだけ必須で、その field 名を持ちます。型は `HostD1Database` です。Cloudflare の `D1Database` を、変換せずに渡せます。`D1` を使う field がなければ、型は `Readonly<Record<string, never>>` です。

**`interface`** は、公開関数の一覧を、7.12 の写像を通す前の Seseragi の型で `host-embedding.json` へ書きます。
型検査か `run.exports` の選択に失敗したときだけ止めます。TypeScript に写像できない型があっても出力します。

```text
schema: 1
kind: "host-embedding-interface"
module: 起点の module
functions: run.exports の順の array
  name: host から見た名前
  function: 選んだ公開関数
  typeParameters: name と arity の array
  parameters: name と type の array（Unit だけを受け取る関数は空）
  effect: Effect を返すか
  environment, failure, success: type（純粋な関数は {} と Never と戻り値）
types: 参照する型の定義。name 順の array
  name: module を含む型の名前
  typeParameters: name と arity の array
  kind: struct | adt | newtype | opaque
  fields: struct の場合の name、optional、type の array
  variants: adt と newtype の場合の name と payload の array
```

- opaque 型は名前と型 parameter だけを載せ、中身を載せません。
- 標準 library の型は名前で参照し、`types` に定義を載せません。
- 絶対 path を含めません。同じ入力からは同じ bytes を出します。
- `run.exports` の選択に失敗すると `SES-K0101` です。

### `invoke` の結果と事前検証

`invoke` の結果は次の四つに分類し、7.12 の `Promise<Either<E, A>>` へは畳みません。

- `success`
- `typed failure`
- `defect`
- `cancellation`

Binding の不足・型不一致・未知の項目は Effect を始める前に検出し、ホスト向けの失敗として返します。
ユーザーのコードは走らせず、関数内の typed failure や defect にはしません。

`invoke` は、関数を呼ぶ前に次の順で検査します。
当てはまれば、固定の `code` を持つ error で Promise を reject し、上の四つの結果にはしません。

| 順 | `code` | 理由 |
| --- | --- | --- |
| 1 | `closed` | `close` を呼んだ後である |
| 2 | `unknown-function` | その名前の公開関数がない |
| 3 | `invalid-input` | `input` の個数か値が、引数の型に合わない |

- `invalid-input` の message は、`input[1].name` のような場所と期待した型を示します。渡された値は示しません。
- 取り消し済みの `signal` を渡しても、検査に通らなければ reject します。
- 戻り値と typed failure の値も、7.12 の型に変換して返します。変換できない値は `defect` です（15.26）。
- 結果は、先に確定したものです（15.27）。defect が確定した後に取り消しても、`cancellation` にはなりません。
- 結果は、取り消しの後始末と finalizer が終わってから返します。finalizer が失敗すれば `defect` です。元の結果は defect の `suppressed` に残します（15.29）。
- `close` は、取り消した呼び出しの後始末と、実行中の provider の操作が終わるのを待ってから、provider を解放します。`foreign` の関数が返した Promise は待ちません。

### 値の変換

7.12 の写像に従って、値を検査してからコピーします。

- `Int` は安全な整数、`Float` は有限の数、`String` と `Char` は Unicode scalar からなる文字列だけを受け取ります。`Int` の負のゼロはゼロにします。
- record の未知の field は捨てます。
- struct と opaque 型は、program が返した値だけを受け取ります。ホストは、同じ field を持つ値を作っても渡せません。
- 型 parameter の値は、検査もコピーもせずに渡します（7.14）。

### 段階的な導入

共通仕様 → TypeScript の Runtime ごとの所有と factory export → 生成 wrapper / `.d.ts` → Node での 2 Runtime 同時実行検証 → Workers / D1 / native の順で進めます。
共通仕様には特定ホスト固有の型や制約（例：isolate に終了シグナルがないこと）を書かず、adapter target と `requires.runtimeFeatures` で表します。
