# Rustバックエンドの設計と対応範囲

ネイティブ実行ファイルを作るRustバックエンドの設計と、いま対応している範囲をまとめる。
全体の進捗は[実用化Issue](https://github.com/KentaroMorishita/seseragi/issues/809)で追う。

## 判断と実装境界

Rustソース生成を第二のbackendとして段階的に実装する。Seseragiの型検査、instance選択、
評価順序の authority は既存frontendとCoreIrに置く。ユーザーにRustの所有権注釈を要求しない。
生成されたプログラムはRust標準ライブラリのみを使い、実行時にBun、Node、TS runtimeを必要としない。

experimentalなpure / Effect、structured Fiber / Deferredと検証済みの複数module・path packageを扱う。既存`process` / `web` targetの意味は
変えず、CLIでは`experimental`配下から明示的に選ぶ。純粋entryは結果をinspection表示し、
Effect entryはnativeの実行loopとresource scopeで実行する。

```text
Source → shared frontend → TypedHir → CoreCompilation / CoreIr
                                        ├→ TypeScriptIr → TS runtime
                                        └→ seseragi-backend-rust → Rust source + metadata
                                                                         → rustc → native
```

## メモリと資源の扱い

ソースに所有権の注釈を書かせずに、値・返す関数・Ref・scopeをRustで扱う。役割は次のように分ける。

- メモリの回収は、参照カウントと循環の検出で行う。参照カウントだけでは、互いを参照し合う値を回収できない。
- ファイルや接続などの外部資源は、Effectのscopeが解放する（仕様5.11と14.9）。
- 回収のときに利用者の関数やRustのデストラクタを呼ばない。回収はSeseragiのプログラムから観測できない。

循環の検出は単一スレッドで、値を動かさず、実行を止めて行う。調べる値に利用者のコードを使わない。
深くつながった値を最後に手放すときは、再帰ではなく繰り返しで破棄する。再帰で破棄すると、深いADTで
スタックが溢れるためである。`unsafe`は使わない。関数が捕捉した値を弱参照に変えて寿命を変える方法は取らない。

## nativeで使える標準moduleの基本操作

次のsum候補は`std/maybe`の`withDefault`／`orElse`／`sequence`／`traverse`を
nativeへ接続する。fallbackは通常のstrictなsource値であり、sequence/traverseは
選択済みTraversableへMaybeのApplicativeを渡す。標準Array/List、独自・輸入・
parameter辞書とFunctor継承を検証し、Nothing後もTSと同じ順にcallbackを評価する。
NonEmptyListの標準providerは、そのnative表現を実装する#1048/#1101で扱う。
実装の確認と正規SDK・全体gate・配布の確認は分け、後者は#1148へ集約する。

v0.61.115では、既存の文字列・整数・Float・List・ファイル操作に加え、次の30 APIを
nativeへ接続する。通常のsource、保存関数・部分適用、検証した複数moduleのpath packageから
呼び出せる。標準module全体のnative対応を意味する一覧ではない。

| module | 追加するAPI |
| --- | --- |
| `std/text` | `split`、`trim`、`contains`、`replace` |
| `std/math` | `sqrt`、`sin`、`cos`、`log` |
| `std/bytes` | `fromInts`、`toInts`、`get`、`toInt` |
| `std/array` | `filter`、`find`、`get`、`length`、`take`、`drop` |
| `std/big-int` | `parse`、`format`、`fromInt` |
| `std/map` | `empty`、`singleton`、`get`、`insert`、`remove`、`keys`、`values`、`size`、`isEmpty` |

Mapのkeyには選択済みの`Eq<K>`と`Hash<K>`を使う。標準HashはInt／Bool／Char／String／Unitに
対応し、user instanceとgenericな辞書も渡せる。Mapは過去のsnapshotを保ち、更新は変更経路以外を
共有する。置換は最初のkeyと位置を保ち、削除して再挿入したkeyは末尾へ移る。結果Mapは削除済みの
keyとvalueを保持しない。内部seedはOS entropyまたは環境変数`SESERAGI_HASH_SEED`から生成し、
publicなhash値や挿入順へ混ぜない。設定したseedはsigned 64-bit整数でなければアプリ開始前に拒否する。

v0.61.116候補ではSetの`empty`／`singleton`／`contains`／`insert`／`remove`／`toArray`／
`size`／`isEmpty`と、Mapの`containsKey`／`entries`を追加する。SetはMapと区別する専用tagを
持ち、同じpersistent storageと循環回収を使う。重複した要素は最初の代表と位置を保つ。
`entries`は挿入順に対応するkeyとvalueのTupleを返す。これらの実装は115の配布候補とは
別に検証し、正式配布の完了は後続のreleaseで確認する。

同じ候補にDecimalの`parse`／`fromInt`と標準`Show`を追加する。係数とscaleを任意精度の
符号付き十進列として保持し、巨大な指数もFloatや固定幅整数へ変換せずにparseする。
表記は指数を使わず、負zeroと不要な末尾zeroを正規化する。表記がhost limitを超える場合は
Defectとして扱う。Decimalの算術・丸め・全標準辞書はこの3操作に含めない。

v0.61.117候補では`std/json`の`parse`／`stringify`と、Json、JsonPathSegment、
JsonParseErrorの公開constructorを追加する。numberは正確なDecimal、objectは標準の
挿入順Mapを保持し、重複するdecoded field名はrootからのpath付きで拒否する。
syntax errorは最初のUTF-8 byte位置とmessageを返す。Unicode escapeとsurrogate pairを
検査し、出力は不要な空白・数値末尾zeroを除く。parserとstringifierはheap frameを使う。
通常2 module packageによるJSONファイル変換も検査し、syntax・重複・不正UTF-8の失敗で
既存出力を上書きしない。この候補の配布は未完了で、JsonEncode/JsonDecode辞書や
decoder combinatorは含めない。

次のsequence候補はArray/Listそれぞれの`findIndex`、`takeWhile`、`dropWhile`、
`last`、`init`、`zip`、`zipWith`、`unzip`、`chunksOf`、`windows`、`reduceRight`と、
`std/collection.NonPositiveSize` constructorをnativeへ接続する。callbackはsource順に
呼び、検索とprefix操作は結果が決まった時点で止める。`reduceRight`は末尾から
`step element accumulator`を呼ぶ。zipは短い入力に合わせ、Tupleはleft/rightの順を保つ。
非正sizeは`Left (NonPositiveSize size)`を返す。結果はstrictで、入力を変更せず、
windowやprefixの結果に含まれない要素を保持しない。Arrayの`last`はO(1)、ListはO(n)。
保存関数・genericな部分適用・通常path package、cold EffectとRef cycleを検査する。
残るcollection APIとSizeErrorの標準Eq/Show辞書はこの候補に含めない。program WASMでの扱いは
[pure program WASM](#pure-program-wasmとtypedな返却関数)を参照。

JSON基本とsequenceは未配布の118候補にまとめる。続くJSON候補ではBool/String/Int/
Decimal/Unit/Jsonの標準JsonEncode/JsonDecodeとstring wrapper、DecodeErrorKindと
JsonReadErrorのconstructorをnativeへ接続する。Intへのdecodeはnormalized Decimalの係数と
scaleから整数性とsafe範囲を検査し、巨大指数の値を展開しない。decode errorのpath/kindと
syntax/domainの区別を保ち、generic/保存関数・明示user辞書と通常path packageを受け入れる。
closedな標準methodは隠れたmanaged captureを持たず、user辞書とclosureは既存のtraced ABIを使う。
共有frontendでは仕様どおりDecodeErrorを公開structに登録し、generic JSON辞書にそのAを保った
TS型を与える。source checkerが証明した通常型のinstantiationを最初のsource段階へ残し、
後続の辞書から型を推測できずunknownになる問題を避ける。collection/record/derived codec、
decoder combinator、暗黙Float/BigInt codecは後続範囲。

同じ119バッチでfield/optionalField/index/array/record/oneOf/map/flatMapも追加する。
decoderは通常のtraced関数値で、source引数の一回評価と、返したdecoderを連続適用する段階を
保つ。missing field/indexのroot errorと、実際のchild decode failureへ加えるpathを区別する。
recordはunknown fieldをcallbackより先に検査し、指定順と重複指定を保つ。oneOfは成功で止まり、
全失敗なら最後のerror、空なら標準messageを返す。flatMapは選択したdecoderへ元Jsonを渡す。
nativeの動的なdecoder合成は同時128 frameでDefectにし、unwindでframeを戻す。
128を超える合成の成功はこのnative sliceに含めず、finalizer/Ref cycle/root0を確認する。
標準collection/record/derived codecは引き続き後続範囲。

Bytesは0〜255のbyteを独立したstorageに保持し、最初の範囲外Intを`ByteOutOfRange`として返す。
BigIntのdecimal parse／formatはFloatや固定幅整数を経由しない。Text replaceはliteralの置換で、
trimはUnicode 17のWhite_Spaceを使う。各APIの詳細は[標準library仕様](../spec/10-library-surface.md)を参照する。

元のsourceと通常path packageは`examples/spec/fixtures/rust-backend/basic-*.ssrg`および
`examples/spec/fixtures/rust-backend-projects/basic-*`にあり、例えば次を実行できる。

```sh
seseragi experimental build-native \
  examples/spec/fixtures/rust-backend-projects/basic-map \
  --entry main --out-dir target/basic-map
./target/basic-map/program
```

MapとSetの残るAPI、JSONのcodec辞書／decoder、Regex、DecimalとBigIntの算術と
全標準辞書、一般provider ABIは未完了で、[基本APIのIssue](https://github.com/KentaroMorishita/seseragi/issues/812)に残る。

## pure program WASMとtypedな返却関数

`experimental build-wasm`はcompiler WASMとは別の、利用者のprogramを生成する。
公開する関数を明示して、checked Coreの完全な関数型と宣言のsource引数を照合する。
単相で制約のないpure関数が対象で、Unit／Bool／Int／String、2〜32要素のTuple、
標準Maybe／Either、返却する関数を扱う。配列・record・任意ADT・generic公開scheme、
入力側の関数、Effect／Ref／providerを含むmoduleは出力前に位置付きで拒否する。

```sh
rustup target add wasm32-unknown-unknown
seseragi experimental build-wasm \
  examples/spec/fixtures/rust-backend/program-wasm.ssrg \
  --export label --export validate --export staged --out-dir target/program
```

source fileとlock済みpackageを受け取り、`program.wasm`、loaderの`program.mjs`、
型宣言`program.d.mts`、生成Rustと`program-wasm.json`を出す。manifestには実際のrustc、
sourceと生成fileのSHA、canonical公開型、source arityとcodecを記録する。失敗したbuildは
前の完成したartifactを保存し、利用者が編集した出力や無関係なdirectoryは置き換えない。

公開関数で受け渡せる値と、JS側の形は次のとおり。TSターゲットで同じ関数を公開したときと
同じ形で、両方向に受け渡す。TSターゲットの形はprofileで変わる（releaseはnewtypeの包みを消す）ので、
`--profile development|release`（既定はdevelopment）で合わせる。Web packageは自分のprofileでprogramを作る。

| Seseragi の型 | JS 側の形 |
| --- | --- |
| Unit / Bool / Int / String | `undefined` / `boolean` / 安全な整数の `number` / `string` |
| Float | `number`（NaN・無限大・-0 を含む） |
| Char | Unicode スカラー値を 1 つだけ持つ `string` |
| BigInt | `bigint`。型宣言は TS と同じく brand 付きで、ホストはプログラムから受け取った値だけを渡せる |
| Decimal | TS と同じ、凍結した `{coefficient, scale}`（どちらも `bigint`）。係数の末尾に 0 がない形（0 はスケール 0）だけを受け取る |
| タプル・Array | 配列 |
| List | `{tag: "Cons", head, tail}` と `{tag: "Empty"}` |
| 閉じた record・struct | 普通のオブジェクト |
| Maybe・Either・ADT | `{tag}` または `{tag, value}`。generic や再帰する ADT も使える |
| newtype | development では `{tag, value}`（tag は型の名前）。release では TS と同じく中身の値だけ |
| opaque な ADT・struct | 中身は ADT・struct と同じ形。opaque struct の型宣言は brand だけを持ち、ホストは中身を読めず、作れない |
| 関数の型パラメータ | JS の値そのもの。WASM は預かって返すだけで、同じ値が返る |
| FiberExit | TS と同じ `{tag: "FiberSucceeded", value}`、`{tag: "FiberFailed", value}`、`{tag: "FiberCancelled"}` |

trait 制約のない generic な関数も公開できる。型宣言では、型パラメータを最初に受け取る呼び出しで
それを決めるので、TS が推論できる。型パラメータを含む ADT・struct（`Box<A>`、再帰する `Tree<A>`）も
受け渡せ、型宣言はその型を同じ型パラメータで generic に宣言する（`export type Box<A> = ...`）。
同じ宣言が違う型引数の並びで現れると、それぞれ `ProgramData<番号>` という名前の別名になる。
高階の型パラメータはまだ公開できない。`Nested<A> = | Next (Nested<Array<A>>)` のように、自分自身を
大きくなる型引数で使う型は codec が無限に増えるので拒否する。`Box<Box<Box<Int>>>` のように、
外側の型の中に書かれた小さい型の入れ子は、何段でも受け渡せる。

ホストの値は、loader の表に番号を付けて預ける。WASM が値を持ち続けられるのは、返したコールバックと
Effect の計画、実行中の Effect だけなので、どれからも参照されなくなった値は、その呼び出しや実行が
終わった時点で表から外す。同じインスタンスで何度呼んでも表は増えず、`ownership().hostValues` で
預かっている数を確かめられる。

trait 制約のある generic な関数は、型引数を決めて公開する（`--export label<Int>`、manifest では
`exports = ["label<Int>"]`）。CLI は選択ごとに、入口の module の末尾へ
`let __seseragi_export_<番号> = label<Int>` を足してから型検査する。番号は、入口の module の source に
その名前が現れないものを選ぶので、利用者の定義や import とは衝突しない。instance は source の呼出しと同じく
型検査が選び、WASM はその束縛を、元の関数の source 引数の数で公開する。instance がない型は、
足した行（直前に `// program WASM export ...` の注釈がある）での型検査の診断になる。
同じ関数を複数の型引数で公開するときは `labelColor=label<Color>` のように名前を付ける。
receipt と依存の hash には、足した行を含まないディスク上の file を記録する。LSP は型引数付きの選択を
検査せず、ビルドで確かめる。`DecimalContext` などは受け渡せない。形が合わない入力（循環した List を
含む）は、WASM に入る前に `TypeError` で拒否する。manifest と loader の `capabilities` は、
プログラムが使う標準ランタイムの領域（`text`、`list` など）を表す。証明のない標準 API は、
ここに載らずにビルドが失敗する。Effect を返す公開関数の ABI は受け入れ判定が別で、
上の新しい型にはまだ対応しない。

プログラムの中では、TS ターゲットと同じ結果になる標準 API を使える。

| 分類 | 使える API |
| --- | --- |
| コレクション | Map、Set、範囲と内包表記、並べ替え、グループ化、iterator、`reduceUntil`、`chunksOf`、`windows` |
| 数値 | Int の checked・saturating 演算、Int・Float と文字列の変換、Float から Int への丸め、`sqrt` と定数 |
| 辞書 | 標準の Show・Debug・Eq・Ord・Hash と `deriving`、Monoid・Reducible の畳み込み（`sum`、`combine` など） |
| 高階 | Array・List・Maybe・Either・NonEmptyList・Validation の Functor・Applicative・Monad・Traversable、利用者の instance と継承したスーパートレイト |
| 文字列とバイト列 | `std/text`、Bytes、hex、base64、UTF-8 の変換、`sliceScalars` |
| JSON | parse、stringify、`deriving JsonEncode, JsonDecode` の codec と decode のエラー |

Float の `pow`（`**` と `std/float.power`）は、NaN・無限大・0・1 などの特殊値を ECMAScript の表どおりに
扱い、ここは TS ターゲットとビット単位で一致する。それ以外の値は ECMAScript でも近似で、JS エンジンごとに
最後の桁が違いうる（JavaScriptCore は `0.9 ** 1000` を正しい値から 100 ulp 以上ずらす）。WASM は native と
同じ実装をプログラムに含めるので、どのホストでも同じ結果になり、正しく丸めた値との差は 1 ulp 以内に収まる。

結果が TS ターゲットとずれうる API は、ビルド時に位置付きで拒否する。Regex、
JS の `Math` と丸めが違う数学関数、Unicode と書記素の表（TS ターゲットは JS エンジンの Unicode
版に従う）がこれに当たる。Effect、Stream、monad transformer、`forEach` も純粋な公開関数からは使えない。

```typescript
import { loadProgram } from "./program/program.mjs"
const program = await loadProgram(wasmBytes)
const prefix = program.exports.label("合計: ")
const callback = prefix(40)
prefix.dispose()
console.log(callback(2)) // 合計: 42
callback.dispose()
program.dispose()
```

JSの一回の呼出しは一つのsource値を適用する。Unitも一段階であり、辞書の導入や
返り値関数の引数と混ぜない。返却callbackはstrongな外部rootで、detachするまで捕捉を保つ。
tokenは再利用せず、detach／instance dispose後の呼出しはWASMへ入らず拒否する。
通常disposeはglobal・辞書・callbackのrootを解放し、managed-live0を検査する。

Effect を返さない公開関数の実行中に Defect（ゼロ除算やオーバーフローなど）が起きると、WASM は
trap し、loader は `ProgramWasmDefect` を投げる。そのメッセージは TS ターゲットと同じ
`ファイル:行:列: Seseragi Defect: 内容` の形で、`kind` は `"defect"`、`location` は
`{file, line, column}` になる。Defect を記録しないまま止まった trap（スタックの使い切りなど）は
`kind: "trap"` で区別する。どちらの場合も、起きた公開関数は `origin` に残る。

Effect を返す公開関数では、型付きの失敗は `{tag: "Failure", error}`、明示的な Defect は
`{tag: "Defect", messages}` として結果に返る。起きた場所は、失敗なら `location`、Defect なら
メッセージごとの `locations`（位置のないものは `null`）で読める。どちらも結果の比較に影響しない
ように、列挙されないプロパティにしている。

このcheckedな完全関数型は共有TS loweringでも使う。pureで単相・制約なしの自己参照関数は、
primitive／Tuple／Maybe／Eitherと関数で閉じる型をconst注釈へ残し、TSの再帰推論による
TS7023を防ぐ。unknown、nominal参照、generic、辞書やasyncの署名へ型を補う処理は加えない。

loaderはIntのsafe範囲、UTF-8／surrogate、Tupleの要素数とown data field、Maybe／Eitherの
variantを検査する。Unitは`undefined`、Tupleはreadonly array、Maybe／Eitherは
`{tag, value}`（Nothingは`{tag}`）で、境界は16MiBまで。loaderとWASMの契約を初期化前に
照合する。この照合は任意の悪意あるWASMを安全に実行する仕組みではない。

整数Defectもengineのstack trapも`ProgramWasmDefect`となり、instanceをretireして
host所有参照を閉じる。originは呼出した公開関数を指し、内部の演算位置までは保証しない。
RustのunwindやEffect finalizerの完了をtrap後に主張せず、`managedLiveAtClose`はnullのままにする。
WASM physical heapの回収時刻も保証しない。新しいinstanceで実行を再開できる。

```sh
python3 scripts/build-program-wasm-demo.py --cli seseragi --out target/program-demo
python3 -m http.server 8080 --directory target/program-demo/site
```

このsampleは、別のSeseragi sourceを既存web targetでTSへ生成し、task foreign bridgeから
program WASMを呼ぶ。画面で成功値・Eitherのdomain failure・callback detach・instance dispose・
Defect後の再生成を確認できる。assetの配置はsample scriptで明示している。標準package buildへの統合は次の経路を使う。一般の同期host callbackは残る。UIの状態を保ったままの差し替えは[Console providerと開発中の差し替え](#console-providerと開発中の差し替え)を参照。providerless Effectと型付きのhost Effect callbackは次の別ABIで扱う。
これだけで#814／#815や実用化全体を完了扱いにしない。

## providerless Effectを実行・取消する

閉じた公開Effectを選ぶと、`seseragi-program-wasm-effect-v3`を生成する。
pure ABIとは別のloaderとresumable runtimeを使い、従来のpure出力を保つ。
source引数を適用するとcoldな`OwnedEffect<E, A>`を返し、`run()`で実行を開始する。
辞書factory、source引数、返り値関数とEffectの実行を一段階へまとめない。

```typescript
const plan = program.exports.value("雪")
const execution = plan.run()
const outcome = await execution.result
switch (outcome.tag) {
  case "Success": console.log(outcome.value); break
  case "Failure": console.log(outcome.error); break
  case "Defect": console.error(outcome.messages); break
  case "Cancelled": break
}
plan.dispose()
await program.dispose()
```

`Success`、型付き`Failure`、明示的な言語`Defect`、`Cancelled`を区別する。
`std/effect.die`はStringを受け取るcoldなDefectで、`recover`や`mapError`の対象にはならない。
scopeの全finalizerをLIFO順で試み、cleanup Defectを失わず結果へ渡す。
明示Defectの後もinstanceは使える。予期しないWASM trapやprotocol違反はinstanceをretireし、
その場合のRust unwindやfinalizer完了を保証しない。

一つのinstanceで実行できるroot Effectは一つである。boundedなmachine turnの間でJSのtaskへ
制御を返し、`execution.cancel()`は取消を要求する。開始済みのacquisitionと登録済みfinalizerを
保持し、masked cleanupを終えてからterminal outcomeを公開する。planのdetachは実行を取り消さず、
実行側がそのplanを保持する。返却callbackも独立したrootであり、planのdetach後に利用できる。
`program.dispose(): Promise<void>`は新しい呼出しを止め、実行中のrootを取消し、cleanup完了後に
全rootを解放してmanaged-live0を確認する。dispose中のcleanup Defectは解放後にrejectする。

このABIはproviderを持たない閉じた型と、生成前に証明した式だけを扱う。Intはsafe範囲の
値の受渡しに限り、演算は含めない。String連結、Bool分岐、Tuple／Maybe／Either、source関数の
保存・部分適用・返却closureと、選択した標準Effect操作を扱う。標準Effect関数自体の保存・部分適用、
公開Ref、公開Fiber／Deferred、host入力callback、open provider row、未証明の式や
同期依存cycleは、未使用のbodyにあっても位置付きで拒否する。取消はcooperativeで、
host I/O providerやOS resourceのWASM ABIを実装した意味にはならない。

公開するEffect関数は、trait制約のない型パラメータを持てる。その型パラメータの値は、pure ABIと同じく
ホストの値を番号で預かって返すだけで、成功・型付きの失敗・返却callbackのどれでも同じ値が返る。
型パラメータを持つ補助関数の呼び出し、型パラメータの値をRefに入れること、trait制約は拒否する。
host Effect ABI（hostのcallbackを受け取る関数）では、型パラメータを持つ公開関数を拒否する。

内部ではcanonicalな`std/ref::Ref<A>`の`make`／`get`／`set`／`update`／`modify`を使える。
`update`と`modify`の変換関数は、ほかのbodyと同じ規則で検査する（Intの演算は含めない）。
`modify`は変換関数が返すTupleの1つ目を結果に、2つ目を次の中身にする。
payloadの`A`は既存の閉じたdata codecに限り、callback・Effect・別のRefを保持できない。
Refの型やhandleを公開codecへ加えず、内部状態をcaptureした返却callbackとcold planが
同じcellを保持する。factory planを再実行すると独立したcellを作り、保存済みplanは元の
callbackをdetachした後もその状態を更新できる。tracingはglobal初期化前に有効にする。
受入例は`program-wasm-private-ref.ssrg`と標準Web packageの
`program-wasm-private-ref-package`。文字列の蓄積、update・modify、Failure・Defectは同じbodyのstrict TS／nativeと比較する。
取消後のLIFO cleanupとinstance終了時のroot解放は実WASMでも確認する。

providerlessなEffect ABIでは、rootのEffectをnativeのschedulerのroot Fiberとして動かす。
`std/effect`のfork・await・poll・join・interrupt・yieldNowと、`std/deferred`の操作を内部で使える。
Deferredの中身はRefと同じく閉じたdataに限り、Fiber・Deferredの型やhandleは公開codecへ加えない。
`await`・`poll`の結果の`FiberExit`と、Deferredの`poll`の結果は公開関数から返せる。
このABIはtimer・file・子process・stdin・signalを受け入れないので、schedulerのturnはhostの時計を読まない。
どのFiberも進めないとき、`ssrg_poll`は停止中（5）を返す。loaderはpollをやめて結果を保留にし、
`cancel()`かdisposeで再開する。TSで誰も完了しないDeferredを待つのと同じく、結果は自然には決まらない。
`ssrg_cancel`はroot Fiberを取消し、root scopeを閉じるときに子Fiberを取消してfinalizerを待つ。
host Effect ABIは一つのrunで保留するhost要求を一つだけ持つので、Fiber／Deferredを拒否する。
受入例は`program-wasm-fibers.ssrg`で、TS・native・Bun・NodeのWASMで同じ順序になることを比べる。
`yieldNow`後に子Fiberが進む量はnativeとTSで異なり（#1264）、WASMはnativeと同じになる。
tuple pattern、fallibleなInt演算は含めない。

Preludeの`succeed ()`と標準moduleを明示した`effects.succeed ()`は匿名Unitを渡せる。
同名のnominal Unitとはcanonicalな型identityを区別し、暗黙の変換を加えない。

## 型付きhost Effect callbackを渡す

公開関数の引数に、閉じた`A -> Effect<{}, E, B>`を持つ関数を渡せる。source引数は複数でもよい
（`A -> B -> Effect<{}, E, R>`）。Effectを返さない同期のhost関数（`A -> B -> R`）も渡せる。
この場合は`seseragi-program-wasm-host-effect-v3`を生成し、pure／providerlessの出力を保つ。
引数・成功値・失敗値には既存の閉じた値codecを使い、成功／失敗の`Never`は値を持たない。
open row、generic、公開Ref／Fiber／Deferred、foreign handleやConsole以外のproviderは生成前に拒否する。

| host関数 | WASMからの呼び方 | hostが受け取るもの |
| --- | --- | --- |
| `A -> B -> Effect<{}, E, R>` | すべてのsource引数がそろったcold planを`run()`が実行するときに一度呼ぶ | source引数と`{signal}` |
| `A -> B -> R` | すべてのsource引数がそろった時点で、その場で同期的に呼ぶ | source引数だけ |

同期のhost関数は、WASMのimport `seseragi.ssrg_host_call`／`seseragi.ssrg_host_take`で呼ぶ。
loaderが結果を預かり、WASMが自分のmemoryへ写すので、呼出し中にloaderからinstanceへ入り直すことはない。
host関数がthrowした場合、Promiseを返した場合、型の合わない値を返した場合は、pure関数のDefectと同じく
instanceをretireし、`ProgramWasmDefect`にその理由を載せる。呼出し中のinstanceはbusyなので、
host関数から同じinstanceの関数を呼ぶ再入もDefectになる。別instanceは独立して使える。

```seseragi
pub effect fn transfer
  request: (String -> Effect<{}, String, String>) ->
  release: (String -> Effect<{}, Never, Unit>) ->
  input: String -> String fails String = effects.scoped $ do {
    resource <- effects.acquireRelease (request ("open:" + input)) release
    result <- request ("read:" + resource)
    effects.succeed ("processed:" + result)
  }
```

生成TSの`HostEffect<A, E, B>`は`(argument, {signal})`を受け取り（source引数が複数なら
`(argument0, argument1, ..., {signal})`）、
`HostResult<E, B>`またはそのPromiseLikeを返す。結果は`Success`の`value`、`Failure`の`error`、
`Defect`の`messages`で、hostから任意の`Cancelled`を返すことはできない。
AbortSignalはtransportの情報であり、Seseragiのsource arityには加えない。
host関数の適用だけではI/Oせず、cold planの`run()`がその関数を一度呼び、応答を待って再開する。
hostのthrow／rejectや不正な応答は言語Defectへ変換し、登録済みfinalizerを試みる。

取消はunmaskedなhost operationのsignalへ通知し、operationの応答を待つ。acquisitionとfinalizerは
maskを保つ。取消中にacquisitionが成功した場合もreleaseを登録し、releaseの応答後に結果を公開する。
async disposeもこの終了を待ち、正常終了でcallback・plan・host登録とmanaged rootを解放する。
host登録は捕捉している最後のlanguage値が解放された時にも回収する。planのdetachだけで実行は取消さない。
同じinstanceへのsource呼出しはhost応答の待機中に拒否し、別instanceは独立して利用できる。

非協調的なPromiseの強制終了や、host関数が自分自身のinstanceのdispose完了を待つ循環は扱わない。
hostに渡したresourceの意味と実際のcloseはhost側が所有する。受入fixtureは実際の非同期fetchと
JSのresource記録を使い、OS file descriptorのWASM ABIを実証したとは扱わない。
予期しないengine trap／protocol違反ではinstanceをretireし、Rust unwindやfinalizer完了、
managed root0を主張しない。一般interopや#814／#815全体の完了とは分ける。

内部data Refとhost callbackを併用する場合も、同じcanonical型・operationのadmissionを通す。
`program-wasm-host-ref.ssrg`は、host応答の成功後にString状態を更新するcold factoryを返す。
取消後に届いたbodyの応答はcommitせず、Refを読むLIFO finalizerのhost応答を待ってから
terminal outcomeとdisposeを完了する。Refへの既存の書込を一般にrollbackする契約ではない。
host leaseをRefのpayloadに入れず、callbackと保持planのcaptureとして追跡し、最後に両方を解放する。
標準Web packageの`program-wasm-host-ref-package`は、同じpackageのinput.txtをfetchして蓄積する。

## Console providerと開発中の差し替え

### Console providerを使うEffect

`with Console`を要求するEffectを公開すると、host Effect ABIを生成する。requirement rowは
WASMの中では使わず、providerはloaderが持つ。

| 場所 | 役割 |
| --- | --- |
| WASM | Consoleの各操作（print・println・error・errorLine・flush）でrunを止め、操作とStringを要求として出す |
| loader | `run(environment)`で受け取った`environment.console`の同名methodを呼び、成功・`ConsoleError`・Defectを戻す |
| 宣言 | `ProviderEffect<E, A, { readonly console: ProgramConsole }>`。TS runtimeの`liveConsole`をそのまま渡せる |

止まる位置はhost Effect callbackと同じなので、acquireの途中とmaskされたreleaseの中のConsole呼び出しは
取消で中断しない。maskされていない呼び出しは、応答が成功でも取消の要求があればCancelledになる。
Consoleのmethodは取消を受け取らないので、loaderは応答を待ってから戻す。

`std/prelude::Console`以外のproviderを要求する公開Effectは生成前に拒否する。公開Effectが
Consoleを要求しないのに内部の関数だけがConsoleを使う場合も拒否する。test fixtureは
`program-wasm-console-provider.ssrg`。

### 開発中にUIの状態を保ったまま差し替える

`seseragi dev`はbuildごとに、`program.wasm`以外の配信fileと、各`program.wasm`の要約値を記録する。
`program.rs`・`program-wasm.json`・`artifact-manifest.json`はWASMの要約値を含むので、前者から除く。
pageは`/__seseragi_dev/swap?from=<自分のversion>`で、差し替えでよいかを尋ねる。

- `program.wasm`だけが変わった場合、pageは`seseragi:program-update`を出し、
  `installProgramReload`がbrowserのprogram lifetimeで差し替える。
- それ以外の場合と差し替えに失敗した場合は、従来の`seseragi:before-reload`からfull-page reloadする。

loaderは、WASMに埋め込まれた型の情報からsource上の位置を除いて照合し、位置はWASM側から読む。
このため、関数の本体だけを直したbuildではloaderと生成UIが変わらず、差し替えの条件を満たす。

差し替えでは、新しいinstanceをすべて作れた場合だけ切り替える。生成loaderの`exports`は
現在のinstanceを呼ぶ固定の関数なので、UIは同じ参照を使い続けられる。旧instanceは公開関数を
閉じたうえで「退役中」として残し、それが返したcallback・Effect plan・実行中のrun・host要求が
すべてなくなってから`dispose`する。page全体を閉じるときは退役中のinstanceも閉じる。
`dev.rs`の`watches_host_effect_programs_and_drains_the_old_application_before_reload`が、
実際のWASMでこの流れを確認する。

## 同じpackageのWASM計算とTS UIをbuildする

rootの`seseragi.toml`で計算moduleと公開関数を選ぶ。

```toml
[web.programs.calculation]
module = "calculation"
exports = ["label", "validate", "staged"]
```

```sh
seseragi build examples/spec/fixtures/rust-backend-projects/program-wasm-package \
  --target web --profile development --out-dir target/program-site
```

このpackageにはSeseragiの`src/calculation.ssrg`と`src/main.ssrg`がある。標準build一回で計算を
program WASMへ、UIをTSへ生成し、手動copyなしで配布できる。`host/bridge.ts`は生成virtual
packageの`@seseragi/programs/calculation`から`loadProgram`、所有callbackの型と
`programWasmPath`をimportする。WASMは`new URL(programWasmPath, document.baseURI)`から取得する。
外部TSの通常のmanifest／lockfile入力も必要である。

選択moduleはsource rootに対するcanonical module pathで、UIのrun entryを変更しない。
共有loaderでそのimport closureを読み、path dependencyの可視性・ownerと初期化順を保つ。
計算moduleから未使用のEffectやforeignを削って認定することはしない。root Web設定が選んだ
pure、providerless Effectまたは型付きhost Effect callbackのABIを生成し、dependency manifestのprogram設定を自動実行しない。実際に生成した
moduleのidentityとloader digestを渡してUIのbrowser importを検査する。

`programs/calculation/`にWASM・loader・型宣言・生成Rust・receiptを配置する。通常の
`artifact-manifest.json`の`programs`へcanonical module、ABI、host importと各assetの相対pathを、
`files`へ実際のbytesとSHAを含める。development／releaseのUIを同じ経路でbundle化する。
型・capability・rustc・bundleの失敗やpublic assetの衝突、検査済みsourceの変更があれば
途中のsiteを公開せず、前の完成artifactを保持する。source／manifestのreceiptを通常の出力と分けない。

`seseragi dev`も同じproducer・UI compile・一括公開を使い、計算module・path dependencyとUIの
変更を監視する。失敗時はそのsessionの最後の完成siteとversionを保持する。reload clientは
HTMLをserveした時のversionを使い、初回fetchで新しいbuildを見落とさない。

生成UIのloaderから作るinstanceはbrowser applicationのlifetimeへ登録する。watchのfull-page
reloadではTS UIをcancelし、finalizer・DOM・providerの終了を待ってから残るinstanceを閉じる。
UIのfinalizerが旧callbackを使える順序を保ち、開始済みloadも回収してからnavigateする。保存callbackは閉じた
ownerを拒否する。trapは従来どおりretireし、Rust unwindやWASM physical heapの即時回収は保証しない。
手動disposeとstandaloneのraw program ABIは維持する。UI stateを保持するHMR、WASM source mapと
host providerを持つ一般Effect ABIは未対応で、到達点3や#814／#815の全体完了とは分ける。Effect instanceの
非同期disposeも完了を待つ。通常のtab終了ではbrowserが
非同期処理の完了を待つ保証はなく、制御したwatch reloadと同じ終了保証を主張しない。

## 共有frontend

`seseragi-driver::compile_core_module`はTS lowering / emissionを呼ばない。
既存TSの`compile_module`とprojectのchecked-module loweringも同じCoreCompilation経路を使う。
`CompiledModule`の既存TS APIは互換性を維持する。backend間で一つの巨大な生成物structを共有せず、
Rust側は`RustArtifact`、`RustMetadata`、`RustBackendError`を返す。

## 値、closure、メモリ

pure ABI名は`rust-erased-pure-v1`、同期Effectは`rust-erased-sync-v2`、
Fiber / Deferredを使う生成物は`rust-erased-cooperative-v3`、FileSystemを使う生成物は
`rust-erased-async-v4`。型消去した共通値`V`を使い、generic / HKTをRustのgenericsで
再現する必要をなくす。Unit / Int / Boolは即値、文字列・collection・ADT・関数・dictionaryは
immutableな共有ノードを使う。Intは既存言語のsafe integer範囲を維持し、算術で検査する。

closureは`captures: Vec<V>`と`fn(&[V], V) -> V`の組である。非捕捉のRust関数pointerを使うので、
値への参照がopaqueな`dyn Fn`の中に隠れない。CoreIrのfree-variable分析で必要なterm nameと
hidden dictionaryだけを捕捉し、不明な式はscope全体へ保守的に戻す。

共有cloneは内容を複製しない。最後の参照を破棄するときはthread内の作業キューへノードを入れ、
親の破棄で発生する子の破棄もキューへ積む。これにより深いADT・collection・captureの破棄が
Rustのcall stackを再帰的に消費しない。inspection表示も明示的なstackで走査する。

pure programは通常のRCを使う。Ref / Fiber / Deferredを使うmoduleでは実行前にweak registryを有効にし、
全container、closure、dictionary、Effect captureのedgeをtraceする。外部rootは強参照数から
内部edgeとcollectorのsnapshotを差し引いて求める。到達不能なRef、完了したFiber / Deferredのpayload edgeを切り、反復Dropで回収する。

mutableなedgeを持つRef / Fiber / Deferredは、borrowのないcheckpointでtraceと切断を行う。local recursive closureや
opaque foreign capture、Signalはまだ未対応。callback captureをWeakへ変えない。
collectorはlanguage finalizerを実行せず、finalizerはscopeの所有物として実行loopが管理する。
full scanを512 checkpointごととroot終了時に行う。pending file I/Oのcaptureはruntime thread側のtaskがrootとして保持する。停止時間の上限は未実装。

## CoreIrで共有する分析

`seseragi-lowering`へtargetに依存しない三つの分析を置いた。CoreIr自体は書き換えない。

- `known_pure_call_shape`: 宣言のparameter数から部分適用・完全適用・返却関数への適用を区別する。
  return typeの矢印数をsource arityとして数えない。lexical shadowingとdeferred evidenceは
  backend側で除外する。
- `is_closed_local_evidence`: parameter evidenceを含まないlocal dictionary依存木を判定する。
  imported / standard / derived / supertrait / method constraintsはここで共有可能と断定しない。
  この判定だけで初期化移動を認めず、backend側でfactoryがmethod closureのみを構築することを確認する。
- `core_free_variables`: term nameとhidden evidence parameterを別に扱い、lambda、順次let、
  decision branchのscopeを解釈する。未対応shapeは`None`を返し、勝手にcaptureを落とさない。

Rustの既知関数の完全適用はdirect helperへ落とす。部分適用・alias・返却関数はcurried ABIを保つ。
通常のcallは各stageを適用してから次の引数を評価する。たとえば`returned a b`では、`returned a`の
bodyが実行されてから`b`を評価する。選択済み辞書で証明できるlocal callable以外の、未対応stagingは診断する。

閉じた単相のmethod参照は、選択済みprimary辞書から得た関数値をそのまま保持する。
保存した`add`や`eq`へ左引数を渡すと、そのsource stageを実行し、返った関数を保存する。
nativeは辞書のowner・型引数・constructorのkindと、実装のsource parameter / bodyの返り値型を照合する。
letで汎化するaliasやmethod固有制約の辞書導入は別に扱う。これらのmethod参照と、source引数を並べ替える
標準演算子のstrict評価は、[部分適用のIssue](https://github.com/KentaroMorishita/seseragi/issues/887)に残る。

純粋関数の直接の自己末尾callは、if / decision / pure sequenceの末尾を辿ってloopへ落とす。
次のdictionaryと全引数を左から右へ評価した後、freshなloop storageへ代入する。各周回のsource
parameterはimmutable snapshotなので、closureが前の値を保持でき、letによるshadowingもstorageへ
干渉しない。部分適用と返却関数のABIは維持する。返却lambda内のcall、alias経由、相互再帰、
非末尾callをこの変換の対象にしない。Effectは別の明示的frameでstackを管理する。

dictionaryはthread内cacheで遅延共有する。static local factoryも入れ子のclosed factoryも共有し、
parameter-dependent factoryは共有しない。cache keyはinstance identity、type arguments、依存evidenceを
含めた選択済みCore evidenceに基づく。factory evaluation中はcacheをborrowしない。harness終了時に
明示的にcacheを空にする。TLS破棄時のcache teardownも検証する。

TypeScriptの出力を実測して改善が見えた二つの処理を、この分析へ戻した（#816）。
TS backendはfree-variable分析を非再帰letのinitializer scope判定へ使う。同名の外側の値を
参照するinitializerは新しいbindingのscope外で評価し、JSのTDZに捕捉される不具合を防ぐ（#820）。
direct helperとdictionary factoryの共有はRust backendの実装であり、TSへ同じ変換を導入したとは扱わない。
TS / nativeのscalar self-tail loop認定とscalar global readの共通改善は#822 / #843で検証した。
過去の測定用TSコピーの改善率を製品性能として扱わず、条件と適用範囲を#816で追跡する。

## 対応範囲と診断

対応するのは、pure / 同期Effect function、返却closure、部分適用、generic / HKTの型消去、
選択済みのuser instanceとnested dictionary、Int / Bool / Unit / String、基本Char / Float / List、
Tuple / Array / field-only Record、local ADT、decision、let / effect sequence。
Show / Debugは対応済みの標準辞書と選択済みchild methodを使う。
BoolとUnitの`==`／`!=`はcanonicalな`std/bool::Eq`／`std/unit::Eq`の型とevidenceを照合する。
Boolの前置`!`も入力と結果のcanonicalなBool型を確認し、operandを一度だけ評価する。
Stringの`==`／`!=`と保存・部分適用は、canonicalな`std/string::Eq`の型と選択済みevidenceを照合する。
比較はUnicode正規化を行わず、内容で判定する。左右の式を一度ずつ評価し、保存した左引数は
返却closureの寿命まで保持する。`filesystem-string-equality.ssrg`はUTF-8入力の内容で分岐し、
別fileへ結果を書き出す。`program-wasm-string-equality-package`は同じ比較を通常Web buildの
typedなprogram関数と返却callbackで使い、callbackとinstanceを解放する。
`std/text.lines`と`std/text.join`は、canonicalなString/Array<String>の型とsourceの適用段階を
確認してnativeで実行する。linesはCRLFを一つの改行として扱い、CR/LF/NEL/LS/PSでも分割する。
途中の空行は保持し、末尾改行による最後の空要素は加えない。joinは行の内容と順序を保つ。
`filesystem-text-line-filter.ssrg`は空行を除いて別fileへ書き、読込失敗時の既存出力を保護する。
同じ計算を使う`program-wasm-text-line-filter-package`はString入出力と返却callbackを公開する。
Array<String>は内部値として使い、公開Array codecの対応を意味しない。
`std/int.parse`はStringを十進Intへ変換し、標準の`IntParseError`を持つEitherを返す。
canonicalなowner、閉じた型、kindとsourceの適用段階を確認し、保存・返却したparseも扱う。
符号とsafe integer範囲、先頭の0、不正な桁の位置と最初の失敗を既存TS契約に合わせる。
`filesystem-decimal-aggregate.ssrg`と`decimal-file-aggregate` packageは各行を集計し、
成功時だけ別fileを置換する。parse/read失敗とoverflowのDefectでは既存出力を保ち、
resource scopeを解放する。標準の`Show<std/int::IntParseError>`は4つのconstructorと
payloadを表示し、同名のlocal型のinstanceとはcanonical ownerで区別する。保存したmethodでも
sourceの引数を一度だけ評価し、型・kind・evidence・返り値を証明できないCoreIrは生成前に拒否する。
radix指定や他の数値変換、IntParseErrorのEq/Debugはこの対応に含めない。
`std/float.parse`はStringをFloatへ変換し、標準の`FloatParseError`を持つEitherを返す。
Int parseと共通の境界でcanonical owner、kind、source arity、引数/返り型とevidenceを検査する。
ASCIIのdecimal/exponent構文を先に検証し、不正文字のUTF-8 byte offsetを返す。
構文が正しくても数値変換で範囲を超えた場合はFloatParseOverflowとなる。
subnormal、underflowとsigned zero、明示したNaN／Infinity／-Infinityは既存TS契約を保つ。
`filesystem-float-aggregate.ssrg`と`float-file-aggregate` packageは小数の各行を合計し、
成功時だけ別fileへ書く。2.5と3.75は6.25、空入力は既存Float表示の0.0となる。
読込・parse失敗では既存出力を保持し、cold計算のFailure/Defectでもresource scopeを解放する。
Float演算の合計がInfinityやNaNとなる場合も既存TS契約に従う。標準FloatParseErrorの3つの
constructorは明示matchで表示し、新しいShow/Debug/Eqは含めない。
`std/float.toInt`と`roundIntegral`は、共通numeric境界でcanonicalなRoundingModeと
FloatConversionError、引数/返り型、kind、evidenceとsource arityを照合する。
6種類の丸めをTSと揃え、roundIntegralはsigned zeroとNaN/Infinityを保つ。
toIntは非finiteを型付き失敗にし、丸めた後のsafe Int範囲を検査してzeroを正規化する。
`filesystem-float-round.ssrg`と`float-round-file` packageはHalfEvenで各行を整数化し、
全行の成功後に別fileへ書く。入力と失敗時の既存出力を保ち、保存・返り値converterと
cold Failure/Defectでも評価順、scope解放とroot0を保つ。
Float Eq/Ord、power/stdmathと新しいnumeric errorのShow/Debugはこの範囲に含めない。
nativeのInt除算と剰余はcanonicalな`std/int::Div`／`std/int::Rem`の型・evidence・source段階を照合する。
商は0方向へ切り捨て、剰余の符号は被除数に従う。保存したmethodや再利用する部分適用でも
同じsafe integer範囲を保つ。0による除算・剰余はDefectとなり、Effectのresource scopeを閉じてから
processを終了する。Powとprogram WASMのInt除算・剰余は、この対応には含まない。
Arrayの`values[index]`はcanonical Array / Int / Maybeと要素型を検証し、
receiver、indexをこの順で一度ずつ評価する。負数・範囲外・空配列ではNothingを返し、
有効な位置では要素の共有edgeをJustへ保持する。取り出した関数・Ref・cold Effectは
配列本体を破棄しても使える。固定長Arrayパターンと`std/array.get`は未対応。
標準MaybeのShow / Debugも選択済みchild methodを使い、Nothingでは呼び出さない。
検証済みのglobal / local / method部分適用では、渡した引数を作成時に評価する。
Maybe表示も既存のclosed dictionaryと残るsource parameterの検査を通る範囲で扱う。
未証明の型・辞書stagingは生成前に拒否する。部分適用した関数値をArrayへ保存・取得する経路も扱う。
Effectはsucceed / fail / defer / flatMap / recover / mapError、Refはmake / get / set / update / modify、
resourceはscoped / acquireRelease、Consoleはprint / printlnとqualified std/consoleの出力を扱う。
Consoleの引数はStringに限り、他の値は`show`で明示的に変換する。引数の評価はcoldな出力処理の作成前に行う。
`std/path`のcurrent / parse / child / join / render / normalize / isAbsolute / parent /
fileName / extensionと、`std/fs`のreadTextUtf8 / writeTextUtf8をnative file workerで扱う。
write modeはReplace / CreateNew / Append。Pathはcanonical ownerを持つopaque値として保持し、
String aliasへ置き換えない。必要なPath・filesystem・UTF8エラーの選択済みShow / Debugと、
`std/effect.fromEither`のfailure / success型を照合する。
小さいファイルを全量で読み書きし、handleはoperationが所有する。成功・失敗とも一度closeし、
read / write / flushの失敗をcloseの失敗で上書きしない。成功後のclose失敗は型付き失敗になる。
Effectの作成はI/Oせず、同じEffectを実行するたびにI/Oを行う。
この範囲はFileSystemの標準host実装に限る。packageの明示filesystem provider選択やprovider artifactを含む構成は出力前に拒否し、
JavaScript providerを黙ってnative hostへ差し替えない。全FileSystem API、
低水準handle公開や一般のprovider ABIの対応を意味しない。

Effect machineはstate、継続frame、resource scopeを保持して中断・再開する。単一runtime threadの
FIFO queueでcheckpointごとにrunnable Fiberを進め、managedな`V`をhost threadへ渡さない。
`fork` / `await` / `poll` / `join` / `interrupt` / `yieldNow`と、`std/deferred`の
make / await / poll / complete / succeed / failを扱う。source引数、環境row、failure / success、
opaque型のcanonical ownerと各slotのvalue kindを、callと保存した関数値の両方で照合する。

scopeは未完了childへcancellationを要求し、cleanupを待つ。待機者だけの取消はtarget Fiberや
Deferredを完了させない。Deferredは最初の完了だけを受け入れ、waiter登録順で再開する。
resource取得成功から登録までを保ち、finalizer中は取消をmaskする。finalizerがDeferredで
待機しても継続を保持し、他のFiberを動かせる。collectorは待機中のframeとscopeをrootとして扱う。
完了したFiberのtyped failureはjoinで伝播し、awaitではFiberExitになる。Defectはfailureへ変換しない。

readTextUtf8 / writeTextUtf8はownedなrequestとresultだけをworkerへ渡し、runtime threadのtaskを中断する。
他のFiberは進行を続け、hostの完了通知後にworkerをjoinして同じtaskを再開する。handleはworkerが
成功・typed failure・Defect・取消のいずれでも一度closeする。open / read / write / flushに存在しない
abortを作らず、実行中のOS呼出しを待ち、chunk間で取消を確認する。取消後の遅い結果を成功・失敗として
公開せず、closeのDefectはcleanupとして保持する。scopeとinterruptはこのdrain・close・joinと
利用者のmasked finalizerが完了するまで待つ。

`std/clock.sleep`は、native CLIで`--provider std/clock::Clock=seseragi/runtime-native#clock-sleep`
を明示して使う。既存のProvider ContractにあるcanonicalなClock／Duration、Never／Unitと
一つのsource引数を検査する。`std/time.milliseconds`は0〜2^63−1 nsを正確に保持するopaque
Durationを作り、負値と範囲外は既存のDurationErrorを持つEitherで返す。
保存・返却した変換関数とsleepも同じsource段階を保つ。

sleepの作成は待機せず、実行時にschedulerへdeadlineを登録する。待機中もsibling Fiberは進行し、
取消時はtimerを解除してからscopeの解放へ進む。取得成功後は次の取消checkpointより先にfinalizerを登録し、
finalizer中は取消を保留する。
finalizerのsleepを含むcleanupを完了してから結果を公開する。`filesystem-delayed-transform.ssrg`と
`delayed-file-transform` path packageは、待機後のfile変換と取消時の旧output保持を受入にする。

nativeの選択はtarget receiptへoperation範囲とContract digestを記録する。TS用lockのBun Clockを
nativeへ読み替えない。providerの選択は、nativeのtoolchain catalog（仕様15.55）に対して、TSと同じ
`[providers]`、toolchain default、診断の規則で行う。`--provider`とroot manifestの`[providers]`が同じservice
に別のidentityを指す場合、dependency packageの`[providers]`、provider artifactは出力前に拒否する。
manifestがTypeScriptのproviderを指す場合は`provider.selection-unavailable`になる。
Clock now、他のDuration API、WASMのClock row、一般provider ABIとnative provider lockは未対応。

外部process shutdownのcooperative処理、強制OS abort、race / parallel API、Queue / Stream等は
未対応。compiler WASMの生成TSで動くことと、一般program WASMの対応も分ける。

検証済みのsource module / path packageをlinkし、単相globalの初期化順も保持する。
全source moduleを検査し、未使用の未対応declarationも黙って消さない。

CoreIrはgeneralizeしたlet lambdaと名前付きlocal functionのbinding scopeを区別する。
let lambdaは前のlexical scopeを捕捉し、名前付き関数のbodyは自身の名前を参照する。
TSはlet lambdaを外側のscopeで生成してからbindingし、nativeは未対応のlocal self参照を
同名の外側の値へ解決せず、生成前に拒否する。

非再帰の制約付きlocal functionとgeneralizeしたlambdaは、呼出しごとの辞書を受け取る。
内部の辞書factoryとsource parameterの段階を分け、選択済みevidenceを辞書frame内のindexへ対応づける。
外側から継承した制約も明示的に渡す。辞書とterm captureは既存のruntime graphで追跡し、
保存関数・部分適用・返却closureが使う値を保持する。部分適用を作るときはcalleeと渡したsource式を
左から右へ一度だけ評価し、未使用でもDefectを省略しない。再利用時は評価済みの値を使う。
未証明のconstructor parameterやstagingは生成前に拒否する。

instance method固有の`where`制約も、instance factoryの制約と分けて扱う。
factoryの辞書を受け取ってmethod closureを作り、source parameterの後にmethod用辞書を渡す。
method内のevidence indexにはfactory側の制約数を加える。返された関数への追加引数は、
method用辞書を渡してbodyを実行した後に評価する。

この呼び出しでは、確定したsource parameter型とprimary / method制約をTyped HIRからCoreIrへ保持する。
nativeはcanonical owner・型引数・辞書の数を検査する。TSも同じsource arityを使う。
TSは渡されたsource引数を先に適用して残る関数値を保存し、未適用のsource引数とその後の辞書だけを
closureへ残す。nativeのmethodも同じ位置まで適用して保存し、method固有の辞書は残りのsource引数の後へ置く。
保存・返却closureの辞書は既存のcapture graphで追跡する。推論された標準Refは`std/ref::Ref`として比較し、
同名のユーザー型のownerと混同しない。

この修復はsource定義の関数と固有制約付きmethodの経路を対象にする。比較演算子のsectionや
標準関数専用の生成経路には、部分適用のstrict評価の調査・修復が残る（#887）。

現在の未対応範囲：残るasync API、残るstdlib API、一般のpolymorphic global、再帰local function、
record spreadと未対応pattern、derived instance、supertrait、一般のMonad辞書を使うdo、
一般のdeferred callable evidence、foreign / provider ABI、並列runtime、標準のprogram WASM target、
source map、一般のDefect provenance。Floatに標準Eq / Ord / Hashは導入しない。
直接の純粋自己末尾call以外はRust stackを使う。一般の再帰・相互再帰のconstant-stack保証はない。
深い値の破棄と深い関数callは別の境界である。

未対応CoreIrは`SES-RUST-0001`とsource byte rangeを持つtarget errorへする。frontendの型エラーは
既存診断を維持する。target検査に失敗した場合はRust sourceやnative outputを作らない。
pure inspectionのInt defectはRust panicとなる。Effect実行中のpanicはDefectへ移し、scopeを閉じて
から報告する。typed failureのpayloadは任意の`V`をそのまま保持し、recover / mapErrorへ渡す。
entryで未処理の一般のuser-defined errorに選択済みShowを適用することとsource frameの報告は残る。

## CLIと再現

Rust toolchainがあれば次を使える。`emit-rust`はrustcもBunも起動しない。
`build-native`はPATH上のrustcでhost native executableを作る。cross compilationはまだ公開しない。

```sh
cargo run --locked -p seseragi-cli -- experimental emit-rust \
  examples/spec/fixtures/rust-backend/ownership.ssrg \
  --entry probe --output /tmp/seseragi-ownership.rs

cargo run --locked -p seseragi-cli -- experimental build-native \
  examples/spec/fixtures/rust-backend/ownership.ssrg \
  --entry probe --out-dir target/rust-native-ownership

env PATH="" target/rust-native-ownership/program
# (42, 42, 11, 12)

cargo run --locked -p seseragi-cli -- experimental build-native \
  examples/spec/fixtures/rust-backend/filesystem-delayed-transform.ssrg \
  --entry main --out-dir target/delayed-file-transform \
  --provider std/clock::Clock=seseragi/runtime-native#clock-sleep
```

`build-native`は`program.rs`、`rust-backend.json`、`program`（Windowsは`.exe`）を保存する。
metadataは生成sourceのbackend、experimental status、ABI、logical module、entry、edition、
生成code内のdirect call / self tail call / closed dictionary site数を記録する。
速度やallocation削減の証明ではない。
このmetadataは既存production artifact-manifest契約へまだ統合しない。

## 検証と次のslice

新backendのunit/runtime testsとnative execution fixturesをRust workspace gateへ組み込んだ。
CLI testはpure 10 fixtureとEffect 14 fixtureをTSとnativeで実行し、stdout / exitとDefect以外の
stderrを比較する。native実行のPATHは空にする。所有権 / dictionary fixtureは1万回反復し、
cacheがwarmした後のlive node数が一定で、明示的なcache teardown後に0となることを確認する。
自己末尾再帰は100万段のsum、再利用した部分適用と各周回のclosure snapshot、generic辞書を
入れ替える再帰を256 KiB stackで検証する。counterは管理ノードのみを数え、RSSではない。

```sh
cargo test --locked -p seseragi-backend-rust
cargo test --locked -p seseragi-cli --test rust_backend
bun run check:rust -- -p seseragi-driver -p seseragi-lowering -p seseragi-backend-rust
bun run check
```

shared driver / compiler基盤とCLIを変更するため、scoped testsの後にrepository-wide gateを実行する。
WASMの正式生成物はLinux x64で再生成して確認する。macOS生成物をcanonicalとして上書きしない。
実際のgate結果と未検証境界は作業の検証記録に残す。

次の範囲と受入条件は[#809](https://github.com/KentaroMorishita/seseragi/issues/809)に集約する。
基本言語機能、stdlib / package、async provider、foreign ABI、program WASM、実測とCoreIr改善、
標準の開発経路と配布を別Issueで追跡する。全言語対応やstable化を現在のsliceの完了と混同しない。
