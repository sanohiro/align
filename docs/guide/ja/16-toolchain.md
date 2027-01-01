# ツールチェーン: alignc、align-repl、フォーマッタ、lint

> 🌐 [English](../16-toolchain.md) · **日本語**

`alignc` はコンパイラ、実行、整形、キャッシュ管理、検査の各機能を持ちます。`align-repl` は同じコンパイラを対話的に使うための別のバイナリです。複数ファイルのプログラムも1つのエントリファイルから始まり、インポートから依存グラフが決まるので、別のビルド定義ファイルは不要です。

## 実際に使うコマンド

```text
alignc check file.align         # whole-program の parse + typecheck + lint
alignc run   file.align [args…] # build + execute。後続引数は main(args) へ
alignc test  file.align         # 指定ファイルとインポート先のテストを実行
alignc build file.align         # current directory に <stem> という executable
alignc fmt   file.align --write # formatting をその場で正規化
```

編集中は `check` と `run` を繰り返し使います。複数ファイルのビルドでは、`.align` ファイルごとにモジュールをコンパイルし、明示的なインターフェースでインポートを検査して、到達可能な依存グラフをリンクします。`check-per-unit` はこのインターフェース単位の検査を行い、`emit-interface` は各単位の公開 API と、インターフェースおよび実装のハッシュを表示します。

## check が成功したときに分かること

`check` はエントリファイルと到達可能なインポート先をまとめて解析します。
`check-per-unit` は `build` と同じインターフェース単位のフロントエンド処理を使い、
検査済み HIR の検証、MIR への変換、値の生成元の認証まで行いますが、実行ファイルは出力しません。
各コマンドの診断範囲は次のとおりです。

| 診断の種類 | `check` | `check-per-unit` | `build` |
|---|---|---|---|
| ソース読み込み、構文、名前、型、lint、move、borrow、region、effect | プログラム全体で解析 | コンパイル単位ごとに解析 | コンパイル単位ごとに解析 |
| インポートしたインターフェースの契約と利用側のジェネリック具体化（borrow、region、可変参照先の保持関係、cleanup の復元を含む） | 独立したインターフェース境界の検査なし | 検査する | 検査する |
| 検査済み HIR の検証、MIR への変換と値の生成元の認証、インターフェース記述子の生成 | 後段に残る | 検査する | 検査する |
| 出力時の関数値・コールバック・並列カーネルの ABI 検証、ネイティブのレイアウト、LLVM 検証、最適化、オブジェクト出力 | 後段に残る | 後段に残る | コード出力時に検査する |
| ビルド専用のオプションと入力、ランタイム・PGO の成果物、ネイティブライブラリとシンボル解決、リンク、実行ファイルの配置 | 後段に残る | 後段に残る | 該当する場合に検査する |

全体解析と単位ごとの解析は、必ずしも同じ診断を出しません。後者は公開されたモジュール契約に
照らして呼び出しを検査します。特に、`check` の成功だけでは、インターフェース経由の
borrow・region 解析や MIR の認証を通過するとは限りません。`check-per-unit` はその段階までを
検査しますが、表の最後の2行にあるネイティブビルドの検査は行いません。
ビルドキャッシュは、各段階を繰り返す代わりに検証済みのフロントエンド結果やオブジェクトを再利用できます。

コンパイル可能な状態を確認するには、同じエントリファイルと依存ソースに対して次の2つを実行し、
ビルドには実際に使うターゲット・プロファイル・リンカーのオプションを指定してください。

```text
alignc check-per-unit path/to/main.align
alignc build path/to/main.align
```

検査の成功は、ネイティブコード生成やリンクの成功を保証しません。
正しいプログラムが内部の HIR・MIR 検証やバックエンド検証で失敗する場合は、引き続き
コンパイラの不具合として報告してください。この処理段階の違いは、言語の制約を増やしたり、
所有権検査の不整合を正当化したりするものではありません。

## ビルドキャッシュ

ビルドには内容のハッシュで識別するキャッシュが2層あり、どちらも既定で有効です。統計を要求しなければ、キャッシュの動作は表示されません。コード生成は並列ワーカーでも実行されます。

