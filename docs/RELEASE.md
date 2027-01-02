# Release contract

Seseragiの公式toolchain versionの唯一のsourceは、root
[`Cargo.toml`](../Cargo.toml) の`[workspace.package].version`です。すべてのRust
crateは`version.workspace = true`を使い、CLI、LSP、runtime、WASM、Playground、VS
Code extensionのpackage versionは`bun run release:sync`でこの値へ同期します。

現在の対応関係は、次のmachine-readable commandで確認できます。

```sh
bun run release:info
cargo run -p seseragi-cli -- --version
cargo run -p seseragi-lsp -- --version-json
```

`seseragi --version`はtoolchain version、commit、build channel、target、dirty状態を
表示します。`seseragi-lsp --version-json`は同じmetadataに加えてprotocol / analysis
schema versionを返します。VS Code extensionは起動前とinitialize後の両方で、同梱LSPの
toolchain version、protocol、analysis schemaをmanifestと照合します。

## Version bump

新しいversionを作るときは、複数manifestを手で書き換えません。

```sh
bun run release:bump -- 0.4.1
# CHANGELOG.mdへ0.4.1のentryを追加
# apps/playground/src/wasm/pkg は Ubuntu 24.04 の CI で生成したものを取り込む
bun run release:check
```

`apps/playground/src/wasm/pkg/seseragi_wasm_bg.wasm` は、GitHub Actions の `dts-portable.yml` を
`workflow_dispatch`（`refresh_artifact=true`）で実行して Ubuntu 24.04 上で生成した
`canonical-playground-wasm-<sha>` をコミットします。macOS のローカル環境で
`bun run build:playground:wasm` を実行して生成したものは、ツールチェーンの版を揃えても
ホスト OS の違いで Cargo の `-C metadata` と `extra-filename` が変わるため、
`convert (ubuntu-24.04)` の比較に失敗します。手元の `bun run build:playground:wasm` は
動作確認にだけ使ってください。

`release:bump`はcanonicalなCargo workspace versionと派生JavaScript manifestだけを
更新します。WASM packageはRust crate metadataから生成されるため、必ずgeneratorを通します。
Cargo.lockのworkspace versionも同期します。toolchain同梱providerを固定するfixtureは、
新versionでbuildしたCLIの`lock update <package-root>`で明示的に更新します。
providerのpackage version/sourceだけが変わり、contract・manifest・artifactのdigestや
dependency graphは変わらないことを確認します。通常buildやidentity testでlockを更新して
stale lockを隠してはいけません。
`release:check`はCargo manifest / lock、runtime、Playground、WASM、extension、CHANGELOG
のversion driftを拒否し、CIも同じgateを実行します。

1.0.0 未満の公開版では、原則としてパッチ番号を上げます。次のいずれかに当たるときは、マイナー番号を上げます。

1. 既存の API の意味が変わる、既存のプログラムが壊れる、または CLI・LSP・公開ランタイムの変更で利用者に移行が必要になる場合
2. 配布するターゲットが増える場合
3. Playground の世代が替わり、使い始めの流れや主要な操作手順の変更について既存の利用者への案内が必要になる場合

標準ライブラリ（`std`）に正式な API を追加するときは、パッチ番号を上げます。
追加した API の最低対応ツールチェーン版は、`CHANGELOG.md` の該当項目と、`std` の文書でその関数を説明する箇所に記載します。
仕様で既に約束している API の実装漏れを、既存のプログラムを壊さずに補う変更もパッチです。
仕様の明確化や、利用者から見た挙動が変わらない変更を公開版に含める場合も、パッチにします。
リリース手順や内部 CI だけの変更では版を上げません。

版上げを含む PR の提出者は、提出時にパッチかマイナーかを判断し、理由を PR 本文に1行書きます。
Muse が確認するのは、マイナー候補と、判断が分かれた場合です。
マイナーを上げるときは毎回、何が変わったかを `CHANGELOG.md` に書きます。
利用者に移行が必要な場合は、移行手順も記載します。

`0.62.0` は、この基準でマイナーに当たる最初のリリースに付けます。規則の変更だけでは版を上げません。

`1.0.0` を出す時期は Morishita が決めます。それまでに、互換性を約束する次の範囲を文書にします。

- 実験中と明記していない構文と型規則
- 安定と明記した標準ライブラリ
- CLI のサブコマンド、オプション、終了コード、公開 JSON 形式
- パッケージ形式
- VS Code 拡張が依存する LSP の初期化
- 正式に対応するターゲット

