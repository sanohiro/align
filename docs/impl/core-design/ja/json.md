# core — json

> 🌐 [English](../json.md) · **日本語**

## Overview

`core.json` は `encode` と `encode_bounded` で型付き値や文書ビューを出力し、
`decode` で型付き値へ変換する。`doc` はスキーマ未知のビューを、`scan` は型付き行の
ストリームを提供する（draft §14）。`json.encode_options` で文書の空白と文字列の
再エスケープを指定する。対象型と行型は文脈から推論し、呼び出しに型引数は書かない。
いずれの操作にも `import core.json` が必要である。

## 文書の部分木エンコード（R158）

`json.encode(document)` と `json.encode_bounded(document, max_bytes: i64)` は、
名前付きの `json.doc` ローカルまたはパラメーターを受理し、`Result<string, Error>` を返す。
名前付きの `get` / `at` の結果も対象となる。object、array、string、number、boolean、null
を root にできる。Missing は `Error.Invalid` を返す。

既定の出力は決定的なコンパクト JSON であり、メンバー順、重複メンバー、配列順を保持する。
数値トークンは負のゼロ、指数表記、機械数値型の範囲外の値も含めて正確にコピーする。
文字列とキーの元のエスケープ表記および復号後の Unicode/NUL の意味を保持する。
構造上の空白を除去し、文字列内の空白は保持する。正規化や型付き数値への変換は行わない。

文書、入力バイト列、parse arena は上限の eager 評価とエンコードが完了するまで借用する。
成功時は最終コピーなしで独立した所有 string を返し、入力と arena の終了後も使用できる。
負の上限または inclusive 上限超過は `Error.Invalid` となり、部分出力を公開せず私有出力を
解放する。完全一致は成功し、上限ゼロでは実際の JSON 値をすべて拒否する。負の上限では
走査しない。既存 builder は拡張前に検査し、容量要求は上限を超えない。復号文字列、
descriptor、走査用の heap scratch は割り当てず、stack 走査は parser と同じ最大値深度128
に従う。parse 済み領域、allocator の丸め、realloc の新旧領域の重複は出力上限の対象外。
割り当て失敗の terminal 方針、型付き schema と出力バイト列、通常の `json.doc` レコード
フィールド禁止は変わらない。[Plan237](../../237-json-doc-encoding.md) が正確なコンパイラ・
native 検証と受け入れ条件を規定する。

## 明示的な文書出力設定（R159）

`import core.json` が必要。通常の Copy レコードである組み込み型
`json.encode_options` は、宣言順に `space_after_comma: bool`、
`space_after_colon: bool`、`reescape_strings: bool` の3フィールドを持つ。
全フィールドが必須で、割り当て、借用元の寿命、解放義務は持たない。

```align
options := json.encode_options {
  space_after_comma: true,
  space_after_colon: true,
  reescape_strings: true,
}
encoded := json.encode_bounded(document, 4096, options)?
unbounded := json.encode(document, options)?
```

省略はすべて false と同じで、従来の出力バイト列を保つ。空白設定は区切りのコンマと
object のコロンの直後に ASCII 空白をちょうど1個挿入する。空のコンテナー、境界、
文字列の内容には追加しない。区切り4通りと文字列方針2通りの全8組を受理する。
任意の区切り文字列、インデント、アプリケーションやテンプレート専用モードはない。

`reescape_strings` が true ならキーと文字列値を逐次復号する。引用符とバックスラッシュ
は2バイトの JSON エスケープ、backspace/formfeed/newline/carriage return/tab は
`\b`、`\f`、`\n`、`\r`、`\t`、残りの C0 制御文字は小文字の `\u00xx` を使う。
スラッシュはそのまま出力する。他の Unicode scalar は UTF-8 を直接出力し、有効な
サロゲートペアの復号結果と U+2028/U+2029 も含む。Unicode 正規化、ASCII 限定化、
HTML エスケープは行わない。false は元のトークンを保持する。両方の方針でメンバー順、
配列順、重複、数値トークンを正確に保持し、機械数値型への変換はしない。

設定は通常のレコード式で指定でき、名前付き文書 root/部分木だけが対象となる。
型付き record/array/sum のエンコーダーは追加設定を拒否する。検査順は引数個数、
入力/schema、上限がある場合の exact i64、設定の nominal 型。実行時には入力元を
予約したまま上限、設定の順に各1回評価し、負の上限でも設定の副作用は実行する。
途中終了と副作用は通常の式の規則に従い、その後の所有権とエラーは R158 と同じ。
空白とエスケープを含む全出力バイトを inclusive 上限に数え、断片ごとに拡張前に検査する。
全文字列の正規化・事前カウント走査や入力長に比例する scratch は使わない。
[Plan238](../../238-json-document-render-options.md) が完全な契約と実装の検証表を規定する。

## エンコーダーの安定した入力参照

`json.encode(value)` と `json.encode_bounded(value, max_bytes)` は、名前付きローカルと、
それを起点とする入れ子のレコードフィールド参照を受理する。既存の規則で受理される共有
パラメーターと match 束縛も含む。選択した型にローカルと同じ完全なスキーマ検査を行い、
選択していないフィールドはエンコード不能な所有値でもよい。選択フィールドは借用され、
通常の移動・寿命検査に従って再利用できる。出力は arena 内でも独立した所有 string となる。
入力コピー、一時的な所有値、descriptor の割り当ては追加しない。

exact-i64 の上限は入力とスキーマの検査後に一度だけ評価し、完了まで外側の root 全体と
推移的な backing を保守的に予約する。その評価中の無関係な兄弟フィールドの変更も拒否する。
それ以前の独立した兄弟フィールドの移動には通常の部分移動規則を適用する。エラー順序、
上限の完全一致、正規化バイト列、失敗時の解放は変わらない。既存のスキーマの制限と、
固定長配列を含む共有 Move payload の制限は維持する。Plan227 が検査済み入力参照の
正確な identity を規定する。

## 添字で選んだレコードの入力

`json.encode(rows[i])` と `json.encode_bounded(rows[i], max_bytes)` は、名前付きの
固定長配列、動的 AoS 配列、スライスから選んだレコード全体を受け付ける。通常の
フィールド参照と既存の規則で認められる借用束縛も起点にできる。添字アクセス、
レコードの完全なスキーマ、上限を指定した場合はその型が厳密に `i64` であることを
順に検査する。添字を一度だけ評価し、通常の境界検査を通過してから上限を一度だけ
評価する。範囲外はハードエラーとなる。引数の評価中に処理が終了した場合は後続の
処理を行わない。Move レコードは通常の添字付き共有借用に従い、添字の評価開始から
呼び出し完了まで借用元を予約する。Copy レコードはビューの寿命を保ったまま添字で
読み取った値を渡す。どちらも所有権の移動や入力用メモリの確保は行わない。一時値を
起点とする参照、SoA、プリミティブ要素、`rows[i].field`、描画オプションは対象外。
[Plan272](../../272-indexed-json-records.md) では、名前付きレコードと同じバイト列、
独立した出力、エラー規則を維持する。成功時も失敗時も Move レコードの所有者は変わらない。

## エスケープ文字列（Request 7）

型付き JSON は、宣言されたキー・未宣言キー、宣言された値・未宣言値、ネストした値、union payload、
`\"`、`\\`、`\/`、`\b`、`\f`、`\n`、`\r`、`\t`、`\uXXXX`
の escape を含む RFC 8259 の文字列文法を、すべての文字列 token で受理する。`\uXXXX` には正しい
surrogate pair が必要で、結果は UTF-8 の意味上のバイト列になる。raw C0 byte、不正・途中で終わる escape、
単独または逆順の surrogate、不正な UTF-8 は `Error.Code(1)`（`json.doc` では `Err`）になる。有効な
`\u0000` は埋め込み NUL であり、native boundary の validator は必要な箇所でこれを拒否する責任を持つ。

clean な文字列は従来どおり入力への zero-copy view のままである。選択された escaped string は caller の
enclosing arena にちょうど一度だけ materialize され、バイト列は arena が所有する。decode された値の region
は入力と arena の両方に束縛される。arena の外では、選択された escaped string は decode error になるが、
clean string の入力 view は従来どおり利用できる。無視される escaped string と key も、比例する scratch
allocation なしで文法検証して破棄する。`json.scan` は arena operand を持たないため、escaped な declared string
は拒否する。`json.doc` は既に arena を所有しており、escaped な `as_str` / `key` をそこへ materialize する。

runtime ABI では、materialize を行う3つの typed entrypoint の最後の引数に nullable arena handle を渡す。
`null` は clean-view-only mode を表す。descriptor layout（`JsonField`、`JsonSubTable`、`JsonUnion`）は変更しない。

| Entry point | 最終 ABI 引数 | Escape の動作 |
| --- | --- | --- |
| `align_rt_json_decode` | `arena: *mut Arena` | record と nested field を arena に materialize |
| `align_rt_json_decode_struct_array` | `arena: *mut Arena` | 全 AoS row が caller arena を共有 |
| `align_rt_json_decode_union` | `arena: *mut Arena` | string と object arm が caller arena を共有 |
| `align_rt_json_decode_soa` | 既存の `arena: *mut Arena` | ABI は変更せず、escaped column を arena に materialize |
| `align_rt_json_scan_next` | なし | escaped declared string を拒否し、hidden allocation もしない |

arena allocation は exact-size の bump-only で、個別 free は行わない。semantic failure では arena 終了まで
到達不能な bytes が残ることがあるが、partial result は publish せず、最初の parser error を保持する。hidden
arena、process-global decoder state、descriptor field、persisted format、JSON の第二表現は導入しない。

canonical design fixture は `bench/json_escape/fixtures/canonical.json`、SHA-256 は最終 LF を含めて
`57fab88300c5522cd49dae7bafe7f90c29e077148cbd50ab6079e70446186321` である。escaped declared key、
short/Unicode escape、surrogate pair、escaped ignored key/value、clean value、scalar field を含む。
実装はこの fixture と malformed mutation に対して semantic record と error precedence を保つ。

### Request 7 implementation closure matrix

