# Runtime Provider Contract

## 15.1 目的と正本

Runtime Provider Systemは、HTTP、filesystem、database、clockなどの外部capabilityを、
applicationが特定hostへ依存せず要求するための境界です。次の4層は別の責務とversionを持ちます。

```text
Seseragi std / package API
        ↓
backend非依存のProvider Contract
        ↓
backend固有のRuntime ABI / shared bridge
        ↓
runtime provider → host API / external library
```

| 層 | 所有するもの | 所有しないもの |
| --- | --- | --- |
| std / package API | applicationが使う型、Effect、typed failure、値の正規化 | Bun / Node等の実装identity、ABI表現 |
| Provider Contract | service identity、論理operation、input、success、typed failure、operation種別、portable性 | TypeScript object、Promise、Rust trait、host handle |
| Runtime ABI / bridge | backend上の値、call、result、handleの受け渡しとstd値への変換 | serviceの公開意味、provider選択 |
| runtime provider | host API呼び出しとABI値への変換 | std内部表現、application API |

Provider Contractの規範的な意味は本章、machine-readableなschema 1の例は
`examples/spec/artifacts/provider-contract-schema-1/`を正とします。JSON fixtureはContractを
TypeScript interfaceやRust traitへ固定するためのものではなく、compiler、resolver、backend projector、
conformance runnerが同じ論理契約を読めるようにするartifactです。

## 15.2 Service identityとrequirement

一つのContract artifactは一つのserviceを定義します。service identityは公開service型のcanonical
identityです。canonical module identity自体がpackage identityとrelative module pathを`::`で
分ける場合も、その完全なidentityを保持します。

```text
<canonical module identity>::<UpperCamelCase service name>
```

標準serviceでは`std/clock::Clock`、`std/fs::FileSystem`のように書きます。外部packageのserviceも
`acme/payments::service::Payments`のように6章と11章のpackage / module identityを使います。backend名、provider
package名、entry module名をservice identityへ含めません。`bun/clock::Clock`や
`typescript/promise::Promise`はportable Contract identityではありません。

`requirement`はEffect environmentへ現れるcanonical fieldと型を表します。

```json
{
  "field": "clock",
  "type": "std/clock::Clock"
}
```

`requirement.type`はContractの`identity`と一致しなければなりません。applicationとdependencyから抽出する
program requirementはこのfield / typeだけを要求し、BunProvider、NodeProvider、npm package、ABI entryを
含みません。同じservice型を複数fieldで使い分けるapplicationは5.4のclosed environment recordでfieldを
区別しますが、provider選択規則は後続節で定めます。

## 15.3 Contract version

`schema`はartifact JSONの読み方、`version`は一つのservice contractの意味を表し、package versionとは
独立です。

```json
{
  "schema": 1,
  "kind": "provider-contract",
  "identity": "std/clock::Clock",
  "version": { "major": 1, "minor": 0 }
}
```

- `schema`は正確に`1`、`kind`は`provider-contract`です。
- `version.major`は1以上、`minor`は0以上の整数です。
- package releaseは複数Contractを含められるため、package SemVerからContract versionを推測しません。
- Contract versionとbackend ABI versionを同一値にする必要はありません。

breaking / additive change、range negotiation、runtime handshakeの詳細は本章の後続仕様で定めます。このsliceでは
version layerを増やさず、schema、service contract、package、backend ABIが別identityであることだけを固定します。

## 15.4 論理型

operationのinput、success、failureはbackend非依存の論理型treeです。schema 1は次を認識します。

| kind | field | 意味 |
| --- | --- | --- |
| `unit` | なし | 引数なし、または有用なsuccess値なし |
| `never` | なし | inhabitantのないfailure / success |
| `primitive` | `name` | `bool`、`bytes`、`float`、`int`、`string` |
| `named` | `identity` | canonical module identityを持つ公開型 |
| `array` | `items` | 同一論理型のimmutable列 |
| `record` | `fields` | 名前付きfieldのclosed record |

`record.fields`はsource順を意味にせず、field名を重複できません。各fieldはlowerCamelCaseの`name`と
再帰的な`type`だけを持ちます。`named.identity`はservice identityと同じcanonical type identity形式です。

Contractには`Promise`、`AbortSignal`、`Uint8Array`、JavaScript object、Rust type、native pointerを
書きません。たとえば`Bytes`のTypeScript表現が`Uint8Array`でもContractは`primitive: bytes`を使い、
投影とownershipはTypeScript Runtime ABIが所有します。schemaで定義していないfieldやkindをconsumerが
黙って無視してはなりません。

## 15.5 Operation identityと最小分類

operation identityは次の形式です。

```text
<service identity>#<lowerCamelCase operation name>
```

各operationは次のfieldを必ず持ちます。

```json
{
  "identity": "std/clock::Clock#now",
  "kind": "one-shot",
  "input": { "kind": "unit" },
  "success": { "kind": "named", "identity": "std/time::Instant" },
  "failure": { "kind": "never" },
  "portability": { "kind": "portable" },
  "summary": "Observe the current monotonic instant."
}
```

`identity`は同じContract内で一意です。`input`は全引数を一つの論理値へまとめ、引数なしは`unit`、
複数のnamed引数は`record`で表します。`failure`は省略できず、失敗しないoperationは`never`です。
host exceptionやinvalid provider valueをtyped failureへ追加してはなりません。

schema 1の`kind`は次の分類だけを持ちます。

- `one-shot`: 一回の開始に対して一回だけsuccessまたはtyped failureを完了する。
- `resource`: scopeに所属するresourceを取得する。release protocolの詳細は後続仕様で定める。
- `subscription`: 複数eventを届けるlifetimeを開始する。callback / backpressureの詳細は後続仕様で定める。

この分類だけからcancellation、close、Stream、callback表現を推測しません。operationごとの意味は本章と
対応するstd / package仕様が所有し、`summary`はartifactを監査する短い説明であって規範本文の代用ではありません。

## 15.6 Portable operationとtarget extension

全targetで同じ意味を持つoperationは次を使います。

```json
{ "kind": "portable" }
```

target固有operationを後から追加する場合は次の形でportable surfaceから区別します。

```json
{ "kind": "target-extension", "target": "bun" }
```

このmarkerはBun固有APIをstandard portable serviceへ昇格しません。target extensionの命名、import、
package portability、diagnostic、互換性は後続仕様で確定します。現時点で具体的なBun / Node extensionを
標準Contractへ予約しません。

## 15.7 Clock、filesystem、HTTP、navigation、storageによる検証

`provider-contract-schema-1/clock/contract.json`は、host resourceを持たない小さいserviceを検証します。

- `Clock#now`: UnitからInstantを返すone-shot operation。
- `Clock#sleep`: Durationを受け取りUnitで完了するone-shot operation。
- どちらもprovider identity、Promise、timer handleをContractへ含めません。

`provider-contract-schema-1/filesystem/contract.json`は、値だけでは足りないresource境界を検証します。

- `FileSystem#openRead`: Pathからopaqueな論理`FileHandle`を取得するresource operation。
- `FileSystem#read`: handleとlimitをclosed recordで受け、BytesまたはFileErrorを返すone-shot operation。
- `FileSystem#close`: host file descriptorではなく論理handleを受けるone-shot operation。

TypeScript runtimeの最小sliceは`seseragi/runtime-bun#filesystem`と
`seseragi/runtime-node#filesystem`を同じContractへ解決します。両providerはhost file handleをABI外へ漏らさず、
read結果をcopied Bytesとして返します。bridgeはhandle ownerを検査し、取得時のEffect cancellation scopeへcloseを
登録します。cancellation cleanup、明示close、provider shutdownが競合してもhost closeは一回だけで、close後のreadは
resource-closed defectです。今回はopen/read/closeだけを実装し、directory、write、metadata、Streamは含めません。

`provider-contract-schema-1/http-server/contract.json`は、async handler callbackとserver resourceを
portableな論理型として検証します。`listen`は`ListenRequest`からopaqueな`ServerHandle`を取得し、`close`は
その論理handleを冪等に解放します。request / response recordやJSON helperはapplication APIとRuntime ABIが
所有し、ContractはBunの`Server`、`Request`、`Response`を公開しません。

`provider-contract-schema-1/http-client/contract.json`は、同じportable `HttpClient#send`をBun / Nodeの
異なるproviderへ解決できることを検証します。request / responseはnormalized header pairとcopied Bytesを持つ
closed valueで、response bodyの消費中にEffectがcancelされた場合もhost requestをabortし、typed failureへ
変換しません。この最小sliceはbody全体を一度に読むため、pull streamingは後続scopeです。

`provider-contract-schema-1/navigation/contract.json`はbrowser target-bound serviceを検証します。
operation自体はhost namespaceを含まないportableな論理contractで、standard module registryとbrowser provider
manifestが利用targetをbrowserへ限定します。`current` / `push` / `replace`はcopied URL stringとtyped failureをone-shotで交換し、
`back` / `forward`はhistory traversalを要求します。`nextChange`は一件のlocation変更を待つcancellable
one-shotであり、Window、History、Location、PopStateEvent、Signal objectをContractへ公開しません。

この四例が同じschemaを使えるため、Contract vocabularyはJavaScript Promiseやhost objectを前提にしません。
一方、`resource`のcleanup、`sleep`のcancellation、closeの冪等性は未確定のままにせず、後続のEffect /
resource contractで定義します。

## 15.8 既存境界との関係

- 5章のEffect environmentはContractの`requirement`をapplication型として運びます。Provider Contractは
  Effectのcold性、failure、cancellation意味を上書きしません。
- 7章のTypeScript `foreign`はprovider実装がhost packageを呼ぶ手段になれますが、Contractそのものでは
  ありません。
- 11章のpackage identity / version / source identityはprovider packageにも適用しますが、service contract
  versionをpackage SemVerへ畳みません。
- 12章のtarget capabilityはprovider resolutionの入力になります。現在の`console`、`stdin`、`dom` registryを
  Contract artifactへ暗黙変換しません。
- `runtime-schema-1/core/abi.json`は現行TypeScript runtime feature registryです。backend非依存の
  `provider-contract-schema-1`とは別artifactであり、feature IDやimport pathをContractへ複製しません。

## 15.9 Schema 1の拒否条件

consumerは少なくとも次をContract errorとして拒否します。

- envelope、version、requirement、operation、logical type、portabilityのunknown field
- 不正schema / kind、空operations、0のcontract major
- requirement typeとservice identityの不一致
- canonicalでないservice / named type / operation identity
- 同じoperation identityまたはrecord field名の重複
- 未知operation kind、logical type kind、primitive、portability kind
- backend固有namespaceを論理type identityへ入れること

unknown fieldを無視すると新producerの意味を旧consumerが誤読するため、schema majorが一致していてもclosed
objectとして検査します。package manifest、TypeScript ABI、Effect / resource、Streamの追加fieldを先回りして
このschemaへ入れず、それぞれの後続契約へ分離します。

## 15.10 Provider manifest

provider packageは、提供する各serviceを一つのclosed `provider.json` artifactとして公開します。packageの
`seseragi.toml`はartifactへのpackage-root相対pathだけを宣言し、artifact内のserviceやtargetをTOMLへ
重複記載しません。

```toml
[provider]
artifacts = ["providers/clock.json", "providers/http-client.json"]
```

artifactを宣言し、`[exports]`を持たないdependencyは、source rootがなくても使えます。

built-in providerも同じ`provider.json` schemaを使います。違いはartifactの発見元がtoolchain catalogか、
root packageの直接dependencyかだけです。built-in専用の暗黙Contractや選択優先度は持ちません。

```json
{
  "schema": 1,
  "kind": "runtime-provider",
  "identity": "seseragi/runtime-bun#clock",
  "service": "std/clock::Clock",
  "contractVersion": { "major": 1, "minor": 0 },
  "backend": { "family": "typescript", "abiMajor": 1 },
  "targets": ["bun-process"],
  "entry": {
    "module": "seseragi/runtime-bun/clock",
    "export": "provider"
  },
  "requires": {
    "runtimeFeatures": ["foreign.task-load"],
    "hostPackages": []
  }
}
```

provider identityは`<package name>#<kebab-name>`です。package versionとsource identityは11.2のresolved
package identityから得るため、identity文字列へversionを埋めません。同じresolved package内でidentityは一意で、
一つのartifactは一つの`service`だけを提供します。複数serviceを実装するpackageはartifactを分けます。

11.10のproject target resolverが選ぶ`process` / `web`はapplicationとcommandのlogical targetです。provider manifestの
`targets`にある`bun-process`等はtoolchain adapter identityで、logical target選択後にtoolchainが対応adapterへ写像します。
target selectionとprovider selectionを同一のfallback処理へ統合せず、provider不足を別logical targetへの切替で隠しません。

- `service`: 15.2のContract identity。
- `contractVersion`: providerが実装するservice Contractのmajor / minor。
- `backend`: backend familyと、そのbackend Runtime ABI major。
- `targets`: 実行可能なtarget IDの非空・重複なし集合。
- `entry`: provider entryのmoduleと、backend上のexport名。
- `requires.runtimeFeatures`: target toolchainがbuild時に提供すべきversioned runtime feature ID。
- `requires.hostPackages`: providerのforeign host dependency名とversion range。exact解決結果はhost lockfileに従う。

entry moduleの評価mode、値表現、operation call protocolはbackend ABIが所有します。manifestの`entry`だけから
moduleをeager loadしたり、operationをPromiseと推測したりしません。

`entry.module`の書き方は、providerを持つpackageで決まります。

- toolchainのproviderは、上の例のようなcanonical module specifierを書く。
- ほかのpackageのproviderは、package rootからの相対pathを`./provider/clock.js`のように書く。

相対pathには次の規則があります。

