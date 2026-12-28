# HTTPクライアント所有値のパッケージ境界

> 英語版 `../http-client-composition.md` が正本です。
> 状態: 実装済み、2026-09-09。実装済みの名前付き時刻形式とパスエンコードに続く、
> S3/SigV4 の前提機能です。

オリジンを指定した TLS クライアントも同じ Move 型 `http_client` として、ローカル関数やインポートした関数に渡せる。クライアントを移動するか関数から返すと、検証設定、認証情報、接続プールの所有権も一緒に移る。

## 根拠と機能境界

この機能の実装前のコンパイラでは `http.client()` と `http.request(...)` を型推論される
ローカル所有値として利用できましたが、ヘルパーの引数型として名前を記述できませんでした。
リクエストを `Result` で返すことも、解析済みレスポンスの型名を記述することもできませんでした。
`prepare() -> Result<http_request, Error>` と
`send(borrow mut client: http_client, req: http_request) -> Result<http_response, Error>`
を試すと、3種類の未知の型と不正なリクエストペイロードが診断されました。
実装済みの機能は所有権や並列モデルを変更せず、このライブラリ合成の不足を解消します。

1つの実装でクライアント・リクエスト・レスポンスの関数境界を閉じます。
署名処理は失敗し得るリクエストを返し、呼び出し側は明示的なクライアントを再利用し、
解析処理は完了したレスポンスを借用できます。S3 がなくても通常の HTTP パッケージで
独立に利用できる境界です。型名、ペイロード、ネイティブ消費、インポートされたヘルパーを
分割すると、不完全または不健全な中間状態になります。手書き差分が1,000行を超えても、
3種類に共通する所有権と永続化の証明を1回で閉じる方が、ゲートの反復より統合リスクを減らします。

## 正式な公開契約台帳

別名、新コンストラクタ、暗黙のクライアント・認証情報・時計、再試行方針、HTTPプロトコル、
S3 API は追加しません。