```text
alignc build app.align --cache-stats -j 4
alignc cache clear
```

`--cache-stats` は処理順に、フロントエンド、コード生成の統計を報告します。

```text
alignc: cache: main frontend hit
alignc: cache: 1 frontend: 1 hit, 0 miss
alignc: cache: main hit
alignc: cache: 1 unit(s): 1 hit, 0 miss
```

**フロントエンドキャッシュ**は、各コンパイル単位の検査済みインターフェース、診断、リンクライブラリを保存し、別プロセスでの再ビルドでも検査を省けるようにします。キャッシュの識別には、その単位のソースのバイト列、検査時に参照した直接・間接の依存インターフェース一式、コンパイラとインターフェース形式の識別子、解決済みのターゲットトリプルを使います。Apple ターゲットでは、このトリプルは deployment target を含み、カーネルのバージョンは含みません。プロファイル、`--target-cpu`、ランタイム LTO、PGO モードはフロントエンドの出力に影響しないため含めず、同じエントリを異なるビルド設定で使えます。

**コード生成キャッシュ**はオブジェクトのバイト列を保存します。識別にはプロファイル、ターゲット CPU、エクスポート指定、ランタイムのビットコード、LLVM の識別子、PGO モードも含めます。そのため `--profile` や `--target-cpu` を変えて同じソースをビルドすると、フロントエンドはヒットしてもコード生成はミスします。`--cache-stats` でその理由を確認できます。

```text
alignc: cache: main frontend hit
alignc: cache: main miss (profile)
```

キャッシュヒットは、タイムスタンプが新しいという意味ではなく、保存済みのバイト列を再利用できるという意味です。`-j` は `ALIGNC_JOBS` より優先します。`ALIGNC_CACHE=off` は両方のキャッシュを無効にし、`ALIGNC_CACHE=<path>` は保存先を変更します。2層は同じルートの別々のサブディレクトリに保存され、`alignc cache clear` はそのルートを空にします。

`pkg.db` パッケージ（第 [23](23-packages.md) 章）を使うプロジェクトでは、さらに 5 つのサブコマンドが使えます。それ以外のプロジェクトには関係しません。

```text
alignc db prepare file.align            検査済み SQLite/PostgreSQL メタデータを再生成
alignc db migrate --entry file.align    明示的なマイグレーションカタログを適用
alignc db status  --entry file.align    マイグレーションの状態を報告
alignc db check   --entry file.align    期待どおりの状態であることを要求
alignc db repair  --entry file.align    dirty な 1 件をチェックサム束縛で修復
```

## コンパイラが見たものを見る

```text
alignc emit-mir  file.align
alignc emit-llvm file.align --stage raw
alignc emit-llvm file.align --stage optimized
alignc emit-obj  file.align
alignc explain-opt file.align --verbose
alignc size file.align --profile tiny
```

`emit-mir` はプログラムの意味を表す中間表現を表示します。最適化前の LLVM IR では低レベルな表現への変換結果を、最適化後の IR では LLVM が最適化した結果を確認できます。`explain-opt` は、コンパイラが現在選んだストレージ方式と明示的並列処理の実行方式を報告し、その後にベクトル化などの LLVM 最適化情報をソース行へ対応づけます。`size` は選択したプロファイルで `build` と同じ成果物を作り、サイズの内訳を報告します。単独のオブジェクトや IR を出力するときは、`--export name` を繰り返し指定すると、エントリ単位の特定の関数を外部に公開できます。公開した関数を C から呼び出すときは、コンパイラが Align の呼び出し側で検査している規則を守る必要があります。`borrow mut` と `out` の引数が指すメモリには、他の引数から届いてはいけません。

実行ファイルをリンクするためのルートと、単位を調査するためのルートは別の問題です。ビルドは `main` と `--export` で指定した関数をルートとし、`emit-obj` の出力はリンクされるものなので同じ集合を使います。調査用のコマンドは、指定したファイル自身のコードを報告します。そのファイルが `main` を定義せず `--export` も指定しない場合は、そのファイルが定義するすべての `pub` 関数がルートになります。そのため `emit-llvm --stage optimized` はその単位自身の関数本体を出力し、`explain-opt` は空のモジュールではなくその単位自身の最適化結果を報告します。追加されたルートは標準エラー出力に通知するので、リダイレクトした IR やレポートの内容は変わりません。`--export` は `emit-obj`、`emit-llvm`、`explain-opt` で使用でき、従来どおりルートを絞り込みます。`emit-mir` は低レベル表現をすべて出力するため、この規則は不要です。

