# std: RAM、ネットワーク、HTTP、プロセス、圧縮、暗号

> 🌐 [English](../18-std-services.md) · **日本語**

本章では RAM の観測、ネットワーク、HTTP、プロセス、圧縮、暗号を扱います。これまでと同じく、使う機能をインポートで明示し、OS やライブラリの失敗は `Result` で返します。リソースを所有するソケット、子プロセス、クライアント、レスポンス、ストリームは Move 値です。

## `std.os`: RAM を観測する

二つの非純粋な引数なし関数は、バイト数を通常の `Result<i64, Error>` で返します。

```align
import std.os

fn main() -> Result<(), Error> {
    total := os.physical_memory()?
    available := os.available_memory()?
    print(total)
    print(available)
    return Ok(())
}
```

Linux/WSL2 は現在のカーネル・仮想マシンの MemTotal と MemAvailable を返します。
macOS は hw.memsize と、Align が定めた
`(free_count + inactive_count) * host_page_size` の参考値を返します。
Align/Rust のヒープ領域を確保せず、ネイティブ資源を保持しません。
それぞれ独立した時点で観測します。RAM の予約や VRAM の測定は行わず、
コンテナやアドレス空間の上限は観測値より低い場合があります。
アプリケーションの上限と割り当ての確認を併用してください。
正確な [std.os の契約](../../impl/std-design/ja/os.md) も参照してください。

## `std.net`

`std.net` は DNS、TCP、UDP、Unix ドメインソケットを提供します。TCP 接続と Unix ストリームはファイルディスクリプタを所有します。`reader()` と `writer()` はその接続を借用し、第 [13](13-std-os.md) 章と同じ I/O 操作で読み書きします。

```align
import std.net

pub fn main() -> Result<(), Error> {
    ips := dns.resolve("example.com")?
    print(ips.len())
    return Ok(())
}
```

主な API は `tcp.connect`、`tcp.listen` / `accept`、`udp.bind` / `send_to` / `recv_from`、`dns.resolve` です。ネットワーク操作は非純粋なので `par_map` 内では呼べません。reader や writer などのビューを得る前に、所有ハンドルを変数へ束縛してください。借用したストリームを接続より長く保持することは、コンパイラが禁止します。

同じマシンのプロセス間で通信するときは、サーバーで `listener := unix.listen(path)?`、
クライアントで `client := unix.connect(path)?` を使います。サーバーは
`server := listener.accept()?` で接続を受け付けます。どちらの接続でも
`reader()` と `writer()` が使えます。ソケット名はリスナーを閉じても残ります。
自分が管理するディレクトリに作成し、最後の接続を受け付けた後に
`fs.remove(path)?` で削除します。[送受信の実行例](../../impl/std-design/ja/net.md)も参照してください。

## `std.http`

HTTP には `std.http` を使います。クライアントはキープアライブ用の接続プールを持ち、システムの証明書ストアで検証する `https://` に対応します。レスポンスは Move 値で、ヘッダーとボディはゼロコピーのビューとして参照できます。

```align
import std.cli
import std.http

pub fn main(args: array<str>) -> Result<(), Error> {
    c := cli.command("get")
    c.flag_str("url", "https://example.com/")
    p := c.parse(args)?

    cl := http.client()
    resp := cl.get(p.get_str("url"))?
    print(resp.status())
    print(resp.body().len())
    return Ok(())
}
```

`404 Not Found` も、正常に受信した HTTP レスポンスとして扱います。HTTP ステータスだけでは `Err` になりません。通信、TLS、不正なメッセージの受信に失敗した場合はエラーになります。

`cl.get_many(urls, degree)` は、入力順を保ちつつ、指定した上限内で複数のブロッキング I/O を並行して進めます。サーバー側には `http.serve`、`accept`、リクエストビュー、`http.response`、`respond` などの基本操作があります。SSE などでボディをストリーミングする場合は `respond_stream` が `http_stream` を返します。リクエストコンテキストは借用された spent 状態になり、内容のビューは引き続き参照できます。チャンクを `send` で送り、正常に完了するには `finish` を呼びます。最初の `send` より前なら、`reject(rb)` で通常のエラーレスポンスに切り替えることもできます。