- 拡張子は`.js`か`.mjs`で、省略できない。TypeScriptのsourceは、Bunでだけ動くproviderを作らないため受け付けない。
- package直下のdirectory（例では`provider`）の中のfileを指す。buildはこのdirectoryを出力へcopyする。
- entryと、entryがimportするfileは、そのdirectoryの外にあるfileやsymbolic linkであってはならない。
- importするfileは`.js`、`.mjs`、`.json`だけで、`.ts`や`.cjs`は使えない。
- importできるhost packageは、`@seseragi/runtime`と、`requires.hostPackages`に書いたものだけである。

`requires.hostPackages`は、provider package自身の`[foreign.typescript]`（11.9）のmanifestとlockfileで解決します。
applicationの`package.json`には足しません。

上の`entry`の形（`module`と`export`）は`backend.family = "typescript"`のものです。`family = "rust"`のproviderは、
`entry`にcrateのdirectoryと関数名を書きます（15.56）。

## 15.11 Requirement収集と候補の可視性

resolverはlinked programの公開`main`が持つclosed Effect environmentからservice requirementを収集します。
使用されるtransitive dependencyのEffect requirementも型を通してこのenvironmentへ合成され、各requirementは
最初に導入したpackage / module / source rangeのtraceを保持します。dependency graphに存在するだけで使われない
serviceは要求へ加えません。

同じservice majorを要求する複数traceは、必要minorの最大値へ統合します。異なるmajorを同時に要求した場合は
providerを選ぶ前に`provider.requirement-conflict`です。一方のdependencyを黙って優先しません。

候補として可視なのは次だけです。

1. 選択targetのtoolchain catalogに登録されたbuilt-in provider artifact。
2. root packageが直接dependencyとして宣言したpackageのprovider artifact。

2のartifactは、選択の有無、backend family、選んだtargetによらず読み、検査します。読めないartifactや規則に合わない
artifactが一つでもあれば、build、run、`seseragi lock update`を止めます。

TypeScriptのproviderを候補にするのは、今は`process`だけです。provider packageが実装できるserviceは、選択targetの
toolchain catalogにContractがあるものです。

transitive libraryはservice requirementを追加できますが、providerをapplicationの代わりに選べません。
transitive dependencyにprovider artifactが含まれていても、rootの直接dependencyでない限り候補へ自動昇格
しません。これにより、通常のlibrary追加だけでprocess / network / filesystem implementationが変わることを
防ぎます。

## 15.12 Compatibility filter

一つのrequirementに対する候補は、次を上からすべて満たす必要があります。

1. `service`がrequirementのcanonical identityと一致する。
2. 選択targetが`targets`に含まれる。
3. Contract majorが一致し、provider minorがrequired minor以上である。
4. backend familyとRuntime ABI majorがtoolchainの選択backendと一致する。
5. `requires.runtimeFeatures`をtarget artifactがすべて提供する。
6. `requires.hostPackages`がforeign host resolverとlockfileで一意に解決済みである。Rustのproviderでは、
   vendorしたcrateが15.61の条件を満たす。

minorをadditive-compatibleと扱える条件とABI handshakeの詳細は15章のversion互換性節で確定します。それまでは
同major・provider minor以上をschema 1の選択前提とし、major違いを黙ってadapter変換しません。

候補を落とした理由はcandidate rejectionとして保持します。一件のproviderが複数条件に違反しても、target、
Contract、ABI、runtime feature、host packageの順で最初のactionableな理由をprimaryにし、残りをnotesへ残します。

## 15.13 Deterministic selection

compatibility filter後の選択順は次で固定します。

1. root manifestのexplicit selection。
2. target toolchainのdefault provider。
3. compatible候補が正確に一件ならその候補。

root manifestはservice identityごとにprovider identityを指定できます。

```toml
[providers]
"std/http::HttpClient" = "acme/undici-provider#http-client"
```

これはapplication sourceへ実装identityを露出させる仕組みではなく、deployment / toolchain configurationです。
library packageは`[providers]`を書いてconsumerの選択を固定できません。
単体の`.ssrg`ファイルにはmanifestがないため、選択は2と3だけで決まります。`seseragi run`と`seseragi build`は、
単体のファイルでもtoolchainのdefault providerを使います。

explicit selectionまたはtoolchain defaultがある場合、resolverはそのidentityだけを検査します。見つからない、
target / Contract / ABI / runtime featureが不適合であっても、別候補へfallbackしません。指定なしでcompatible候補が
0件ならmissing、2件以上ならambiguousです。package version、dependency order、filesystem order、provider identityの
lexicographic orderをtie-breakerとして使いません。

## 15.14 事前diagnostic

provider resolutionはgenerated moduleのstageやentry moduleの評価より前に完了します。error payloadは最低でも
service identity、required Contract version、requirement trace、target、backend / ABI、候補identity、候補ごとの
rejection理由、explicit / default selectionの出所を持ちます。

| code | label | 条件 |
| --- | --- | --- |
| `SES-K0201` | `provider.missing` | service候補が一件もない |
| `SES-K0202` | `provider.ambiguous` | 指定なしでcompatible候補が複数ある |
| `SES-K0203` | `provider.target-mismatch` | 選択providerがtargetを提供しない |
| `SES-K0204` | `provider.contract-mismatch` | service Contract major / minorが不適合 |
| `SES-K0205` | `provider.abi-mismatch` | backend familyまたはABI majorが不適合 |
| `SES-K0206` | `provider.runtime-feature-mismatch` | target runtime featureまたはhost packageが不足 |
| `SES-K0207` | `provider.requirement-conflict` | transitive requirementのContract majorが衝突 |
| `SES-K0208` | `provider.selection-unavailable` | explicit / default identityが候補として不可視 |

target不一致は既存のtarget capability検査と競合しません。target registryはまずprogramが要求するserviceをtargetが
原理的に扱えるかを検査し、その後provider resolverが具体provider artifactを選びます。たとえばprocess targetで
DOMだけを要求するprogramは従来どおりtarget mismatch、Bun processが扱えるHttpClientにproviderがない場合は
`provider.missing`です。どちらも未提供fieldへ`undefined`を注入せず、実行前にexit code 2で停止します。

## 15.15 Lock / build metadataと具体例

`seseragi.lock`は選択providerについて、provider identity、resolved packageのexact version / source identity /
content digest、provider artifact digest、service / Contract version、backend / ABI、target、entry module、host packageの
exact identityを固定します。build artifactは同じ情報とruntime feature集合を記録し、absolute pathや候補探索順は
記録しません。manifest、lock、artifactのいずれかが変わればstale selectionとしてbuild前に拒否します。

machine-readable fixtureは次の異なる候補を同じschemaで検査します。

- `bun-clock`: host packageを持たないClockのtoolchain default候補。
- `bun-http-server`: Bun processの組み込みlistenerを使うHttpServerのtoolchain default候補。
- `bun-http-client-native` / `node-http-client`: 同じHttpClient Contractを各processの組み込みfetchへ接続する候補。
- `bun-http-client`: Bun / Nodeの両targetでexternal `undici`を使うHttpClient候補。
- `bun-filesystem` / `node-filesystem`: 同じFileSystem Contractを各processの組み込みfilesystemへ接続する候補。

conformance modelは、HTTP候補が複数ある場合のexplicit / default / ambiguity、FileSystemの一意選択、Clockの
target / Contract / ABI / runtime feature mismatch、候補なし、不可視explicit selection、transitive major conflictを
固定します。このmodelはcompiler resolver実装ではなく、後続実装が満たす選択contractです。

## 15.16 TypeScript Provider Runtime ABI v1

TypeScript backendでProvider Contractを実行する境界のidentityは
`seseragi/provider-abi/typescript`、ABI majorは`1`です。machine-readableなclosed artifactは
`examples/spec/artifacts/provider-typescript-abi-schema-1/core/abi.json`を正とします。

このartifactは15.3のservice Contract versionとも、`runtime-schema-1/core/abi.json`とも別物です。後者は
generated moduleが`@seseragi/runtime`からimportするfeature registryであり、本節のartifactはprovider entryへ
渡す値、operation call、result、handleを定義します。同じTypeScript backendかつ同じmajorでも、consumerは
identityを取り違えてはなりません。

provider manifestの`backend.family = "typescript"`かつ`backend.abiMajor = 1`を選んだ後、bridgeはprovider
artifactのABI identity / majorと完全一致する実装だけをloadします。minor negotiationをこのABI v1へ先回りして
追加しません。不一致は15.14の`provider.abi-mismatch`でentry moduleの評価前に拒否します。

## 15.17 論理値のTypeScript投影

Contract schema 1の論理型kindは次のTypeScript境界値へ投影します。bridgeはinputをencodeし、provider resultを
decodeするたびに表の検査を行います。

| 論理型 | ABI値 | 検査・ownership |
| --- | --- | --- |
| `unit` | `undefined` | 正確に`undefined` |
| `never` | `never` | 値が現れればboundary defect |
| `primitive: bool` | `boolean` | `typeof`が`boolean` |
| `primitive: bytes` | `Uint8Array` | 両方向でsnapshot copy |
| `primitive: float` | `number` | `typeof`が`number`、NaN / infinity / signed zeroを保持 |
| `primitive: int` | `number` | safe integerを検査し、`-0`を`0`へ正規化 |
| `primitive: string` | `string` | `typeof`が`string`で、対になっていないsurrogateを含まない |
| `array` | `ReadonlyArray<unknown>` | 要素を再帰decodeし、新しいimmutable列へsnapshot |
| `record` | readonly plain object | 宣言fieldだけをown propertyとして持ち、再帰decodeしてsnapshot |
| `named` | registered codecの入力値 | canonical type identityで選んだbridge / std codecが検査 |

providerが返したobjectやarrayをSeseragi値として参照共有しません。`Bytes`もforeign境界と同じcopy規則を使い、
zero-copy viewはv1に存在しません。recordはprototype、accessor、symbol field、未知fieldを意味へ含めず、decode時に
getterを実行しません。named codecはtype identityごとにbackend projectorが生成またはruntime / std packageが提供し、
provider packageがSeseragi struct、ADT、Effect、Streamの内部表現を直接構築することを許可しません。

対になっていないsurrogateを含むstringは、両方向でboundary defectです。例外はproviderが返す`failure`の中のstringです。
hostの説明文が原因で失敗がdefectへ変わらないように、decodeの前に、対になっていないsurrogateをU+FFFDへ置き換えます。
named codecで読む`failure`も、置き換えた値をcodecへ渡します。

## 15.18 `null`、`undefined`、missing

三つを同じ「値なし」として扱いません。

- `undefined`は`unit`のABI値としてだけ受理します。別logical typeのfieldへ現れればinvalid valueです。
- `null`は既定ではどのlogical kindにも変換しません。named codecが公開型の意味として明示した場合だけ、そのcodecが
  解釈できます。`null`から`Maybe`を推測しません。
- missingはrequired record fieldのown propertyが存在しない状態です。presentなfieldの値が`undefined`であることと
  区別し、どちらもfield typeに従って個別に検査します。

Contract schema 1のrecord fieldはすべてrequiredです。将来optional fieldを追加する場合もpresenceを先に検査してから
値をdecodeし、`null` / `undefined`へ畳みません。これらを曖昧に受理したprovider固有の慣習をstd APIの意味へ持ち込んでは
なりません。

## 15.19 Operation callとresult envelope

manifestの`entry.export`は、operation名をreadonly function memberとして持つobjectです。bridgeはContractのinput全体を
一つのABI値へencodeし、該当memberを正確に一回呼びます。`unit` inputでもargumentを省略せず`undefined`一個を渡します。

ABI v1のoperation memberは必ず`Promise<ProviderResult>`を返します。同期値を返すproviderを暗黙に
`Promise.resolve`で受理しません。戻り値は次のclosed envelopeだけです。

```ts
type ProviderResult =
  | Readonly<{ kind: "success"; value: unknown }>
  | Readonly<{ kind: "failure"; failure: unknown }>;
```

`success.value`と`failure.failure`はContractの論理型でdecodeします。`failure`は宣言済みtyped failureのABI値であり、
bridge / std wrapperがSeseragi failure値へ変換します。providerが`defect` variantを通常resultとして返すこと、exceptionを
typed failureへ変換すること、Promise rejectionを`failure`として扱うことはできません。

bridgeが観測する同期throw、Promise rejection、Promiseでないreturn、malformed envelope、success / failure payloadの
decode失敗は、すべて`provider-boundary` defectへ変換します。内部runnerへ渡すbridge outcomeは
`success` / `failure` / `defect`を区別しますが、`defect`はproviderが返す`ProviderResult` variantではありません。

defect metadataはprovider、service、operation、`input | call | result` stage、短いmessageを持ちます。同期throwまたは
Promise rejectionの元のhost valueは`cause: unknown`として保持し、文字列化だけで置換しません。ただしcauseを
applicationのtyped failure型へcastしたり、JSON serializableだと仮定したりしません。

## 15.20 Opaque handle

resource successのhost tokenは、readonly branded objectへ包んでbridgeへ返します。v1 handle metadataは次だけです。

- opaqueなhost object token
- 選択provider identity
- canonical service identity
- canonical logical handle type identity

bridgeはhandleを受けるoperationごとにbrand、provider owner、service、logical typeを検査してからtokenをproviderへ戻します。
別provider、別service、別handle typeへ渡すこと、tokenをserialize / clone / inspectすること、Contractが宣言しない
ownership transferを行うことを拒否します。close、scope、idempotence、partial acquire、leak検出の意味は次のresource
contractが所有し、本節はその意味をTypeScript object shapeから推測しません。

## 15.21 変換責任

一回のcallでは責任を次の順に固定します。

1. std / package wrapperが公開値の正規化とapplication向けdecoderを所有する。
2. generated / shared bridgeがContract logical typeとABI値のencode / decode、copy、envelope、handle検査を行う。
3. providerがABI値をhost API値へ変換し、host APIを呼び、ABIのsuccess / failureへ戻す。
4. bridgeがhost throw / rejectionとinvalid boundary valueをdefectとして隔離する。