CPU名の欠落、空文字、埋め込みNUL、未知の名前、別アーキテクチャ用の名前は、成果物の処理前にエラーになります。名前は対象アーキテクチャのLLVM情報で検証します。`emit-llvm` と `explain-opt` は選択したプロファイルのパイプライン、コード生成レベル、サイズ属性を使用します。raw IRにもサイズ属性は含まれますが、最適化前の状態です。`explain-opt` はruntime LTOを無効にした単位ごとの観測結果であり、ThinLTOでリンクした実行ファイルの結果ではありません。

## プロファイル、ターゲット、プログラム全体の最適化

```text
--profile dev|release|fast|small|tiny   # O0、O2、O3、小さいコード向けの O2、最小のコード向けの O2
--target-cpu baseline|native|<LLVM CPU>
--deployment-target VERSION            # Apple ターゲット専用: 成果物が対象とする OS バージョン
--sdk-version VERSION                   # Apple ターゲット専用: オブジェクトに明示する SDK 来歴
--rt-lto / --no-rt-lto                 # runtime bitcode LTO の強制 on/off（既定: release/fast で on）
--thin-lto                             # cross-unit ThinLTO
```

Apple ターゲットでは、deployment target は生成する成果物の最低 OS バージョンを指定し、ビルドキャッシュの識別子にも含まれます。値は `--deployment-target`、プラットフォームの `MACOSX_DEPLOYMENT_TARGET`（`IPHONEOS_`/`WATCHOS_`/`TVOS_`/`XROS_`）環境変数、ホストの `sw_vers -productVersion`、文書化されたプラットフォームごとの下限値の順に、最初に値を与えた段階が採用されます。各段階の値は `major.minor` の精度で読み取り、不正な値はその段階を明示したエラーになります（次の段階へは進みません）。環境変数が未設定の場合は次の段階に進みますが、空文字などの使用できない値が設定されている場合は「値が与えられた」とみなしてエラーになります。Apple 以外のホストで `--deployment-target` を指定した場合も、黙って無視せずエラーになります。バージョンは識別子に含まれ OS のパッチレベルは含まれないため、OS のパッチ更新だけではビルドキャッシュは無効化されず、deployment target を変更すると無効化されます。

`--sdk-version` はこれとは別に、Apple オブジェクトの `LC_BUILD_VERSION` へ明示的な SDK の来歴を記録します。`major`、`major.minor`、`major.minor.patch` を受け付け、省略時は従来どおりオブジェクトの SDK を未指定（`sdk n/a`）のままにします。SDK や sysroot を選択するオプションではなく、`SDKROOT` や `xcrun` から暗黙に補いません。正規化した値は codegen と ThinLTO のキャッシュ識別子に含めますが、フロントエンドキャッシュには含めません。不正な値と Apple 以外のターゲットでの指定は、ソースや成果物を処理する前にエラーになります。

既定は移植性のある `baseline` ターゲットと `release` プロファイルです。`native` は現在のマシン向け、`x86-64-v3` などの LLVM CPU 名は配布先のハードウェアが決まっている場合に使えます。
ランタイム LTO は `release` / `fast` で**既定で有効**です。`dev` / `small` / `tiny` では無効で、`--no-rt-lto` / `--rt-lto` で切り替えられます。`--thin-lto` はコンパイル時間と最適化の範囲を変えるため、明示的に指定します。`release` / `fast` のリンクを伴う `build` / `run` / `size` に適用され、並列化とキャッシュに対応し、ランタイム LTO と組み合わせられます。

ランタイム LTO はランタイムの補助関数の本体を最適化対象に含め、文字列の条件判定などから関数呼び出しを取り除けるようにします。[計測記録](../../../bench/rt_lto/README.md)は特定の処理とターゲットでの結果です。自分のプログラムでも、有効・無効の両方を測って判断してください。