| Transition | Owner | Required regression |
| --- | --- | --- |
| 文字列文法、UTF-8、short escape、Unicode/surrogate、決定的な error order | shared runtime string-token decoder と `json.doc` parser | `align_runtime::tests::json_escape_string_grammar_matrix`、`align_runtime::tests::json_doc_top_level_scalar_and_escapes` |
| clean view と一度の arena materialization、arena 外の拒否、embedded NUL | `JsonParser`、arena writer、`align_rt_json_decode` | `align_runtime::tests::json_escape_record_lifecycle`、`m5::json_escape_typed_decode_materialization_and_region`、`m5::json_scalar_array_str_element_materializes_and_is_region_bound` |
| escaped semantic key、duplicate detection、ignored key/value validation | semantic key matcher、`parse_object`、structural prevalidation | `align_runtime::tests::json_escape_aos_path_equivalence`、`align_runtime::tests::json_escape_nonmaterializing_paths`、`align_runtime::tests::json_escape_string_grammar_matrix` |
| slow record と nested record の成功/失敗、return、Drop | `parse_object`、`write_value`、Request 15 の decoded-owner cleanup | `m5::json_decode_encode_nested_struct_roundtrip`、`m5::json_option_move_struct_later_failure_cleans`、`align_runtime::tests::json_array_field_error_path_frees_buffer` |
| AoS の slow/speculative/fallback 同値性と row cleanup | `json_speculate`、`json_fallback`、`align_rt_json_decode_struct_array` | `align_runtime::tests::json_escape_aos_path_equivalence`、`m5::json_decode_struct_array_malformed_errors`、`align_runtime::tests::json_array_field_error_path_frees_buffer` |
| SoA の direct fill と arena cleanup | `align_rt_json_decode_soa`、`SoaDst` | `align_runtime::tests::json_escape_soa_path_equivalence` |
| union と scanner の materialization 境界 | `decode_union_value`、`align_rt_json_scan_next` | `align_runtime::tests::json_escape_nonmaterializing_paths`、`m5::json_union_decode_by_shape_class`、`m5::json_scan_malformed_row_errors` |
| HIR/MIR arena operand、region meet、descriptor/cache identity、ABI | sema storage/region analysis、MIR Rvalue、LLVM runtime registry | `m5::json_escape_typed_decode_materialization_and_region`、`cache_codegen::gate2b_json_decode_field_rename_invalidates`、`align_codegen_llvm::runtime_abi_extern_type_matrix_is_exact_for_every_row_and_ordinal` |
| canonical fixture identity | checked-in fixture と runtime oracle | `align_runtime::tests::json_escape_record_lifecycle` が fixture bytes と semantic-output oracle を検証し、SHA-256 は上記に固定 |

implementation PR を開く前に、author-side matrix-to-diff pass で全 applicable row を実装と focused
owner test に対応付ける。benchmark-evidence document は別の trusted measurement boundary であり、この
language/runtime contract を定義しない。

## Owned JSON record

**所有・借用が混在するグラフ（AM-R02）。** 既存の再帰 JSON グラフで `str` と `string`
を併用できる。Option、動的配列、入れ子のレコード内でも同じで、レコードと AoS レコード配列の
ルートが対象となる。到達可能な所有 string がこの経路を選び、その他の型・layout・深さ制限、
SoA、scanner は変わらない。両エンコーダーは上限評価中も含めて入力と推移的な文字列を共有借用し、
独立した所有 `Result<string, Error>` を返す。bounded 成功時の出力バイトは通常版と一致する。

decode は arena 内でも各 string と配列本体を個別に所有する。通常の `str` は入力を借用し、
選択されたエスケープ付き `str` は明示的な enclosing arena を使う。arena がなければ
`Error.Code(1)` を返す。mixed 結果は入力と arena の両方の寿命を保守的に保持する。
完全所有の結果はどちらにも依存しない。途中失敗も含め、Drop は所有領域だけを解放する。
`array<str>` が所有するのは配列本体であり、文字列ではない。暗黙 clone、隠れた arena、
別の所有モデルは導入しない。Plan193 が V4 descriptor/envelope と interface19 を規定し、
同じ機械表現でも Str/String を識別する。native ABI は変わらない。
以下の従来の mixed-view 除外と JSON transport version はこの契約が置き換える。

**所有レコード配列のデコード（R133）。** `json.decode(input)` はレコード単体と同じ
V4 グラフで `Result<array<R>, Error>` を推論する。arena 内でも各所有領域は個別に確保する。
完全所有の結果は入力の破棄後も使え、mixed 結果は上記の文字列の寿命に従う。空配列は確保しない。
配列全体の構文を確保前に検証し、スキーマ不一致では完成済み要素と途中の要素を解放して
`Error.Code(1)` を返す。要素 view は配列所有者と借用文字列の寿命に従う。
Plan188 がルート受理と解放を規定し、Plan193 が mixed-view 除外と graph version を置き換える。
SoA と scanner は変わらない。

**所有文字列配列のデコード（V005）。** `json.decode(input)` の推論対象に
`array<string>` を指定できる。UTF-8 JSON の文字列配列全体をデコードし、arena 内でも
入力から独立した所有配列を返す。通常の文字列もエスケープされた文字列も、デコード後の
バイト列を所有する。エスケープされた U+0000 も有効。不正な要素・区切り・UTF-8・
エスケープ・末尾入力は `Error.Code(1)` となり、結果を公開する前に、それまでの
文字列領域をすべて解放する。空配列は確保せず、それ以外はヘッダー配列１個と各非空
文字列の領域を所有する。添字から得る view の寿命は配列所有者に従う。配列の ABI と解放の表は Plan183 に従う。

**借用文字列配列のデコード。** 期待型が `array<str>` のとき、`json.decode(input)` は
UTF-8 JSON の文字列配列を１個受理する。非空の結果はヘッダー配列を１個所有し、
エスケープのない要素は入力を借用する。エスケープされた要素（U+0000 を含む）は
最も内側の有効な arena に展開する。arena の外でのエスケープ、不正な入力、末尾の余分な
データ、表現不能なヘッダー領域は `Error.Code(1)` となり、部分配列は公開しない。
空配列は確保しない。取り出した view は配列を置き換えた後も、入力とデコード時の
arena が有効な範囲で使える。共有パーサー・ネイティブ出力・寿命検査は Plan262 に従う。

**所有文字列ルートのデコード。** `json.decode(input)` の推論対象に `string` を指定できる。
前後の JSON 空白を除いて UTF-8 JSON 文字列を１個だけ受理し、既存のエスケープと
エスケープされた U+0000 に対応する。通常・エスケープのどちらも、arena 内であっても
入力から独立したバイト列を所有する。空文字列は null/0 で確保せず、非空文字列は
デコード後のバイト数ちょうどの領域を１個所有する。不正な UTF-8・文字列、他の JSON
形状、末尾入力は `Error.Code(1)` となり、部分結果や確保済み領域を残さない。
出力は入力・arena より長く生存でき、出力の view は所有者の寿命に従う。単独の `str` と
`char` は別の対象である。正確な検証・公開・解放の規則は Plan203 に従う。

**動的配列ルート（R87）。** 両エンコーダーは JSON レコードフィールドと同じ既存の要素文法で
動的配列を借用する。対応する整数・浮動小数点・bool・str・string と受理済み AoS レコードが対象。
ルートの出力バイトは埋め込まれた配列値と一致し、空配列は `[]`。入力は再利用でき、所有する出力は
入力の寿命を越えられる。上限との完全一致は成功し、負の上限・超過・選択された非有限浮動小数点は
部分出力を公開せず `Error.Invalid` を返す。暗黙のコピー・ラッパー・新しい要素構成・decode の拡張はない。
オーナーが明示的に制限を再検討し、plan 59 が従来の bare 動的配列 encode の除外を置き換える。
V4 グラフは引き続き要素レコードを表し、型付き入力が配列コンテナを検証する。

**R63 の契約（2026-09-10）。**
[詳細契約](../../47-json-numeric-contract.md) を数値変換と encode の正本とする。
`json.encode(value)` と `json.encode_bounded(value, max_bytes: i64)` は共に
`Result<string, Error>` を返す。入力を消費せずに読み、成功時は伸長バッファの
所有権を移して独立した string を返す。arena 内でも同じで、最後の全体コピーはない。
選択された非有限 float、負の上限、上限超過は `Error.Invalid` とし、部分結果を返さない。
割り当て失敗の terminal 方針は維持する。decode は f32/f64 へ直接最近接・偶数丸めし、
符号付きゼロと subnormal を保持する。丸めた結果が非有限なら `Error.Code(1)`。
`json.doc` の `as_f64()` はこの範囲エラーで None を返すが、文法上有効な巨大な数は
ナビゲーションや読み飛ばしで受理する。数値の先頭ゼロは拒否する。有限値の encode は
元の幅で最短の有効数字を選ぶ固定小数点表記と `.0` / `-0.0` を維持する。
通常の template と print は変更しない。owned graph の既存 scalar/Option/array の各位置に
f32/f64 を追加し、他の root/container 制限は維持する。descriptor/envelope は V3、
interface は 11 から 12 へ統一し、互換経路は残さない。以下の古い float 除外、
`encode -> str`、V1/V2 transport、実装状況の記述はこの変更が置き換える。
古い golden vector は履歴として残す。所有者が R63 の再検討を明示的に承認したため、
本件に追加の friction 件数条件はない。性能は計画に沿う実装前後のローカル計測で確認し、
未計測の速度保証はしない。

### Request 9 の過去の境界

Request 9 は、既存の inferred operation に、closed で flat な owned-record graph を1つ追加する。
implementation は shipped である。direct record に direct `string`、
`Option<string>`、`array<string>` のいずれかが1つ以上あれば owned route を選ぶ。選択後、その他の
field は required な signed/unsigned 8/16/32/64-bit integer または `bool` だけでなければならない。
`str`、`array<str>`、float、char、nested record/array/enum、その他の `Option`、明示的な
`layout(C)`、`align(N)` があれば、descriptor 構築や runtime allocation より前に graph 全体を拒否する。
owned text leaf を持たない record は既存 JSON route のままである。

3つの operation は同じ accepted graph を共有する。

```text
json.decode(input: str) -> Result<T, Error>
json.encode(value: T) -> str
json.encode_bounded(value: T, max_bytes: i64) -> Result<string, Error>
```

owned decode は ownership-directed materializer である。各 text field は free-standing owner、
`array<string>` は spine と各 element、`Option<string>` は `Some` のみを所有する。result は input
にも arena にも依存せず、`arena {}` 内で decode しても free-standing のままである。owned target
type と `json.decode` が allocation を可視にする。borrowed JSON は Request 7 の input/arena 動作を
維持し、owned/borrowed の mixed graph は暗黙 clone せず拒否する。