providerはstd内部型をimportして構築せず、bridgeはHTTP statusやSQL error等のservice固有意味を発明せず、std wrapperは
provider identityやhost objectへ依存しません。これによりbackend ABIを差し替えてもProvider Contractとapplication APIを
再設計しない境界を保ちます。

## 15.22 異なるcapabilityへの投影

- Clock `now`: inputは`undefined`、successは`std/time::Instant`のregistered codecが読むclosed valueです。timer objectや
  `Date`を公開値として返しません。
- HTTP client `send`: wrapperが正規化したheader pair列とrequest recordをbridgeがsnapshotし、bodyはコピーした
  `Uint8Array`です。responseもclosed recordとしてdecodeし、providerがstd Responseを構築しません。
- Navigation `current` / `nextChange`: normalized absolute URLをstring codecでcopyし、bridgeが
  `Location`へdecodeします。`push` / `replace`はsame-origin検査をprovider境界でも行い、host history objectを
  applicationへ返しません。
- Storage `get`: input recordの`StorageArea`をregistered codecで`local | session`へencodeし、successの
  `string | null`は`StorageLookup` codecだけが`Maybe<String>`へdecodeします。`set` / `remove` / `clear` / `keys`も
  host Storage objectを渡さず、keyとvalueをcopyします。
- filesystem `openRead`: Pathはnamed codecでencodeし、successはfilesystem provider所有のopaque handleです。後続readへ
  他providerのhandleを渡せません。
- PostgreSQL `query`: query input、row列、database failureはpackage Contractのlogical typeとregistered codecで投影します。
  driver固有class instance、symbol、prototypeをapplication recordとして漏らしません。

値だけのClock、structured bytesを持つHTTP、lifetimeを持つfilesystem、external driverのrow / failureを同じcallとvalue
boundaryで表せます。streaming body、cursor、cancellation、cleanupのprotocolは後続節に委ね、ここでPromise一回完了の
ふりをさせません。

## 15.23 ABI v1の拒否条件

consumerはunknown field、未知logical kind、欠けたvalue mapping、重複mapping、identity / backend / ABI major不一致、
sync return、malformed result tag / payload、共有mutable Bytes、未登録named codec、recordのmissing / unknown field、
不正handle owner / typeを実行境界で拒否します。entry評価前に分かるartifact不整合はbuild error、call後にしか分からない
host value不整合は`provider-boundary` defectです。どちらもprovider都合でtyped failureへ追加しません。

## 15.24 Provider lifecycle contract

provider operationをEffectへ接続する規範は5.9〜5.11を正本とし、本節はその意味をProvider Contract / Runtime ABIへ
投影します。machine-readableな共通fixtureは
`examples/spec/artifacts/provider-lifecycle-schema-1/core/contract.json`です。identityは
`seseragi/provider-lifecycle`、schema / contract versionはともに1です。

このartifactはservice operationへEffect、cancellation、resourceの既存意味を適用するcontractであり、別のeffect
systemやprovider固有schedulerを導入しません。具体operationのservice仕様は、cancellation modeを`cooperative`または
`unavailable`として選びます。providerごとの都合で同じportable Contractのterminal outcomeを変えてはなりません。

## 15.25 Cold Effectと一回の開始

service wrapperの呼び出しはcold `Effect<R, E, A>`を構築するだけで、provider object取得、argument encode、operation
member呼び出し、Promise作成を行いません。そのEffectをhost runnerまたは別Effectが実行した時点で初めてbridgeが
provider operationを開始します。

一回のEffect runにつきprovider memberは正確に一回だけ呼びます。Effect valueを別runとして再実行すれば、それぞれが
新しい一回のoperationです。retry、memoization、deduplication、timeoutはprovider bridgeの暗黙policyではなく、公開APIや
applicationが明示するEffect compositionです。providerが同期に副作用を開始するconstructorやgetterをentry objectへ置くことも
禁止します。

## 15.26 Terminal outcomeの分類

一回のrunは次の四つのterminal outcomeを混同しません。

| 観測 | Effect outcome |
| --- | --- |
| ABIの`success`とvalid payload | success `A` |
| ABIの`failure`とvalid declared payload | typed failure `E` |
| synchronous throw / Promise rejection | defect |
| malformed envelope / invalid boundary value / invariant違反 | defect |
| caller cancellationがraceに勝つ | cancellation |

typed failureはContractのfailure logical typeに宣言された回復可能なdomain / I/O failureだけです。bridgeやproviderが
exception textから`E`を推測しません。defectは`recover`、`mapError`、retry-on-typed-failureへ入りません。
cancellationは`E`のconstructorでも`defect`でもなく、5.11のcooperative cancellationとして伝播します。

## 15.27 Cancellation通知と競合

operation runは`running`から一つのterminal stateへだけ遷移するlinearization pointを持ちます。

- valid result / defectが先にterminal stateをcommitした後のcancel requestは、その完了結果を変更しません。
- cancel requestが先にcancellationをcommitした場合、後続result / throw / rejectionをcaller outcomeにしません。
- bridgeはcooperative operationのprovider cancellation hookをrequest後に高々一回呼びます。重複cancelはno-opです。
- cancellation後のhost Promiseはunhandled rejectionにせず最後までobserveし、late completionとしてdiscardします。
- acquireがcancellation後に成功した場合は、handleを公開せずreleaseを完了してからdiscardします。

「同時」はwall-clock時刻で決めず、bridge terminal stateへの最初のcommitで一意に決めます。late defectは既に決まった
typed outcomeへ変換せずdiagnostic noteへ保持します。ただしlate acquireで必要なrelease defectはscope cleanup defectとして
扱い、resourceを黙って失いません。

`cancellation: unavailable`のoperationではbridgeは存在しないhost abortを捏造しません。Effect outcomeはcancel requestで
cancellationをcommitできますが、host Promiseをsupervised taskとしてobserveし続けます。late success / failureは捨て、
late resource successだけはreleaseします。このsupervision自体を新しいunscoped Fiberとしてapplicationへ露出しません。

## 15.28 Resource acquireとhandoff

Contractで`kind: resource`のoperationは、valid handle取得とcurrent scopeへのfinalizer登録をcancellationに対してatomicに
行います。次のどちらかだけが起きます。

1. acquireが失敗 / defect / cancellationし、公開handleも登録済みfinalizerもない。
2. handleが成功し、対応release finalizerが登録済みでuseへ渡る。

provider内部で複数host resourceを取得してからhandleを返す場合、公開前のpartial initialization stateはprovider自身が
逆順にcleanupします。bridgeは受け取っていないtokenを推測してcloseしません。partial cleanupのthrow / rejectionは元の
acquire failureへtyped errorとして混ぜずdefect metadataへ残します。

公開handleの`close` Effectはidempotentです。最初のcloseだけがprovider releaseを正確に一回開始し、並行または後続closeは
同じ完了を待つか既完了Unitを返します。close開始後にそのhandleで新operationを開始するとresource-closed defectです。

## 15.29 Scope cleanupとshutdown順序

releaseはuseのsuccess、typed failure、defect、cancellationのすべてで走り、一つのscope内では登録のLIFO順です。
resourceにchild operation / resourceがある場合、shutdownは次の順です。

1. 新規operation受付を停止する。
2. 未完了childへcooperative cancellationを要求する。
3. childのlate completionとchild finalizerを待つ。
4. parent provider handleをreleaseする。
5. parent scopeを閉じる。

HTTP serverはrequest childrenを止めてからlisten handleを閉じ、database poolはcursor、checked-out connection、poolの順に
閉じます。filesystem handle単体でも同じscope規則を使います。process shutdownはroot scopeへのcancellationで開始し、
11.1のgrace period内はこの順序を変えません。forced terminationだけが保証外です。

finalizerはtyped failureを持ちません。releaseがthrow / reject / invalid resultで失敗しても残りのfinalizerを実行し、最初の
cleanup defectをprimary、後続cleanup defectをordered notesにします。useのtyped failureよりcleanup defectを優先しますが、
元のoutcomeをcause / noteとして保持します。この規則は5.11と同一で、providerのclose APIに合わせて逆転しません。

## 15.30 Causal metadata

bridgeはprovider identity、service / operation identity、Contract / backend ABI version、source call range、run ID、lifecycle
stage（`acquire | use | cancel | release`）、host causeをdefect metadataへ付けます。providerはSeseragi source rangeを
捏造せず、generated bridgeがcompiler metadataから対応付けます。host stackはcross-language frameとして保持し、typed failureの
公開payloadへ埋め込みません。

## 15.31 異なるlifecycleの検証

- Clock `sleep`: resourceを持たないcold one-shotで、timer cancellationを高々一回通知します。
- filesystem `openRead`: cancel不能なhost openがlate successした場合も、file handleをreleaseしてから捨てます。
- HTTP server `listen`: acquireしたserver handleをscopeへatomic登録し、shutdown時はrequest childrenのcleanup後に閉じます。
- PostgreSQL pool: partial acquireはproviderが接続を逆順cleanupし、公開後はcursor / connection / poolの親子順を守ります。

one-shotとlong-lived resource、cancel可能 / 不可能、単一handle / child graphを同じterminal outcomeとscope規則で表せます。
retry、timeout、protocol engine、process-wide manager、leak detector実装、Stream backpressureは本contractへ混ぜません。

## 15.32 Lifecycle schema 1の拒否条件

consumerはunknown field、cold construction以外、run中の複数provider start、terminal outcomeの重複commit、cancellationの
typed failure化、重複cancel notification、late completionの未観測、late acquire handleの未解放、non-idempotent close、
success / failure / cancellationでreleaseを省くこと、scope内FIFO cleanupをcontract違反として拒否します。

## 15.33 Provider callback / stream contract

host callback、subscription、body chunk、cursor rowをprovider固有objectのまま公開せず、15.17のvalue boundaryと
10.12の`Stream<R, E, A>`へ接続します。machine-readableな最小contractは
`examples/spec/artifacts/provider-stream-schema-1/core/contract.json`、identityは
`seseragi/provider-stream`、schema / contract versionは1です。

このcontractはproviderとshared bridgeのevent protocolだけを所有します。Streamの公開combinator、ordering、failure、
resource semanticsは10.12、Signal subscriptionは5.15が正本です。providerがStream / Signal / Subscriptionのruntime内部表現を
importして直接構築しません。

## 15.34 one-shot callbackとmulti-shot callback

host callbackは登録前にkindを固定します。

- one-shot callbackは正確に一件のterminal callbackを受けます。callback APIを15.19のone-shot Promise resultへadaptする
  場合に使い、複数回呼ばれれば最初だけをcommitして後続をprovider protocol defectとして記録します。
- multi-shot callbackは0件以上の`next`の後に、`complete`、declared typed failure、defectのいずれか一件だけで終了します。
  terminal後の`next`や二件目のterminalはcallerへ届けず、observeしてdiscardします。

callbackが一件か複数件かを実行中の回数から推測しません。one-shot operationをmulti-shot subscriptionとして公開したり、
multi-shot callbackの最初のeventだけをPromiseへ変換して残りをleakさせたりしてはなりません。

## 15.35 登録と解除

bridgeはhost registerを呼ぶ前にcallback receiver、terminal state、正のcapacityを持つregistration queueを準備します。
hostがregister中に同期callbackを呼んでも取りこぼさず、registration successをcommitするまではapplication consumerへ
deliveryしません。

registrationがtyped failure、defect、cancellationで終わった場合は、得られたdetach tokenがあれば解除し、queue済みeventを
discardしてSubscriptionを公開しません。registration successとscope finalizer登録のhandoffは15.28と同じくatomicです。

unsubscribeはidempotentなEffectで、host detachを正確に一回開始します。consumer cancellation、Stream terminal operationの
早期終了、scope終了はいずれも新規demandを止め、unsubscribeし、bufferを破棄してから終了します。unsubscribe後のhost
callbackもreceiver自体はobserveしますが、decodeやapplication callbackを再開せずlate eventとしてdiscardします。

## 15.36 Demandと最小backpressure

provider stream bridgeのdemandは正の整数countです。outstanding demandはoverflowを検査した非負整数として保持し、
`next`を一件deliveryするたび一件減らします。

- pull sourceはoutstanding demandを超えてeventをemitできません。HTTP body readとdatabase cursor fetchは、downstreamの
  demandが0なら新しいhost read / fetchを開始しません。
- push sourceはhostを完全停止できない場合があるため、公開wrapperが正の有限capacityとoverflow policyを明示してから
  registerします。unbounded queueはありません。
- providerがpause / resumeを正確に実装すると宣言した場合だけ、満杯時にproducerをsuspendするlossless modeを使えます。
  callback threadを任意にblockしてsuspendを捏造しません。

producerの通常completeではbufferをFIFOでdrainしてから完了します。producer typed failure / defectはbuffer値より優先し、
bufferを破棄してterminalを通知します。この規則は10.12のbuffer semanticsと一致します。

## 15.37 Overflowとprotocol violation

capacity到達時の選択肢は公開APIが明示した次だけです。

- lossless suspend: providerがpause / resumeを提供する場合。
- drop oldest / latest: application-facing APIがlossy strategyを明示した場合。
- fail: service Contractのfailure typeがBufferOverflow相当を宣言した場合だけtyped failure。

providerがdemand超過eventを送る、capacityを無視する、不正なevent envelopeを送る、terminal後に無制限に送信し続けることは
provider protocol defectです。宣言にないoverflowをapplicationのtyped failureへ追加しません。逆に、公開Contractが通常の
backpressure overflowを回復可能failureとして宣言したなら、bridge都合でdefectへ格上げしません。

## 15.38 Producer / consumer cancellation

consumer cancellationはoutstanding demandを0にし、未開始pullを起動せず、開始済みhost operationとsubscriptionへ
cancellation / unsubscribeを高々一回通知します。bufferはdiscardし、late event / terminalは15.27と同じくobserveして
caller outcomeへ入れません。unsubscribe中のdefectはcleanup defectとして保持します。