本番を代表する処理を使って、実行時の計測結果に基づく PGO も利用できます。

```text
alignc build app.align --profile fast --pgo-instrument
./app                                      # 表示された .profraw file を書く
llvm-profdata-23 merge default.profraw -o app.profdata
alignc build app.align --profile fast --pgo-use app.profdata
```

コンパイラは生のプロファイルデータの出力先を表示します。計測モードと利用モードは同時に指定できず、キャッシュも別々です。現在は `--thin-lto` と組み合わせられませんが、`--rt-lto` とは併用できます。

プロファイルが存在しない、読めない、壊れている、バージョンが合わない場合はビルドエラーになります。読めても古いプロファイルや別のプログラムのプロファイルであれば、警告を出してビルドを続けます。この不一致は性能に影響しますが、プログラムの意味は変えません。

## リンカ

`build`、`run`、`size`、`test` では `--cc /absolute/path/to/cc`
（または `--cc=/absolute/path/to/cc`）で C ドライバを明示できます。
`--` より前に一度だけ指定します。区切りの `--` を受け付けるのは `run` だけで、
以降はプログラムの引数です。他のコマンドでは処理前に区切りを拒否します。
UTF-8 の絶対パスで実行可能な通常ファイルを指定してください。値不足、相対パス、
重複、対象外のコマンドへの指定はコンパイル前にエラーになります。空白や
シンボリックリンクは使えますが、シェル展開は行いません。指定パスを直接実行し、
`PATH` へのフォールバックはしません。`build --watch` の再ビルドでも指定を保持します。
省略時は通常の `cc` 探索を維持します。対象はドライバだけであり、その内部の
リンカー探索、シンボル削除、サイズ調査には通常のツールチェーン設定が必要です。
実行ファイルの内容認証や、検証後のファイル差し替え防止は行いません。

`alignc` は既定ではシステムの C ドライバ経由でリンクします。ELF ターゲットでは、利用可能なら LLVM の `ld.lld` を使うよう選択したドライバに指示します。Debian/Ubuntu では `lld-23` という別パッケージなので、`llvm-23-dev` だけでは入りません。環境変数 `ALIGNC_LINKER` で選択を固定できます。

```text
ALIGNC_LINKER=lld       ELF: ld.lld を使う。見つからなければ明示的に失敗
                        Mach-O: 黙って無視せず、ハードエラー
ALIGNC_LINKER=system    常にシステムリンカを使う
未設定（既定）          ELF: ツールチェーンに ld.lld があればそれ、なければシステムリンカ
                        Mach-O: 常にシステムリンカ
```

これ以外の値はエラーです。この設定はリンカを選び、入力オブジェクト、保護用のリンクフラグ、プロファイルごとのシンボル削除、コード生成の最適化は変えません。Mach-O ではシステムのリンカを使います。リンクの失敗時には選ばれたリンカを表示し、lld の失敗では `ALIGNC_LINKER=system` への切り替えも案内します。

## フォーマッタ

`alignc fmt` は整形したソースを出力し、`--write` はファイルを書き換えます。空白、`;` の配置、末尾のカンマ、位置揃えなど、意味に影響しない違いをそろえ、改行位置は保ちます。構文解析できないファイルは整形しません。日常的に使うと、差分で意味のある変更を読み取りやすくなります。

## lint

`check` と `build` は毎回 lint を実行します。ファイル単位の抑制機能はありません。

**ハードエラー**は正しいプログラムを書くための検査です。
- `unhandled Result`：返された `Result` を処理していない場合。

**警告**はビルドを止めずに、変換、不要な領域確保、未使用のインポートを知らせます。
- `lossy conversion`：値の情報を失う可能性がある変換。
- `huge struct copy`：およそ2キャッシュライン（128バイト）を超える構造体のコピー。
- `unnecessary heap`：`.get()` で読むだけで外へ渡されない box。
- `intermediate array`：融合した sum で領域確保を省ける `.to_array().sum()`。
- `wasteful default`：大きなリテラル配列に、必要以上に広い既定の要素型を使うこと。
- `unused import`：使われていないインポート。