| 公開面 | 入力・既定値・結果・エラー | 所有権・寿命・割り当て | 担当・識別・検証 |
|---|---|---|---|
| `http_client` | 既存の `http.client()` の結果を表す、型引数なしのグローバル組み込み型名。型名の記述に import は不要で、構築には既存の import が必要。不正な型引数はコンパイルエラー。 | 既存プールを所有する公称の不透明な Move 値。移動は割り当てなし。Drop は既存の解放を正確に1回実行。Copy・等値比較・表示・raw変換・暗黙の複製は不可。 | 新しい `Scalar::HttpClient` と既存の `Ty::HttpClient`。H1、O1、I1。 |
| `http_request` | 既存の `http.request(method: str, url: str)` の結果のグローバル型名。型引数なし。構築は従来どおり全域的で、検証はシリアライズ・送信時、setter の中断規則も不変。 | method、URL、ヘッダ、コピーした本文を所有。ヘルパーから返却可能。移動は割り当てなし。未完了の Drop は既存の request free を正確に1回実行。コンストラクタとsetterの明示的なコピーは従来どおりで、入力ビューは保持しない。 | 新しい `Scalar::HttpRequest` と既存の `Ty::HttpRequest`。H1、O1、W1、I1。 |
| `http_response` | 既存の `http.parse` と本文一括受信の成功値のグローバル型名。型引数なし。`http.response(status)` が構築する既存の `response_builder` とは別型。 | 既存の公称 Move レスポンス。新しい scalar 表現は不要。ヘッダ・本文ビューはその正確なストレージルートを借用。移動はコピーなし、Drop は既存の解析済みレスポンス解放。 | 既存の `Scalar::HttpResponse` と `Ty::HttpResponse`。H1、O1、V1、I1。 |
| `http2_streams` | `request_stream_http2` が返すグローバル組み込み型。型引数なし。各メソッドと検証は [Plan284](../../284-http2-streams.md) を参照。 | 独立した Move 所有値。参照時は共有借用、`submit` と `next` は可変借用。読み進めてもヘッダービューの借用は保持される。 | `Ty::Http2Streams` と `Scalar::Http2Streams` の正規タグは 89 と 69。ドライバーテスト `http2_client`。 |
| 4型の所有キャリア | ローカル、値渡し引数・戻り値、既存レコード・ユーザーsum・タプル・`Option`・`Result`内の4種類の葉。既存の入れ子・型形成規則を維持し、タプルにはHTTP葉のみを追加して任意の集約要素・入れ子タプルは許可しない。固定長Moveレコード配列は既存の構築・借用・再帰Drop規則を維持。ジェネリック置換後も同じ。 | 生きた各所有値は移動、移動元の無効化、Drop が正確に1回。既存の部分移動、所有値全体の再初期化・置換、早期終了を含む。所有フィールドの直接置換は一般規則に従い、置換値を先に評価し、古い生存フィールドを正確に1回Dropし、兄弟フィールドと親の割り当てモードを維持する。可変ストレージまたは `borrow mut` が必要。添字経由の非resource Moveフィールド取り出しは引き続き拒否し、HTTP専用のplace操作は追加しない。借用から所有権を生成しない。 | 既存の再帰処理が4種類の葉に対応。直接のハンドル集合要素、所有レコードの動的集合の構築、所有値のbox、定数・グローバル、脱出するcapture、task・並列capture、公開externは既存規則で拒否。既存のバッチ所有値はヘルパー戻り値を含め `array<http_response>` と記述可能にするが、responseハンドルの配列リテラルは引き続き拒否し、client/request配列表現は追加しない。H1、O1、M1。 |
| 借用ヘルパー引数 | 既存の `borrow`・`borrow mut` と寿命推論を使用。借用所有値の消費・所有値としての返却・callee終了時のDropは不可。共有 `borrow` は置換不可。`borrow mut` は既存規則で所有値全体を置換でき、旧値をstore前にDropし、新値のcleanup bitを呼び出し側へ伝達する。生きたビュー・依存streamの排他規則は維持。返したレスポンスビューは入力ルートを保持。raw/SSEストリームの既存キャリア・起源規則も維持。 | 新たな割り当て・参照カウント・ネイティブシェルなし。呼び出し側が所有。可変貸出はその寿命中、重なるアクセスと移動・Drop・置換を排除。依存ストリームは共有client貸出を保持し、追加の共有リクエストは可能。clientの移動・Drop・置換と互換性のない可変ヘルパーアクセスは拒否。 | 借用・移動・region検査とインポートされた所有権要約。V1、M1、I1。 |
| clientメソッド | `get`、`post`、`request`、`request_http2`、`request_stream_http2`、`request_stream`、`get_many` は共有 `borrow` 引数を許可。設定setterの `timeout` と `max_response_body_bytes` は借用引数に `borrow mut` が必要。所有ローカル・値渡し引数に新たな `mut` 束縛は不要。引き続き束縛済みローカルのみ。 | 完了レスポンスと HTTP/2 ストリームはクライアントから独立。HTTP/1.1 ストリームはクライアントの借用を保持。引数の評価中はクライアントを移動・置換できない。リクエストを受け取る4メソッドは、通信失敗時も正確に1回消費。未完了ストリームを無効化するclientアクセスは不可。 | 既存HIR・native操作。インポート・ジェネリックにも同じ排他性とregion規則。通信はImpure、setterはPure。M1、V1、W1。 |
| requestメソッド | `header`、`body`、`timeout`、`max_response_body_bytes` は借用された束縛済みローカルに `borrow mut` を要求。 | setterは入力を呼び出し中にコピーし入力貸出を保持しない。共有・可変借用されたrequestを消費してはならず、native消費操作には所有する値のみを渡す。 | 既存操作・割り当て・エラー契約。M1、W1、V1。 |
| responseメソッド | `status() -> i64`、`header(name: str) -> Option<str>`、`body() -> slice<u8>` は共有借用された束縛済みローカルで利用可能。他の受信者規則は不変。検索名は保持しない。 | statusは独立Copy。ヘッダ・本文ビューは、ヘルパー戻り値、フィールド、Option、合流、importを通してresponseルートを保持。生きたビューがある間のルートの移動・置換・Dropを拒否。完了responseはclient/request/入力bufferを借用しない。 | 既存region生成と保持ルート要約。V1、I1。 |

`borrow mut` 引数を持つヘルパーへの呼び出しには、呼び出し側の可変ストレージ
(`mut client := http.client()`) が必要です。所有ローカルの既存メソッドを直接呼ぶ規則とは別です。

受信者と引数はソース順に各1回評価します。型、借用、不正HIR、所有権の違反はnative出力前の
コンパイルエラーです。実行時エラーや優先順位は追加しません。URL、ヘッダ、timeout、上限、通信、
TLS、フレーミング、割り当て失敗は既存HTTP台帳の規則に従い、OOMは中断します。

## 表現と永続化

4 つの公称組み込み型はそれぞれ 1 ポインタで表す。従来の 3 型は構築と解放の方法を維持する。
解析済みレスポンスは `align_rt_http_resp_free`、レスポンスビルダーは
`align_rt_http_response_free`、ストリームの集合は `align_rt_http2_free` が解放する。
検証済み HIR と MIR では、クライアントを別種のハンドルとして渡す操作、借用値の消費、
ネイティブ命令の入力や出力領域の不一致をコード生成前に拒否する。