producerが通常completeまたはtyped failureで終われば、consumer側の未使用demandは消滅します。producer terminalが先に
commitした後のconsumer cancelはterminalを変更しません。consumer cancelが先なら後続producer terminalはlateです。
providerがconsumerのStream scopeを越えてcallbackを保持することを禁止します。

## 15.39 Stream / Signalへの変換責任

providerはABI event envelopeとhost detach / demand hookだけを実装します。shared bridgeがcallback linearization、value
decode、bounded queue、demand accounting、unsubscribeを所有し、std / package wrapperがそれを公開`Stream`または`Signal`へ
変換します。

Signalへ変換するwrapperは5.15のcurrent value、transaction、observer serializationを守り、provider callbackを直接Signal
subscriberとして登録しません。Streamへ変換するwrapperは10.12のcold再実行、failure type、operator semanticsを守ります。
同じStream descriptionを二度runすれば別subscription / scopeを作り、provider subscriptionを共有しません。

## 15.40 Capability境界

- HTTP request / response body: pull modeで一demandにつき高々一つのcopied Bytes chunkをreadします。full HTTP framingや
  compressionはprovider / protocol layerの責務で、Stream contractへ入れません。
- browser File upload: DOM adapterはnative Fileをopaque `std/web/file::File`へ包み、readerは一demandにつき最大64 KiBを
  copyします。portable multipart encoderは`http.Body`だけを受けるため、HTTP coreやproviderへnative File / Blob /
  FormDataを渡しません。browser Fetchのrequest Streamは`duplex: half`を明示し、hostが要求するTLS / HTTP2 transport
  条件を満たさない接続は`HttpConnectionFailure`です。Fetchがnegotiated versionを公開しなければ
  `HttpVersionUnknown`としてresponse eventを継続し、既知versionを捏造しません。
- PostgreSQL cursor: row demandに従ってfetchし、cancel / early terminationでcursor handleをcloseします。row decode failureは
  declared database failureまたはboundary defectとして分類します。
- SSE: `std/http.exchange`のpull Streamをportable parserへ渡すため、追加callback queueを持ちません。
  event blockごとの`DecodeLimit`でbufferを有限にし、reconnectはapplication policy、Last-Event-IDは明示request headerです。
- WebSocket: message callbackの登録・解除・bounded deliveryだけを表し、handshake、frame、ping、close code、fan-outは
  future protocol contractです。

HTTP body、SSE、database cursorでlossless demandが成立し、停止できないWebSocket callbackには有限bufferを要求できます。
この共通部分を固定することは、高度なreplay / fan-out、transport固有flow control、distributed backpressureを
現在実装したことを意味しません。

## 15.41 Stream schema 1の拒否条件

consumerはunknown field、callback kind未宣言、one-shotの重複callback、multi-shot terminal後event、非atomic registration、
non-idempotent unsubscribe、0 / 負 / unbounded capacity、pull demand超過、未宣言dropping / failing policy、late event再delivery、
providerによるStream / Signal内部値の構築をcontract違反として拒否します。

## 15.42 Portable surfaceとtarget extension

portable serviceは`std/http/server::HttpServer`のようなtargetを含まないcanonical identityと
`portability.kind: portable`を使います。target extensionはportable Contractへoperationを足さず、
`std/http/bun::BunHttpServer`のようなtarget segmentを含む別service / moduleから明示importします。そのoperationは
`portability.kind: target-extension`と同じ`target`を持たなければなりません。

portable markerなのにservice moduleが`bun` / `node` / `browser`等のtarget namespaceを含む場合、またはextension markerの
targetがmodule identityにない場合、Provider Contract validatorが拒否します。
`provider-contract-schema-1/bun-http-extension`はこの機械検査を固定します。

source / interface / build metadataはimport closureからpackage portabilityを導出し、portableまたはsorted target集合として
表示します。宣言だけでportableを名乗れません。target extensionをpublic exportするlibraryはそのtarget集合をconsumerへ
伝播し、別target buildではimport rangeを指す事前diagnosticにします。provider identityやABI entryはapplication importへ
現れません。

## 15.43 独立したversion role

次のversionは交換可能ではありません。

- artifact schema: JSON fieldの読み方。consumerが対応するschema majorだけを読む。
- service Contract: operationと意味。same majorかつprovider minorがrequired minor以上。
- backend ABI: TypeScript / Rust（15.57）等のbackendのvalue / call shape。major完全一致。
- runtime package:実装SemVer、source identity、content digestをlockfileでexact固定。
- compiler: artifact producer / consumer feature supportを明示handshake。

package SemVerやcompiler versionから他のversionを推測しません。handshake順はartifact schema、target extension、service
Contract、backend ABI、runtime package、compiler feature、provider conformanceです。前段不一致でentryを評価せず、
後段fallbackで別providerを黙って選びません。
exact選択結果は11.11のcanonical `seseragi.lock` `[[providers]]`に統合し、Provider専用の
第二lockfileを作りません。

## 15.44 Additive / breaking change

同じmajorでadditiveなのは、旧consumerが意味を誤読しないoptional artifact metadata、新しい別target extension、既存operationを
変えないservice minor operation追加、既存semanticsを具体化するconformance case追加です。

operationの削除 / rename、logical input / success / failureやterminal outcome変更、cancellation / cleanup / backpressure保証の
弱化、ABI value / call shape変更はbreakingです。新required JSON fieldを同schema majorへ追加することもbreakingで、closed
schemaをoptional扱いして回避しません。breaking changeは該当Contract / ABI / schema majorを上げます。

## 15.45 Handshake diagnostic

既存`SES-K0204 provider.contract-mismatch`と`SES-K0205 provider.abi-mismatch`に加え、次を使います。

| code | label | 条件 |
| --- | --- | --- |
| `SES-K0209` | `provider.extension-mismatch` | importしたtarget extensionと選択targetが不一致 |
| `SES-K0210` | `provider.runtime-mismatch` | locked runtime package identity / digestがartifactと不一致 |
| `SES-K0211` | `provider.compiler-mismatch` | compilerがrequired producer / consumer featureを未対応 |
| `SES-K0212` | `provider.conformance-mismatch` | required conformance profile / resultが不足またはstale |

payloadは全version identity、required / actual、provider / target、manifest / lock / artifact path、source import rangeを保持します。
どのmismatchもapplication開始前にexit code 2で停止します。

## 15.46 Provider conformance case model

provider conformance profileは最低でもsuccess、declared typed failure、defect、cancellation、cleanup、concurrent operation、
invalid boundary value、target mismatch、ABI mismatch、provider ambiguityを独立caseとして持ちます。caseはContract operation
identity、seed / virtual time、input、expected event trace / terminal、cleanup後active handle数を記録できます。

型のshapeだけ一致しても、cancel後event、cleanup漏れ、demand超過、failure / defect混同があれば不適合です。すべての
capability実装をこのsliceで作りませんが、後続runnerが同じcase identityと結果分類を使えるclosed modelを
`provider-compatibility-schema-1/core`で固定します。

## 15.47 Backend差し替え

BunとNodeは同じProvider Contract / application APIを使い、provider manifest entryとTypeScript runtime packageだけを
差し替えます。native backendも同じContractとapplication APIを使い、backend ABIだけをRust Provider Runtime ABI v1
（15.54〜15.62）へ差し替えます。どのbackendを追加する場合も新backend ABI projectionを定義し、service identity、
Effect / Stream意味、application importを変更しません。target extensionを使うsourceだけは明示target dependencyを
持つため、portable sourceと同じだとは表示されません。

Wasm用のbackend ABIを今定義・実装すること、registry migrationやcertification serviceを運用することは対象外です。

## 15.48 Compatibility schema 1の拒否条件

consumerはportable / extension markerとmodule identityの不一致、handshake順の変更、version roleの混同、breaking changeの
minor扱い、required conformance case欠落、runtime digest不一致、backend差し替えでapplication Contract identityが変わることを
拒否します。

## 15.49 8 capabilityによる最終検証

確定した4層を性質の異なるserviceへ適用した結果を次に固定します。

| capability | std / package application API | Provider Contract operation | TypeScript ABI / bridge | provider |
| --- | --- | --- | --- | --- |
| Clock | `std/clock.now` / `sleep` | `std/clock::Clock#now` / `#sleep` | Unit / Instant codec、Promise result、cancel race | monotonic clock / timer |
| HTTP client | `std/http.sendBytes` / `sendEmpty` | `std/http::HttpClient#exchange` | closed record、copied Bytes、bounded body集約、subscription cancellation | streaming fetchまたはexternal client |
| HTTP server | `std/http/server.listen` / `serveOnce` / `close` | `std/http/server::HttpServer#listen` / `#close` | callback queue、opaque handle、child cleanup | listener / response writer |
| Navigation | `std/web/navigation.current` / `push` / `replace` / `locationSignal` | `std/web/navigation::Navigation#current` / `#push` / `#replace` / `#nextChange` | copied URL、typed same-origin failure、cancellable one-shot | browser location / history / popstate |
| Storage | `std/web/storage.get` / `set` / `remove` / `clear` / `keys` | `std/web/storage::Storage#get` / `#set` / `#remove` / `#clear` / `#keys` | explicit area、copied String、lookup codec、typed host failure | browser localStorage / sessionStorage |
| filesystem | `std/fs` path / metadata / read / write / directory / temporary API | `std/fs::FileSystem` Contract 1.1 file / directory / metadata / mutation / temporary operations | named codec、copied Bytes、owner-checked file / directory / temporary handle | filesystem / descriptor / temporary tree |
| PostgreSQL | `seseragi/postgres` package API | `seseragi/postgres::Postgres`のpool / query / transaction / cursor operations | driver value codec、opaque handle、row demand | external driver adapter |
| SQLite | `seseragi/sqlite` package API | `seseragi/sqlite::Sqlite`のopen / query / execute / transaction operations | SQLite value codec、connection-owned handle、copied row | built-in SQLite driver adapter |

Clockは小さいvalue / cancellation、filesystemはopaque resource、PostgreSQLはstd外packageとexternal dependencyを反証例に
し、SQLiteは単一connectionと組み込みdriverを反証例にするため、共通modelはHTTP objectやBun APIへ過適合していません。通常application APIにBunProvider / NodeProvider、entry
module、ABI identityは現れず、manifest / toolchainがproviderを選びます。

各例はmissing / ambiguous / target / Contract / ABI mismatchを15.14 / 15.45で開始前に拒否し、success、typed failure、
defect、cancellation、cleanup、concurrency、invalid value、mismatch、ambiguityのconformance caseへ写像できます。
machine-readableな対応表と実装handoffは`provider-design-validation-schema-1/system/validation.json`です。

この表の左列とContract operationは同じnamespaceではありません。たとえばHTTP small-response wrapperは
`sendBytes`と`sendEmpty`は`HttpClient#exchange`を集約し、各body chunkを保持する前に指定された
`HttpBodyLimit`を検査します。超過時は`HttpResponseBodyLimitExceeded`を返してsubscriptionを終了し、
response全量の読み込み後にだけ制限を検査する実装にはしません。標準native providerの既知Content-Encodingは
backpressureを保ってstreaming decodeし、decode後のbyte数でこの上限を検査します。browserはFetchのdecode済み
bodyを使います。filesystem wrapperは複数回のopen / read / closeを
組み立てます。`std/http.exchange`のbody Streamはone-shot `#send`の別名ではなく、15.33〜15.40を満たす
subscription operationを使います。初期検証用`acme/postgres` identityは
application package実装時に`seseragi/postgres`へ移行し、標準`Database` application APIは導入しません。

標準Node HTTP server providerは、request bodyを1 requestあたり既定8 MiBまで受信します。
`Content-Length`の宣言と実際の受信byte数の両方を確認し、超過時はapplication handlerを呼ばず
413を返して接続を終了します。Bun providerはBunのnative上限を使い、固定toolchainのBun 1.4.4では
128 MiBです。これらはhost providerの受信制限であり、全接続の合計memory quotaではありません。

Bun HTTP/1 clientの応答metadataは、status lineを含む各header blockとtrailer blockをそれぞれ
16 KiB、chunk sizeとextensionの行を1 KiB、最終応答までのinformational responseを16件に制限します。
区切りがまだ届いていない入力にも制限を適用し、超過時は`HttpProtocolFailure`でsocketとrequest bodyを
終了します。bodyそのものはStreamのdemandと、集約時に指定された`HttpBodyLimit`で管理します。

PostgreSQLの実装sliceは`pg`と`pg-cursor`をhost packageとしてmanifestへ宣言し、wire protocolを所有しません。
`seseragi/postgres::Postgres` Contractはpool、transaction、cursorを別のopaque resourceとして扱い、query / fetchのrowをclosed logical
recordへcopyします。driver rejectionは`QueryError`へ写像し、未宣言のDateやclass instance等がrowへ現れた場合はtyped
failureではなくresult boundary defectです。cancellation、明示close、provider shutdownはいずれもcursor close、checked-out
connection release、pool endの順を守り、各releaseを一回だけ実行します。

SQLiteの実装sliceは`seseragi/sqlite::Sqlite` Contractでmemory / file database、parameterized query / execute、
`BEGIN IMMEDIATE` transactionを扱います。lock contentionはtyped `BusyFailure`、その他のdriver errorは
`DriverFailure`へ写像し、Bytesとrowを境界でcopyします。同期driver callの途中interruptは保証せず、cancellation前後の
観測とtransaction rollback、database closeを一回だけ実行します。Cursor / Streamは`std/stream`完成後の別sliceです。

## 15.50 実装Epicへの依存順handoff

実装はContract artifact foundation、manifest / resolution、TypeScript ABI bridge、target diagnostic、runtime provider package
boundary、最小Clock provider、HTTP server縦slice、HTTP clientとNode差し替え、filesystem resource、PostgreSQL external
driver、conformance / authoring guideの順に分割します。前段の共通基盤を後段capabilityへ重複実装しません。