recoverable な parse、duplicate、shape、integer range、missing field、trailing-input failure は、
`Error.Code(1)` を返す前に初期化済み direct owner を正確に1回解放する。cleanup は declaration 順、
text-array element の昇順、最後に spine の順である。overflow と allocator failure は runtime 全体の
terminal-abort policy を維持する。`u64` は typed integer hole が dedicated unsigned builder ABI を
選ぶため、signed intermediate を通さず `0..=u64::MAX` 全域を decode/encode する。missing と `null` は
`None`、`None` は omit、`Some("")` は別状態である。

checked compiler-private `OwnedJsonDescV1` は structural かつ target-local である。field name と
declaration order、integer width/sign、natural-layout algorithm と offset、optional tag/payload offset、
allocation/drop tag、`array<string>` element Drop-plan version を固定する。naked には serialize せず、
per-unit interface は canonical LLVM target triple、object format、関連する exact ABI cell を
`OwnedJsonInterfaceEnvelopeV1` で bind してから cache identity に含める。envelope は descriptor offset を
trust する前に target/ABI mismatch を拒否する。interface format 7 が新 descriptor list を所有し、
format 6 は list parse 前に拒否する。public artifact や reflection surface ではない。既存 AoS、SoA、union、fixed-array、
scalar-array、`json.doc`、recursively-Copy `json.scan` route は変更しない。

exact public ledger、descriptor bytes、error precedence、implementation closure matrix、golden vector の
正本は [`../../24-owned-json-plan.md`](../../24-owned-json-plan.md) である。

### Request 13 の過去の境界

Request 13 は同じ3つの inferred operation を維持したまま、flat な owned implementation boundary を
acyclic で view-free な単一 graph に置き換える。transitive な owned `string` が route を選ぶ。graph
全体は fixed-width signed/unsigned integer、bool、owned `string`、nonempty natural-layout record、
`Option<T>` payload、および element が integer、bool、string、accepted record のいずれかである dynamic
array を受理する。missing と `null` は同じ absence state であるため、option payload 自身を
option にすることはできない。record/option/dynamic-array constructor depth は最大128である。
option/array の array、borrowed text、float、
char、enum、fixed array、明示的 layout/alignment、その他の constructor は descriptor 構築や allocation
より前に拒否する。transitive owned string を持たない root は既存 route のままであり、狭めない。

decode は `arena {}` 内でも全 reachable owner を free-standing にする。recursive failure cleanup は
live field を declaration 順、`Some` になった option payload、array element を昇順、最後に spine の順で
処理する。encode と bounded encode は同じ root を borrow し、単一の descriptor-driven writer で
declaration 順の bytes を生成する。bounded success は byte-identical で Request 12 の inclusive limit を
維持する。

`OwnedJsonGraphDescV2` と `OwnedJsonInterfaceEnvelopeV2` は全 owned root について flat V1 record を
置き換える。interface format 8 は format 7 を atomic に置き換え、compatibility decoder や parallel
runtime route は追加しない。A103 decode と A80 encode の ABI は変えない。accepted grammar、exact V2
bytes、validation order、C6 fixture scope、implementation matrix の正本は
[`../../25-recursive-owned-json-plan.md`](../../25-recursive-owned-json-plan.md) である。この歴史的な
境界は実装済みであり、上記 amendment が指定する軸については新しい契約に置き換えられている。

## Signatures

```text
json.encode(x)   -> Result<string, Error>
json.encode_bounded(x, max_bytes: i64) -> Result<string, Error>
json.decode(s)   -> Result<T, Error>         // T from the binding/context: u: User := json.decode(s)?

// decode targets, all verified:
//   i64 / f64 / bool       (a BARE scalar — parses the whole input as one JSON number/bool; Copy → Static/returnable; T1b)
//   struct                 (flat OR with nested-struct / Option<T> / array<Struct> / array<scalar> fields; field order free; unknown keys ignored)
//   array<i64> / array<f64>
//   array<Struct>          (AoS; clean str fields = zero-copy views into the input; escaped selected fields use the caller arena; nested-struct + Option fields recurse)
//   soa<Struct>            (direct columnar decode — no AoS intermediate, no transpose;
//                           inside arena {}; clean str columns borrow the input text; escaped selected columns use the caller arena; primitive/str columns only,
//                           NO nested columns — the owned-columns deferral stands)
//   enum (union)           (shape-directed: a JSON oneOf → a sum type; the variant is selected by the
//                           value's shape class — str/number/bool/object/array; O(1) first-byte dispatch;
//                           str payloads borrow the input; an owned array<Struct> variant is J2b)
```

**Union（直和型）ターゲット（JSON completeness J1b）。** JSON `oneOf` は、値の **shape class** —
`Str`（`"`）/ `Number`（数字・`-`）/ `Bool`（`t`/`f`）/ `Object`（`{`）/ `Array`（`[`）— で判別される
直和型にマップされる（先頭構造バイトでの O(1) ディスパッチ）。**コンパイル時検査（Align らしい設計）:**
union-decodable な enum は各バリアントがちょうど 1 つの payload を持ち、各 payload が 1 つの shape class
にマップされ、すべての class が **相互に排他** — `i64 | f64`（両方 Number）・2 つの object payload・2 つの
array payload は clash としてコンパイルエラー、tag-only や shape を持たない（`char`）payload も拒否。`null`
は class ではない（不在は `Option` の担当）。実行時に該当バリアントのない shape（array バリアントを持たない
union への配列、や `null`）は decode `Err`。encode は生きているバリアントの payload を **そのまま
（ラッパーキー無し）** 出力するので、`decode(encode(x))` は構成上ラウンドトリップする。ランタイム:
`JsonUnion` descriptor（バリアントごとに 1 つの `JsonField` payload arm ＋ shape-class→arm テーブル ＋
arm→enum-tag テーブル）。decode は先頭バイトを分類し、共有 `write_value` で payload を書き、tag を設定。
encode は tag を読んで共有 `json_encode_value` で該当 arm を出力。**所有 `array<Struct>` payload（J2b,
SHIPPED — OpenAI マルチモーダル `content: str | array<Part>` union）:** `[` は Array-class アーム
（descriptor kind 5、要素構造体のサブスキーマ）にディスパッチし、enum の tag-switched `Drop` が解放する
所有 AoS に decode、encode は bare な JSON 配列として出力。完全な `Content { Text(str), Parts(array<Part>) }`
がラウンドトリップする。要素構造体は非所有でなければならない（Slice-C ルール。`array<string>` /
`array<Move-struct>` は延期）。`array<scalar>` union payload はまだ descriptor アームがない（J3）。
トップレベル union の `json.encode` はローカル束縛または安定したレコードフィールド参照が必要。**構造体フィールドとしての union（J1b-2b / J3a,
SHIPPED）:** 構造体フィールドは union であってよい（`Message { content: Content }`）— descriptor
**kind 6**（`sub` は `JsonUnion`、decode/encode で共有）。`field_width`/`write_value`（全 decode パス
= slow + Mison speculative + fallback）と `json_encode_value` に kind-6 アームが加わり、union
フィールドは nested struct・`Option` フィールド（trailing-comma layout）・`array<Struct>` フィールドと
合成される。**J3a** はこれを **Move** union フィールドへ拡張する — 完全なマルチモーダル
`content: str | array<Part>`（`Content { Text(str), Parts(array<Part>) }`）が `Message` に合成され、
両シェイプを decode/encode して byte-identical にラウンドトリップする。Move-enum フィールドは外側 struct を
**Move** にする: canonical な再帰的 `DropPlan` が enum payload を認識し、
`struct_is_move`/`enum_is_move` はそこから一貫して導出される。`drop_struct_fields` の `Ty::Enum` アームが
tag-switched な `drop_enum` で生きているバリアントを解放する。ランタイム `drop_decoded_owned` には
**kind-6** アーム（`→ drop_decoded_union`）が加わり、decode エラーパスで union の所有 payload を解放する。
`match m.content { … }` は所有 payload をムーブアウトしフィールドをゼロ化する（`NullStructField` が型対応
= `{tag,payloads}` 集約全体をゼロ化）ので、struct の `Drop` はそこで null を解放する（単一解放）。
union のバリアントは構造化 MIR の型テーブルに含まれるので、バリアント変更で decode/encode キャッシュが
無効化される。有限で非再帰な Move struct/union は shipped recursive tagged `DropPlan` を使うので、raw
`Result`/`Option` payload は通常の control-flow ownership path で bind/pass/return/transfer できる。続く
J3b スライスが所有要素の deep free を提供するため、`Message` が Move の場合も
`Chat { messages: array<Message> }` までラウンドトリップする。

**`array<Struct>` フィールド（REST-gateway runway, Slice C）。** 構造体フィールドは所有の `array<Struct>`
であってよい — `messages: array<Message>` / `choices: array<Choice>` shape。フル OpenAI リクエスト/
レスポンスがラウンドトリップする。decode: descriptor kind 5（`sub` = 要素スキーマ）が
`decode_struct_array_value` を駆動し、JSON サブ配列を所有 AoS にパース（要素ごとに `parse_object`、
nested/`Option` 要素フィールドも再帰）して `{ptr,len}` をフィールドに書く。バッファは構造体の `Drop` で解放。
encode: `StructArrayField` ピースが runtime の descriptor 駆動エンコーダ（`json_encode_struct_array` →
`json_encode_object`、**decode descriptor を再利用** — 対称的で nested/Option/str/scalar を扱う）を呼ぶ。
**memory-safety:** array フィールド確保後に decode が `Err` になった場合、`drop_decoded_owned` が部分構造体の
AoS バッファを解放（codegen `drop_struct_fields` の runtime 双対）。**`array<Move-struct>` 要素（J3b,
SHIPPED）:** 要素自体が **Move** であってよい — `Chat { messages: array<Message> }` shape で各 `Message` が
Move-enum の `content` フィールドを所有する。drop は **deep** free: 共有の codegen `deep_free_struct_array`
ヘルパが `len` 要素をループして各要素を再帰的に `drop_struct_fields`（その `string`/所有 array/Move-enum
フィールドを解放）し、その後 AoS を解放する — 構造体フィールドの drop からも、スタンドアロンな
`array<Struct>` ローカルの `Stmt::Drop` からも呼ばれる。runtime のエラーパスも同様: `drop_decoded_owned`
の kind-5 アームが各要素を deep-free（`sub_owns_buffers` で判定）し、`decode_struct_array_value` は
mid-array パース失敗時に `buf[0..count]` の既 materialize 要素を解放する。**J3b で OpenAI chat ゲートウェイが
エンドツーエンドで閉じる**（`Chat` が byte-identical にラウンドトリップ）。borrowed/nested/AoS route は
bare-`string` 要素の array field を引き続き拒否する。Request 10 は standalone deep Drop を再利用して通常の
owned record construction ではこの field を有効にし、Request 9 は closed direct-owned flat-record JSON
route だけでこの field を受理する。R87 は既存の配列フィールドが要素レコードを受理する場合、
bare `array<Move-struct>` のルートも受理する。独立した pipeline の制限は変更しない
（decode→encode パススルーは動作）。

