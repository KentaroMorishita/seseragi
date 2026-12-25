# Runtime Provider authoring guide

このguideは、Seseragi application APIを変えずに新しいruntime providerを追加し、共通
conformance profileへ接続するための実装手順です。公開意味の正本は
[Runtime Provider Contract](./spec/15-runtime-providers.md)、実行可能なprofileの正本は
`examples/spec/artifacts/provider-conformance-profile-schema-1/core/profile.json`です。

## 1. 最初に固定する境界

providerは次の4層を分離します。

1. application API: `std/http::HttpClient`のような通常のSeseragi API。
2. Provider Contract: operation、logical input / success / typed failure、operation kind。
3. backend ABI / bridge: logical valueのencode / decode、Promise result、opaque handle。
4. provider entry: Bun / Node APIやexternal driverを呼ぶhost固有実装。

application source、Contract、typed failureへprovider identity、host object、Promise、driver classを
漏らしてはいけません。host throw / rejectionと未宣言boundary valueはtyped failureではなくdefectです。

## 2. Artifactを追加する

既存の最も近いcapabilityを複製元にし、次を別artifactとして追加します。

- `examples/spec/artifacts/provider-contract-schema-1/<service>/contract.json`
- `examples/spec/artifacts/provider-manifest-schema-1/<provider>/provider.json`
- TypeScript ABIの新しいlogical typeが必要な場合だけ
  `provider-typescript-abi-schema-1/core/abi.json`
- native用のRust providerのABIは`provider-rust-abi-schema-1/core/abi.json`と仕様の15.54〜15.62です。
  providerのcrateは`crates/seseragi-provider-abi`（ABI v1）に依存します。今のnative buildが呼べるのは
  `std/clock::Clock`、`std/entropy::Entropy`、`std/random::Random`、`std/child-process::ChildProcesses`、
  `std/fs::FileSystem`、`std/time::TimeZones`、`std/http::HttpClient`、`std/websocket::WebSocketClient`、
  `std/http/server::HttpServer`、`std/websocket/server::WebSocketServer`、
  `seseragi/sqlite::Sqlite`、`seseragi/postgres::Postgres`のRust providerです。
  例は`examples/spec/fixtures/rust-provider-projects/`の`fixed-clock`、`fixed-random`、`fixed-child-process`、`memory-http-client`、
  `memory-filesystem`、`fixed-timezones`、`echo-websocket`、`memory-http-server`、`memory-websocket-server`、
  `memory-sqlite`、`memory-postgres`です。
  crates.ioのcrateを使う場合は、crateのdirectoryで`cargo vendor --versioned-dirs`を実行して`vendor/`と`Cargo.lock`を同梱します
  （15.61）。gitとpathの依存は使えません。

Contract identityはpackage / module / service identity、provider identityは
`<package>#<provider>`です。Contract version、backend ABI major、target、entry export、runtime
feature、host packageはmanifestで明示します。external driverを使うproviderはSemVer rangeをmanifestと
runtime packageの両方へ置き、lockfileのexact version / source / digestをresolution結果へ残します。

artifact schemaはclosedです。unknown fieldを将来互換として無視せず、schema majorを変えない新fieldは
optionalでなければなりません。

## 3. TypeScript entryを実装する

共通bridgeは`@seseragi/runtime/provider`、package entry / load / shutdownは
`@seseragi/runtime/provider-package`を使います。provider entryは次を守ります。

- Effectはcoldで、一runにつきhost operationを一回だけ開始する。
- declared failureだけを`{ kind: "failure", failure }`へ写す。
- throw、rejection、invalid input / result valueはboundary defectとして保持する。
- cancellation通知は高々一回。cancel後のlate completionは観測して破棄する。
- resource acquireとfinalizer登録をatomicにし、closeは冪等にする。
- child resourceからparent resourceへLIFOで解放し、shutdownはchild cleanupを待つ。
- Stream / cursorはconsumer demandを超えてpullせず、unsubscribe後のeventを渡さない。

opaque handleはowner provider / serviceを検査し、application値や別providerへhost handleを渡しません。
record、array、Bytesはbridgeで検証してcopyします。

### 自分のpackageで配る

applicationが直接依存するpackageは、`process`ターゲット用のTypeScript providerを配れます。次の3つを置きます。

```text
seseragi.toml
provider.json
provider/clock.js
```

`seseragi.toml`に、artifactの場所を書きます。

```toml
[provider]
artifacts = ["provider.json"]
```

`provider.json`の`entry.module`には、package rootからの相対pathを書きます。`targets`には`bun-process`を入れます。

```json
{
  "schema": 1,
  "kind": "runtime-provider",
  "identity": "acme/clock#clock",
  "service": "std/clock::Clock",
  "contractVersion": { "major": 1, "minor": 0 },
  "backend": { "family": "typescript", "abiMajor": 1 },
  "targets": ["bun-process"],
  "entry": { "module": "./provider/clock.js", "export": "provider" },
  "requires": { "runtimeFeatures": [], "hostPackages": [] }
}
```