この順序はprotocol engine自作、full streaming / WebSocket、Wasm provider、本番registryを現在scopeへ含めません。

native providerは、TypeScriptの基盤の後に次の順で実装します。

1. 仕様: Rust Provider Runtime ABI v1、Rustのmanifest、nativeのcatalog、lockとreceipt（15.54〜15.62）
2. nativeの組み込みhostのcatalog化: 振る舞いを変えずに、選択と診断をnativeに通す
3. `seseragi-provider-abi` crateと、生成したprogramからの呼び出し
4. 最初の外部のRust provider

2により、nativeはroot manifestの`[providers]`とcommand lineの選択をcatalogに通し、15.14の診断で拒否します。
3が入るまで、nativeで選べるproviderはcatalogの組み込みproviderだけで、provider artifactを持つpackageは
`SES-RUST-0001`で拒否します。nativeの選択は`seseragi lock update`がlockへ記録し、nativeのbuildは食い違うlockを
`SES-K0102`で拒否します。lockに記録するのはroot manifestの選択とtoolchain defaultで、一回のbuildの`--provider`による
上書きは含めません。build metadataのreceiptも15.62の形で、選んだserviceごとに記録します。

3のうち、次は入っています。

- `seseragi-provider-abi` crate（15.57〜15.59の値、結果、取り消し、handle、subscriptionと、bridge側の呼び出し）
- native runtimeがschedulerの外で進む操作を待つ仕組み（他のFiberを止めずに待ち、取り消しを伝え、その操作が
  落ち着くまで待つ）
- root packageの直接dependencyのRust providerを、`std/clock::Clock`、`std/entropy::Entropy`、`std/random::Random`、
  `std/child-process::ChildProcesses`、`std/fs::FileSystem`、`std/time::TimeZones`、
  `std/http::HttpClient`、`std/websocket::WebSocketClient`、`std/http/server::HttpServer`、
  `std/websocket/server::WebSocketServer`、`seseragi/sqlite::Sqlite`、`seseragi/postgres::Postgres`について
  候補にし、そのcrateをbuildへつなぎ、`main`の前に登録してContractと照合し、各operationをbridge経由で
  呼ぶこと
- providerのcrateがvendorしたcrates.ioのcrate（15.61）を、Cargoの前に検査し、一つのsource replacementでbuildすること

外部のChildProcesses providerの`runStreaming`は、`Attachment`を受け取るsubscriptionです（15.59）。

- 入力のStreamは、providerが`Attachment::next`を呼ぶたびに、schedulerの上で一件ずつpullします。providerの
  handlerが登録中に`next`を呼んで待っても、入力は進みます。
- 出力のStreamは、pullのたびにdemandを一つ渡します。登録の時点のdemandは0です。
- providerが`Attachment::close`を呼ぶと、進行中のpullを含めて入力のStreamを取り消します。childが入力より先に
  終了したproviderは、`close`を呼びます。
- 入力のStreamがdefectで終わると、出力のStreamも同じdefectで終わります。providerは、入力の終わりとして`End`を
  受け取ります。
- Streamの取り消し、途中での終了、scopeの終わりでは、入力を閉じてから`unsubscribe`を呼び、戻るまで待ちます。
  providerは、childをreapしてから`unsubscribe`から戻ります（10章）。
- 登録、demand、unsubscribeはschedulerのthreadの外で呼ぶので、providerが待っても他のFiberは進みます。

外部のHttpClient providerでは、`std/http.sendBytes`、`sendEmpty`、`exchange`のどれも`exchange`のsubscriptionを
使います（15.47）。`HttpClient#send`は呼びません。送信本文は`Attachment`で渡し、入力、demand、取り消し、後始末の
規則は`runStreaming`と同じです。HTTPでは、次の規則が加わります。

- 本文は、1〜65,536 byteの`Bytes`に分けて渡します。空のchunkは渡しません。
- `Content-Length`のheaderは、runtimeが検査します。形が正しくなければ、providerを呼ばずに`HttpProtocolFailure`で
  失敗します。本文の終わりで長さが違えば`HttpRequestLengthMismatch`で、providerは入力の失敗を受け取ります。
- `HttpError`で終わったときに本文が先に失敗していれば、providerが返した`HttpError`の種類によらず、本文の失敗で
  終わります。本文の失敗を受け取ったproviderは、connectionを閉じて`Sink::failure`を呼びます。
- 本文より先に最終responseが届いたproviderは、`Attachment::close`を呼んで本文を取り消し、responseを最後まで
  渡します。
- `sendBytes`と`sendEmpty`の本文の上限は、chunkを保持する前にruntimeが検査します。超えればsubscriptionを
  unsubscribeします。
- providerは、connectionを閉じるかpoolへ戻してから`unsubscribe`から戻ります（10章）。
- providerはcontent codingをdecodeしません。`sendBytes`と`sendEmpty`は、組み込みのclientと同じく、
  圧縮されたresponseの本文を`HttpProtocolFailure`にします。

ネイティブの既定の HttpClient は、15.55 の公式プロバイダーです。`http://` と `https://` に対応しています。
TLS は 1.2 と 1.3 を使います。TLS に必要な機能が CPU にないときは、`https://` を `HttpTlsFailure` にします。
x86_64 では AES、PCLMULQDQ、BMI1、BMI2、ADX、AVX、AVX2、aarch64 では NEON、AES、PMULL、SHA-2 の命令が必要です。

既定の WebSocketClient も 15.55 の公式プロバイダーで、`ws://` と `wss://` に対応しています。TLS の版と CPU の条件は
HttpClient と同じです。`wss://` の接続に失敗したときは `WebSocketConnectionFailed` を返し、暗号化せずに接続を
試みることはありません。
既定の WebSocketClient の `closeConnection` は、close frame を書き終えてから戻ります。相手がデータを受け取らず、
5秒以内に書き終えられなければ、接続を切って戻ります。取り消した `sendText` と `sendBytes` の接続も同じです。
close frame を書いてから30秒の間に相手が close を返さなければ、接続を切ります。`messages` は code 1006 の
`RemoteClosed` で終わります。
外部の provider は `https://` と `wss://` の URL も受け取るので、TLS を自分で扱えます。

外部のWebSocketClient providerでは、TypeScriptのclientと同じく、`connect`でconnectionのhandleを得て、すぐに
`protocol`で選ばれたsubprotocolを読みます。`sendText`と`sendBytes`は`send`、`closeConnection`とscopeの終わりの
解放は`closeConnection`で、どちらも最初の一回だけがproviderへ届きます。close後の`sendText`と`sendBytes`は
`WebSocketClosed`で失敗します。handleはclose後も残し、後から開いた`messages`のStreamも、providerが返す相手の
closeで終わります。

`messages`のStreamは、`receive`のsubscriptionです。subscriptionはStreamのscopeのresourceで、pullが取り消された
ときや失敗したときもunsubscribeします。bridgeは、最初にreceive bufferより一つ多いdemandを渡し、値を一つ渡すたびに
一つ足します。pullが待っていない間はbufferの数まで溜まり、待っているpullはもう一つ受け取ります。pullの始めに
bufferより多いmessageが溜まっていれば、組み込みのhostと同じく`WebSocketBufferOverflow`でStreamが失敗し、connectionを
1008で閉じます。相手のcloseはmessageの数に入れません。失敗やdefectが届いたら、まだ渡していない値は捨てます。subscriptionの登録、demand、unsubscribe、
closeはschedulerのthreadの外で呼ぶので、providerが待っても他のFiberは進みます。一つのconnectionで同時に開ける`messages`は
一つで、二つ目は組み込みのhostと同じdefectになり、providerへは届きません。取り消しの
後に開いたconnectionは`closeConnection`で閉じます。サーバー側で受け入れたconnectionは、組み込みのhostのままです。

外部のFileSystem providerでは、`std/fs`の関数を、TypeScriptの`std/fs`と同じくContractのoperationの組み合わせで
実行します。たとえば`readBytes`は、`openRead`、空のbytesまでの`read`の繰り返し、`close`です。runtimeは、得た
handleを、後のoperationの入力でproviderへ貸し出し（15.59）、失敗や取り消しの後も`close`まで済ませます。取り消しの
後に成功したresourceも`close`します。そうした解放のdefectは、失敗や取り消しより優先する後始末のdefectです（15.27、15.29）。providerの`FileError`の`code`は、組み込みのhostと同じ規則で`FileSystemError`の
`kind`になります。今は`exists`、`metadata`、`symlinkMetadata`、`canonicalize`、`readBytes`、`readTextUtf8`、
`writeBytes`、`writeTextUtf8`、`createDirectory`、`createDirectories`、`removeFile`、`removeDirectory`、`move`、
`writeAtomic`、`readChunks`、`writeChunks`、`list`、`withTemporaryDirectory`、`withTemporaryFile`、つまり`std/fs`の
すべての関数を実行します。`readChunks`、`writeChunks`、`list`、`withTemporary*`のresourceの取得と解放、Streamのpull、
後片付けは組み込みのhostと同じ組み立てで、各段だけをproviderで行います。fileは`openRead`、`openWrite`、`read`、
`write`、`flush`、`close`、directoryは`openDirectory`、`readDirectory`、`closeDirectory`、一時file / directoryは
`createTemporary`、`temporaryPath`、`cleanupTemporary`です。

外部のHttpServer providerでは、`listen`でrequestのhandlerをcallbackとしてproviderへ貸します（15.59）。providerは
listenerを持ち、requestを渡して応答を書きます。渡されたrequestは、組み込みのhostと同じdispatcherとrequestのscopeで
handlerを実行します。そのため、request scope、handlerのdefectへの500、close時の取り消しと待ち合わせの順序（15.53）は
組み込みのhostと同じです。

- 応答の全体は、request scopeが閉じた後に渡します。
- `streamResponse`のbodyは、chunkを一つずつ渡します。providerが次をpullすると、前のchunkを書き終えたことになり、
  そこでStreamの次のpullへ進みます。
- providerが応答の終わりの前にrequestを手放すと（clientが去ったときなど）、そのrequestのhandlerを取り消します。
  まだhandlerを始めていなければ、始めません。
- `close`とscopeの終わりの解放は、requestがすべて終わった後に`close`を一回だけ呼びます。その前に貸したcallbackを
  取り消すので、後から渡されたrequestは応答なしに終わります。
- 取り消しの後に始まったserverは、requestを受けずに`close`で閉じます。その解放のdefectは後始末のdefectです
  （15.27、15.29）。
- port、hostnameがTypeScriptのbridgeの検査に通らなければ、inputのdefectです。
- requestをcodecが受け付けなければ、そのrequestだけのdefectとしてdiagnosticを出し、応答なしに終えます。serverは
  そのまま次のrequestを受けます。

外部のWebSocketServer providerでも、`listen`でconnectionのhandlerをcallbackとして貸します。providerはlistenerと
opening handshakeを持ち、受け入れたconnectionのhandleとsubprotocolを渡します。

- 渡されたconnectionのhandlerは、組み込みのhostと同じdispatcherで実行します。
- connectionの`messages`、`sendText`、`sendBytes`、`closeConnection`、`selectedProtocol`は、外部のWebSocketClient
  providerのconnectionと同じ組み立てで、serverのContractの`receive`、`send`、`closeConnection`を呼びます。
- handlerが終わると、応答で伝えます。完了なら`Unit`、失敗か取り消しなら応答なしです。providerは、TypeScriptの
  hostと同じく、それぞれ1000と1011でconnectionを閉じます。
- `closeServer`とscopeの終わりの解放は、`closeServer`を一回だけ呼びます。providerは開いているconnectionを1001で
  閉じ、handlerの終わりを待ちます。runtimeは、その間もhandlerを進め、終わった後でdispatcherを止めます。
- 取り消しの後に始まったserverは、handlerを実行せずに`closeServer`で閉じます。その解放のdefectは後始末のdefect
  です（15.27、15.29）。
- 組み込みのhostが拒むoptionsは、同じdefectです。

`std/random`の`choose`と`shuffle`は、Contractの`chooseIndex`と`shuffleIndices`に値の個数を渡し、返った位置で値を
選び、並べ替えます。範囲の外の位置や、並べ替えになっていない位置の列は、boundaryの違反です。


## 15.51 設計監査結果

4層責任、backend非依存Contract、TypeScript ABI、manifest / resolution / diagnostic、Effect / failure / cancellation / cleanup、
Stream / callback / backpressure、portable extension、version / conformance、5 capability適用のすべてに規範本文とclosed fixtureが
あります。共通schema変更を必要とする反例は残らず、実装Epicは上の依存順で開始できます。

provider実装を追加するときのartifact、entry、probe、共通profileへの接続手順は
[`docs/PROVIDER_AUTHORING.md`](../PROVIDER_AUTHORING.md)に定めます。実行可能なprofileは
`provider-conformance-profile-schema-1/core/profile.json`で固定し、successからambiguityまでのcaseに加えて、
cleanup後のactive handleを直接観測する`leak` caseを要求します。

## 15.52 application capability再基準化

Provider System実装後に10章、13章、関連fixtureを再監査し、application surfaceからProvider Contractへ
投影する規則を10.2へ集約しました。監査で解消したドリフトは次です。

- HTTP client requirementは実装・Contractと同じ`{ httpClient: HttpClient }`へ統一し、旧`http` fieldを廃止した。
- Clock operationをpure time value moduleから`std/clock`へ分離し、`now` / `sleep`のtyped failureをContractと
  同じ`Never`にした。timer障害やinvalid boundary valueはdefect、sleep中断はcancellationである。
- 最終監査artifactの`applicationApi`と`contract`を別identityとして検査し、service member名をapplication APIと
  呼ばないようにした。