**`array<scalar>` フィールド（JSON 完全対応 T1b + `array<str>`, align-llm Request 3）。** 構造体フィールドは
所有の `array<i64>` / `array<f64>` / `array<bool>`（align-LLM のデータシェイプ — embeddings、token ids）
**または `array<str>`**（argv リスト、`stop`/`tags`、tool 名リスト）であってよい。JSON descriptor **kind 7**:
フィールド自身の `{ptr,len}` スロットは幅 16（下位バイト）、要素スカラーの kind（0=int / 1=bool / 2=float /
**3=str**、bits 20-23）・width（bits **24-28** — 5 ビット。`str` 要素の `{ptr,len}` は幅 16 で元の 4 ビットに
収まらないため）・sign（bit 16）をタグ上位ビットに詰めるので、1 つのタグが両方を運ぶ。decode:
`decode_scalar_array_value` が共有の per-scalar `write_value` で JSON 配列を所有バッファにパースするので、scalar
*フィールド*と同じ範囲/符号/float 幅チェックが要素ごとに適用される。**clean な `str` 要素（kind 3, 幅 16）は入力への
zero-copy な `{ptr,len}` ビューとして書き込まれる**（top-level `str` フィールドと同じルール）。選択された escaped 要素は
enclosing arena に exact-size materialize されるので、所有スパインの各エントリは入力または arena を借用する。decode
結果は input/arena region に束縛され、`.clone()` はその寿命を越えてコピーする。arena がなければ escaped 要素は
`Err` になる。encode: `ScalarArrayField`
テンプレートピース → `json_encode_scalar_array` がバッファをループして `[e0,e1,…]` を出力（`str` 要素は quote +
`write_json_str_body` エスケープでレンダリング）。drop: 所有スパインを flat free（scalar / `str`-view 要素は何も
所有しない — ビューは誰も free せず入力を借用する）— 成功時は `drop_struct_fields` の `DynArray` アーム、decode
エラーパスは `drop_decoded_owned` kind-7（要素非依存の flat-free）。`sub_owns_buffers` に kind 7 があるので
`array<Move-struct>` 要素内の scalar/str-array フィールドも cleanup される。J3b と合成する
（`Table { rows: array<Row>, meta: array<i64> }`、`Row { vals: array<f64> }`）。構造化 MIR の指紋には
要素型も含まれるため、`array<i64>`→`array<f64>` の変更でキャッシュが無効化される。`array<char>` は JSON 形式がなく、引き続き延期。v1 制限: 所有 scalar-array フィールド上の `.sum()`/pipeline は制限される。
R87 は動的 scalar-array の bare ルートを対応するフィールドと同じ要素文法・出力バイトで受理する。

**`Option<T>` フィールド（REST-gateway runway, Slice B）。** 構造体フィールドは `Option<T>`（payload は
scalar / `str` / ネスト構造体）であってよい。**null ポリシー:** decode はキー欠落→`None`、JSON `null`→
`None`、型不一致→`Err`、必須（非 `Option`）フィールドは欠落で `Err`。**encode は `None` フィールドを
完全省略**（`"k":null` にしない）ので `decode(encode(x))` はラウンドトリップする。ランタイム: `JsonField`
に `opt_tag`（`-1`=必須、それ以外は `Option` の tag バイトオフセット）を追加。optional フィールドは
`all_required_seen` の対象外で、共有の `write_value` が payload スロットに書いてから `Some` tag を立てる。
encode は `Option` を含むオブジェクトを trailing-comma 方式に切替え、`}` の前で `align_rt_builder_pop_comma`
を 1 回呼ぶ（必須のみのオブジェクトは静的レイアウトを維持）。**JSON の ownership 境界:** L1a 以降、
通常の言語構造体では所有する `Option<T>` field も許可されるが、各 JSON 経路はより狭い descriptor 契約を
持ち得る。現在の compiler の Decode schema は `Option<Move-struct>` shape を受理し、通常の decode、encode、
scope Drop もこの shape を維持する。既知の partial-error cleanup 欠陥（`Some` payload を decode した後、後続の
required sibling が失敗する場合）は別の ownership request が所有する。`Option<string>` は現在の JSON Decode
schema の範囲外である。以下の scanner 規則はこれらの通常 JSON の詳細によって弱められない。到達可能な型
グラフが `Drop` を必要とする row は `json.scan` が拒否する。**`Option<struct>` encode（T1b, SHIPPED）:**
`Some` は runtime の descriptor 駆動エンコーダ（新 `OptionStructField` テンプレートピース →
`align_rt_json_encode_object`、descriptor テーブルで単一 struct を出力）でネストオブジェクトを描画し、
`None` はフィールドを省略（同じ trailing-comma + `PopComma` 方式）。再帰的に合成する（ネスト plain struct と
ネストした `Option<str>` を持つ payload はその `None` も省略）。payload struct は encodable であることを
検証（`decode_struct_fields_ok`）し、現在受理される `Option<Move-struct>` shape も含む。scanner-only の
Copy 制約は通常の JSON decode、encode、scope Drop を狭めない。構造化 MIR の指紋には payload struct の定義も
含まれるため、`Option<struct>` payload のフィールド変更で decode/encode の両オブジェクトが無効化される。
JSON の MIR ノードは target id だけを持ち、手動で受け渡すスキーマ文字列は存在しない。

**ネストされた構造体フィールド（REST-gateway runway, Slice A）。** 構造体のフィールドはそれ自身が
`Struct` であってよい。`decode` はネストされたオブジェクトへ再帰し、`encode` はそれを再構築するため、
ネストされたレコードもラウンドトリップできる。ランタイム側ではフィールドディスクリプタが kind 4 と
`JsonSubTable` ポインタ（ネスト構造体自身のディスクリプタ + PHF + store size）を持ち、`parse_object` /
`write_field_indexed` が再帰する — したがってスローパスと Mison 投機パスの **両方** がネストを扱う
（ネストフィールドはレコードレベルのコロン 1 個で、その値をレコード分割器はより深いブラケット深度に
残す）。ネストされた `str` フィールドは入力へのゼロコピービューのままなので、値全体が再帰的に入力へ
region-tie される（`struct_has_str` が再帰する）。上で説明した後続の Option、array-field、union の
各スライスは、この再帰パスと合成済みである。

## Type & ownership classification

- 確定した R63 契約では両 encode が入力を呼び出し中だけ借用し、arena 内でも独立した
  owned string を Result で返す。伸長バッファを移し、最後の全体コピーはしない。
  失敗時は部分 string を公開せず内部バッファを解放する。bounded 版では伸長前に
  inclusive な UTF-8 バイト上限も検査する。両 API は V4 graph/writer を共有する。
- `array<T>` / `array<Struct>` への `decode` は、所有権を持つ Move 配列を生成する（破棄時は deep-drop される）。
- `soa<T>` への `decode` は、外側の arena に列（カラム）を割り当てる（`align_rt_json_decode_soa` により、1 回のカウント用パスと 1 回の値パース用パスが `FieldDst` を介して Mison の投機的実行（speculation）パスを共有する）。
- デコードされた `str` フィールドや列は、**入力された `str` へのビュー（参照）** である。そのため、入力データはデコード結果よりも長生きしなければならず、これは region チェッカによって強制される。

## Effects

Pure（パース処理は純粋な計算であり、I/O は発生しない。バイトデータの入出力には `std.fs` や `std.io` を組み合わせる）。

## Errors & aborts

不正なデータはすべて `Err(Error)` として扱われ、パニックが発生したり、静かに誤った値が返されたりすることは決してない。これには構文エラー、フィールドの欠落、型の不一致、**範囲外の整数** が含まれる（符号を考慮するフィールドタグ、#295。`u64` フィールドは単一のディスパッチャを経由して `u64` の全範囲を受け入れる、#311）。宣言済みフィールドは正確に1回だけ現れなければならず、重複した宣言済みキーは strict path と speculative path の両方で `Err` になる。学習済みパターンが未照会位置とみなした場所に重複が現れた場合も同じであり、未宣言キーだけが読み飛ばされる。

R63 では選択された非有限 float を両 encode が `Err(Error.Invalid)` として返す。
bounded 版の負の上限と超過も同じエラーとなる。成功時は同一の canonical bytes を所有する。
decode の対象幅への直接丸め後の overflow は `Error.Code(1)`、document の数値 accessor は
None を返す。割り当て失敗は terminal のままである。確定した契約と closure matrix の正本は
[plan 47](../../47-json-numeric-contract.md) である。この契約が上の Request 9/13 の
古い実装経過に優先する。

## Regions

`region_of(clean decoded str view) = region_of(input)`、escaped な選択文字列は入力と enclosing arena の両方に束縛され、`region_of(soa columns) = enclosing arena` となる。要素がすべて owned な配列だけは自由にエスケープできる。デコード済みのビューを入力または arena の寿命を超えてエスケープさせようとした場合は、エスケープの時点でコンパイルエラーとして捕捉される（保持し続けたい場合は `.clone()` でコピーを取り出す必要がある）。

## 完全対応の実装状況と残る境界

完全な設計は `open-questions.md` →「JSON completeness — DESIGN SETTLED」（実装履歴。spec 本文は
draft §14 + §18.1）。以下は出荷済みスライスと、現在も残る少数の境界をまとめた台帳である：