代表的な既存プロジェクトが配布物で動くことを確認します。
安定を宣言するときは、ツールチェーン版と、`package.language` が参照する言語版（現在は `0.1.0`）の関係を説明し、
どちらに `1.0.0` を付けるかを明記します。

release済みversionのtagより後に最初のuser-visible変更を入れるIssueで、次versionへのbumpと
CHANGELOG entryを同時に追加します。各user-visible PRはbase/head間でcanonical versionが
単調増加し、head versionのCHANGELOG entryを持つことをmerge前に検証します。同じ未公開
versionへ後続のuser-visible変更を積み増すことはできません。
状態はbuildを伴わない次のcommandで確認できます。

```sh
bun run release:readiness
bun run release:readiness:check
```

`pending-release`は現在versionのtagがまだなく公開待ち、`released`は現在version以降に
配布対象の変更がない状態です。現在versionのtagがあるのにcompiler、CLI、LSP、runtime、
WASM / Playground、VS Code extension、言語仕様へ変更があれば
`version-bump-required`としてcheckが失敗します。mainへの該当変更と毎月1日のscheduled
workflowが同じ軽量checkを実行します。

`pending-release` は `main` 更新時にリリース用ワークフローが検出します。WASM の鮮度と
版の情報を確認してタグを作り、同じ実行で成果物のビルドと GitHub Release の公開を行います。
`GITHUB_TOKEN`によるtag pushの再帰triggerには依存しません。同じversionはconcurrency keyと
既存GitHub Releaseの照合で一度だけ公開し、tag作成後の失敗は同じtag commitから再開します。
通常の内部変更だけではversionを上げません。ただしtag確定後にrelease infrastructureの
source修正が必要になった場合は、同名tagを移動せず、CHANGELOG付きのpatch versionを明示的に
作って次のcanonical releaseとして収束させます。

## Channelとtag

正式releaseはcleanな`v<version>` tagでbuildした場合だけです。tagとversionが一致しない
build、未tag commit、またはdirty worktreeはすべて`development` channelとしてmetadataへ
記録され、正式releaseを名乗りません。build metadataのcommit、target、dirty状態は利用者が
local buildと公開artifactを区別するための情報であり、version sourceを上書きしません。

release tagは`v0.4.0`のようにtoolchain versionと同じ名前を使います。旧
`vscode-v0.3.0` tagは履歴であり、新しいreleaseに使用しません。

タグは `main` に取り込まれたリリース用コミットに付けます。`gate` は版の情報を照合し、
必要なら注釈付きタグを作ります。タグが予定のコミットを指し、そのコミットが
`origin/main` に含まれることを確認してから、成果物のビルドへ進みます。

`main` への push では、別の [Main source checks](../.github/workflows/main-source-checks.yml)
が Ubuntu 24.04 で実行されます。Rust ワークスペース、適合検査、サンプルと Tour、
Playground、拡張の全体テストはこのワークフローで確認します。リリースはこの結果を待たずに進みます。

release workflowは次を同じversionで生成します。

- `seseragi-v<version>-darwin-arm64.tar.gz` (macOS Apple Silicon CLI / LSP)
- `seseragi-v<version>-darwin-x64.tar.gz` (macOS Intel CLI / LSP)
- `seseragi-v<version>-linux-x64.tar.gz` (Linux x64 CLI / LSP)
- `seseragi-v<version>-win32-x64.zip` (Windows x64 CLI / LSP)
- 各native archiveと同名の`.sha256`
- `seseragi-v<version>-vscode-<target>.vsix`
- `seseragi-legacy-migration-v<version>.vsix`（旧extension IDを更新する非LSP stub）
- `seseragi-runtime-v<version>.tar.gz`
- `seseragi-wasm-v<version>.tar.gz`

GitHub Releaseの本文はroot `CHANGELOG.md`の該当entryから`bun run release:notes`で生成します。

## Local dogfood sync

CLI、LSP、official VS Code extensionのuser-visible変更をmainへ統合した後は、次のqueue
leafへ進む前に公開済みcanonical artifactをlocal環境へ同期します。

```sh
bun run dogfood:sync
bun run dogfood:check
```