- filesystemの`FileError`から`FileSystemError`へのcontext付加、HTTP small-response wrapper、server handler、
  PostgreSQL package wrapperはapplication層の責務であり、providerが公開型を構築しないことを確認した。
- Stream、callback、resource、browser-only capability、TypeScript foreign bindingは既存の共通lifecycle / target /
  interop境界を再利用し、個別moduleがPromise、AbortSignal、host handle、provider identityを公開しない。

未実装surfaceへ仮のContract operationを予約しません。process I/O、追加database package等は、
10.2のidentity・failure・resource規則に従って各実装IssueでContractを追加します。standard moduleの存在・
export・availabilityのmachine-readable SSOTは#359、
fixtureの実装状態分類は#363、target既定値とCLI overrideは#364が所有し、本再基準化で別の正本を作りません。

## 15.53 HTTP server Effectful handler bridge

`std/http/server::Handler<R, E>`はapplication APIであり、Provider Contractのoperationではありません。server境界は
`Handler<R, Never>`を受け取り、listen開始時にRのenvironmentをcaptureします。Provider Contract
`std/http/server::HttpServer#{listen,close}@1`とTypeScript Provider ABI v1は変更せず、shared runtime bridgeだけが
hostのasync callbackとrequestごとのEffect executionを接続します。Promise / await、Bun / Node request object、
provider identityをSeseragi sourceへ公開しません。

requestをacceptするたびにserver resource scopeのchildとして独立したrequest scopeを一つ作ります。request scopeは
handler execution、response write、handlerが直接またはnested scoped blockで取得するresourceを所有します。handler成功後も
response writeの完了または中断までscopeを開き、完了後はLIFOで閉じます。nested scoped blockで明示的に短くしたresourceだけは
そのblock終了時に先にreleaseします。

server closeまたはroot cancellation時は15.29を具体化して次の順でshutdownします。

1. 新しいrequestのacceptを停止する。
2. すべてのrequest scopeをcancelする。
3. handlerのlate completion、response write、request finalizerを待つ。
4. cancellation後に完成したresponseをdiscardし、hostへwriteしない。
5. listener handleをcloseする。

`serveOnce`は最初のrequestを一件claimした時点でacceptを停止し、そのrequestのresponse writeとcleanupを待ってlistenerを
closeしてから完了します。requestのaccept前にcancelされた場合はhandlerを開始しません。

同時requestは別scopeと別Effect executionで並行に進み、一件のtyped recovery、defect、cancellation、cleanupが他のrequestの
outcomeを変更しません。handlerはreentrantであることを前提とし、共有serviceの直列化や排他はそのservice自身のcontractへ
従います。server bridgeはhandlerを暗黙にserializeしません。

failure境界は次です。

| source | outcome | channel |
| --- | --- | --- |
| listener bind / acquire / start | typed failure | `HttpServerError` |
| application handler E | response | `recoverHandler`等による明示変換 |
| request decode / ABI boundary | defect | request runtime diagnostic |
| handler defect | defect | request runtime diagnostic |
| host response write failure | defect | request runtime diagnostic |
| client disconnect / server close / root cancellation | cancellation | Effect lifecycle |

handlerのEをserver typed failureへ昇格したり、defectを500 responseへ捏造したりしません。request diagnosticはprovider identity、
request run ID、lifecycle stageを15.30どおり保持しますが、host detailをpublic responseへ漏らしません。

machine-readable acceptance contractは
`examples/spec/artifacts/provider-design-validation-schema-1/system/http-server-handler.json`です。JSON decodeからDB / HTTP /
Clock等のEffectを経てJSON responseを返すchain、pure handler、明示typed recovery、並行request、server close cancellation、
request resource cleanup、late response discardを固定します。router、middleware、authentication、WebSocket / SSE protocol、
Provider engine再設計はこのcontractに含めません。`streamResponse`は同じbridge上でrequest scopeをbody transfer完了まで
延長し、HandlerのR / E合成、Provider Contract operation identity、failure境界は変更しません。

Bun / Node providerは同じContractとTypeScript ABIを実装します。target差はmanifestとhost listener adapterにだけ置き、
requestを同じlogical snapshotへ変換し、responseをhost writerへ投影します。closeでcancelされたhandlerのlate responseには
runtime-private markerを付け、providerはapplication status/bodyとしてwriteせずconnection cancellationとして完了します。
このmarkerはstandard interface、Seseragi source、Provider Contractのlogical valueへ公開しません。

## 15.54 native backendのprovider

native backendも、TypeScript backendと同じProvider Contract、manifest、選択の規則（15.10〜15.15）を使います。
違うのはbackend ABIだけで、native backendは15.57〜15.61のRust Provider Runtime ABI v1でproviderを呼びます。
service identity、Contract、Effect・取り消し・後片付けの意味（15.24〜15.41）、application sourceのimportは変えません。

12章の`--target native`は、toolchainのadapter `native-process`へ写像します。providerの`targets`に書くtarget IDは
`native-process`です。今のnative backendが扱うadapterはこれ一つです。

nativeの候補は、次の両方を満たすproviderだけです。

- `backend.family`が`rust`で、`backend.abiMajor`が`1`である。
- `targets`が`native-process`を含む。

TypeScriptのproviderを、native用の実装として読み替えません。`family = "typescript"`のproviderは`native-process`を
`targets`に書けません。`native-process`を選んだbuildで、explicit selectionがTypeScriptのproviderを指せば、
そのproviderはnativeの候補として見えないため、15.14の`provider.selection-unavailable`です。候補として見えるproviderが
targetやABIで合わなければ、`provider.target-mismatch`または`provider.abi-mismatch`です。

逆も同じです。TypeScript backendのtargetを選んだbuildで、explicit selectionが`family = "rust"`のproviderを指せば、
`provider.selection-unavailable`です。直接dependencyのproviderがこの理由で候補に入らないときは、そのproviderの
familyと`targets`を診断に示します。

本節から15.62までの規則は、native backendがprovider artifactを読む範囲を定めます。Wasmのbackend ABI、
本番registry、certification serviceは、この範囲に含めません。

## 15.55 nativeのtoolchain catalog

native runtimeに組み込んだhostも、catalogのproviderです。toolchainは、組み込みで実装する各serviceを
`seseragi/runtime-native#<kebab-name>`の`provider.json`として、`native-process`のtoolchain catalogへ載せます。
各serviceについて、catalogの組み込みproviderがtoolchain defaultです。

| service | toolchain default |
| --- | --- |
| `std/clock::Clock` | `seseragi/runtime-native#clock` |
| `std/fs::FileSystem` | `seseragi/runtime-native#filesystem` |
| `std/child-process::ChildProcesses` | `seseragi/runtime-native#child-process` |
| `std/random::Random` | `seseragi/runtime-native#random` |
| `std/entropy::Entropy` | `seseragi/runtime-native#entropy` |
| `std/http::HttpClient` | `seseragi/runtime-native#http-client` |
| `std/http/server::HttpServer` | `seseragi/runtime-native#http-server` |
| `std/websocket::WebSocketClient` | `seseragi/runtime-native#websocket-client` |
| `std/websocket/server::WebSocketServer` | `seseragi/runtime-native#websocket-server` |
| `std/time::TimeZones` | `seseragi/runtime-native#timezones` |

組み込みproviderの`entry.crate`は、toolchainが同梱するpackage `seseragi/runtime-native`の中のcrateを指します。
`HttpClient`と`WebSocketClient`の公式providerは`native-clients`、ほかの組み込みproviderは`native-runtime`にあります。
`native-clients`は、選択した公式providerを使うprogramだけがリンクします。依存するcrateのソースもtoolchainが
同梱するので、ビルドはネットワークを使いません。

`HttpClient` と `WebSocketClient` を差し替える単位は、それぞれのサービス全体です。
通信路だけをプロセス全体に登録する API は公開しません。TLS はツールチェーンに同梱する
上表の公式プロバイダーが担当し、外部の実装と同じ Rust ABI v1（15.57〜15.59）を通します。
`seseragi-native-runtime` は TLS のクレートに依存せず、プロバイダーに接続を貸し出しません。
実装の対応範囲は 15.50 に示します。

TLS を使う両サービスのプロバイダーは、外部の実装も含め、既定ではツールチェーンに同梱した
認証局の一覧だけを信頼します。一覧はランタイムパッケージの版に固定します。
OS の証明書ストアと環境変数 `NODE_EXTRA_CA_CERTS`、`SSL_CERT_FILE`、`SSL_CERT_DIR` は既定では参照しません。
証明書の検証や TLS ハンドシェイクに失敗した場合、`HttpClient` は `HttpTlsFailure`、
`WebSocketClient` は `WebSocketConnectionFailed` を返します。

`seseragi/runtime-native#clock-sleep`は、`sleep`だけを提供するClockの組み込みproviderです。catalogには載りますが、
defaultではありません。

catalogへ載せても、組み込みhostの振る舞いは変えません。変わるのは選択の経路だけです。

- 15.11〜15.14の選択と診断が、nativeでもTypeScriptと同じ順で働きます。
  - explicit selection、toolchain default、一件だけのcompatible候補の順に選びます。
  - missing、ambiguous、mismatchの診断も同じです。
- root manifestの`[providers]`で、組み込みhostの代わりに直接dependencyのproviderを選べます。

Console、Stdin、Process、Loggerは、今までどおり12章のtarget registryが扱うserviceです。provider artifactは使いません。

command lineの`--provider <service>=<provider>`は、root manifestの`[providers]`と同じexplicit selectionです。
両方が同じserviceに別のidentityを指定した場合は、どちらも優先せず、provider resolutionの前にexit code 2で
拒否します。

## 15.56 Rustのprovider manifest

Rustのproviderも、15.10と同じ`provider.json`を使います。`backend`と`entry`だけがTypeScriptと違います。

```json
{
  "schema": 1,
  "kind": "runtime-provider",
  "identity": "acme/rustls-http#http-client",
  "service": "std/http::HttpClient",
  "contractVersion": { "major": 1, "minor": 0 },
  "backend": { "family": "rust", "abiMajor": 1 },
  "targets": ["native-process"],
  "entry": {
    "crate": "native/http-client",
    "export": "provider"
  },
  "requires": {
    "runtimeFeatures": [],
    "hostPackages": []
  }
}
```

**`entry.crate`**

- provider packageのrootから見た、Rustのcrateのdirectoryです。
- そのdirectoryは`Cargo.toml`と`Cargo.lock`を持ちます。
- `/`区切りのrelative pathで、各segmentはkebab-caseです。
- absolute path、`.`、`..`、package rootの外を指すpathは使えません。

**`entry.export`**

- crateのlibrary rootが公開する関数の、Rustの識別子です。
- 関数の形は15.58で定めます。

**`entry`のfield**

- `family = "rust"`の`entry`は、`crate`と`export`だけを持ちます。`module`は書けません。
- 逆に、`family = "typescript"`の`entry`に`crate`は書けません。
- どちらも、15.9と同じclosed objectとして検査します。

**`requires`**

- `requires.runtimeFeatures`には、native runtimeが提供するversioned feature IDを書きます。
- `requires.hostPackages`は空でなければなりません。providerのcrateが使う外部のcrateは、15.61のvendorで同梱します。

## 15.57 Rust Provider Runtime ABI v1と値

native backendでProvider Contractを実行する境界のidentityは`seseragi/provider-abi/rust`、ABI majorは`1`です。
machine-readableなclosed artifactは`examples/spec/artifacts/provider-rust-abi-schema-1/core/abi.json`を正とします。
TypeScript ABI（15.16）とは別のidentityで、majorが同じ`1`でも取り違えてはなりません。

toolchainは、このABIをRustのcrate `seseragi-provider-abi`として同梱します。crateのmajor versionはABI majorと
一致します。providerのcrateが依存できるSeseragiのcrateはこれだけです。native runtime、生成したcode、
compilerの内部crateには依存できません。

値は、runtime内部の表現を使わず、論理型（15.4）に当たる安定した列挙型`Value`で渡します。

| 論理型 | `Value` | 検査・ownership |
| --- | --- | --- |
| `unit` | `Unit` | 正確に`Unit` |
| `never` | なし | 値が現れればboundary defect |
| `primitive: bool` | `Bool(bool)` | 正確に`Bool` |
| `primitive: bytes` | `Bytes(Vec<u8>)` | 両方向でownedのcopy |
| `primitive: float` | `Float(f64)` | NaN、infinity、signed zeroのbitを保持 |
| `primitive: int` | `Int(i64)` | 2.2のsafe integerの範囲を検査 |
| `primitive: string` | `String(String)` | 正しいUTF-8のowned値 |
| `array` | `Array(Vec<Value>)` | 要素を再帰的に検査 |
| `record` | `Record(BTreeMap<String, Value>)` | 宣言したfieldだけを、ちょうど一回ずつ持つ |
| `named` | registered codecが決める | canonical type identityで選んだcodecが検査 |

named codecは、上の値に加えて次の二つを使えます。named codec以外の論理型は、この二つを作りも受け取りもしません。

- `Variant { tag: String, value: Box<Value> }`: 公開ADTのconstructorです。
- `Handle(HandleToken)`: opaque handleです（15.59）。

**closedの規則**

- `Value`はclosedな列挙型です。variantを足すことはABIのbreaking changeで、ABI majorを上げます（15.44）。
- Rustの`Option`や`null`に当たる「値なし」はありません。
- recordのfieldの欠け・余り・型違いは、どれも15.18のmissingと同じくboundaryの違反です。
- `Maybe`のような公開型は、named codecが`Variant`として表します。

**named codecのRust表現**

`std/time::Duration`と`std/time::Instant`のnamed codecは、`seconds`と`nanoseconds`の二つのfieldを持つ`Record`です。

- `seconds`: 0以上のsafe integerの`Int`。
- `nanoseconds`: 秒未満のnanosecondで、0〜999,999,999の`Int`。
- `Duration`の合計は2^63 − 1 nanosecond以下です。
- `Instant`はruntimeのmonotonicな原点からの時間です。