- **union（J1–J2）:** JSON の `oneOf` は sum type に写像し、**shape class**（Str/Number/Bool/
  Object/Array、pairwise 相異をコンパイル時強制、先頭バイト O(1) ディスパッチ）で判別。encode は
  生きている variant の payload を裸で書く。言語側の前提: enum の `str` payload（region 追跡）→
  所有 payload（`array<Struct>`、tag 分岐 drop）。**ここまで SHIPPED:** enum `str` payload + region
  追跡（J1a）、構造体フィールドとしての enum（J1b-1）、トップレベル union decode/encode（J1b-2a）、
  構造体フィールドとしての union（J1b-2b）、enum の所有 `array<Struct>` payload + tag 分岐 drop（J2a）、
  union の Array shape-class アーム（J2b）、**Move-enum 構造体フィールド**としてのマルチモーダル union
  （`Message { content: Content }`、J3a）、`array<Move-struct>` 構造体フィールド — 所有要素の deep
  free（J3b）で `Chat { messages: array<Message> }` を閉じる — いずれも上記で文書化。**OpenAI chat
  ゲートウェイはエンドツーエンドで閉じた。**
- **行列残り（J3/T1b）: 完了。** ~~top-level scalar/bool decode ターゲット~~（SHIPPED）、
  ~~`array<scalar>` フィールド~~（SHIPPED）、~~`Option<struct>` encode~~（SHIPPED）。`array<Option<T>>`
  は **延期** — composite 要素の所有配列は非再帰 `Scalar`/`PrimScalar` の型システムで表現不可（専用の
  composite-element 配列型が必要な言語型のギャップで、JSON matrix-fill ではない。価値も低い）。
  open-questions "T1b" 参照。
- **`json.doc`（J4）:** スキーマ未知の遅延ビュー — arena 常駐 tape。ナビゲーションは total かつ
  Missing 伝播（`get`/`at` は常に doc を返し、欠落は葉の `as_*` の `None` として一度だけ現れる）。
  キーがデータの object は順序付き `keys()`+`elems()` で吸収、1 階層を materialize して
  pipeline に流す（map 型も serde 式 value 木も導入しない）。**Slice 1 SHIPPED:** `json.doc` 型 +
  `json.doc(s)?` パース（arena 常駐 tape、`Result<json.doc, Error>`）+ `kind()`（→ 組み込み
  `json.kind` 直和型）+ `get`/`at` ナビゲーション + 4 つの葉アクセサ `as_str`/`as_i64`/`as_f64`/
  `as_bool`（→ `Option`。`as_str` は入力へのゼロコピービュー、エスケープ文字列は arena に unescape）。
  数値は**形**でアクセサが決まる（`42.0` / `1e3` は整数値だが非整数形 → `as_i64` は `None`、`as_f64`
  は `Some`。simdjson on-demand と同じ）。**重複キー**の `get` は**最初**の出現を返す（遅延ビュー。
  型付き `decode` は重複した宣言済みキーを拒否するため、その規則とは意図的に異なる）。**Slice 2 SHIPPED:**
  `d.len()`（要素/メンバー数、非コンテナは 0）+ `d.key(i) -> Option<str>`（object の i 番目のキーを
  文書順で。順序付き object-as-data）。`at(i)` と併せて、doc 配列の反復を再帰で回せる（`loop` 不要）。
  型 `json.doc` / `json.kind` は**名前で書ける**ようになった（`fn f(d: json.doc)` ヘルパや
  `k: json.kind` 束縛が直接解決 — `core.json` の 2 つの組み込み型名）。**Slice 3 SHIPPED — J4 完了:**
  `d.elems() -> slice<json.doc>` は 1 階層（Array の各要素、または Object の各メンバー**値** — キーは
  `keys()` または `key(i)`）を arena 常駐の `slice<json.doc>` に**一度で** materialize する（O(n)、以降のインデックスは
  O(1)。`at(i)` の呼び出しごと O(i) 再走査に対して有利）。既存の `slice` 機構を再利用:
  `slice<json.doc>` = `Ty::Slice(Scalar::JsonDoc)`（既に表現可能 — 新配列型は不要）なので `.len()` と
  `xs[i] -> json.doc`（slice に region 拘束、Copy な 16 バイトハンドル → 二重解放なし）がそのまま動き、
  `slice<json.doc>` は引数型として名前で書けるので `fn f(xs: slice<json.doc>)` が再帰で 1 階層を回せる。
  slice バッファは外側 arena に bump-allocate（`arena {}` が必要）、min(input, arena) に region 拘束。
  `slice<json.doc>` 上の `.map`/`.where` **pipeline fusion**（json.doc を取る closure）は自然な次段だが
  必須ではない — index + len + 再帰で階層反復は今日すでにできる。
  **線形なキー列挙 (Plan186):** `d.keys() -> slice<str>` は引数なしで、明示的な
  外側 arena を必要とする。Object のキーを文書順に返し、異なるエスケープ表記が同じ
  バイト列になる場合も含め、全ての重複を残す。`keys()[i]` は `elems()[i]` と対応する。
  Object 以外、Missing、空の Object は空の slice。連続したヘッダ配列とエスケープを
  解いた各キーの正確な UTF-8 バイト列は呼び出し側 arena に確保し、無加工のキーは
  入力を借用する。slice と各要素は doc/入力/parse arena と呼び出し側 arena の両方に
  寿命を拘束される。Unicode サロゲートペアと U+0000 も通常どおりデコードする。
  兄弟ノードを一度走査し、入れ子の値を飛ばすため O(メンバー数 + キーバイト数)、以後の
  添字アクセスは O(1)。再呼び出しは再確保する。parse のエラーと arena 確保失敗時の
  終了規則は不変。個別の key(i)/as_str は引き続き parse arena でデコードし、key(i)
  は O(i) の先頭からの走査を行う。map 型や iterator 型は追加しない。
  共通の文字列・数値検証は、生の C0 バイト、不正なエスケープ、UTF-8/サロゲート、
  数値の先頭ゼロを拒否する。既存の owned-JSON と
  [数値契約](../../47-json-numeric-contract.md) のテストが doc と decode の両方を担う。