### HTTP/2 を指定する

HTTP/2 を必須とする接続先には `req := http.request("GET", url)` と
`resp := cl.request_http2(req)?` を使います。[実行例](../../../examples/http2_client.align)
は `--url` を受け取り、最終ステータスと本文サイズを出力します。証明書を検証した HTTPS 接続で
ALPN の `h2` を必須とし、HTTP/1.1 への切り替えは行いません。

1 接続で複数の応答を読み進めるには、[多重化の例](../../../examples/http2_streams.align) の
`--url` と `--second` に同じ HTTPS オリジンの URL を指定します。2 件を登録してから
受信を始めます。`streams.next(out)?` はストリーム ID を返し、同じ 8 KiB のバッファを
上書きします。次の呼び出しまでに受信した分を処理します。空のバッファは最終応答の
ヘッダー到着を示し、`streams.ended()` が真ならその応答の完了を示します。
ID 0 は全件の完了です。この例では完了ごとに ID とステータスを表示し、最後に
受信バイト数をリクエスト順に表示します。
上限とエラーは [HTTP/2 の仕様](../../impl/std-design/ja/http.md#http2) を参照してください。

### リスナーを所有し、リクエストビューをキャプチャする

`http.serve` が返すリスナーは Move 型の `http_server` です。呼び出し元が所有したまま、
補助関数が借用して `accept` できます。`ctx.view()` は Copy 型の
`http_request_view` を返し、リクエストの読み取りやコールバックへのキャプチャに使えます。

```align
import std.http

fn receive(borrow server: http_server) -> Result<http_request_ctx, Error> = server.accept()
fn checkpoint(read: fn() -> Result<bool, Error>) -> Result<bool, Error> = read()

fn main() -> Result<(), Error> {
    server := http.serve("127.0.0.1", 8080)?
    ctx := receive(server)?
    request := ctx.view()
    print(request.path())
    print(checkpoint(fn { request.peer_eof() })?)
    return ctx.respond(http.response(200))
}
```

このプログラムはリクエストを一つ受け付け、パスと EOF の観測結果を表示し、
本文が空の 200 レスポンスを返します。コールバックがキャプチャするのはビューなので、
最後にビューを使った後で `ctx` から応答できます。ビューの生成では領域を確保せず、
リクエストのバイト列もコピーしません。`method`、`path`、`body`、`headers`、
`upgrade_ready`、`peer_eof` を使えますが、応答の送信や接続の所有はできません。

`peer_eof()` は、ブロックせず、受信データを消費せず、一度だけ状態を観測します。
`true` には送信側だけを閉じた相手も含まれ、その相手が応答を待っている場合もあります。
`false` も相手の生存を保証しません。観測結果によって処理を中止するかは、
アプリケーションが決めます。この例は観測エラーを `?` で伝播し、真偽値にかかわらず応答します。

リクエストビューはコンテキストより長く使えません。spawn したタスクにキャプチャした場合は、
応答の送信やレスポンス・アップグレードのストリーム開始前にタスクを join します。
ライフタイムと応答の詳しい規則は [HTTP の仕様](../../impl/std-design/ja/http.md)を参照してください。

### 本文全体を保持せずバイナリを受信する

実行できる [http_fetch の例](../../../examples/http_fetch.align) は、
`std.cli`、`std.http`、`std.io` を組み合わせています。
リポジトリのルートでビルドします。

```bash
./target/debug/alignc build examples/http_fetch.align
./http_fetch --url http://127.0.0.1:8082/v1/jobs/EPOCH/ID/artifacts/mux > scene.mp4
```

URL は利用するエンドポイントに置き換えてください。
[multimodal の参照例](27-multimodal-reference.md) では、ジョブ完了後にこの成果物
ルートを使えます。終了コード 0 は、本文の受信が完了し、標準出力への書き込みも
すべて成功したことを意味します。途中で失敗すると、不完全なファイルが残る場合が
あります。標準出力のリダイレクトは、ファイルを原子的に公開する処理ではありません。

この例は最終ステータス 200 のみを受け入れ、本文のバイトをそのまま書き出します。
ループ前に 64 KiB のバッファと非バッファリングの標準出力 writer を 1 個ずつ用意します。
`stream.read(out)` でバッファを上書きし、`output.write(out.bytes())` で
次の読み取りの前に借用したバイトビューを書き出します。
読み取り数 0 が本文の完了を表します。チャンクのフレーミングは
ストリームが取り除き、アプリケーションは UTF-8 変換も本文全体の蓄積もしません。
`buffer.try_new(65536)?` は、領域を確保できなければ最初の読み取り前に確保エラーを伝播します。

`--max-body-bytes` の既定値は 64 MiB で、復号済み本文の 1..1073741824 バイトを
指定できます。`--timeout-ns` の既定値は 30 秒で、正の値が必要です。
両方の制限を通信前に検証します。HTTP のタイムアウトは接続、送信、
各トランスポート受信に個別に適用され、DNS、標準出力への書き込み、
ダウンロード全体の所要時間は制限しません。進行中の通信は、1 回分の
タイムアウトより長くかかる場合があります。`--help` は別途実行してください。ヘルプの表示も標準出力の書き込みエラーを返します。
空の URL、不正な制限値、200 以外のステータスは `Error.Invalid`、
本文サイズ上限の超過は `Error.Code(-1)` になります。
通信、フレーミング、タイムアウト、出力のエラーは `?` で伝播します。

### 上限を設定したクライアントでSSEの進捗を読む

実行可能な [http_sse_watch例](../../../examples/http_sse_watch.align) は、既存のSSE受信機能を使い、届いたデータをその都度出力します。

```bash
./target/debug/alignc build examples/http_sse_watch.align
./http_sse_watch --url http://127.0.0.1:8081/v1/jobs/EPOCH/ID/events --max-events 32
```

[multimodalの参照例](27-multimodal-reference.md) のジョブのepoch/idとobserverのポート、または別のSSEエンドポイントを指定します。リクエストで `text/event-stream` を要求し、リクエストの受け入れ後はステータス200だけを許可します。応答のContent-Type検証やアプリケーションのスキーマ解析は行いません。配信された各イベントのdataにLFを一つ付けて出力します。複数行のdataはそのまま複数行になり、空のdataは空行になります。event名・ID・retry値は出力しません。出力はデータのテキストであり、JSONLやイベントレコードの形式ではありません。

`--max-events` の既定値は1024で、1..1048576を指定できます。指定件数に達したら観測成功として、相手が送信中でも直ちにストリームを閉じます。正常なストリームEOFでも成功します。コメントや制御フィールドだけのブロックは数えず、末尾の未完了ブロックは既存のSSEパーサーの規則で破棄します。自動再接続や再試行は行いません。

`--event-bytes` の既定値は65536で、1..1048576を指定できます。一つの明示的なバッファを全イベントで再利用します。この容量は、標準出力に出さないフィールドも含めたevent名・data・最新IDの合計を制限します。`buffer.try_new(event_bytes)?` は、領域を確保できなければ接続前に確保エラーを伝播します。イベントのビューは、次の `next(out)` が無効化する前に書き出し、全履歴を蓄積しません。

`--max-body-bytes` の既定値は67108864で、コメントや制御フィールドを含め、デコード済みの1..1073741824バイトを指定できます。`--timeout-ns` の既定値は30000000000で、正の値が必須です。無通信期間が長い生成側には長めの値を設定します。既存のタイムアウトは個々の接続・送信・トランスポート受信を制限し、DNS・標準出力への書き込み・観測全体の時間は制限しません。CLIの上限はネットワークI/O前に検証し、`--help` は別途使用法を表示し、その書き込みエラーも返します。出力容量・本文容量の超過はCode(-1)のままで、SSEのsource-work超過はInvalidです。同じ入力位置で本文容量も超過する場合は本文の上限エラーを優先します。通信・解析・タイムアウト・出力のエラーは伝播します。途中の失敗では標準出力に接頭部分が残ることがあります。

## `std.shm`

親子プロセスでメッセージを交換する
[shared_memory.align](../../../examples/shared_memory.align) をリポジトリのルートから実行します。

```bash
alignc build examples/shared_memory.align
./shared_memory demo-$$
```

親は 4 バイトの領域を作り、世代 0 に `ping` を書いて同じ実行ファイルを子として起動します。
子は同じ名前の領域を開き、`inspect` で 4 バイトの内容を直接確認します。その世代を
`edit` に渡し、母音だけを書き換えます。すでに別のプロセスが更新していれば編集関数を
呼ぶ前に失敗します。親は世代 2 の内容を `read_into` でコピーし、`pong` と表示します。

交換中にエラーが起きても親は `unlink` を呼びます。Drop は接続を解除するだけです。
コピー中や関数の実行中にプロセスが終了すると、処理中の状態が残ることがあります。その場合は
領域を開いて名前を削除し、作り直します。アプリ間で使う前に
[名前、サイズ、復旧方法](../../impl/std-design/ja/shm.md)を確認してください。

## `std.process`

```align
import std.process

pub fn main(args: array<str>) -> Result<(), Error> {
    if args.len() < 2 { return Err(Error.Invalid) }
    ch := process.spawn(args[1], args[1..])?
    result := ch.wait()?
    match result.termination {
        Exited(code) => {
            print("exited")
            print(code)
        }
        Signaled(signal) => {
            print("signaled")
            print(signal)
        }
    }
    return Ok(())
}
```

引数のスライスには `argv[0]` も含めます。`wait()` は Copy レコードの `process.wait_result` を返します。`termination` の `Exited(code)` は通常の終了、`Signaled(signal)` はシグナルによる終了です。子プロセスの非ゼロ終了は結果のデータであり、I/O エラーではありません。この例は終了の種類と値を表示して `Ok(())` を返し、子プロセスの終了コードを自身の終了コードには使いません。`max_rss_bytes: Option<i64>` は、取得できた場合の子プロセスの最大常駐メモリをバイト数で表します。

終了前のバイナリ出力を読む例は [`examples/process_output.align`](../../../examples/process_output.align) です。`alignc build examples/process_output.align` でビルドし、`./process_output /usr/bin/printf 'align\n'` を実行するか、別の実行ファイルと引数を渡します。`command.start()` は標準入力に `/dev/null` を使い、標準出力と標準エラーを別々のパイプで捕捉します。この例は明示的に初期化した 64KiB の書き換え可能な配列を再利用し、受信した範囲だけを対応する出力へ書き込みます。テキストへの変換は行いません。`Some(n)` は受信したバイト数、`Some(0)` は EOF、`None` は待機中または割り込みがあった状態です。両方の EOF を確認してから最後の `wait()` を呼びます。非ゼロ終了とシグナル終了は、子プロセスの終了状態をそのまま返す代わりに `Error.Invalid` にします。

各 `poll` の待機は最大 1 秒ですが、コマンド全体の期限ではありません。出力への書き込み、最後の wait、子プロセスの Drop はブロックすることがあります。読み書きのエラーが起きると、書き込み済みの出力が残ることがあります。この例は標準入力の転送や出力量の制限を行いません。

`child` は Move ハンドルです。`wait` せずに drop しても、後始末で直接の子プロセスを回収するため、ゾンビプロセスが残りません。Drop は待機でブロックすることがあり、子孫プロセスの終了は保証しません。

`process.exec` は現在のプロセスイメージを置き換え、成功時には後始末を行いません。`process.exit` は現在のクリーンアップ処理を実行してから終了します。`process.abort` は `_exit` に相当し、後始末をせず即座に終了します。

## `std.compress` と `std.crypto`

圧縮関数はシステムの圧縮エンジンを使い、所有権のある出力バッファを返します。

```align
import std.compress

pub fn main() -> Result<(), Error> {
    zipped := compress.gzip_compress("align", 6)?
    plain := compress.gzip_decompress(zipped.bytes(), 1024)?
    print(plain.len())    // 5
    return Ok(())
}
```

`gzip_*`、`zstd_*`、`zlib_*`、`deflate_raw_*` は入力を借用し、独立した所有バッファを
返します。ファイルやプロトコルが要求する形式を選びます。zlib にはヘッダーとチェックサムが
ありますが、raw DEFLATE にはありません。デコーダは入力全体を検証し、末尾の余分なバイトを
拒否します。gzip と zstd は連結されたメンバーやフレームを受け付けますが、zlib と
raw DEFLATE は1つのストリームだけを受け付けます。

どのデコーダも、上の 1024 バイトの例のように、末尾の引数で出力バイト数の上限を指定できます。
省略時は 1 GiB です。上限はゼロ以上 1 GiB 以下でなければならず、範囲外ならデコード前に
abort します。不正な入力や出力の上限超過では、部分バッファを返さずエラーになります。
ちょうど上限と同じ出力は成功します。制限されるのは展開後のデータ領域であり、ネイティブ
エンジンの作業領域、アロケータの追加領域、プロセス全体のメモリ量は含みません。
形式とエラーの詳細は[圧縮の契約](../../impl/std-design/ja/compress.md)を参照してください。

`compress.crc32(data)` は gzip・PNG・ZIP のファイルが持つチェックサムを `u32` で返します。分割されたデータでは、
それまでの値を渡して `compress.crc32(second, compress.crc32(first))` と書きます。偶発的な破損の検出用です。
意図的な改変の検出には `std.crypto` を使ってください。

`std.crypto` は OS の乱数、SHA-256/512、HMAC-SHA256、HKDF-SHA256、Argon2id、AES-256-GCM、ChaCha20-Poly1305、定数時間の比較を提供します。暗号処理には OpenSSL を使います。

Argon2id には OpenSSL 3.2 で追加されたプロバイダが必要で、古い環境では出力を生成せず `Error.Code` を返します。AEAD の復号では、認証に失敗すると平文を一切返しません。`constant_time_equal` は同じ長さの入力に対し、内容によらず一定時間で比較します。長さ自体は公開情報として扱います。`crypto.blake3(data)` は公式 BLAKE3 C ライブラリを使い、呼び出し側が所有する32バイトのダイジェストを返します。

### ファイルを少しずつハッシュする

大きな成果物は、ファイル全体を保持せず、同じバイトバッファを再利用して
`crypto.sha256_stream()` に渡せます。次のプログラムは `artifact.bin` をハッシュします。

```align
import std.crypto
import std.encoding
import std.fs

fn sha256_reader(input: reader) -> Result<string, Error> {
    digest := crypto.sha256_stream()
    mut chunk := buffer.try_new(65536)?
    loop {
        n := input.read(chunk)?
        if n == 0 { break }
        digest.update(chunk.bytes())
    }
    result := digest.finish()
    return Ok(encoding.hex_encode(result[..]))
}

pub fn main() -> Result<(), Error> {
    input := fs.open("artifact.bin")?
    print(sha256_reader(input)?)
    return Ok(())
}
```

読み取りのたびに、バッファの初期化済みバイト列を置き換えます。Update がその
バイト列を借用するのは呼び出し中だけなので、次の読み取りで同じ領域を使えます。
入力はバイナリで、NUL や UTF-8 でないバイトを変換する必要はありません。
`finish()` はダイジェストを消費し、所有権のある32バイトの結果を返します。
`buffer.try_new` は、領域を確保できなければ読み取り前に確保エラーを返します。
容量不足を EOF と取り違えてダイジェストを出力することはありません。
16進エンコードも所有権のある文字列を作ります。`?` はバッファ確保・ファイルオープン・
読み取りのエラーを伝播し、通常の Drop が reader と未完了のダイジェストを
解放します。ハッシュの対象は実際に読み取ったバイト列であり、ファイルシステムの
安定したスナップショットを保証しません。所有権とプロバイダ失敗時の規則は
[増分 SHA-256 の契約](../../impl/std-design/ja/crypto.md#増分-sha-256)を参照してください。

実行できる [file_sha256 の例](../../../examples/file_sha256.align) は、CLI での
入力選択、バイト数の上限、stdout への書き込みエラーの確認を加えています。

```bash
./target/debug/alignc build examples/file_sha256.align
./file_sha256 --file scene.mp4 --max-input-bytes 4294967296
./file_sha256 < scene.mp4
```

`--file` を省略するか空にすると stdin を読み取ります。`--max-input-bytes` の
既定値は 1 GiB で、0..2305843009213693951 を指定できます。0 は空の入力だけを
許可します。引数と上限の検証は、ファイルを開く前、stdin を読み取る前に行います。
使い方は `--help` で確認でき、ヘルプの書き込みエラーも返します。同じ 64 KiB の領域を再利用し、EOF に到達してから
小文字の64文字のダイジェストと改行を出力します。上限を超えた場合は、ダイジェストを
更新する前に `Error.Code(-1)` を返します。ただし、読み取りでは既に上限を超える
1チャンクを消費している場合があります。入力エラーではダイジェストを出力しません。
stdout のエラーも伝播し、ダイジェストの一部が出力される場合があります。バイト数の
上限は、入力待ち時間の上限ではありません。暗号プロバイダやメモリ確保の失敗は、
上記の既存仕様どおりハードエラーになります。

## `std.log`

ロガーには、出力先の writer と出力する最低レベルを渡します。次のプログラムは標準エラーに `[INFO] ready` を書き、Debug の行は出力しません。

```align
import std.io
import std.log

fn main() -> Result<(), Error> {
    logger := log.new(io.stderr.buffered(), log.level.Info)
    logger.line(log.level.Info, "ready")
    logger.line(log.level.Debug, "details")
    return logger.flush()
}
```

`log.new` は writer を消費するので、以後はロガーを使います。レベルは `Debug`、`Info`、`Warn`、`Error`、`Off` です。`line` はテキストまたは builder を受け取り、Unit を返します。出力が失敗すると最初のエラーを内部に記録して、以後の書き込みを止めます。`flush()` はそのエラーを `Result` で返します。ログの欠落をプログラムの結果に反映したい場合は、明示的に呼んでください。

無効なレベルでも引数は評価されます。重いメッセージの組み立てを省くには、`if logger.enabled(log.level.Debug) { ... }` で囲みます。メッセージ内の改行はエスケープされ、1レコードが1行になります。タイムスタンプ、構造化フィールド、グローバルなロガーは追加しません。本文の組み立てには通常のテンプレートや builder を使います。詳しい出力形式と所有権は[ログ機能の設計](../../impl/std-design/ja/log.md)にあります。

## 大量のデータを処理するための基本機能

ストリーミングや大きなプログラムには、次の機能も使えます。

- **オフセット指定のファイル操作**： `fs.create_rw` や `fs.open_rw` によってランダムアクセス可能なファイルを開き、指定した位置から読み書きする `pread`、`pwrite`、およびファイルサイズを取得する `len` メソッド。
- **動的配列の構築**： データを読み込みながら最終的な要素数が決まっていくような処理のために、`push` や `append` で要素を追加し、`len()` で途中の要素数を調べ、最後に `build()` で所有権を消費して配列を完成させる `array_builder<T>`。
- **ストリーミング処理向けの最適化**： バッファリングされた `read_line`（行単位の読み込み）、アリーナのメモリを部分的に再利用するための `checkpoint` と `reset` 機構、そして前述した HTTP レスポンスのストリーミング機能。

既に追加した独立した Copy 値は `b[i]` で読み出せます。値は成長や `build()` の後も使えます。
添字は初期化済みの長さの範囲内に限られ、予約容量はデータに含みません。string、view、
所有権を持つ要素は build 前にはこの方法で読めません。添字の評価中は builder を変更しません。

```align
fn main() {
  mut spans: array_builder<i64> := array_builder(1)
  spans.push(7)
  first := spans[0]
  spans.push(9)
  values := spans.build()
  print(first)
  print(values[1])
}
```

処理に必要な層を選んでください。バイト列の読み書きは `reader` / `writer`、ソケットは `std.net`、HTTP は `std.http` を使います。ルーティング、ミドルウェア、アプリケーションプロトコル、フレームワークは `pkg` が担当します。Align が提供する `pkg.web`、`pkg.frame`、`pkg.auth` は、第 [23](23-packages.md) 章で紹介します。