fieldの欠けや余り、範囲外の値は、boundaryの違反です。

失敗の公開ADTは、constructorごとの`Variant`です。`tag`はconstructorの名前で、payloadのないconstructorの`value`は`Unit`です。

| named type | `Variant`の`tag`と`value` |
| --- | --- |
| `std/entropy::EntropyError` | `EntropyUnavailable`、`EntropyReadFailure`。どちらも`value`は`Unit` |
| `std/random::RandomRangeError` | `InvalidProbability`の`value`は`Float`。`EmptyRandomIntRange`の`value`は`lower`と`upperExclusive`の二つの`Int`を持つ`Record` |
| `std/process::ProcessSignal` | `Interrupt`、`Terminate`、`Hangup`、`Quit`、`User1`、`User2`。`value`は`Unit` |
| `std/child-process::Executable` | `SearchPath`の`value`は実行fileの名前の`String`。`ExecutablePath`の`value`は`Path` |
| `std/child-process::ChildOutputChannel` | `ChildStdout`、`ChildStderr`。`value`は`Unit` |
| `std/child-process::ChildExitStatus` | `ChildExited`の`value`は0以上の`Int`。`ChildSignaled`の`value`は`ProcessSignal`。`ChildHostTerminated`の`value`は`String` |
| `std/child-process::ChildProcessError` | 10章のconstructorと同じ`tag`。recordのpayloadは同じfield名の`Record`、`ChildInputAfterClose`の`value`は`Unit` |
| `std/child-process::ChildInput` | `WriteChildStdin`の`value`は`Bytes`、`SignalChild`の`value`は`std/process::ProcessSignal`。`CloseChildStdin`と`KillChild`の`value`は`Unit` |
| `std/child-process::ChildEvent` | `ChildStdoutChunk`と`ChildStderrChunk`の`value`は`Bytes`、`ChildExitedWith`の`value`は`ChildExitStatus` |
| `std/child-process::StreamingFailure` | `runStreaming`の失敗。`input`の`value`は、`Attachment`が返した入力の失敗の`Handle`そのもの。`child`の`value`は`ChildProcessError`（15.59） |
| `std/time::TimeZoneError` | `UnknownTimeZone`と`TimeZoneDatabaseUnavailable`の`value`は`String`。`TimeZoneDatabaseVersionMismatch`の`value`は`required`と`actual`の二つの`String`を持つ`Record` |
| `std/websocket::WebSocketError` | 10章のconstructorと同じ`tag`。`value`はmessageの`String` |
| `std/http::HttpVersion` | `HttpVersionUnknown`、`Http1_0`、`Http1_1`、`Http2`、`Http3`。`value`は`Unit` |
| `std/http::HttpError` | `HttpDnsFailure`、`HttpConnectionFailure`、`HttpTlsFailure`、`HttpProtocolFailure`、`HttpRequestBodyFailure`の`value`はmessageの`String`。`HttpRequestLengthMismatch`は`declared`と`actual`（0以上の`Int`）の`Record`。`HttpResponseBodyLimitExceeded`は`limitBytes`（正の`Int`）の`Record`。`HttpClientUnavailable`は`Unit`。送信本文の失敗で終わるときは、`HttpRequestBodyFailure`の`value`を`Attachment`から受け取った`Handle`にします（15.59） |
| `std/http::HttpEvent` | `InformationalResponse`と`ResponseStarted`の`value`は、`version`（`HttpVersion`）、`status`（100〜999の`Int`）、`headers`の`Record`。`ResponseBodyChunk`の`value`は1〜65,536 byteの`Bytes`。`ResponseTrailers`の`value`は`headers` |
| `std/websocket::WebSocketEvent` | `TextMessage`の`value`は`String`、`BytesMessage`の`value`は`Bytes`、`RemoteClosed`の`value`は`code`（`Int`）、`reason`（`String`）、`wasClean`（`Bool`）の`Record`。`send`の`message`も同じcodecで、`TextMessage`か`BytesMessage`です |
| `std/fs::FileError` | `FileAccessFailed`の`value`は、`operation`（ContractのFileSystemのoperation名）、`code`（`ENOENT`などのcode）、`message`の三つの`String`を持つ`Record` |

`std/fs::ProviderFileMetadata`は、`fileType`（`regular-file`、`directory`、`symbolic-link`、`other`のどれかの
`String`）、`sizeBytes`（0以上の`Int`）、`modifiedNanoseconds`と`createdNanoseconds`の`Record`です。時刻は、Unix epoch
からのnanosecondを10進の`String`（それより前の時刻には負号）にした`Just`、または`Unit`の`Nothing`という`Variant`です。`FileHandle`、`DirectoryHandle`、
`TemporaryHandle`は`Handle`です。`std/fs::ProviderDirectoryRead`は、終わりを表す`Unit`の`done`、または`entry`という
`Variant`です。`entry`の`value`は、`name`（`String`）、`path`（`Path`）、`fileType`（`ProviderFileMetadata`と同じfile typeの
`String`の`Just`、またはfile typeが分からないときの`Nothing`）の`Record`です。

`std/websocket::ConnectRequest`は、`url`（`String`）、`protocols`（`String`の`Array`）、`receiveBuffer`（正の`Int`）の
`Record`です。`ConnectionHandle`は`Handle`です。

`std/http::ClientStreamRequest`は、`method`、`url`（絶対URLの`String`）、`headers`、`hasKnownLength`（`Bool`）、
`knownLength`（`Int`）の`Record`です。`hasKnownLength`は、本文を読む前に長さが分かるかを表し、`false`なら
`knownLength`は0です。長さが分かる本文は、`Content-Length`を付けて送れます。

`std/http::ClientRequest`は、`method`、`url`、`headers`、`body`（`Bytes`）の`Record`です。`ClientResponse`は、
`status`（`Int`）、`headers`、`body`（`Bytes`）の`Record`です。この二つは`HttpClient#send`の値です。

HTTP clientの値の`headers`は、下のserverの`headers`と同じ形です。headerの名前と値がHTTPで使えない文字を含めば、
boundaryの違反です。長すぎる`ResponseBodyChunk`だけは、`HttpProtocolFailure`になります。

`std/http/server::ListenRequest`は、handlerを除いた`hostname`と`port`（`Int`）の`Record`です。`hostname`は、
名前の`String`の`Just`か、`Unit`の`Nothing`という`Variant`です。handlerは、`listen`の呼び出しに貸すcallbackです
（15.59）。callbackのinputのrequestと、応答のresponseは次の`Record`です。

| 値 | field |
| --- | --- |
| request | `method`（空でない`String`）、`url`（絶対URLの`String`）、`headers`、`body`（`Bytes`） |
| response | `status`（`Int`）、`headers`、`body`。`body`は、全体の`Bytes`を持つ`Bytes`か、chunkが続く`Unit`の`Stream`という`Variant`です。`Stream`の後には、1〜65,536 byteの`Bytes`のchunkが続きます |

`headers`は、`name`と`value`の二つの`String`を持つ`Record`の`Array`です。`ServerHandle`は`Handle`、
`std/http/server::ServerError`は`HttpServerUnavailable`の`Variant`で、`value`はmessageの`String`です。

`std/websocket/server::ListenRequest`は、handlerを除いた`hostname`（HTTPと同じ`Variant`）、`port`（`Int`）、`path`
（`String`）、`protocols`（`String`の`Array`）、`receiveBuffer`（正の`Int`）の`Record`です。handlerのcallbackの
inputは、受け入れたconnectionの`connection`（`ConnectionHandle`）と`protocol`（`String`）の`Record`で、応答は
handlerが完了したときの`Unit`です。`ServerHandle`は`Handle`、失敗は`std/websocket::WebSocketError`です。

`std/time::TimeZone`は、`id`とtzdbの`version`の二つの`String`を持つ`Record`です。TypeScriptと同じく、zoneの規則は
toolchainが同梱するdataから`id`で引くので、そのdataにない`id`はboundaryの違反です。

`std/path::Path`は、portableなpathのtextを`String`で渡します。受け取る側は`std/path::parse`と同じ規則で検査し、
通らなければboundaryの違反です。

`std/child-process::CommandRequest`は次のfieldを持つ`Record`です。`CapturedProcess`は`status`
（`ChildExitStatus`）、`stdout`と`stderr`（`Bytes`）の`Record`です。

| field | 値 |
| --- | --- |
| `executable` | `Executable` |
| `arguments` | `String`の`Array` |
| `hasDirectory`、`directory` | directoryがあるかの`Bool`と、その`Path`。`inDirectory`の指定がなければapplication root（11章）で、それもなければ`hasDirectory`は`false`、`directory`は空の`String` |
| `clearEnvironment` | `Bool` |
| `environment` | `name`、`value`、`unset`の`Record`の`Array`。nameの順。`unsetEnvironment`は`unset`が`true`で`value`が空 |
| `terminationGraceMilliseconds`、`outputBufferChunks` | `Int` |

ほかの`tag`や、`value`の形の違いは、boundaryの違反です。

**値の共有**

- providerが返した値を、Seseragiの値として参照共有しません。
- bridgeは、受け取った`Value`をdecodeしてから、Seseragiの値を新しく作ります。
- providerは、Seseragiのstruct、ADT、Effect、Streamの内部表現を作れません。

## 15.58 Rustのoperation callと結果

`entry.export`は、引数を取らず`seseragi_provider_abi::Provider`を返す`pub fn`です。

**`Provider`の登録**

- `Provider`は、Contractのoperation名ごとに、operationのkindに合うhandlerを一つずつ登録します。
  - kindは`one-shot`、`resource`、`subscription`です。
- runtimeは、選ばれた各providerについて、この関数をprocessの中で一回だけ呼びます。
  - 呼ぶのは、applicationの`main` Effectを始める前です。どのserviceのoperationもまだ始まっていない時点で、
    選ばれた全providerの登録を済ませます。
  - 関数とhandlerの登録は、host側の副作用を始めてはなりません（15.25）。host resourceの取得は、
    operationを実行したときに始めます。
- 生成したprogramは、`entry.crate`の`entry.export`を名前で参照します。関数がない、または形が違えば、
  native buildのcompileが失敗し、build errorになります。

**登録とContractの照合**

`Provider`の内容は、登録した時点、つまりapplicationの開始前にContractと照合します。次の場合は、`main` Effectを
始めずに、起動errorとしてexit code 2で停止します。applicationの副作用は、まだ一つも起きていません。

- programが使うoperationのhandlerがない。
- Contractにない名前を登録している。
- 同じ名前を二回登録している。
- kindが違う。
- programが使う、入力ストリーム付きのoperationを、`Attachment`を受け取らないsubscriptionとして登録している。

起動errorのdiagnosticには、provider、service、operationを含めます。

**one-shotの完了**

- one-shotのhandlerは、inputの`Value`と、そのcallの`Call`を受け取ります。
- 結果は、次のどちらかで正確に一回完了します。
  - handlerの戻り値として返す。
  - `Call`から得たcompleterで、任意のthreadから返す。
- 二回目以降の完了は、15.34のone-shot callbackと同じく、protocol defectとして記録して捨てます。

**結果の形**

結果は次のclosedな列挙型だけです。

```rust
enum Outcome {
    Success(Value),
    Failure(Value),
}
```

- `Success`と`Failure`の値は、Contractのsuccessとfailureの論理型でdecodeします。
- providerは、`Outcome`にdefectを入れられません。

次は、すべて`provider-boundary` defectです。

| 観測 | stage |
| --- | --- |
| inputをencodeできない | `input` |
| handlerが`Err(ProviderError)`を返す | `call` |
| handlerがpanicする | `call` |
| completerが結果を返さずにdropされる | `call` |
| 結果の値をdecodeできない | `result` |

TypeScript ABIの同期throwとPromise rejectionに当たるのが、`ProviderError`とpanicです。どちらも、typed failureへ
変換しません。

**defectのmetadata**

- 15.19と同じく、provider、service、operation、stage、messageを持ちます。
- causeには、`ProviderError`が持つerrorのsource chain、またはpanicのpayloadを、文字列だけにせず保持します。

**thread**

- handlerは、runtimeのworker threadで実行してよく、そのthreadをblockしてもかまいません。
- `Provider`、handler、`Value`、completerは`Send`です。`Provider`とhandlerは`Sync`でもあります。
- handlerは、runtimeのschedulerやSeseragiの値に触れません。
- 完了と取り消しは、組み込みhostのoperationと同じく、runtimeのschedulerが待ちます。待っている間も他のFiberは進みます。

## 15.59 Rustの取り消し、resource、subscription

**取り消し**

- `Call`は、取り消しの要求を知らせます。
- `cooperative`のoperationでは、bridgeは、providerが`Call`へ登録したcancellation hookを、要求の後に高々一回呼びます。
- terminal stateと取り消しの競合、late completionの扱い、`unavailable`のoperationの監視は、15.27に従います。
- cancellation後に成功したresourceは、handleを公開せず、Contractのreleaseを完了してから捨てます。

**handle**

- resourceのsuccessは、`HandleToken`を`Handle`として返します。
- `HandleToken`は、providerの任意の`Send + Sync + 'static`な値を包み、cloneもserializeもできません。
- bridgeは、受け取ったtokenに、選んだprovider identity、canonical service identity、canonical handle type identityを付けます。

handleを受けるoperationでは、次の順に扱います。

1. bridgeは、15.20と同じくowner、service、handle typeを検査する。
2. 検査が通れば、tokenへの参照をproviderへ渡す。
3. providerは、包んだ値の型をtokenから取り出す。型が違えば`ProviderError`を返し、bridgeはdefectにする。

tokenのRustの`Drop`は、Contractのreleaseの代わりになりません。bridgeは、releaseが完了した後か、processの
終了時にだけtokenをdropします。

**subscription**