- **`json.scan`（J5）:** 型付き行ストリーミング。binding annotation で型付け、v1 は pipeline
  source 専用。**Slice 1 出荷済み:** `json.scanner<Row>` 型（Copy の `{ptr,len}` 入力ビュー。
  region-tracked — 入力を借用し、`array<Row>` を実体化しない）＋ `json.scan(view)`（行型は binding
  annotation `rows: json.scanner<Row> := json.scan(view)` から、`decode` と同じく。arena 不要 — 行は
  ステップごとのスタックスロットへ decode され、その `str` フィールドは入力を借用）＋ ストリーミング
  fused reducer `.sum()` / `.count()` → **`Result<T, Error>`**（不正な行は一度だけ `Err` として現れる。
  `?` で unwrap）。ステージ: `.field` 射影、`.where(.field)`、`.where(pred)`、`.map(f)` — 全ステージを
  行ごとに [`lower_json_scan_reduce`] が駆動（`lower_array_reduce` のカウントループではない）。1 つの
  scanner がトップレベル JSON 配列と NDJSON の**両方**を扱う（ランタイム `align_rt_json_scan_next` が
  先頭 `[`・値間 `,`・空白/改行を区切り、`]`/EOF を終端として扱い、行ごとに struct decode の descriptor を
  再利用）。ストリームに対する実体化終端（`.to_array()` / `.sort()` / `group_by`）は sema で拒否
  （誤 lowering ではなく明快な診断）。**Slice 2 出荷済み:** scanner に対する残りのストリーミング
  reducer 一式 — `.reduce(init, f)` / `.any(p)` / `.all(p)` / `.min()` / `.max()` — いずれも
  `Result<T, Error>`。`lower_json_scan_reduce` の guarded な行ごと fold を共有する。よって完全な
  ストリーミング reducer 集合は `sum` / `count` / `reduce` / `any` / `all` / `min` / `max`。
  実体化終端のみ対象外（設計どおり — ストリーミングを無効化するため）。

  **J5 の安全境界 — Request 6（実装済み）。** scanner は入力値ごとに 1 つの行
  スロットを再利用し、行ごとの arena や `Drop` 遷移を持たない。そのため行スキーマは再帰的に
  **Copy** でなければならない。`json.scan` は、到達可能な struct・option・union の完全な型
  グラフについて canonical な再帰 `DropPlan` が drop 不要と判定した場合だけ行を受理する。
  これは scanner 専用の規則であり、同じ宣言は通常の Align 型として有効なまま、各通常 JSON
  経路のスキーマ契約が許す限り通常の JSON 操作で利用できる。既存 JSON schema whitelist を
  通過した row について、配列の種類を個別列挙するのではなく、直接または推移的な
  `array<T>` / `array<Struct>`、所有する option/union payload を拒否する。JSON schema 自体が
  拒否する field shape（owned `string` や `array<string>` など）には既存の schema 診断を使い、
  下記の Copy 診断は schema-admitted な Move row の ownership error に限定する。

  意味解析の source check は既存の JSON decode schema whitelist の後、入力型検査、MIR 構築、descriptor 構築、
  runtime 呼び出しより前に行う。universal な expression `Span` 検査は non-expression envelope field の後に行う。
  whole-program では active な `align_mir::hir_program_is_valid` pre-lowering gate が scanner の HIR envelope 全体を
  再検査し、同じ pure row predicate を適用する。`JsonScan` は一般の stored-field-before-`Span` 規則に対する唯一の
  明示的な順序例外である。active HIR の決定的な順序は、(1) `Expr.span`、(2) `Expr.ty == Ty::JsonScanner(struct_id)`、
  (3) `struct_id` が既存 row 定義を指すこと、(4) `input.ty == Ty::Str`、(5) Decode schema、(6) canonical な再帰 Copy
  検査である。stored `struct_id` は typed な `u32` なので、semantic row lookup は step (3) であり raw representation
  state は別に設けない。従って malformed span は wrong stored type、unknown row id、wrong input type、schema error、Copy
  error より優先する。envelope の各段階で失敗したら row graph
  の descriptor walker より前に拒否する。imported/per-unit では、まず interface/import reconstruction が checked HIR を
  構築し、その後 active gate が同じ順序と row predicate を MIR lowering、descriptor 構築、runtime 呼び出しの前に再検査する。
  gate は source spelling を復元せず、dormant な `align_sema::checked_hir_body_facts_are_valid` の body replay は代替に
  ならない。active-envelope の precedence owner は `hir_program_json_scan_envelope_precedence_matrix` とし、
  crate-private な reason-valued seam `align_mir::validate_hir::json_scan_validation_reason(&hir::Program) ->
  Result<(), JsonScanValidationReason>` を呼ぶ。production の `hir_program_is_valid(&hir::Program) -> bool` は boolean
  caller のまま `reason.is_ok()` を返す。この enum は user-facing diagnostic ではなく test seam である。
  paired-invalid case は normative であり、malformed `Span` と wrong stored type、unknown row id、non-`str` input、
  schema-invalid row、Move/Copy failure の各組み合わせでは `Span` が報告される。valid な `Span` の後は wrong stored
  type、unknown row id、non-`str` input、schema、Copy の順に先のエラーが選ばれる。reason variant は `InvalidSpan`、
  `StoredType`、`UnknownRow`、`InputType`、`Schema`、`Copy` とし、この順序を反映する。schema-admitted な row の拒否時の
  診断は次の exact な source-level 形式とする。

  ```text
  `json.scan` row type '<row-type-source-spelling>' must be Copy; Move rows need per-row Drop before the scanner can reuse its row slot
  ```

  `<row-type-source-spelling>` は module qualifier と具体化済み generic 引数を含む公開表記であり、
  内部 `$` mangled 名や monomorph interner 名を出してはならない。`check_json_scan` は AST の
  spelling が `Ty` に消去される前に、producer-owned な source-type annotation または source-type
  formatter からこの表記を受け取らなければならない。formatter は expected row type を生成した
  module/type-resolution table を使って local/imported path と concrete generic argument を解決し、
  `ty_name`、`StructDef::name`、`StructDef::source_name`、内部 mangled/interner 名を使ってはならない。
  これは runtime reflection や cache/artifact read ではなく、diagnostic contract の producer-owned
  spelling である。受理されたプログラムでは既存の
  scanner handle、入力 region、framing、terminal の `Result`、HIR、MIR、codegen、runtime entrypoint、
  cache identity は変えない。これは行ごとの cleanup 実装ではなく、危険な既存 surface を compile-time
  で拒否する変更である。

  実装ゲートの契約 ledger は次のとおり。

  | Surface | 契約 |
  | --- | --- |
  | Public entrypoint | `rows: json.scanner<Row> := json.scan(view)`。row type は call-site の型引数ではなく expected scanner annotation から得る。scanner は pipeline source のみ。 |
  | Input と result | `view` は既存の `str` input（または既存の `string` からの明示的 borrow）。region は scanner を束縛する。5 つの accepted HIR terminal variant（`ArraySum`、`ArrayCount`、`ArrayReduce`、`ArrayAnyAll`、`ArrayMinMax`）が 7 つの public method（`sum`、`count`、`reduce`、`any`、`all`、`min`、`max`）を提供し、各 terminal は既存の `Result<T, Error>` scalar result を返して malformed-row と exhaustion の挙動を保つ。 |
  | Compiler/runtime owner | `align_sema::Checker::check_json_scan` が source validation と source spelling を所有し、`align_sema::Checker::check_generic_call` が下記の expected-return propagation enabling rule を所有する。numeric finalization の既存 `IntVar -> i64`、`FloatVar -> f64` default は維持する。imported/per-unit では interface/import reconstruction が先に checked HIR を構築し、4 つの MIR lowerer が private な `align_mir::hir_program_is_valid(&hir::Program) -> bool` を呼ぶ。その active Request 6 exception は reason-valued `align_mir::validate_hir::json_scan_validation_reason` を `Span`、type、row-id、input、schema、Copy の順序で実行し、`.is_ok()` を MIR/runtime 構築より前に使う。これは dormant な `align_sema::checked_hir_body_facts_are_valid` とは別であり、共有できるのは pure row-predicate helper だけである。既存の MIR `JsonScan` lowering、LLVM emission、`align_rt_json_scan_next` が受理時の実行を所有し、gate は runtime owner を追加しない。 |
  | 行の受理条件 | canonical `DropPlan` が有効で drop 不要な再帰的 non-owning row のみ `json.scan` が受理する。 |
  | 検査順序 | Source は capability import、arity、scanner annotation/inference、既存 JSON schema、再帰 Copy 検査、最後に入力 `str` 型と region。active HIR replay は explicit な `JsonScan` exception として `Expr.span`、`Expr.ty == Ty::JsonScanner(struct_id)`、既存 row id、`input.ty == Ty::Str`、Decode schema、再帰 Copy 検査の順で、descriptor/MIR consumer より前に拒否する。reason-valued seam が winner を testable にし、production lowering は boolean を消費する。 |
  | Ownership | 拒否行では scanner、descriptor、行スロット、allocation、runtime side effect を構築しない。受理行は既存の入力 borrow と Copy 行スロットを保持する。 |
  | 診断の identity | producer-owned な公開 local/imported/generic source spelling を使い、HIR mangling から復元しない。 |
  | ABI と永続化 | N/A。accepted program の source syntax、HIR/MIR node、descriptor、runtime ABI、wire format、cache identity は変更しない。 |
  | Runtime cleanup | accepted row の完全な型グラフは Drop 不要なので N/A。既存の scanner 入力と scalar accumulator の cleanup が引き続き所有する。 |
  | Compatibility prerequisite | implementation PR はこの design gate 後に作成し、既存 JSON schema と scanner terminal 契約を保持する。Request 6 の align-llm adoption は implementation release を pin した後の consumer gate である。 |
  | Acceptance と benchmark | 下記の現行 owner test と `json_scan_copy_row_no_owned_alloc` allocation probe が live contract を閉じる。`scripts/compare-json-scan-identity.sh` は implementation-time の固定 cross-compiler evidence を保存する。性能主張はなく benchmark は N/A。 |
  | Source-of-truth map | この English design、本文書、`draft.md`、`docs/language-spec.md`、`docs/design-notes.md`、`docs/open-questions.md`、`docs/impl/17-library-boundary-prerequisites.md`、`docs/impl/19-hir-validation-ledger.md`、align-llm Request 6 register が一致しなければならない。 |
  | 並行 scanner | compile-time gate には N/A。accepted scanner は既存の独立した handle と slot を使う。 |
  | Performance | N/A。性能主張はせず、production MIR・codegen・runtime は変更しない。 |

  **Generic inference の境界。** Request 6 が扱うのは、call checking 前に scanner row が concrete
  になっている通常の generic call だけである。checker は全 argument の検査前に concrete な expected return を
  substitution に seed し、generic slot を bind しながら concrete return leaf を全て検証する。concrete return leaf の
  mismatch は seed が所有し、argument 検査前に停止する。その後各 declared argument type へ bound parameter を substitute する。
  argument は source order で substituted expected type を使って検査するため、nested な `json.scan(view)` にも
  concrete な `json.scanner<Row>` context が自身の source check 前に伝播する。expected-return の seed 自体も
  inference boundary であり、structural match が error を出した場合は argument を一つも検査せず既存の error
  sentinel を返す。substituted expected type が完全に bound なら、その argument 検査が mismatch を所有し、inference
  pass は未束縛 parameter だけを bind する（逆順の重複 mismatch を報告しない）。partial 判定は raw な `Ty::Param`
  の数値ではなく callee 固有の inference slot の束縛状態で行う。position 内の callee slot が全て unbound なら
  wholly unresolved、全て bound なら（外側の generic parameter を symbolic に運ぶ場合も含め）fully substituted、両方
  があれば partial とする。parameter position は wholly unresolved で argument から推論するか、argument 検査前に
  fully bound でなければならない。Request 6 は、例えば return context から `T` だけを seed した後の `Result<T, U>`
  のような partially substituted composite を意図的に拒否する。`Ty::Param` は通常の expression checker で wildcard
  ではなく、この状態を受理すると constructor の expected context を失うか、callee の inference slot が HIR に漏れる
  ためである。source checker は argument を検査する前に、次の deterministic な exact diagnostic を出す。
  `generic argument {ordinal} of '<function>' has a partially inferred type; annotate the argument or use a bare generic parameter`。
  argument は最初の新しい error で source order のまま停止し、partial call/scanner を publish しない。scanner の
  producer-owned spelling は checker-only の inference slot と一緒に、annotation 付きまたは推論された scanner local、
 annotated な generic-call return result（scanner argument を持たない producer を含む）、透過的な generic-call result、parameter、lambda capture を越えて運ぶ。annotated parameter の spelling、slot の
  spelling、active な外側の expected spelling の順で優先する。checker は producer-owned な local/block/borrow/call
  境界だけを辿って spelling を導出し、HIR には保存しない。これにより alias や bare wrapper が正確な diagnostic identity
  を消去しない。その後 actual type を元の declared
  parameter と unify し、未束縛の bare parameter を bind するか、最初の conflicting な
  `type mismatch: <actual> vs <declared>` を出す。全 argument 後に bound parameter を finalize し、unresolved な bare
  parameter が残れば既存の
  `cannot infer type parameter '<name>' of '<function>'; annotate the call's context` を出し、concrete instantiation
  を構築して既存 schema と Copy 検査を再実行する。wrapper call と multi-argument call も同じ規則で、expected context
  は bare return/argument boundary を越えて伝播し、最初の source-order conflict が勝つ。

  inference state は明示的に次のとおりである。direct `json.scan` の scanner context 欠落は
  `cannot infer the scan row type; annotate the binding, e.g. \`rows: json.scanner<Row> := json.scan(d)\``、expected または
  argument binding がない bare slot は unresolved として generic inference diagnostic、numeric `IntVar`/`FloatVar` は
  ambiguous ではなく既存 finalizer の deterministic な `i64`/`f64` default を使い、異なる候補が衝突する slot は最初の
  source-order type mismatch とする。新しい ambiguous diagnostic は設けない。未解決の `json.scanner<Row<T>>` type argument は Request 6 が追加する
  inference state ではない。別の Align prerequisite として残し、既存の正確な resolver 診断
  `instantiating a generic struct with a type parameter ('Row<…>' inside a generic function) is not supported yet`
  を使う。`m5::json_scan_generic_return_context_wrapper_matrix` が wrapper propagation（異なる外側 generic slot 番号を跨ぐ forwarding を含む）を、
  `m5::json_scan_generic_return_context_argument_order_matrix` が 2 つ以上の argument の source order を所有し、
  `m5::json_scan_generic_return_context_expected_conflict_no_cascade` と `m5::json_scan_generic_return_context_expected_concrete_conflict_no_cascade` が expected-return seed の conflict 境界を、
  `m5::json_scan_generic_argument_source_spelling` が annotation 付きまたは推論された local alias、generic-call result、
  lambda capture の spelling 伝播を、
  `m5::json_scan_generic_return_context_partial_composite_rejection` が上記の partial composite rejection を所有する。
  `m5::json_scan_generic_return_context_inference_matrix` は missing、unresolved、numeric-defaulted、conflicting state と
  failed state で `ExprKind::JsonScan` HIR node が生成されないことを検査する。wrapper/argument-order owner は exact
  first-conflict、no-cascade、bare wrapper の Copy diagnostic identity も検査し、対応する driver/cache owner は `cas`、
  `actions`、`index` の全 cache-owned file を snapshot して `PerUnitArtifact`、cache manifest、cache blob が publish
  されないことを検査する。

  generic inference の closure には追加の owner を置く。concrete return-leaf mismatch は expected-return seed が
  scanner argument の検査前に拒否し、annotated な scanner return spelling は scanner argument を持たない generic call
  でも保持する。これらは `m5::json_scan_generic_return_context_expected_concrete_conflict_no_cascade` と、
  `m5::json_scan_generic_argument_source_spelling` の return-producer case が所有する。

  **Ownership closure matrix（implementation gate）。** 次の cell は implementation PR の開始前に閉じる。
  `N/A` は recursively Copy precondition の結果であり、決定の省略ではない。

  | Cell | Intended owner | Exact regression / benchmark |
  | --- | --- | --- |
  | Type formation、row validation、scanner construction | `align_sema::Checker::check_json_scan`。schema と Copy check を通るまで scanner node を生成しない。 | `m5::json_scan_copy_row_terminal_matrix`、`m5::json_scan_rejects_owned_row_fields` |
  | Move-in、move-out、source nulling、replacement、returned row ownership | accepted row では N/A。`DropPlan` が Move field なしを証明し、拒否経路は construction 前に戻る。 | `m5::json_scan_copy_row_error_matrix`、`json_scan_copy_row_no_owned_alloc` |
  | `if`、`match`、`else`、`?`、`map_err`、branch/loop join、early terminal return、malformed input | 既存 scanner MIR/runtime control flow。新しい ownership edge は Copy row invariant を越えて導入しない。 | `m5::json_scan_copy_row_terminal_matrix`、`m5::json_scan_copy_row_error_matrix` |
  | Direct、nested、optional、union、invalid/cyclic schema graph | canonical recursive `DropPlan` と JSON schema の producer table。missing/invalid graph node では fail closed。active gate は interface/import reconstruction 後も同じ pure predicate を適用し、scanner envelope の type/id mismatch と non-`str` input も fail closed にする。 | `m5::json_scan_rejects_transitive_owned_row_fields`、`m5::json_scan_row_schema_matrix`、`hir_body_validator_json_scan_copy_row`、`hir_program_json_scan_copy_row`、`hir_program_json_scan_envelope_mismatch` |
  | Generic monomorphization、return-context inference、imported source spelling | Request 6 が扱うのは、scanner row が call checking 前に concrete である通常の generic function call だけである。`align_sema::Checker::check_generic_call` が新しい enabling rule を所有し、全 argument の検査前に expected return を bare substitution に seed し、seed が error を出した時点で直ちに止まり、bound parameter を declared argument type へ substitute して source order で検査し、各 concrete instantiation が既存 Decode schema と canonical `DropPlan` を再検査する。parameter position は callee 固有の inference slot で判定し、全て unbound なら wholly unresolved、全て bound なら（外側 generic parameter を運ぶ symbolic forwarding を含め）fully substituted、両方なら partially substituted とする。partially substituted composite は上記の exact diagnostic で argument 検査前に拒否する。最初の新しい error 後は後続 argument を検査せず、partial call/scanner を publish しない。producer-owned scanner spelling は inference slot と一緒に、annotation 付きまたは推論された scanner local、透過的な generic-call result、parameter、lambda capture を越えて運ぶ。annotated parameter、slot、active な外側 expected の順で選び、checker は producer-owned な local/block/borrow/call 境界だけを辿る。これは checker-only state であり HIR には保存しない。numeric `IntVar`/`FloatVar` は既存 finalizer の `i64`/`f64` default を使い、unresolved bare parameter は既存 generic inference diagnostic、conflicting な inference は expected-context/argument order で最初の既存 type-mismatch diagnostic を使う。wrapper propagation、expected-return conflict、source spelling、推論された alias/call result、2 つ以上の argument の source order、partially substituted composite rejection は別 fixture とする。未解決 row parameter を含む `json.scanner<Row<T>>` は追加しない。current resolver の exact な「generic type parameter inside a generic type argument is not supported yet」diagnostic を明示的な Align prerequisite として deferred にする。失敗状態では `ExprKind::JsonScan` HIR node と artifact を生成しない。 | `m5::json_scan_generic_row_ownership`、`m5::json_scan_generic_return_context_ownership`、`m5::json_scan_generic_return_context_wrapper_matrix`、`m5::json_scan_generic_return_context_argument_order_matrix`、`m5::json_scan_generic_return_context_expected_conflict_no_cascade`、`m5::json_scan_generic_argument_source_spelling`、`m5::json_scan_generic_return_context_partial_composite_rejection`、`m5::json_scan_generic_return_context_numeric_default`、`m5::json_scan_generic_return_context_inference_matrix`、`modules::json_scan_imported_row_ownership`、`modules::json_scan_imported_generic_return_context_ownership` |
  | Whole-program、per-unit、cold/hot cache、schema edit/revert | 既存 structural MIR/cache identity が owner。拒否 row は artifact を publish しない。per-unit fixture は interface reconstruction、accepted Copy row、rejected Move row、全ての failed generic inference state を網羅し、拒否時は `cas`、`actions`、`index` の全 cache-owned file を snapshot する。 | `cache_codegen::json_scan_row_schema_rejection`、`cache_codegen::json_scan_per_unit_interface_row_ownership`、`cache_codegen::json_scan_generic_return_context_no_publication`、accepted Copy-row MIR/raw-LLVM identity comparison |
  | Interface serialization と persisted/wire identity | imported/per-unit の checked HIR には interface/import reconstruction が入力される。その reconstructed HIR の scanner envelope と row graph を active gate が MIR/runtime construction 前に検証し、accepted source identity は不変。 | `cargo test -p align_interface --test summary`、`modules::json_scan_imported_row_ownership`、`cache_codegen::json_scan_per_unit_interface_row_ownership` |
  | Runtime ownership provenance と allocation parity | 既存 scanner input/accumulator owner。exact な composite fixture は `Leaf { score: i64, name: str }`、`CopyContent { Text(str), Count(i64), Flag(bool), Object(Leaf) }`、`CopyRow { maybe_i64: Option<i64>, maybe_f64: Option<f64>, maybe_bool: Option<bool>, maybe_text: Option<str>, maybe_leaf: Option<Leaf>, leaf: Leaf, content: CopyContent, label: str }` とする。nonempty stream は全 optional field（`maybe_leaf` を含む）の Some、明示的 `null`、欠落 optional field、`Text`/`Count`/`Flag`/`Object` の全 arm、nested `Leaf`、borrowed `label` を含み、別 stream は valid first row の後に malformed input を置く。LLVM allocation oracle は `align_rt_json_scan_next` を要求し、`align_rt_alloc` と `align_rt_arena_alloc` の call を禁止する。 | `json_scan_copy_row_no_owned_alloc`、`json_scan_copy_row_copy_composites_no_owned_alloc`、`m5::json_scan_copy_composite_runtime_matrix` |
  | Exhaustion、empty input、malformed first/later row、`Result`/`?` cleanup | 既存 scanner input と accumulator cleanup。row-slot cleanup は invariant により N/A。Copy option/union row には nonempty と later-malformed stream を追加する。 | `m5::json_scan_copy_row_error_matrix`、`m5::json_scan_copy_row_terminal_matrix`、`m5::json_scan_copy_composite_runtime_matrix` |
  | Concurrent independent scanners | 新 gate には N/A。既存 independent handle、immutable descriptor、row slot の分離を保持する。 | 1 program 内の accepted scanner terminal 2 つと既存 nested-scanner rejection |
  | Performance | N/A。production performance claim はしない。 | N/A。implementation PR に理由を記録する。 |

  設計受入マトリクスは、直接・推移的な owned field、nested/optional struct（`Option<Leaf>` の
  Some/null/omitted を含む）、JSON の全 scalar width、borrowed `str`、Copy option/union（object-payload arm を含む）、
  local/imported 型、concrete row generic call における resolved/numeric-defaulted/unresolved-bare/conflicting/expected-seed-conflicting/forwarding/source-spelling/partially-substituted-rejected return-context
  inference、wrapper propagation、multi-argument source order、未解決 row-type generic argument の明示的 deferred
  境界、MIR より前の semantic rejection、active scanner envelope の valid-`Span` における `StoredType`、`UnknownRow`、
  `InputType`、`Schema`、`Copy` の全 precedence pair と malformed-`Span` pair、whole-program/per-unit interface reconstruction、cache の cold/hot/edit/revert、
  malformed/exhausted stream、通常の `json.decode` 互換性を網羅する。主な owner test は
  `m5::json_scan_copy_row_terminal_matrix`、`m5::json_scan_rejects_owned_row_fields`、
  `m5::json_scan_rejects_transitive_owned_row_fields`、`m5::json_scan_generic_row_ownership`、
  `m5::json_scan_generic_return_context_ownership`、`m5::json_scan_generic_return_context_wrapper_matrix`、
  `m5::json_scan_generic_return_context_argument_order_matrix`、`m5::json_scan_generic_return_context_expected_conflict_no_cascade`、
  `m5::json_scan_generic_argument_source_spelling`、`m5::json_scan_generic_return_context_partial_composite_rejection`、
  `m5::json_scan_generic_return_context_numeric_default`、
  `m5::json_scan_generic_return_context_inference_matrix`、
  `m5::json_scan_copy_composite_runtime_matrix`、
  `m5::json_scan_rejects_owned_composite_rows`、`hir_program_json_scan_envelope_mismatch`、
  `hir_program_json_scan_envelope_precedence_matrix`、
  `modules::json_scan_imported_row_ownership`、`modules::json_scan_imported_generic_return_context_ownership`、
  `cache_codegen::json_scan_row_schema_rejection`、`cache_codegen::json_scan_per_unit_interface_row_ownership`、
  `cache_codegen::json_scan_generic_return_context_no_publication` とする。historical な implementation-time evidence は
  `json_scan_cross_compiler_identity` であり、
  runtime の allocation probe は `json_scan_copy_row_no_owned_alloc` と
  `json_scan_copy_row_copy_composites_no_owned_alloc` とする。名前付き cross-compiler probe は
  `scripts/compare-json-scan-identity.sh` であり、review 済み implementation commit に保存された Rust owner と fixture を current-tree test として compile せず再生する。2 つの固定入力は baseline Align commit
  `576e57307fe4ef34e74566f5e389a2f0e2a04acd` と implementation commit `aa5bb7d66d0436c2d9ebf89f252b0ba5d528c2a8` である。
  2 つの clean release worktree で `cargo test --release --locked --target x86_64-unknown-linux-gnu -p align_driver --test json_scan_identity -- --exact json_scan_cross_compiler_identity` を実行し、`rustc 1.96.1`、`llvm-config-22 22.1.8`、`cc`、`LC_ALL=C`、`ALIGNC_CACHE=off`、custom `RUSTFLAGS` なしを固定する。test は worktree ごとの明示的 output directory に exact file を書く。owner は `cmp` と normalization なしで canonical serialized interface bytes（`align_interface::serialize`）、complete structural codegen-input MIR（`align_mir::print::codegen_input_to_string`）、raw LLVM、`BuildTarget::Baseline` / `Profile::Release` の `emit_object_file` object bytes、`InterfaceSummary.interface_hash` と実際の `CodegenKey` fields（`cache_format_version`、`compiler_build_id`、`frontend_schema`、`located`、`impl_hash`、`dep_interface_hashes`、`exports`、`target_triple`、`object_format`、`resolved_cpu`、`resolved_features`、`profile_name`、`pipeline`、`codegen_opt`、`reloc_model`、`code_model`、`llvm_version`、`rt_lto`、`rt_lto_digest`、`pgo_mode`、`unit`）を比較する。`interface_hash` は `CodegenKey` field ではないため、interface artifact と codegen action key は別々に比較する。baseline と implementation-head の `compiler_build_id` は compiler binary hash なので意図的に異なり、full cache-key digest も異なる。cache object を compiler build 間で共有してはならない。implementation-side の `cache_codegen::json_scan_copy_row_codegen_key_identity_owner` が production の `CodegenKey::non_compiler_build_digest()` で compiler_build_id 以外の全 full-key input を比較し、compiler-build variant を実際の `CodegenKey::first_diff()` classifier に通して、期待値の echo だけではなく `FirstDiff::CompilerBuildId` を記録する。cross-worktree shell owner は古い baseline に新しい cache API を持ち込まず、pinned identity test が出力する explicit な serialized fields と full/slot digest を比較する。current `main` は意図的に入力ではない。後続の interface/cache evolution はこの固定 implementation-time comparison ではなく現行 owner test が所有する。他の listed field に差があれば gate は fail とする。既存の `cache_codegen::json_scan_row_schema_rejection` と `cache_codegen::json_scan_per_unit_interface_row_ownership` が cold/hot、schema edit/revert、cache-hit/miss、no-publication を別に所有する。required Linux object comparison が unavailable なら gate は fail とし、optional な主張にはしない。align-llm Request 6 の adoption fixture が後の pin 変更を所有する。

  現在の compiler は一部の owning row をまだ受理する。この記述は reviewed target contract で
  あり、実装済みという主張ではない。実装 PR はこの設計ゲート後にのみ作成し、通常の decode、encode、
  scope Drop が維持する `Option<Move-struct>` JSON shape と、後続 sibling の decode error 後の cleanup 欠陥を
  別 request として明示する。