警告は対象のソース位置を示します。操作やデータの配置を変えれば問題を解消できるか
確認してください。性能に関する警告は計測の手がかりであり、実行時の性能低下を証明する
ものではありません。`explain-opt`、`size`、代表的なベンチマークで確かめます。
一般的なループ内確保、clone、添字ループへの警告は未実装です。

## `core.test` でテストを書く

モジュールのトップレベルに、名前を付けた `test` 宣言を書きます。アサーションを使うには `core.test` をインポートします。次を `arithmetic.align` として保存してください。`main` は不要です。

```align
module arithmetic

import core.test

fn twice(value: i64) -> i64 = value * 2

test "twice a positive number" {
    test.expect_eq(twice(21), 42)
}

test "zero stays zero" {
    test.expect(twice(0) == 0)
}
```

```text
alignc test arithmetic.align
```

指定したファイルと、そこから直接・間接にインポートするモジュールのテストを実行します。`tests/` ディレクトリやファイル名の末尾を使った自動探索は行いません。依存先のモジュールから順に、各モジュールでは宣言順に実行します。この例が成功すると、最後に `test result: ok. 2 passed; 0 failed` と表示されます。

`test.expect` は `bool` を検査し、`test.expect_eq` は通常のスカラーまたは文字列の等価比較を使います。アサーションはテストブロック内の文として書き、補助関数やクロージャの中には置けません。補助関数から `Result` を返し、テスト側で `?` を使うことはできます。ブロックの終わりまで進めば成功です。最初のアサーション失敗や返された `Err` でそのテストは失敗し、通常の後始末を行います。

ランナーは一度ビルドしてから、テストを別々のプロセスで1つずつ実行します。既定の上限は、1テスト60秒、標準出力と標準エラーがそれぞれ1 MiBです。`--timeout-ns` と `--max-output-bytes` で変更できます。`-j` が変えるのはコンパイルの並列度で、テストの同時実行数ではありません。失敗したテストがある場合や、テストが見つからない場合は、非ゼロの終了コードを返します。現在、テストからは補助関数経由でも `process.command` を呼べません。外部プロセスと組み合わせる検証には、別のテストスクリプトを使います。

`check` や `build` もテスト宣言を型検査しますが、通常の成果物にテストコードは含めません。`alignc test` が自動的に `main` を呼ぶことはなく、`align-repl` にテスト宣言を入力することもできません。その他のオプションと出力規則は[テスト機能の設計](../../impl/core-design/ja/test.md)を参照してください。

## align-repl

もう 1 つのバイナリ `align-repl` は AOT REPL です。`alignc` と同じリリースアーカイブ、`.deb`、Homebrew formula に同梱されているので、パッケージ版をインストールしていればすでに入っています。引数は取りません。

```text
$ align-repl
align> 1 + 2
3
```

セッションは**少しずつ書き足していく1つの Align プログラム**です。入力のたびに `alignc build` と同じドライバで全体を再コンパイルし、生成されたネイティブバイナリを実行します。インタプリタや JIT は使いません。プロファイル、ランタイム LTO の既定値、生成するオブジェクトは通常のコンパイルと同じです。

入力のたびにプログラム全体を実行し直すので、以前の I/O やその他の副作用も再び起きます。REPL は変わらなかった出力を省き、新しい行だけを表示します。

```text
align> x := 5
align> print(x * 2)
10
```

同じ名前にもう一度束縛すると、**先に書いた行をその場で置き換え**、後続の行を新しい値で実行し直します。これにより、シャドーイングを禁止する規則を保ちます。以前の出力も変わる場合があるため、REPL は見出しを付けて実行結果全体を表示します。

```text
align> x := 21
align-repl: re-execution differs from the previous run (a replaced binding, nondeterminism, or an external side effect) — full output follows
42
align-repl: replaced entry 1
```

`:list` は実際にコンパイルされているプログラムを表示します。左がソース行番号、その隣がエントリの序数です。序数は再利用されないので、削除したエントリは欠番として残ります。