正規グラフのスカラータグは `49`（`http_client`）、`50`（`http_request`）、
`27`（`http_response`）、`69`（`http2_streams`）。いずれもペイロードなしの
1 バイトで、16 進の基準値は順に `31`、`32`、`1b`、`45`。
不完全な外側レコードと未知タグを拒否し、既存タグの値を保持する。
Plan284 ではインターフェース内の既存の名前付き型の符号化を使う。
公称型、順序付き集約型定義、引数モード、ジェネリック本体、保持ルート要約は既存のinterface・
依存・object cache identityに入ります。cold/warm/edit/restoreと全体コンパイルは一致し、
旧interfaceはmissまたは検証失敗となり、別ハンドルへ読み替えません。実行時I/Oは増えません。

## 実装閉包マトリクスと検証項目

主担当は `align_driver --test http_client_composition`。以下は正確なテスト名です。
semaは型形成・権限・保持ルート、MIRは再帰移動と不正HIR拒否、LLVM producer graphは
ネイティブの正確な入出力とアクセス権限を担当します。canonical codecとinterface version 11が
永続化を担当し、既存ネイティブシンボルと再帰cleanupを再利用します。

| ID | 検証軸 | 正確なowner |
|---|---|---|
| H1 | 4型名・arity、直接・再帰キャリア、ジェネリック、禁止集合・box・capture・parallel・extern・型混同の拒否 | `formation_and_carrier_matrix` |
| O1 | 構築、移動、移動元無効化、再帰Drop、許可された部分移動・所有値全体の再初期化と置換・返却、新規構築値・束縛済み所有値の値形式if・文形式if/return・match/else/?/map_err、分岐・loop合流、早期終了。移動した可能性のある値の再利用は拒否 | `ownership_control_flow_whole_and_unit`, `recursive_carriers_replacement_and_early_exit`; `formation_and_carrier_matrix` が束縛済み所有値の選択と再利用拒否を検証 |
| M1 | client通信の共有権限と設定の排他権限、requestメソッドの共有・可変権限、responseの共有読取、借用消費と同一ルート重複の拒否、共有置換の拒否と可変の所有値全体置換・cleanup | `borrow_authority_and_consumption_matrix`, `borrowed_whole_owner_replacement` |
| V1 | responseビューの戻り寿命、独立status/完了response、helper/import/genericを通したstreamの共有client貸出、生きたstreamと追加の直接・import共有リクエストの成功、移動・置換・Drop・非互換な可変ヘルパーアクセスの拒否 | `retained_views_and_stream_origins` |
| W1 | 返したrequestの呼び出し側clientからの送信と実際のワイヤバイト列、literal/owned/NUL/binary、成功・失敗時の消費、プール再利用、全体/単位・最適化あり/なし | `package_request_and_pool_wire_round_trip` |
| I1 | import/genericのモード、完全公称型グラフ、codecタグと不正レコード、cache復元、借用ルートの保持 | `interfaces_and_cache_restore`; `align_mir --lib canonical_field_codec_covers_every_primitive_and_scalar_tag` と `canonical_type_codec` |
| P1 | HIR型、nativeアクセスとslot証明、型の置換、欠けた証明、借用消費偽造の拒否、str/string/callable葉と混在したキャリア内でも全HTTP所有葉を再帰検証 | `align_mir --lib hir_body_validator_native`; `align_codegen_llvm --lib http_mir_gate_preserves_owner_identity_and_authority` と `http_mixed_carriers_preserve_recursive_ownership_proof` |
| A1 | ポインタABIと解放、移動の無割り当て、成功・失敗消費時の二重解放・リーク防止、部分移動cleanup | `recursive_carriers_replacement_and_early_exit`, `package_request_and_pool_wire_round_trip`; `align_codegen_llvm --lib http_recursive_carriers_emit_the_exact_owner_free` |

値形式 `if` は、[Plan 38](../../38-bound-if-result-plan.md) で実装された一般的なMove規則に従い、
束縛済み所有値を選択できます。選ばれた移動元だけが結果へ所有権を移し、選ばれなかった値は
所有を維持します。移動した可能性のある値の再利用は拒否します。HTTP専用の例外ではありません。
既存の `align_sema --lib move_owned_local_through_if_arm_checks` と
O1のHTTP型の選択・再利用拒否例で境界を固定します。

速度やピークメモリの改善は約束せず、benchmark gateは不要です。新しい実行時割り当て経路はなく、
新しいグローバルprobe ABIも不要です。所有権テストはルート喪失や二重所有の実際の欠陥を検出し、
ソースの文字列出現数だけを証拠にしてはいけません。

## 使用例と同期

次の構成を利用できます。