決着済みの削除（未実装のまま残すのではなくカタログから削除）: `json.validate<T>`（decode して
捨てるのが validation）、`json.token`（doc + scan で覆う。consumer なし）、`json.field_table<T>`
（コンパイラ内部）。`json.decode<T>(...)` 呼び出し構文は恒久的に不採用（no turbofish）。

## decoded owner 遷移の closure（Request 15）

Request 15 は、既に受理されている decoded owner の遷移を、JSON schema の拡張、構文変更、runtime
ABI の追加、エラー優先順位の変更なしに閉じる。live な `Option<Move-struct>` payload は、後続の
recoverable な object failure 後に解放し、tag と payload を null にする。indexed AoS の speculation
は owned field に対して transactional とし、失敗した speculation は fallback が同じ領域へ書く前に
部分書き込みをすべて cleanup する。top-level AoS の staging は、element、delimiter、EOF、trailing-input
failure のいずれでも、完了済み row と現在の partial row をすべて cleanup する。single-record の decode
完了後に trailing-input 検査が拒否した場合も owned field を cleanup する。cleanup は exact-once かつ
idempotent とし、成功時の construction、生成された `Drop`、move-out、replacement、既存の SoA/scanner
non-owning 契約は変更しない。

実装 closure matrix は次のとおり。