```text
align> :list
   1             | // generated by align-repl; every line below is real Align
   2             | // `main` is fixed at `-> Result<(), Error>` so `?` works in every entry
   3             | // every statement re-runs on each entry; external side effects are repeated
   4             | fn main() -> Result<(), Error> {
   5    1   main |   x := 5
   6    2   main |   print(x * 2)
   7             |   return Ok(())
   8             | }
```

値を print できないエントリは、代わりに型を表示します。このとき何も束縛されず、値も消費されません。

```text
align> xs := [1, 2, 3]
align> xs
<array<i64>[3]>
```

### コマンド

```text
:help              this text                :undo            remove the last entry
:quit              exit (also Ctrl-D)       :drop N          remove entry N
:list              show the program         :clear           drop every entry
:type EXPR         the type of EXPR         :out             reprint the last output
:const NAME := E   a top-level constant     :time [N]        time the built binary
:save PATH         write a .align file      :save! PATH      … overwriting
```

`:save` は実際にコンパイルしたプログラムを保存します。そのファイルを `alignc` でコンパイルすると、バイト単位で同じオブジェクトを生成します。

`:const` が必要なのは、自分で定義した `fn` から `main` の束縛が見えないからです。セッションの `x := …` は `main` の中のローカルです。関数から参照したい値はトップレベル定数にします。

```text
align> :const WIDTH := 6
align> fn area(h: i64) -> i64 = WIDTH * h
align> print(area(7))
42
```

`:time [N]` はビルド済みバイナリを N 回実行し、min/median/max を報告します。コンパイル時間は除外しますが、各サンプルにはプロセス起動と I/O を含むプログラム全体の実行が入ります。表示される起動時間の下限をサンプル時間と比べ、起動コストが支配していないかを確認します。別に計測した値には揺らぎがあり、そのまま差し引ける正確な補正値ではありません。短い処理には、代表的な大きさの入力やカーネルを反復する測定プログラムを使います（[26 章](26-performance.md)）。

```text
align> :time 3
3 runs: min 1.6 ms, median 1.8 ms, max 3.7 ms
```

Ctrl-D と `:quit` はどちらも終了します。Ctrl-C はセッションを終了させます。プログラムの実行中であれば、そのプログラムも一緒に終了します。REPL はシグナルハンドラを一切設置しないためです。

行編集は組み込まれていないため、矢印キーによるヒストリは使えません。必要であれば `rlwrap align-repl` として外側から付けられます。

先に知っておく価値のある制限が 2 つあります。1 つは、リージョンに属する値がエントリをまたげないことです。`arena` と `heap.new` は言語仕様上ブロックスコープであり、各エントリは 1 つの文なので、あるエントリで確保した box は次のエントリの時点ですでに drop されています。ブロックごと 1 つのエントリとして入力してください。括弧が開いている間、プロンプトは入力を読み続けます。

```text
align> arena {
...     ys := [1, 2, 3, 4, 5].map(fn v: i64 { v * 2 }).where(fn v: i64 { v > 4 }).to_array()
...     print(ys.sum())
...   }
24
```

もう 1 つは、行をまたぐメソッドチェーンが括弧の内側でしか継続しないことです。トップレベルでは 1 行に書くか、括弧で囲んでください。

`ALIGNC_CACHE`、`ALIGNC_JOBS`、`ALIGNC_LINKER` は `alignc` と同じドライバのコードが読み取り、REPL が独自に解釈し直すことはありません。したがってキャッシュを無効にしてもセッションはそのまま動きます。

```text
$ ALIGNC_CACHE=off align-repl
align> 6 * 7
42
```

## 意図的に欠けているもの

Align には、パッケージレジストリやリゾルバ、取得コマンド、プロジェクトのマニフェスト、デバッガ統合はまだありません。言語内のテストには、上で紹介した `alignc test` を使えます。ソースパッケージはプロジェクトの `pkg/` 以下に置き、依存グラフは `import` とファイルシステムで決まります。マニフェストや lockfile はありません。Homebrew や apt が配布するのはコンパイラとランタイムで、ソースパッケージは含みません。パッケージの使い方は第 [23](23-packages.md) 章で説明します。

ツールチェーンの中心は `alignc` です。インポートからビルド対象を決め、内容のハッシュで成果物を識別し、最適化の結果を検査できます。