```align
module main
import std.http

fn prepare(url: str) -> Result<http_request, Error> {
  req := http.request("GET", url)
  req.header("accept", "application/octet-stream")
  return Ok(req)
}

fn send(borrow client: http_client, req: http_request) -> Result<http_response, Error> {
  return client.request(req)
}

fn main() -> Result<(), Error> {
  client := http.client()
  req := prepare("https://example.com/object")?
  response := send(client, req)?
  print(response.status())
  return Ok(())
}
```

`package_request_and_pool_wire_round_trip` は同じ構成を隔離loopbackで全体・単位コンパイルし、
最適化あり・なしで実行します。`batch_owner_crosses_imported_helper` は同じ境界を通る
既存バッチレスポンス所有値を検証します。

同期対象は英日両台帳、`http.md` とその日本語版、`draft.md`、`docs/language-spec.md`、
`docs/design-notes.md`、`docs/open-questions.md` のSettled、`docs/impl/07-roadmap.md`。
HIR・runtime ABI台帳は規範的契約が変わる場合のみ更新します。HANDOFFは受理された機能境界で
前提作業を1回記録します。S3のendpoint・認証情報・正規リクエスト・署名・response/status・
相互運用契約は、この前提の後に別のパッケージ設計で確定します。

## 設計レビューの修正

候補 `0d03915a` の独立レビューでP2が2件見つかりました。実装前に両方を閉じました。
通信ヘルパーは共有client権限と生きたstreamとの併用を維持し、設定ヘルパーは排他権限を要求します。
当時のO1は束縛済み所有値の値形式ifの一般的な拒否を維持しましたが、後にPlan 38がこの不足を
解消しました。M1/V1は権限の検証を維持し、現在のO1は実装済み規則に従う選択と、移動した可能性のある
値の再利用拒否を検証します。全要約、使用例、英日台帳は現在の契約を記述します。

実装調査で誤ったAPI一覧記述を修正しました。requestの `.serialize()` は元から公開メソッドではなく、
内部処理のまま維持します。W1は既存送信操作のワイヤバイト列を検証します。新メソッド・opcode・
実行時境界は追加しません。

キャリア監査では「既存規則」の範囲も確定しました。タプルには 4 種類の HTTP の葉を含め、
入れ子タプルや集約要素の規則は変えません。固定長の所有レコード配列からの添字経由Move葉の
取り出しも追加しません。所有フィールドの直接置換は[メモリのガイド](../../../guide/ja/05-memory.md#所有フィールドの置換と配列の短縮)にある
可変placeと割り当てモードの一般規則に従い、O1は所有値全体の置換・再初期化を検証します。`array<http_response>` は既存バッチ所有値をヘルパー型として
記述するもので、配列リテラルの構築は追加しません。H1は各境界の成功・拒否を固定します。

## 再帰所有権と置換の閉包

client/request/responseの全葉は、既存MIR producerの固定点検証に参加します。
レコード・タプル・sum・Option・Resultにstr/string/callableの保護対象葉が混在していても同じです。
キャリア全体のMoveフォールバックだけでは各フィールドの証明になりません。
構築・return・値渡しcall・projection・借用引数の転送で、同じ選択パスの検証を要求します。
共有・可変借用起源は所有結果や所有call引数に変換できません。
バッチレスポンスのヘッダーも移動時は所有されていなければならず、添字は要素を借用します。

P1のパラメータ化ownerは、各HTTP型の直接・混合・入れ子キャリアについて、returnと消費callを
検証します。正しい所有起源と、偽造した共有・可変借用起源・異なる型の負例を対にします。
実装は `xml_owned_leaf_paths` と既存operand権限を使用し、別グラフやポインタ幅からの推論を
導入しません。native出力slotのHTTP葉は正確なclient-family契約だけが生成できます。
集約decoder内のHTTPフィールドも同じで、他のnative opcodeはslotの型記録だけから
所有権を得られません。`http_owner_slots_reject_foreign_native_producers` が直接・入れ子の
producer置換を拒否します。castからMove所有権を生成することはできず、戻り値の所有権判定は
意味上の所有権述語を使用します。String/XmlReaderの動的cleanup-bit ABIを、常に所有される
HTTPハンドルへ追加しません。間接callの対照例は既存scalar関数型引数の範囲を対象とし、
tuple・Option/Resultの関数型引数は引き続き拒否します。

M1は `draft.md` の既存借用置換規則とRequest 39のcleanup実装に従います。
`borrowed_whole_owner_replacement` が3所有型のimportされたジェネリック置換を、
全体・単位コンパイルとDev/Release実行で検証します。生きたレスポンスビュー・依存streamは
非互換な置換を引き続き拒否します。HTTP固有の置換禁止は追加しません。