| 遷移 | owner | regression |
| --- | --- | --- |
| optional-owner の formation と受理済み success | `align_sema` の JSON schema と既存 recursive `DropPlan` | `m5::json_option_move_struct_payload_remains_admitted` |
| 後続 sibling/type/duplicate/malformed/trailing failure 後の optional payload | `align_rt_json_decode`、`parse_object`、`drop_decoded_owned` | `json_decoded_optional_owner_failure_matrix` |
| indexed speculation の partial write → fallback success/failure | `json_speculate`、`json_fallback`、`write_field_indexed`、AoS destination | `json_decoded_owner_speculation_transition_matrix` |
| malformed element、delimiter、EOF、trailing input 時の top-level AoS row | `align_rt_json_decode_struct_array` staging ledger と recursive cleanup | `json_decoded_owner_aos_slow_failure_matrix` |
| nested record、Move union、field-array、scalar-array の互換性 | `parse_object`、`drop_decoded_union`、既存 descriptor-kind cleanup | `json_nested_move_struct_array_failure_no_double_free`、`json_array_of_move_struct_sibling_failure_deep_frees_every_element`、`json_union_array_arm_trailing_garbage_frees_buffer`、`json_scalar_array_field_sibling_failure_frees_buffer` |
| success move、replacement、return、branch/loop exit、生成 `Drop` | 既存の MIR/codegen ownership path。runtime ABI は追加しない | `m5::json_option_move_struct_payload_remains_admitted`、`m5::json_option_move_struct_later_failure_cleans`、既存の Move/Drop control-flow owner |
| whole/per-unit/interface/cache と concurrent call | 既存の structural fingerprint、変更しない descriptor、call-local runtime state | 既存の JSON cache/interface owner と `json_decoded_owner_same_process_pair_matrix` |

実装では、該当する各行を最終 diff と regression witness に対応付ける。process-global allocation
counter を読む runtime test は fixture 作成前に `ALLOC_COUNT_LOCK` を取得し、cleanup と最終 assertion
まで保持する。この修正では process-global state、CLI input、persisted field、benchmark claim、scanner
ownership を追加しない。

## Pitfalls

- P1 — **デコードのターゲット文法はホワイトリスト制** であり、意味解析（sema）で強制される。ターゲットとなる型を追加するということは、既存の投機的パスやフォールバック機構（カウントパス、`FieldDst`、エラータグ）をすべて対応させることを意味する。特殊なデータ構造に対してパニックを引き起こすような不完全なサポートは、#295 で解決したバグクラスそのものである。その問題を再び引き起こしてはならない。
- P2 — 投機的（Mison PHF）パスとスローパスは、**外部から観測可能な挙動が完全に同一（observably identical）** に保たれなければならない（重複キーの扱い、エスケープ文字、数値の境界値など）。パーサーに変更を加えた場合は、必ず両方のパスに対して再度ファジング（`fuzz_differential` 方式のオラクルテストまたは m5 コーパス）を実行する必要がある。
- P3 — `encode` のエスケープ用テーブルは string builder のパスに組み込まれている。新しくエスケープが必要なフィールド型を追加する場合は、その場限りのエスケープ処理をインラインで書くのではなく、このテーブルの機能を拡張すること。
- P4 — soa デコードのパフォーマンス目標（100万行の処理において `serde` と同等レベル、`bench/json_soa`）は、パフォーマンス低下（リグレッション）を検知するための罠（tripwire）である。パーサーの変更をマージする前に、必ずこのベンチマークを再実行すること。
- P5 — **デコードターゲットのフィールドスキーマは codegen のキャッシュキーに反映されなければならない。** デコードターゲット構造体のフィールド名/型は周囲の文列ではなく codegen のディスクリプタテーブルに効く。そのため per-unit キーは、struct/enum テーブル、`layout(C)`、alignment を含む構造化 MIR Program 全体を指紋化する。`cache_codegen.rs` の gate 2/2b が flat、nested、型テーブルだけの変更を固定する。JSON の MIR ノードはコピーしたスキーマ文字列ではなく target id を持つ。新しいスキーマ面も全 backend 入力を構造化 Program に置き、人向け MIR printer にキャッシュ専用文字列を追加してはならない。

## Test anchors

`m5.rs`（デコードのマトリクステスト: 構造体/配列/str フィールド/順序/未知のキー/不正なデータ/数値の範囲 #295 #311、エンコード時のエスケープ、重複キー #306、**ネスト** の decode+encode ラウンドトリップ `json_decode_encode_nested_struct_roundtrip` と Mison パス `json_decode_nested_struct_array_mison`）、`soa.rs:317`（json から soa へのフィルタ済み集約）、`cache_codegen.rs` gate 2/2b（構造化 codegen 入力によるキャッシュ無効化、flat + nested）、ランタイム `json_decode_nested_struct_single` / `..._array_mison`（ディスクリプタレベルのスロー + Mison 再帰）。例として `json.align`、`json_decode.align`、`json_nested.align`、`soa_json_str.align`。ベンチマークとして `bench/json_decode`、`bench/json_soa`（計測モデルの詳細はそれぞれの README を参照）。