`dogfood:sync`はhost向けnative archive、checksum、VSIXをGitHub Releaseから取得し、既存の
release smokeで検証してからCLI / LSPとofficial extensionを導入します。`dogfood:check`は
CLI、LSP、installed extension、bundled LSPのversion、release channel、target、protocol、
analysis schema handshakeを確認します。`code` CLI、対応host、権限、artifactのいずれかが
使えない場合は失敗し、未同期componentを黙ってskipしません。Codex運用は
`.agents/skills/seseragi-release-dogfood/SKILL.md`をcanonical手順として使います。

## GitHub ReleaseのVSIXからinstall

tag workflowは正式VS Code extensionを4つのplatform別VSIXとしてpackageし、GitHub
Releaseへ添付します。Marketplaceへの公開やPAT secretはこのrelease手順に含めません。

GitHub Releaseから実行環境に合うVSIXをdownloadし、VS Codeの
**Extensions: Install from VSIX...**から選択するか、次のcommandでinstallします。

```sh
version=0.4.0
target=darwin-arm64 # darwin-x64、linux-x64、win32-x64
vsix="seseragi-v${version}-vscode-${target}.vsix"
curl -LO "https://github.com/KentaroMorishita/seseragi/releases/download/v${version}/${vsix}"
code --install-extension "./${vsix}" --force
```

cleanなVS Codeで`.ssrg`を開き、status barが`0.4.0`を示すこと、
`Seseragi: Show Language Server Output`に`seseragi-lsp 0.4.0`と対象target、protocol、
analysis schemaが出ることを確認します。0.3.0の旧extensionを利用している環境では、
正式VSIXをinstallして`Seseragi: Migrate Legacy Settings`を実行した後、旧extensionを
uninstallします。GitHub Releaseへ添付するlegacy migration VSIXはLSPを起動せず、
この移行案内だけを表示します。

native archiveの直下には`seseragi`と`seseragi-lsp`（Windowsでは`.exe`付き）だけを
収録します。macOS / Linuxの2 binaryはmode `755`です。tag workflowはarchive作成前だけでなく、
Actions artifactから再downloadした後にもchecksum、収録file、mode、version、targetを確認し、
両binaryを展開直後のpathから実行します。GitHub Releaseへ添付するのは、この再検証済みの
archiveとchecksumです。

release gateが確定したcommit SHAは、全artifact jobのcheckoutとActions artifact名へ
埋め込みます。publish jobは同じworkflow run内でそのSHAを含むartifact名だけをdownloadし、
native archiveのdownload後smoke、インストール用スクリプトの確認、全VSIX package、WASM / runtime archive、
配布物を使うLocal WebのE2Eが成功した場合だけ開始します。job retryでは同じSHAのartifactだけを置換・再利用するため、別commitの成果物が
混在しません。native / VSIXは、実際にuploadするmatrix jobが
一度だけ生成して検証します。WASM archiveは`wasm-freshness`がfreshnessを確認した同一SHAの
committed packageを再buildせずに収録します。