- subscriptionのhandlerは、inputの`Value`と`Sink`を受け取り、`Registration`を返します。
  - `Sink`は、`next`、`complete`、`failure`、`defect`を任意のthreadから送れます。
  - `Registration`は、`demand(count)`と`unsubscribe`を持ちます。
- 登録中の同期のevent、terminalの後のevent、demandを超えたevent、unsubscribeの後のeventは、15.34〜15.38と同じ規則で
  扱います。
- push sourceの有限のbufferとoverflowの方針は、公開wrapperが登録の前に決めます（15.36、15.37）。
- 入力ストリーム付きのsubscriptionでは、handlerがinputの`Value`、`Attachment`、`Sink`を受け取り、`Registration`を返します。
  - `Attachment::next`は同時に最大1件だけ`AttachmentSource::next`を実行し、`Value`、入力側の型付き失敗（`Failure(Value)`）、終端（`End`）のどれかを返します。`Failure`または`End`を返した後の`next`は常に`End`を返し、出力側のsubscriptionは自動で閉じません（provider側が`Sink`へ終端を送ります）。
  - 閉じた`Attachment`の`next`も`End`を返します。`Attachment::is_closed`が`true`なら、その`End`は入力の終わりではありません。providerは、途中で切れた入力を完全なものとして相手へ送りません。
  - `Attachment::close`は冪等で、分離された`stop` hookがあれば即座に呼んで待機中のpullを起こし、`AttachmentSource::next`の終了を待たずに戻ります。`close`後の`next`は`End`を返します。
  - 登録失敗、早期拒否（`MissingAttachmentSupport` / `NoHandler`）、`Subscription::unsubscribe`、`Drop`では、bridgeが入力の`Attachment`を閉じます。`stop` hookまたは`AttachmentSource::close`がpanicしてもホスト側の`unsubscribe`は一度実行されます。明示的な`unsubscribe`内で同期的に発生したpanicはcleanup defectとして返します（進行中の`Attachment::next`がある場合は`close`を待たずに戻り、後続の終了処理はpull側で行うため、その際のpanicは先に戻った`unsubscribe`からは観測できません）。早期拒否や登録失敗では元のエラーを隠しません。
  - 通常の`Provider::check`は入力付きsubscriptionと通常subscriptionを区別しません。対応有無の確認には`Provider::accepts_attachment`または`start_subscription_with_attachment`の`StartError::MissingAttachmentSupport`を使います。runtimeは、programが使う入力付きのoperationを、15.58の照合のときに`Provider::accepts_attachment`で確認します。
- 入力の失敗を操作の失敗型へ変換するのは、Contractのfailureのnamed codecです。
  - 入力の失敗の型はapplicationが決めるので、Contractの論理型では表せません。runtimeは失敗の値を保持し、providerには
    `Failure`の値として中身の見えない`Handle`を渡します。
  - providerは、入力の失敗で操作を終えるとき、受け取った`Handle`を、そのcodecが定める入力側の`Variant`に入れて
    `Sink::failure`へ渡します。
  - codecは、`Handle`がその実行の入力の失敗であることを確かめ、保持していた値を操作の失敗型の入力側へ入れます。
    `runStreaming`では、`input`が`Left`、`child`が`Right`です。`HttpClient#exchange`では、`Handle`を持つ
    `HttpRequestBodyFailure`が入力側です。
  - 入力が失敗していないのに入力側の`Variant`を返す、または別の値を入れることは、boundaryの違反です。
  - runtimeは、入力の失敗だけでは操作を終えません。操作の終わりは、providerが後始末を済ませてから決めます。

**callback**

serverのrequest handlerのような、applicationのcallbackを受け取るoperationでは、runtimeがcallbackをproviderへ貸します。
`Value`はclosedなので、callbackは`Value`に入れません。

- 貸すのはresourceのoperationの呼び出しだけです。handlerは`Call::callback()`で`Callback`を受け取ります。
  - そのinputのnamed codecは、callbackを除いた値です。
  - callbackを持たない呼び出しでは`None`です。
- `Callback`はcloneでき、任意のthreadから`invoke(input)`を呼べます。
  - `invoke`は、providerのthreadでSeseragiのcodeを実行しません。
  - applicationの処理は、runtimeのschedulerの上で、そのresourceのscopeの子として進みます。
- `invoke`が返す`Invocation`では、まず`reply()`で応答を待ちます。応答は次のどちらかです。
  - `Value`：callbackの結果です。named codecでencodeした値です。
  - `Aborted`：applicationの処理が応答なしに終わりました。取り消し、resourceのclose、または処理のdefectです。
    defectはruntimeがdiagnosticとして扱い、providerには届けません。providerは、接続を閉じるなどして、hostへ
    応答せずに終えます。
- 応答の後に値が続くcallbackでは、`pull()`で一つずつ受け取ります。`Next`、終わりの`End`、途中で終わった
  `Aborted`のどれかです。
  - 応答を待っている間や、別の`pull()`が待っている間の`pull()`は、runtimeに届かず`Aborted`です。
  - 応答のどの値の後に値が続くかは、named codecが決めます。続かない場合、最初の`pull()`は`End`です。
  - 各`pull()`は、前の応答または値をproviderが届け終えたことも伝えます。runtimeは、それまでapplicationの処理の
    scopeを開いておきます（15.53）。
- `End`の前に`Invocation`をdropするか`cancel()`を呼ぶと、applicationの処理を取り消します。取り消しは一回だけです。
  `End`の後のdropは、届け終えたことを伝えます。
- runtimeは、resourceのreleaseで貸したcallbackを取り消します。その後の`invoke`はruntimeに届かず、すぐに
  `Aborted`になります。取り消しの前に始まった`Invocation`は、そのまま終わりまで進みます。

## 15.60 native buildとproviderのcrate

native buildは、生成したcrateとnative runtimeに、選ばれた各providerのcrateをCargoの`path`依存としてつなぎます。
pathは、resolved packageのrootと`entry.crate`から作ります。build用の一時directoryに置くpathはbuildの中だけで使い、
lock、build metadata、receiptには書きません。

buildはofflineです。

- Cargoは`--offline`と`--locked`で実行します。
- 依存のsourceとして使えるのは、次だけです。
  - toolchainが同梱するcrate
  - 選ばれたprovider packageのcrate
  - 15.61でvendorしたcrate
- registryやgitから取得しません。

providerのcrateの`Cargo.toml`は、`seseragi-provider-abi`へABI majorと同じmajorで依存します。この依存は、buildの中で
toolchainが同梱する`seseragi-provider-abi`へ解決します。次の場合は、
Cargoを実行する前に`provider.abi-mismatch`で拒否します。

- 依存がない、またはmajorが違う。
- 15.57で禁止したSeseragiの内部crateへ依存している。

providerのcrateとvendorしたcrateのbuild scriptとprocedural macroは、native buildの中で実行されます。
それを許すのは、rootのpackageがprovider packageを直接dependencyとして宣言した場合だけです（15.11）。
transitive dependencyのproviderのcrateは、buildに入りません。

## 15.61 外部のcrateのvendor

providerのcrateが使う外部のcrateは、provider packageの中にvendorして同梱します。

**同梱の形**

- vendorしたcrateは、`entry.crate`のdirectoryの`vendor/<name>-<version>/`に置きます。
- 形は`cargo vendor --versioned-dirs`の出力と同じで、`.cargo-checksum.json`を含みます。
- providerのcrateの`Cargo.lock`に、使うcrateのexact versionとchecksumを固定します。
- buildはその`Cargo.lock`の解決に従います。buildの解決が`Cargo.lock`にない依存の辺を含めば、15.14の
  `provider.runtime-feature-mismatch`です。

**使えるsource**

- `Cargo.lock`に現れるsourceは、crates.ioのregistryだけです。
- 次は、Cargoを実行する前に拒否します。
  - gitの依存
  - package rootの外を指すpath依存
  - vendorにないcrate
  - checksumが`.cargo-checksum.json`と一致しないcrate

**複数のproviderの統合**

- toolchainは、選ばれた全providerのvendorを、build用の一つのsource replacementへまとめます。
  このbuildでは、root manifestの`[tool.native]`が書いたcrates.ioの依存も、同じsource replacementから解決します。
- 同じnameとversionのcrateを複数のproviderが同梱する場合、content digestが一致しなければなりません。
- 一致しない場合と、上の拒否の場合は、15.14の`provider.runtime-feature-mismatch`です。payloadには、
  provider、crateのnameとversion、両方のdigestを含めます。

**digest**

- providerのcrateとvendorしたcrateは、package contentの一部です。
- 11.11のcontent digestに含まれます。範囲は`entry.crate`のdirectory全体で、Cargoの出力の`target/`だけを除きます。
- 1 byteでも変われば、lockはstaleになります（`SES-K0102`）。

## 15.62 nativeのlockとreceipt

**lock**

nativeで選んだproviderも、`seseragi.lock`の`[[providers]]`に、TypeScriptと同じkeyで記録します（11.11、15.15）。
keyの意味は次のとおりです。

| key | nativeでの値 |
| --- | --- |
| `backend` / `backend_abi_major` | `rust` / `1` |
| `target` | `native-process` |
| `entry_module` | `<provider package name>/<entry.crate>` |
| `entry_export` | `entry.export` |
| `runtime_features` | native runtimeのfeature ID |
| `host_packages` | vendorした各crate |
| `package_source`（組み込みprovider） | `toolchain:seseragi/runtime-native@<version>` |

`host_packages`の各entryの値は次です。

- `name`: crateのname
- `version`: crateのversion
- `source`: `vendor:crates-io/<name>@<version>`
- `content_digest`: vendorしたdirectoryのcontent digest

**build metadata**

- build metadataは、TypeScriptと同じprovider build metadataを記録します。
  - 項目は、target、backend family、ABI major、runtime feature、選んだproviderの一覧です。
- 選んだserviceごとに、native provider receiptを記録します。

native provider receiptの項目は次です。

- target、backend family、ABI major
- provider identity
- 選択の出所（`explicit`、`command-line`、`toolchain-default`、`unique`）
- service、Contract version、Contract digest
- providerが提供するoperation
- requirementのtrace

今のClockのreceiptは、この形へ移します。absolute path、build用の一時directory、候補の探索順は記録しません。

## 15.63 Host Embedding における provider の生成・寿命・所有

11.14 節の Host Embedding における provider の生成契約・寿命・所有の規則を定めます。
lifecycle と cleanup 順序の基準は 15.24〜15.29 節に従います。

### identity と所有

- `lock` と `receipt` に記録するのは provider の identity のみです。instance、Binding の値、秘密、instance 数は記録しません。診断にも Binding の値を出しません。
- requirement 収集の起点は、`Embedded` では公開する関数（`exports`）すべての environment の和です。`exports` 外の関数は含めません。`Standalone` は従来どおり公開 `main` のみを見ます。両方を同一 package が持つ場合も mode ごとに起点を混ぜません。
- field 名は一つの Runtime 内で一意です。同じ field はその Runtime の公開関数で一つの instance を共有し、異なる field 名の同じ service は別 instance です。別の Runtime は同じ field 名でも別 instance を持ちます。
- process 全体の singleton（TypeScript の `globalThis` 上の状態や Rust の static 状態）は廃止し、Runtime ごとの所有へ移します。

### 寿命と解放順

既定の寿命は `Runtime` です。
manifest が `Invocation` 寿命を許可した provider だけを Invocation ごとに生成できます。
許可されていない寿命の指定は実行前診断で拒否します。

- `Runtime` 寿命の instance は `create` が生成し、Runtime が所有します。
- `Invocation` 寿命の instance とその呼び出しの取り消し状態は、結果を返す前に解放します。他の呼び出しが使う `Runtime` 寿命の instance は閉じません。
- Effect の scope が取得した資源は、従来どおりその scope が所有し、15.29 節に従って解放します。

`close` の順序は 15.29 節に合わせます。
新規呼び出しを停止し、実行中の Invocation を取り消し、late completion と finalizer を待ったうえで、`Runtime` 寿命の instance を生成の逆順に解放します。
`create` の途中で失敗した場合も、生成済みの instance のみを逆順に解放します。
複数の解放失敗は最初を primary、残りを順序付きの notes とし、新しい集約型は作りません。

### 生成契約と v1 entry の維持

生成契約は operation を呼ぶ契約とは別の identity と版を持ちます。
生成後の operation・結果・handle・取り消し・cleanup は既存の呼び出し契約（ABI v1）のままです。

- v1 の entry（TypeScript の固定 object、Rust の引数なし `fn() -> Provider`）は変更せず、Binding なしの `Runtime` 寿命として残します。この entry のみを持つ provider は同時に一つの Runtime に限り、二つ目の `create` は既存の singleton 拒否と同じ種類の失敗にします。
- factory は v1 の entry を置き換えず、追加の export として定義します。Binding を渡す Host Embedding はこの export を持つ provider のみをロードし、無い場合は読み込み時に失敗させます（v1 の entry を factory と読み替えません）。Bun と Node で動く公式の provider は、Binding を受け取らない factory を `createProvider` という名前で export します。この追加では呼び出し ABI の major を上げません。
- Binding を受け取る provider は、manifest に `"binding": { "kind": "cloudflare-d1" }` のように種類を書きます。省略した provider は Binding を受け取りません。
  - `kind` は決まった値だけを受け付けます。今あるのは `cloudflare-d1` だけで、`targets` は `workers` だけにします。知らない `kind` と、合わない `targets` は拒否します。
  - `schema` は 1 のままです。`binding` を知らない古いコンパイラーは、知らない項目としてこの manifest を拒否します。
  - `create` は provider を読み込む前に、Binding の不足、余分な項目、必要な method の有無を調べます。method は呼び出しません。
- Rust の終了フックは既存の `Provider` に必須メソッドとして追加せず、無い場合は解放処理なしとして扱う追加のフックにします。native の Host Embedding 実装時に呼び出します。