`provider/clock.js`は、`defineProviderPackage`で作った値をexportします。

```js
import { providerRuntimeAbi } from "@seseragi/runtime/provider"
import { defineProviderPackage } from "@seseragi/runtime/provider-package"

export const provider = defineProviderPackage({
  abi: providerRuntimeAbi,
  provider: "acme/clock#clock",
  service: "std/clock::Clock",
  targets: ["bun-process"],
  operations: {
    now: async () => ({ kind: "success", value: process.hrtime.bigint() }),
    sleep: async (nanoseconds) => {
      await new Promise((done) => setTimeout(done, Number(nanoseconds / 1000000n)))
      return { kind: "success", value: undefined }
    },
  },
})
```

- providerだけを配るpackageには、`src/`も`[exports]`も要りません。
- entryは`.js`か`.mjs`にします。TypeScriptで書く場合は、変換した結果を同梱します。
- entryがimportするfileは、entryと同じ、package直下のdirectoryに置きます。使えるのは`.js`、`.mjs`、`.json`です。
- buildした結果をNodeでも動かす場合は、`bun`と`bun:`で始まるmoduleを使わず、`node:`のmoduleを使います。
- npm packageを使う場合は、名前と版の範囲を`requires.hostPackages`に書き、packageの`[foreign.typescript]`に
  `package.json`とlockfileを指定します。
- applicationは、`[providers]`に`"std/clock::Clock" = "acme/clock#clock"`と書いて選びます。書かなければ、
  組み込みのproviderのままです。

規則の全体は、仕様の15.10と15.11にあります。

## 4. 共通profileへ接続する

providerごとのprobeは実operationを通し、観測結果を
`@seseragi/runtime/provider-conformance`へ渡します。profileは次の10 caseを一つずつ要求します。

| case | 必須観測 |
| --- | --- |
| `success` | success terminal |
| `typed-failure` | declared failure channel |
| `defect` | input / call / result boundary defect |
| `cancellation` | 通知高々一回、late completion破棄 |
| `cleanup` | acquire / release一致、active resource 0 |
| `concurrency` | 2 operation以上がoverlapし、すべてsettle |
| `invalid-value` | application値へ漏れずdefect |
| `mismatch` | entry評価前にresolution失敗 |
| `ambiguity` | entry評価前にresolution失敗 |
| `leak` | cleanup後active handle 0 |

resource shapeには`cleanup`と`leak`、cancellable shapeには`cancellation`が必須です。
`mismatch` / `ambiguity`は個別entryを起動せずresolver fixtureで検査します。Never failureのoperationだけを
持つproviderは、suite内の別のdeclared failure operationで`typed-failure`を満たし、その対応をprofileへ記録します。

```ts
import { assertProviderConformanceCase } from
  "@seseragi/runtime/provider-conformance"

assertProviderConformanceCase({
  id: "leak",
  activeAfterCleanup: activeHandles.size,
})
```

canonical profileの各`evidence`はrepository-relativeな実在fileでなければなりません。新capabilityを追加するときは
profileのcapability / case対応とevidenceを同じcommitで更新します。

## 5. Probeの最低条件

provider probeはapplication側importとprovider側entryを分け、applicationにprovider identityが現れないことを
検査します。hostを決定的fixtureへ差し替えられる境界を用意し、少なくとも次を実行します。

- 正常値とdeclared failureをContract valueへ変換する。
- synchronous throw / rejected Promise / invalid boundary valueをdefectにする。
- cancelとcompletion、明示closeとshutdownを競合させる。
- closeを複数回呼び、host releaseが一回であることを確認する。
- cleanup後のactive handle数を0として観測する。
- 二つ以上のoperationを同時に進め、結果やresource ownershipが混線しないことを確認する。
- target / ABI mismatchとambiguityでentry module評価回数が0であることを確認する。

network、filesystem、databaseのprobeは終了時にlistener、file、cursor、connection、poolを残してはなりません。
一時artifactは成功時も失敗時もcleanupします。

## 6. 検証と変更の完了条件

まず対象crate / probeを絞って失敗を短くし、最後に変更範囲に対応するrepository gateを実行します。

```sh
cargo test -p seseragi-conformance provider_conformance_profile
cargo run -p seseragi-conformance -- .
bun run check
```

`cargo run -p seseragi-conformance -- . --json`では
`providerConformanceProfile`の件数と失敗pathをmachine-readableに取得できます。local TypeScript / Bun依存は
lockfileからinstallし、floating tool downloadや`--skipLibCheck`で検査を弱めません。

完了時はContract、manifest、ABI / bridge、runtime entry、probe、profile evidence、documentationを同じ
変更として揃えます。full gateがgreenでも、profileにcaseまたはevidenceがないproviderはconformance済みとは扱いません。