配布WASMの正規再生成元はLinux x64です。Rust/wasm-pack、WASI SDK 25.0、
`cargo install wasm-bindgen-cli --version 0.2.126 --locked`を揃えて生成します。
releaseでは計画したexact SHAの全byte freshnessをLinux jobの`wasm-freshness`で確認し、その成功を
tag作成の必須前提にします。macOS CIは独立した2つのfresh
Cargo targetで再構築します。1回目はfresh output、2回目はrepo/pkgへのstagingを使い、
全packageのfile集合とbyte一致・実行回帰を検証し、Linuxとの変換結果も比較します。
macOSの生成packageは検証用で、commitやrelease archiveへ採用しません。
Cargoのhost build metadataによりhost間のbinaryが異なり得るため、再生成環境の詳細は
[変更に合わせて実行するチェック](SCOPED_CHECKS.md#wasm-を作り直すとき)の固定したツールを参照してください。

## Release failureからの復旧

GitHubのmacOS arm64ランナーが足りないと、ジョブがランナーに割り当てられないままcancelledになり、
`publish`や`homebrew-publish`が飛ばされます。`Release retry` workflow（`scripts/release-retry.ts`）は、
release workflowの実行が終わるたびと30分ごとに、一番新しい実行を調べます。失敗がすべて
「ランナーに割り当てられなかった」cancelledのジョブなら、`gh run rerun --failed`で失敗したジョブだけを
やり直します。テストやビルドの失敗はやり直しません。やり直しは同じ実行で4回目の試行までです。
workflow tokenで始めたやり直しは`workflow_run`をもう一度起こさず、scheduleは何時間も遅れることがあるので、
やり直したジョブ自身がその実行の終わりを待ち、同じジョブの中でもう一度調べます。scheduleは、
`workflow_run`が届かなかったときの予備です。
一番新しい実行だけを見るのは、`main`へ新しいpushがあれば、その実行がその時点の版を公開するためです。
タグがあってReleaseがない版は、release-promotionが`incomplete-release`としてやり直します。

`homebrew-publish`は、tapにあるformulaより古い版では上書きしません。古い実行を手でやり直しても、
tapの版は戻りません。

途中の版のReleaseが欠けても、後から作り直しません。次に公開された版がその変更を含みます。
また、`install.sh`と`seseragi upgrade`は`releases/latest`を見るので、古い版のReleaseを後から作ると、
それが最新として扱われてしまいます。

それ以外の一時的なrunner障害で、tag commitと`main`が変わっていない場合は、同じworkflow runの
failed jobだけをretryします。SHA付きartifact名が同じcommitへ固定されるため、成功済みjobの
artifactと安全に合流できます。

`wasm-freshness`と`gate`の版の照合はtag作成前に実行されます。ここでの失敗は通常branchで修正して`main`へ
統合すると、同じpending versionの次runが再検証します。tag作成後のartifact検証がsource起因で失敗した
場合はtagを削除・強制移動せず、修正を通常branchへ入れ、patch versionとCHANGELOG entryを
追加して新しいcanonical tagから全artifactを作り直します。

publish job自体が失敗して不完全なGitHub Releaseが作られた場合は、添付assetとtarget SHAを
確認し、不完全なreleaseを削除してから同一SHAのpublish jobをretryします。公開済みreleaseの
tagを別SHAへ付け替えません。

## インストール用スクリプト

`scripts/install.sh`（macOS と Linux）と `scripts/install.ps1`（Windows）は、
リリースのたびに `install.sh` と `install.ps1` という名前で GitHub Release に添付されます。
利用者は `releases/latest/download/install.sh` を取得して実行するので、手作業で更新する必要はありません。

スクリプトは次の順に動きます。

1. OS と CPU から対象のアーカイブを決める
2. `SESERAGI_VERSION` がなければ、最新のリリースの版を調べる
3. アーカイブと `.sha256` を取得し、チェックサムが合わなければ止まる
4. `~/.seseragi/bin`（`SESERAGI_INSTALL` で変更できる）に `seseragi` と `seseragi-lsp` を置く

公開の前に、release workflow の `install-verify` が各環境でスクリプトを実行します。
ビルドしたアーカイブを `SESERAGI_DOWNLOAD_URL` で指定してインストールし、もう一度実行して
更新できることと、`seseragi --version` が新しい版を表示することを確かめます。
チェックサムが合わないときに止まることは、`scripts/install.test.ts` で確かめています。

`seseragi upgrade` は、最新のリリースの版を同じ方法で調べます。新しい版があれば、その版の
`install.sh` を取得し、`SESERAGI_VERSION` と、自分が置かれている場所を `SESERAGI_INSTALL` に
指定して実行します。更新の手順はスクリプトと同じなので、リリースの手順に作業は増えません。
スクリプトで入れた場所（`<root>/bin` に `seseragi` と `seseragi-lsp` がある）でなければ、
置き換えずにインストールのコマンドを表示します。`cargo install` で入れた場所は、`<root>/.crates.toml` の記録で
見分けて、cargo のコマンドを表示します。`--check` も、置き場所に合わせて同じ案内を出します。Windows では実行中の `seseragi.exe` を
置き換えられないため、コマンドの表示だけにします。

## Homebrew の tap

tap は [`KentaroMorishita/homebrew-seseragi`](https://github.com/KentaroMorishita/homebrew-seseragi) で、
formula は `Formula/seseragi.rb` です。手で書き換えません。リリースのたびに、release workflow が作り直します。

1. `publish` のあとで、`homebrew-verify` が公開したリリースの `.sha256` を取得し、
   `scripts/homebrew-formula.ts` で formula を作る
2. macOS（arm64、x64）と Linux（x64）で、その formula をローカルの tap から `brew install` し、
   `seseragi --version`・`brew test`・`seseragi upgrade` が `brew upgrade seseragi` を案内することを確かめる
3. `homebrew-publish` が、tap にだけ書き込める deploy key（secret `HOMEBREW_TAP_DEPLOY_KEY`）で
   formula を tap の `main` へ push する

formula が対象にするのは、リリースで配っている macOS と Linux のアーカイブです。Linux arm64 の
アーカイブは配っていないので、formula も対象にしません。formula の書き方は
`scripts/homebrew-formula.test.ts` で確かめています。

Homebrew で入れた CLI は `<prefix>/Cellar/seseragi/<版>/bin` にあります。`seseragi upgrade` はこの場所を
見分けて、ファイルを置き換えずに `brew upgrade seseragi` を案内します。

## Native archiveからinstall

macOS / Linuxでは、GitHub ReleaseからOS / CPUに合うarchiveとchecksumを取得します。

```sh
version=0.4.0
target=darwin-arm64 # darwin-x64 または linux-x64
archive="seseragi-v${version}-${target}.tar.gz"
curl -LO "https://github.com/KentaroMorishita/seseragi/releases/download/v${version}/${archive}"
curl -LO "https://github.com/KentaroMorishita/seseragi/releases/download/v${version}/${archive}.sha256"
# macOS: shasum -a 256 -c "${archive}.sha256"
# Linux: sha256sum -c "${archive}.sha256"
tar -xzf "$archive"
./seseragi --version
./seseragi-lsp --version-json
```

Windows x64では`seseragi-v<version>-win32-x64.zip`と同名の`.sha256`を取得し、
`Get-FileHash -Algorithm SHA256`の値がchecksum fileの先頭値と一致することを確認してから
`Expand-Archive`します。展開先には`seseragi.exe`と`seseragi-lsp.exe`だけが含まれます。

```powershell
$version = "0.4.0"
$archive = "seseragi-v$version-win32-x64.zip"
$base = "https://github.com/KentaroMorishita/seseragi/releases/download/v$version"
Invoke-WebRequest "$base/$archive" -OutFile $archive
Invoke-WebRequest "$base/$archive.sha256" -OutFile "$archive.sha256"
$expected = (Get-Content "$archive.sha256").Split()[0]
$actual = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expected) { throw "SHA-256 checksum mismatch" }
Expand-Archive $archive
& ".\\$($archive.Replace('.zip', ''))\\seseragi.exe" --version
```

### Linux native ABI compatibility

`linux-x64` は `x86_64-unknown-linux-gnu` のCLI / LSPで、最低glibcは **2.34** です。
AlmaLinux 9のlinux/amd64 container digestを `scripts/linux-native-contract.json` に固定し、
その中で同じRust toolchainから両binaryをbuildします。最低環境の実行gateはこのcontainerで行い、
別jobがdownloadしたarchive / checksum / VSIXを使います。modern Ubuntu 24.04でも同じ配布物を検証します。
Amazon Linux 2023 / RHEL 9のglibc 2.34、Ubuntu 22.04、Debian 12以降を意図したcompatibility windowです。
個別distribution固有の設定や外部providerの依存まで保証するものではありません。

イメージは `imageRepositories` の順に取得します。どの配布元からも、digest が同じイメージだけを使います。
Docker Hub の取得制限などで全部から取れないときは、1分おきに3回まで試してから失敗します。

Ubuntu 22.04 runner固定だけではglibc 2.35になり、Amazon Linux 2023へ届きません。
controlled containerを採用し、musl版は現時点では追加しません。`linux-x64` のGNU loader、archive名、
checksum形式は保持します。muslを追加する場合は独立targetとしてruntime / packaging / smokeを設計します。
[Amazon Linuxのtoolchain contract](https://docs.aws.amazon.com/linux/al2023/ug/glibc-gcc-and-binutils.html)も参照してください。

`readelf` gateはCLI / LSP両方のELF architecture、GNU loader、必要library、RPATH / RUNPATH、GLIBC symbol
versionを検査し、2.34超過や未知のGLIBC ABI requirementを失敗にします。VSIXはnative archiveと同じLSPを
再buildせず同梱し、download後にbytesの一致も確認します。baseline smokeはCLI version / metadata、LSP initialize、
型不一致programをbuild時の診断で拒否するcheck、最小programのbuild / runと生成entryの実行を含みます。glibc versionはcontainer内の `getconf` でも照合します。
container digest更新はこのgateを通して明示的に行い、runner更新によるABI floorの上昇を許しません。

canonical releaseとVS Code CIは `.github/workflows/linux-native.yml` を共有します。単独確認は既存の
VS Code Extension workflowを `linux-portability-only=true` でdispatchできます。配布前のsourceチェックは別途必要です。
