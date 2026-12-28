//! Synchronous HTTP/2 client. nghttp2 owns HPACK, framing, stream state and
//! flow control. This adapter owns policy, byte budgets and response delivery.

use super::*;
use libnghttp2_sys as ng;
use std::{borrow::Cow, cell::RefCell, collections::VecDeque, ops::Range, ptr};

const MAX_STREAMS: usize = 32;

const MAX_STRING: usize = 65_536;
const WIRE_ALLOWANCE: usize = 8 * 1024 * 1024;
const CHUNK: usize = 16 * 1024;

#[derive(Default)]
struct Fields {
    bytes: usize,
    ordinary: usize,
}

impl Fields {
    fn charge(&mut self, name: &[u8], value: &[u8]) -> Result<(), i32> {
        if name.len() > MAX_STRING || value.len() > MAX_STRING {
            return Err(AL_INVALID);
        }
        // Both lengths are capped above. Reject excess before retaining this field.
        self.bytes = self
            .bytes
            .checked_add(name.len() + value.len() + 32)
            .ok_or(AL_INVALID)?;
        self.ordinary += usize::from(!name.starts_with(b":"));
        if self.bytes > HTTP_MAX_HEADER_BLOCK || self.ordinary > HTTP_MAX_HEADERS {
            return Err(AL_INVALID);
        }
        Ok(())
    }
}

fn valid_value(value: &[u8]) -> bool {
    !matches!(value.first(), Some(b' ' | b'\t'))
        && !matches!(value.last(), Some(b' ' | b'\t'))
        && http_upgrade_header_value_valid(value)
        && std::str::from_utf8(value).is_ok()
}

fn forbidden(name: &[u8]) -> bool {
    matches!(
        name,
        b"connection"
            | b"keep-alive"
            | b"proxy-connection"
            | b"transfer-encoding"
            | b"upgrade"
            | b"http2-settings"
            | b"te"
    )
}

type Header<'a> = (Cow<'a, str>, Cow<'a, str>);

fn request_fields(req: HttpRequestView<'_>) -> Result<(Vec<Header<'_>>, http_tls::Origin), i32> {
    let (scheme, authority, path) = http_split_url(req.url).ok_or(AL_INVALID)?;
    if scheme != HttpScheme::Https {
        return Err(AL_INVALID);
    }
    let origin = http_tls::Origin::parse(authority, scheme)?;
    if !http_is_token(req.method.as_bytes())
        || req.method == "CONNECT"
        || (req.method == "TRACE" && req.body_present)
        || !path
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && b != b'#')
        || req.headers.len() + usize::from(req.body_present) > HTTP_MAX_HEADERS
    {
        return Err(AL_INVALID);
    }
    let path = if req.method == "OPTIONS" && req.url.len() == "https://".len() + authority.len() {
        "*"
    } else {
        path
    };
    let mut headers = Vec::with_capacity(req.headers.len() + 5);
    let mut budget = Fields::default();
    for (name, value) in [
        (":method", req.method),
        (":scheme", "https"),
        (":authority", authority),
        (":path", path),
    ] {
        budget.charge(name.as_bytes(), value.as_bytes())?;
        headers.push((Cow::Borrowed(name), Cow::Borrowed(value)));
    }
    for (name, value) in req.headers {
        budget.charge(name.as_bytes(), value.as_bytes())?;
        if !http_is_token(name.as_bytes()) || !valid_value(value.as_bytes()) {
            return Err(AL_INVALID);
        }
        let key = name.to_ascii_lowercase();
        if forbidden(key.as_bytes())
            || matches!(key.as_str(), "content-length" | "host" | "trailer")
        {
            return Err(AL_INVALID);
        }
        headers.push((Cow::Owned(key), Cow::Borrowed(value.as_str())));
    }
    if req.body_present {
        let length = req.body.len().to_string();
        budget.charge(b"content-length", length.as_bytes())?;
        headers.push((Cow::Borrowed("content-length"), Cow::Owned(length)));
    }
    Ok((headers, origin))
}

struct Exchange {
    upload: Vec<u8>,
    sent: usize,
    received: usize,
    wire: usize,
    head: bool,
    limit: Option<usize>,
    fields: Fields,
    status: Option<i64>,
    final_head: bool,
    declared: Option<usize>,
    buf: Vec<u8>,
    headers: HttpHeaderSpans,
    body: Option<HttpResponseAccumulator>,
    done: bool,
}

impl Exchange {
    fn new(req: HttpRequestView<'_>, limit: Option<usize>) -> Self {
        Self {
            upload: Vec::new(),
            sent: 0,
            received: 0,
            wire: limit.unwrap_or(HTTP_MAX_BODY) + WIRE_ALLOWANCE,
            head: req.method == "HEAD",
            limit,
            fields: Fields::default(),
            status: None,
            final_head: false,
            declared: None,
            buf: Vec::new(),
            headers: HttpHeaderSpans::new(),
            body: None,
            done: false,
        }
    }

    fn limit_error(&self) -> i32 {
        if self.limit.is_some() {
            AL_HTTP_BODY_LIMIT
        } else {
            AL_INVALID
        }
    }

    fn bodyless(&self) -> bool {
        self.head || matches!(self.status, Some(204 | 304))
    }

    fn header(&mut self, name: &[u8], value: &[u8]) -> Result<(), i32> {
        self.fields.charge(name, value)?;
        if !valid_value(value) {
            return Err(AL_INVALID);
        }
        if name == b":status" && self.status.is_none() {
            if value.len() != 3 || !value.iter().all(u8::is_ascii_digit) {
                return Err(AL_INVALID);
            }
            let status = value
                .iter()
                .fold(0i64, |n, b| n * 10 + i64::from(*b - b'0'));
            if !(100..=599).contains(&status) || status == 101 {
                return Err(AL_INVALID);
            }
            self.status = Some(status);
            return Ok(());
        }
        if !http_is_token(name) || forbidden(name) {
            return Err(AL_INVALID);
        }
        let status = self.status.ok_or(AL_INVALID)?;
        if self.final_head {
            return if matches!(name, b"content-length" | b"host" | b"trailer") {
                Err(AL_INVALID)
            } else {
                Ok(())
            };
        }
        if name == b"content-length" {
            if status < 200
                || status == 204
                || self.declared.is_some()
                || value.is_empty()
                || !value.iter().all(u8::is_ascii_digit)
            {
                return Err(AL_INVALID);
            }
            let declared = std::str::from_utf8(value)
                .ok()
                .and_then(|text| text.parse::<i64>().ok())
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(AL_INVALID)?;
            self.declared = Some(declared);
        }
        if status >= 200 {
            let name_start = self.buf.len();
            self.buf.extend_from_slice(name);
            let value_start = self.buf.len();
            self.buf.extend_from_slice(value);
            self.headers.push(HttpHeaderSpan {
                name_start,
                name_len: name.len(),
                value_start,
                value_len: value.len(),
            });
        }
        Ok(())
    }

    fn data(&mut self, bytes: &[u8], streaming: bool) -> Result<(), i32> {
        if !self.final_head || self.bodyless() {
            return Err(AL_INVALID);
        }
        let needed = self.received.checked_add(bytes.len()).ok_or(AL_INVALID)?;
        if self.declared.is_some_and(|declared| needed > declared) {
            return Err(AL_INVALID);
        }
        if needed > self.limit.unwrap_or(HTTP_MAX_BODY) {
            return Err(self.limit_error());
        }
        self.received = needed;
        if streaming {
            return Ok(());
        }
        let body = self.body.get_or_insert_with(|| {
            self.limit.map_or_else(
                HttpResponseAccumulator::new,
                HttpResponseAccumulator::new_fixed,
            )
        });
        body.extend_from_slice(bytes).map_err(|_| AL_INVALID)
    }

    fn frame(&mut self, kind: u32, end: bool) -> Result<(), i32> {
        if !self.final_head {
            let status = self.status.ok_or(AL_INVALID)?;
            if kind != ng::NGHTTP2_HEADERS {
                return Err(AL_INVALID);
            }
            if status < 200 {
                self.status = None;
                return if end { Err(AL_INVALID) } else { Ok(()) };
            }
            if !self.bodyless()
                && self
                    .declared
                    .is_some_and(|n| n > self.limit.unwrap_or(HTTP_MAX_BODY))
            {
                return Err(self.limit_error());
            }
            self.final_head = true;
        } else if kind == ng::NGHTTP2_HEADERS && !end {
            return Err(AL_INVALID);
        }
        if end {
            if !self.bodyless() && self.declared.is_some_and(|n| n != self.received) {
                return Err(AL_INVALID);
            }
            self.done = true;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<HttpResponse, i32> {
        if !self.done {
            return Err(AL_INVALID);
        }
        let body_len = self.body.as_ref().map_or(0, HttpResponseAccumulator::len);
        Ok(HttpResponse {
            status: self.status.ok_or(AL_INVALID)?,
            headers: std::mem::replace(&mut self.headers, HttpHeaderSpans::new()),
            buf: std::mem::take(&mut self.buf),
            body_start: 0,
            body_len,
            bounded_body: self.body.take().map(HttpResponseAccumulator::into_vec),
        })
    }
}

enum Event {
    Head(i32),
    Data(i32, Range<usize>),
    End(i32),
}

// The one-response path has no extra stream vector or event allocation.
struct Batch {
    first: Exchange,
    extra: Vec<Exchange>,
    streaming: bool,
    pending_heads: usize,
    events: VecDeque<Event>,
    input: Range<usize>,
    error: Option<i32>,
}

impl Batch {
    fn last_id(&self) -> Result<i32, i32> {
        // At most MAX_STREAMS-1 additional requests.
        Ok(1 + 2 * i32::try_from(self.extra.len()).map_err(|_| AL_INVALID)?)
    }

    fn stream(&mut self, id: i32) -> Result<&mut Exchange, i32> {
        if id == 1 {
            return Ok(&mut self.first);
        }
        if id < 3 || id % 2 == 0 {
            return Err(AL_INVALID);
        }
        self.extra
            .get_mut(usize::try_from((id - 3) / 2).map_err(|_| AL_INVALID)?)
            .ok_or(AL_INVALID)
    }

    fn complete(&self) -> bool {
        self.first.done && self.extra.iter().all(|s| s.done)
    }

    fn frame(&mut self, id: i32, kind: u32, end: bool) -> Result<(), i32> {
        let stream = self.stream(id)?;
        if stream.done {
            return Ok(());
        }
        let headers = stream.final_head;
        stream.frame(kind, end)?;
        let head = !headers && stream.final_head;
        if self.streaming {
            if head {
                self.events.push_back(Event::Head(id));
            }
            if end {
                self.events.push_back(Event::End(id));
            }
        }
        Ok(())
    }

    fn data(&mut self, id: i32, bytes: &[u8]) -> Result<(), i32> {
        let streaming = self.streaming;
        let stream = self.stream(id)?;
        if stream.done {
            return Ok(());
        }
        stream.data(bytes, streaming)?;
        if streaming {
            // mem_recv2 points DATA into this synchronous input. Record only
            // checked offsets. No FFI pointer or Rust slice survives this call.
            let addr = bytes.as_ptr().addr();
            let start = addr.checked_sub(self.input.start).ok_or(AL_INVALID)?;
            let end = start.checked_add(bytes.len()).ok_or(AL_INVALID)?;
            if end > self.input.len() {
                return Err(AL_INVALID);
            }
            self.events.push_back(Event::Data(id, start..end));
        }
        Ok(())
    }
}

// The callback pointer is installed only around synchronous send and receive.
// No borrow of the batch is held during either call.
unsafe fn event(user: *mut c_void, apply: impl FnOnce(&mut Batch) -> Result<(), i32>) -> i32 {
    let Some(cell) = (unsafe { user.cast::<RefCell<Batch>>().as_ref() }) else {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE;
    };
    let Ok(mut state) = cell.try_borrow_mut() else {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE;
    };
    if let Err(status) = apply(&mut state) {
        state.error = Some(status);
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE;
    }
    0
}

// nghttp2 intentionally skips begin-frame callbacks for unknown extensions
// and ignored payloads. Account for those bytes too, without parsing any
// payload or taking over protocol validation. A frame belongs to its ID
// until the entire batch completes, even after that response's END_STREAM.
#[derive(Default)]
struct WireCursor {
    header: [u8; 9],
    used: usize,
    skip: usize,
}

impl WireCursor {
    fn admit(&mut self, bytes: &[u8], batch: &mut Batch) -> usize {
        if batch.extra.is_empty() {
            // The connection allowance already covers the only stream.
            return bytes.len();
        }
        let mut offset = 0;
        while offset < bytes.len() {
            if self.skip != 0 {
                let skip = self.skip.min(bytes.len() - offset);
                self.skip -= skip;
                offset += skip;
                continue;
            }
            let n = (self.header.len() - self.used).min(bytes.len() - offset);
            self.header[self.used..self.used + n].copy_from_slice(&bytes[offset..offset + n]);
            self.used += n;
            offset += n;
            if self.used != self.header.len() {
                break;
            }
            self.used = 0;
            let [a, b, c, _, _, high, x, y, z] = self.header;
            self.skip = (usize::from(a) << 16) | (usize::from(b) << 8) | usize::from(c);
            let id = i32::from_be_bytes([high & 0x7f, x, y, z]);
            if let Ok(stream) = batch.stream(id) {
                // A 24-bit payload length plus nine fits all supported targets.
                let Some(left) = stream.wire.checked_sub(self.skip + self.header.len()) else {
                    // Stop before submitting the offending header's last byte.
                    // Earlier completion or failure must keep its precedence.
                    return offset - 1;
                };
                stream.wire = left;
            }
        }
        offset
    }
}

unsafe extern "C" fn header(
    _: *mut ng::nghttp2_session,
    frame: *const ng::nghttp2_frame,
    name: *const u8,
    n: usize,
    value: *const u8,
    len: usize,
    _: u8,
    user: *mut c_void,
) -> i32 {
    unsafe {
        event(user, |state| {
            if n == 0 || name.is_null() || (len != 0 && value.is_null()) {
                return Err(AL_INVALID);
            }
            let name = std::slice::from_raw_parts(name, n);
            let value = if len == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(value, len)
            };
            let id = frame.as_ref().ok_or(AL_INVALID)?.hd.stream_id;
            state.stream(id)?.header(name, value)
        })
    }
}

unsafe extern "C" fn invalid_header(
    _: *mut ng::nghttp2_session,
    _: *const ng::nghttp2_frame,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
    _: u8,
    _: *mut c_void,
) -> i32 {
    ng::NGHTTP2_ERR_CALLBACK_FAILURE
}

unsafe extern "C" fn invalid_frame(
    _: *mut ng::nghttp2_session,
    _: *const ng::nghttp2_frame,
    _: i32,
    _: *mut c_void,
) -> i32 {
    ng::NGHTTP2_ERR_CALLBACK_FAILURE
}

// The only local reset is a NO_ERROR cancellation of an unfinished
// upload after the peer's complete response. Engine-generated termination
// before completion must be observed even behind a blocked write.
unsafe extern "C" fn before_send(
    _: *mut ng::nghttp2_session,
    frame: *const ng::nghttp2_frame,
    user: *mut c_void,
) -> i32 {
    let Some(frame) = (unsafe { frame.as_ref() }) else {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE;
    };
    let hd = unsafe { frame.hd };
    match u32::from(hd.type_) {
        ng::NGHTTP2_GOAWAY => ng::NGHTTP2_ERR_CALLBACK_FAILURE,
        ng::NGHTTP2_RST_STREAM => unsafe {
            event(user, |batch| {
                if frame.rst_stream.error_code == ng::NGHTTP2_NO_ERROR
                    && batch.stream(hd.stream_id)?.done
                {
                    Ok(())
                } else {
                    Err(AL_INVALID)
                }
            })
        },
        ng::NGHTTP2_HEADERS => unsafe {
            event(user, |batch| {
                batch.pending_heads = batch.pending_heads.checked_sub(1).ok_or(AL_INVALID)?;
                Ok(())
            })
        },
        _ => 0,
    }
}

unsafe extern "C" fn stream_closed(
    _: *mut ng::nghttp2_session,
    id: i32,
    _: u32,
    user: *mut c_void,
) -> i32 {
    unsafe {
        event(user, |batch| {
            if batch.stream(id)?.done {
                Ok(())
            } else {
                Err(AL_INVALID)
            }
        })
    }
}

unsafe extern "C" fn frame(
    session: *mut ng::nghttp2_session,
    frame: *const ng::nghttp2_frame,
    user: *mut c_void,
) -> i32 {
    let Some(frame) = (unsafe { frame.as_ref() }) else {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE;
    };
    let hd = unsafe { frame.hd };
    let id = hd.stream_id;
    let kind = u32::from(hd.type_);
    unsafe {
        event(user, |batch| match kind {
            ng::NGHTTP2_HEADERS | ng::NGHTTP2_DATA => {
                let end = u32::from(hd.flags) & ng::NGHTTP2_FLAG_END_STREAM != 0;
                batch.frame(id, kind, end)?;
                if end && !batch.stream(id)?.upload.is_empty() {
                    // Never retain an interrupted upload while the caller drains
                    // queued events, including for the last response.
                    batch.stream(id)?.upload = Vec::new();
                    if !batch.complete() {
                        // Release a peer concurrency slot for remaining streams.
                        let rc =
                            ng::nghttp2_submit_rst_stream(session, 0, id, ng::NGHTTP2_NO_ERROR);
                        if rc != 0 {
                            return Err(engine_error(rc as isize));
                        }
                    }
                }
                Ok(())
            }
            ng::NGHTTP2_RST_STREAM if batch.stream(id)?.done => Ok(()),
            ng::NGHTTP2_RST_STREAM | ng::NGHTTP2_PUSH_PROMISE => Err(AL_INVALID),
            ng::NGHTTP2_GOAWAY
                if frame.goaway.error_code != ng::NGHTTP2_NO_ERROR
                    || frame.goaway.last_stream_id < batch.last_id()? =>
            {
                Err(AL_INVALID)
            }
            _ => Ok(()),
        })
    }
}

unsafe extern "C" fn data(
    _: *mut ng::nghttp2_session,
    _: u8,
    stream: i32,
    bytes: *const u8,
    n: usize,
    user: *mut c_void,
) -> i32 {
    if n != 0 && bytes.is_null() {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE;
    }
    if n == 0 {
        return 0;
    }
    unsafe {
        event(user, |state| {
            state.data(stream, std::slice::from_raw_parts(bytes, n))
        })
    }
}

unsafe extern "C" fn upload(
    _: *mut ng::nghttp2_session,
    id: i32,
    out: *mut u8,
    n: usize,
    flags: *mut u32,
    _: *mut ng::nghttp2_data_source,
    user: *mut c_void,
) -> isize {
    if flags.is_null() || (n != 0 && out.is_null()) {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE as isize;
    }
    let mut count = 0;
    let rc = unsafe {
        event(user, |batch| {
            let state = batch.stream(id)?;
            let unsent = state.upload.get(state.sent..).ok_or(AL_INVALID)?;
            count = unsent.len().min(n).min(CHUNK);
            if count != 0 {
                ptr::copy_nonoverlapping(unsent.as_ptr(), out, count);
            }
            state.sent += count;
            if state.sent == state.upload.len() {
                *flags |= ng::NGHTTP2_DATA_FLAG_EOF;
                state.upload = Vec::new();
            }
            Ok(())
        })
    };
    if rc != 0 {
        return ng::NGHTTP2_ERR_CALLBACK_FAILURE as isize;
    }
    count as isize
}

struct Session {
    raw: *mut ng::nghttp2_session,
    state: RefCell<Batch>,
    cursor: WireCursor,
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { ng::nghttp2_session_del(self.raw) };
    }
}

fn engine_error(rc: isize) -> i32 {
    if rc == ng::NGHTTP2_ERR_NOMEM as isize {
        AL_CODE
    } else {
        AL_INVALID
    }
}

impl Session {
    fn new(first: Exchange, streaming: bool) -> Result<Self, i32> {
        let state = RefCell::new(Batch {
            first,
            extra: Vec::new(),
            streaming,
            pending_heads: 0,
            events: VecDeque::new(),
            input: 0..0,
            error: None,
        });
        let mut raw = ptr::null_mut();
        let mut callbacks = ptr::null_mut();
        let mut options = ptr::null_mut();
        // The session copies its callbacks and options. Callback state is
        // lent only inside send and receive and cleared before returning.
        unsafe {
            if ng::nghttp2_session_callbacks_new(&mut callbacks) != 0 {
                return Err(AL_CODE);
            }
            if ng::nghttp2_option_new(&mut options) != 0 {
                ng::nghttp2_session_callbacks_del(callbacks);
                return Err(AL_CODE);
            }
            ng::nghttp2_session_callbacks_set_on_header_callback(callbacks, Some(header));
            ng::nghttp2_session_callbacks_set_on_invalid_header_callback(
                callbacks,
                Some(invalid_header),
            );
            ng::nghttp2_session_callbacks_set_on_invalid_frame_recv_callback(
                callbacks,
                Some(invalid_frame),
            );
            ng::nghttp2_session_callbacks_set_on_frame_not_send_callback(
                callbacks,
                Some(invalid_frame),
            );
            ng::nghttp2_session_callbacks_set_before_frame_send_callback(
                callbacks,
                Some(before_send),
            );
            ng::nghttp2_session_callbacks_set_on_stream_close_callback(
                callbacks,
                Some(stream_closed),
            );
            ng::nghttp2_session_callbacks_set_on_frame_recv_callback(callbacks, Some(frame));
            ng::nghttp2_session_callbacks_set_on_data_chunk_recv_callback(callbacks, Some(data));
            ng::nghttp2_option_set_max_send_header_block_length(options, HTTP_MAX_HEADER_BLOCK);
            ng::nghttp2_option_set_max_continuations(options, 16);
            let rc = ng::nghttp2_session_client_new2(&mut raw, callbacks, ptr::null_mut(), options);
            ng::nghttp2_option_del(options);
            ng::nghttp2_session_callbacks_del(callbacks);
            if rc != 0 {
                return Err(AL_CODE);
            }
        }
        Ok(Self {
            raw,
            state,
            cursor: WireCursor::default(),
        })
    }

    fn submit(&mut self, headers: &[Header<'_>], upload_body: bool) -> Result<i32, i32> {
        // nghttp2 copies every name and value (no NO_COPY flag).
        let sensitive = u8::try_from(ng::NGHTTP2_NV_FLAG_NO_INDEX).map_err(|_| AL_CODE)?;
        let fields: Vec<_> = headers
            .iter()
            .map(|(name, value)| ng::nghttp2_nv {
                name: name.as_ptr().cast_mut(),
                namelen: name.len(),
                value: value.as_ptr().cast_mut(),
                valuelen: value.len(),
                flags: sensitive,
            })
            .collect();
        let settings = ng::nghttp2_settings_entry {
            settings_id: i32::try_from(ng::NGHTTP2_SETTINGS_ENABLE_PUSH).map_err(|_| AL_CODE)?,
            value: 0,
        };
        let provider = ng::nghttp2_data_provider2 {
            source: ng::nghttp2_data_source {
                ptr: ptr::null_mut(),
            },
            read_callback: Some(upload),
        };
        let body = if !upload_body { ptr::null() } else { &provider };
        unsafe {
            let expected = self.state.get_mut().last_id()?;
            if expected == 1 && ng::nghttp2_submit_settings(self.raw, 0, &settings, 1) != 0 {
                return Err(AL_CODE);
            }
            let id = ng::nghttp2_submit_request2(
                self.raw,
                ptr::null(),
                fields.as_ptr(),
                fields.len(),
                body,
                ptr::null_mut(),
            );
            if id != expected {
                return Err(engine_error(id as isize));
            }
            self.state.get_mut().pending_heads += 1;
            Ok(id)
        }
    }

    fn receive(
        &mut self,
        bytes: &[u8],
        remaining: &mut usize,
        mut emit: impl FnMut(&[u8]) -> Result<(), i32>,
    ) -> Result<bool, i32> {
        // TLS records can span both the terminal frame and later stream events.
        // Only bytes admitted through the wire limit may contribute to completion.
        let bytes = &bytes[..bytes.len().min(*remaining)];
        *remaining -= bytes.len();
        let accepted = self.cursor.admit(bytes, self.state.get_mut());
        let over_limit = accepted != bytes.len();
        if accepted == 0 {
            return Err(AL_INVALID);
        }
        let bytes = &bytes[..accepted];
        // The library can report a trailing reset in this same input slice. Once the
        // application callback saw a complete response, stop processing this connection.
        let base = bytes.as_ptr().addr();
        self.state.get_mut().input = base..base.checked_add(bytes.len()).ok_or(AL_INVALID)?;
        let rc = unsafe {
            ng::nghttp2_session_set_user_data(
                self.raw,
                ptr::from_ref(&self.state).cast_mut().cast(),
            );
            let rc = ng::nghttp2_session_mem_recv2(self.raw, bytes.as_ptr(), bytes.len());
            ng::nghttp2_session_set_user_data(self.raw, ptr::null_mut());
            rc
        };
        let state = self.state.borrow();
        if state.complete() {
            return Ok(true);
        }
        if usize::try_from(rc) != Ok(bytes.len()) {
            return Err(state.error.unwrap_or_else(|| engine_error(rc)));
        }
        if over_limit || *remaining == 0 {
            return Err(AL_INVALID);
        }
        drop(state);
        // nghttp2 counts queued request HEADERS as well as controls.
        // Keep new requests behind the bounded send loop, but detect
        // queued local protocol termination even behind a stalled upload.
        while unsafe { ng::nghttp2_session_get_outbound_queue_size(self.raw) }
            > self.state.get_mut().pending_heads
        {
            let next = self.send()?;
            if next.is_empty() {
                break;
            }
            emit(next)?;
        }
        Ok(false)
    }

    fn send(&mut self) -> Result<&[u8], i32> {
        let mut data = ptr::null();
        let rc = unsafe {
            ng::nghttp2_session_set_user_data(
                self.raw,
                ptr::from_ref(&self.state).cast_mut().cast(),
            );
            let rc = ng::nghttp2_session_mem_send2(self.raw, &mut data);
            ng::nghttp2_session_set_user_data(self.raw, ptr::null_mut());
            rc
        };
        if rc == 0 {
            return Ok(&[]);
        }
        let len = usize::try_from(rc).map_err(|_| engine_error(rc))?;
        if data.is_null() {
            return Err(AL_INVALID);
        }
        // nghttp2 owns these bytes until the next call. The returned slice
        // holds the exclusive borrow of this session.
        Ok(unsafe { std::slice::from_raw_parts(data, len) })
    }
}

unsafe extern "C" {
    fn align_tls_http2_buffer_output(ssl: *mut c_void) -> c_int;
    fn align_tls_http2_restore_output(ssl: *mut c_void);
    fn align_tls_http2_drain(ssl: *mut c_void, buf: *mut u8, capacity: c_int) -> c_int;
}

#[derive(Default)]
struct Stalls {
    read: Option<MonotonicTimeoutBudget>,
    write: Option<MonotonicTimeoutBudget>,
}

impl Stalls {
    // Exclude caller time from a blocked direction without giving it a
    // fresh timeout every time the opposite direction yields another event.
    fn pause(&mut self, now: std::time::Instant) {
        for active in [&mut self.read, &mut self.write].into_iter().flatten() {
            active.budget = active
                .budget
                .saturating_sub(now.saturating_duration_since(active.start));
        }
    }

    fn resume(&mut self, now: std::time::Instant) {
        for active in [&mut self.read, &mut self.write].into_iter().flatten() {
            active.start = now;
        }
    }

    fn read_progress(&mut self) {
        self.read = None;
    }

    // Return only bytes accepted by the socket. Writability notifications
    // and useful work on the opposite half never renew a stalled send.
    fn transmit(&mut self, fd: i32, bytes: &[u8], timeout: i64) -> Result<usize, i32> {
        let n = unsafe { libc::send(fd, bytes.as_ptr().cast(), bytes.len(), 0) };
        if n > 0 {
            self.write = None;
            return usize::try_from(n).map_err(|_| AL_INVALID);
        }
        if n == 0 {
            return Err(AL_INVALID);
        }
        let error = std::io::Error::last_os_error();
        if !matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
        ) {
            return Err(io_error_to_status(&error));
        }
        if self.write.is_none() {
            self.write = MonotonicTimeoutBudget::from_positive_ns(timeout);
        }
        Ok(0)
    }

    fn remaining_ms(&self, now: std::time::Instant) -> Result<i32, i32> {
        let mut ms = None;
        for active in [&self.read, &self.write].into_iter().flatten() {
            let time = remaining_timeout_budget(
                active.budget,
                now.saturating_duration_since(active.start),
            )
            .and_then(poll_timeout_ms)
            .ok_or(AL_TIMEOUT)?;
            ms = Some(ms.map_or(time, |other: i32| other.min(time)));
        }
        Ok(ms.unwrap_or(-1))
    }
}

fn wait(fd: i32, writing: bool, stalls: &Stalls) -> Result<(), i32> {
    let mut event = libc::pollfd {
        fd,
        events: libc::POLLIN | if writing { libc::POLLOUT } else { 0 },
        revents: 0,
    };
    loop {
        let ms = stalls.remaining_ms(std::time::Instant::now())?;
        // SAFETY: poll borrows a single initialized record for this call only.
        let rc = unsafe { libc::poll(&mut event, 1, ms) };
        if rc > 0 {
            return if event.revents & libc::POLLNVAL != 0 {
                Err(AL_CODE)
            } else {
                Ok(())
            };
        }
        if rc < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(io_error_to_status(&error));
            }
        }
    }
}

// SAFETY: SSL has the private memory output BIO. Serialize one frame into
// that bounded queue without waiting for any network write.
unsafe fn queue_frame(ssl: *mut c_void, frame: &[u8]) -> Result<(), i32> {
    let len = i32::try_from(frame.len()).map_err(|_| AL_INVALID)?;
    crypto_asymmetric::clear_errors();
    if unsafe { SSL_write(ssl, frame.as_ptr().cast(), len) } != len
        || unsafe { align_tls_http2_drain(ssl, ptr::null_mut(), 0) } < 0
    {
        crypto_asymmetric::clear_errors();
        return Err(AL_INVALID);
    }
    Ok(())
}

fn protect() -> Result<SigpipeBlock, i32> {
    let guard = SigpipeBlock::new();
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    if !guard.active {
        return Err(AL_CODE);
    }
    Ok(guard)
}

// One bounded pair of TLS windows per connection, independent of stream
// count and body sizes. The one-shot path keeps both windows on the stack.
struct Channel {
    conn: Option<Conn>,
    origin: http_tls::Origin,
    session: Session,
    timeout: i64,
    budget: usize,
    stalls: Stalls,
    input: [u8; CHUNK],
    wire: [u8; 2 * CHUNK],
    pending: Range<usize>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        // On error or abandonment, never skip queued ciphertext to write
        // a close_notify. This path must not need a thread signal mask.
        if let Some(conn) = self.conn.take() {
            let (fd, ssl) = conn.into_parts();
            unsafe {
                if !ssl.is_null() {
                    SSL_free(ssl);
                }
                close(fd);
            }
        }
    }
}

impl Channel {
    fn connect(
        client: &HttpClient,
        request: HttpRequest,
        policy: &Snapshot,
        streaming: bool,
    ) -> Result<Self, i32> {
        let req = request.as_view();
        let (_, host, port) = http_tls::destination(Some(client), req)?;
        let (fields, origin) = request_fields(req)?;
        let limit = http_selected_stream_body_limit(policy.limit, req.max_response_body_bytes)?;
        let timeout = policy.timeout(req.timeout_ns);
        let mut session = Session::new(Exchange::new(req, limit), streaming)?;
        session.submit(&fields, !request.body.is_empty())?;
        let _guard = protect()?;
        let conn = unsafe { http_tls_connect(host, port, timeout, client.policy.as_ref(), true) }?;
        session.state.get_mut().first.upload = request.body;
        let channel = Self {
            conn: Some(conn),
            origin,
            session,
            timeout,
            budget: limit.unwrap_or(HTTP_MAX_BODY) + WIRE_ALLOWANCE,
            stalls: Stalls::default(),
            input: [0; CHUNK],
            wire: [0; 2 * CHUNK],
            pending: 0..0,
        };
        let Some(Conn::Tls { fd, ssl }) = channel.conn else {
            return Err(AL_INVALID);
        };
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
            || unsafe { align_tls_http2_buffer_output(ssl) } != 1
        {
            return Err(AL_CODE);
        }
        Ok(channel)
    }

    fn advance(&mut self) -> Result<(), i32> {
        let _guard = protect()?;
        if self.pump()?
            && let Some(conn) = self.conn.take()
        {
            unsafe { conn.close() };
        }
        Ok(())
    }

    // The caller holds SIGPIPE protection for this invocation. SSL_read
    // never blocks. SSL_write consumes frames into the memory BIO.
    fn pump(&mut self) -> Result<bool, i32> {
        let Self {
            conn,
            session,
            timeout,
            budget,
            stalls,
            input,
            wire,
            pending,
            ..
        } = self;
        let Some(Conn::Tls { ssl, fd }) = *conn else {
            return Err(AL_INVALID);
        };
        let timeout = *timeout;
        stalls.resume(std::time::Instant::now());
        let input_size = i32::try_from(input.len()).map_err(|_| AL_CODE)?;
        loop {
            // Busy peer traffic can prevent poll from being called at all.
            stalls.remaining_ms(std::time::Instant::now())?;
            let mut progress = false;
            crypto_asymmetric::clear_errors();
            let rc = unsafe { SSL_read(ssl, input.as_mut_ptr().cast(), input_size) };
            if rc > 0 {
                let len = usize::try_from(rc).map_err(|_| AL_INVALID)?;
                if session.receive(&input[..len], budget, |bytes| unsafe {
                    queue_frame(ssl, bytes)
                })? {
                    // A queued record must never be bypassed by close_notify.
                    if Range::is_empty(pending) {
                        unsafe { align_tls_http2_restore_output(ssl) };
                    }
                    return Ok(true);
                }
                stalls.read_progress();
                progress = true;
            } else {
                let error = std::io::Error::last_os_error();
                let why = unsafe { SSL_get_error(ssl, rc) };
                crypto_asymmetric::clear_errors();
                if why != SSL_ERROR_WANT_READ {
                    return Err(unsafe { ssl_error_status(ssl, why, &error) });
                }
            }
            if !Range::is_empty(pending)
                && unsafe { align_tls_http2_drain(ssl, ptr::null_mut(), 0) } < 0
            {
                return Err(AL_INVALID);
            }
            if Range::is_empty(pending) {
                let drain = |buf: &mut [u8]| {
                    let capacity = i32::try_from(buf.len()).map_err(|_| AL_CODE)?;
                    let rc = unsafe { align_tls_http2_drain(ssl, buf.as_mut_ptr(), capacity) };
                    usize::try_from(rc).map_err(|_| AL_INVALID)
                };
                *pending = 0..drain(wire)?;
                if Range::is_empty(pending) {
                    let frame = session.send()?;
                    if !frame.is_empty() {
                        unsafe { queue_frame(ssl, frame) }?;
                        *pending = 0..drain(wire)?;
                        if Range::is_empty(pending) {
                            return Err(AL_INVALID);
                        }
                    } else if unsafe { ng::nghttp2_session_want_read(session.raw) } == 0 {
                        return Err(AL_INVALID);
                    }
                }
            }
            if !Range::is_empty(pending) {
                let sent = stalls.transmit(fd, &wire[pending.clone()], timeout)?;
                pending.start += sent;
                progress |= sent != 0;
            }
            if !session.state.get_mut().events.is_empty() {
                stalls.pause(std::time::Instant::now());
                return Ok(false);
            }
            if !progress {
                // Reads while uploading are opportunistic. Once input is needed
                // to make progress, only a successful read retires that stall.
                if Range::is_empty(pending) && stalls.read.is_none() {
                    stalls.read = MonotonicTimeoutBudget::from_positive_ns(timeout);
                }
                wait(fd, !Range::is_empty(pending), stalls)?;
            }
        }
    }
}

struct Snapshot {
    limit: i64,
    default_timeout: i64,
    revocation: bool,
}

impl Snapshot {
    fn new(client: &HttpClient) -> Self {
        use std::sync::atomic::Ordering::Relaxed;
        Self {
            limit: client.max_response_body_bytes.load(Relaxed),
            default_timeout: client.timeout_ns.load(Relaxed),
            revocation: client.policy.as_ref().is_some_and(|p| p.revocation),
        }
    }

    fn timeout(&self, requested: i64) -> i64 {
        if requested > 0 {
            requested
        } else {
            self.default_timeout
        }
    }
}

fn perform(client: &HttpClient, req: HttpRequest) -> Result<HttpResponse, i32> {
    let mut channel = Channel::connect(client, req, &Snapshot::new(client), false)?;
    channel.advance()?;
    channel.session.state.get_mut().first.finish()
}

/// Consume a request and return one complete HTTP/2 response.
///
/// # Safety
/// A non-null client must be live throughout. A non-null request transfers
/// unique ownership even on failure. Non-null out points to fresh, writable
/// and aligned storage disjoint from both handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http_client_request_http2(
    client: *mut HttpClient,
    req: *mut HttpRequest,
    out: *mut *mut HttpResponse,
) -> i32 {
    let request = (!req.is_null()).then(|| unsafe { Box::from_raw(req) });
    if out.is_null() {
        return AL_INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    let (Some(client), Some(request)) = (unsafe { client.as_ref() }, request) else {
        return AL_INVALID;
    };
    match perform(client, *request) {
        Err(status) => status,
        Ok(response) => {
            unsafe { out.write(Box::into_raw(Box::new(response))) };
            #[cfg(test)]
            LIVE_HTTP_RESPONSES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            0
        }
    }
}

mod streams;
#[cfg(test)]
pub(crate) use streams::*;

#[cfg(test)]
mod http2_tests {
    use super::*;

    #[test]
    fn backpressure_and_inbound_progress() {
        use std::io::{Read, Write};
        use std::os::{fd::AsRawFd, unix::net::UnixStream};
        use std::time::Duration;
        let (mut client, mut peer) = UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        let fd = client.as_raw_fd();
        let mut stalls = Stalls::default();
        let timeout = 1_000_000_000;
        let pending = [0u8; 4096];
        // The peer never drains this direction. Use the same nonblocking send
        // and timer as the TLS socket without depending on a TCP window size.
        for _ in 0..4096 {
            if stalls.transmit(fd, &pending, timeout).unwrap() == 0 {
                break;
            }
        }
        let start = stalls.write.expect("filled socket buffer").start;
        let req = http_get_request("https://example.com/");
        let mut session = Session::new(Exchange::new(req, None), false).unwrap();
        session
            .submit(&request_fields(req).unwrap().0, false)
            .unwrap();
        while !session.send().unwrap().is_empty() {}
        let mut budget = WIRE_ALLOWANCE;
        let mut queued = Vec::new();
        let settings = b"\0\0\0\x04\0\0\0\0\0";
        let ping = b"\0\0\x08\x06\0\0\0\0\0abcdefgh";
        for control in [settings.as_slice(), ping.as_slice(), ping.as_slice()] {
            peer.write_all(control).unwrap();
            let mut received = vec![0; control.len()];
            client.read_exact(&mut received).unwrap();
            let before = queued.len();
            assert_eq!(
                session.receive(&received, &mut budget, |frame| {
                    queued.extend_from_slice(frame);
                    Ok(())
                }),
                Ok(false)
            );
            assert!(queued.len() > before, "control acknowledgement queued");
            stalls.read_progress();
            assert_eq!(stalls.transmit(fd, &pending, timeout), Ok(0));
            assert_eq!(stalls.write.unwrap().start, start);
        }
        assert_eq!(
            stalls.remaining_ms(start + Duration::from_millis(999)),
            Ok(1)
        );
        assert_eq!(
            stalls.remaining_ms(start + Duration::from_secs(1)),
            Err(AL_TIMEOUT)
        );

        // nghttp2 accepts the complete input but queues a local GOAWAY for
        // two DATA bytes after a declared length of one. The preceding
        // graceful peer GOAWAY permits stream 1 to continue.
        let graceful = b"\0\0\x08\x07\0\0\0\0\0\0\0\0\x01\0\0\0\0";
        let headers = b"\0\0\x05\x01\x04\0\0\0\x01\x88\x0f\x0d\x011";
        let data = b"\0\0\x02\0\x01\0\0\0\x01xx";
        for bytes in [graceful.as_slice(), headers.as_slice()] {
            assert_eq!(session.receive(bytes, &mut budget, |_| Ok(())), Ok(false));
        }
        assert_eq!(
            session.receive(data, &mut budget, |_| Ok(())),
            Err(AL_INVALID)
        );
        assert_eq!(stalls.transmit(fd, &pending, timeout), Ok(0));
        let mut drain = [0; 8192];
        while let Ok(n) = peer.read(&mut drain) {
            assert!(n > 0);
        }
        assert!(stalls.transmit(fd, &pending, timeout).unwrap() > 0);
        assert!(stalls.write.is_none());
    }

    #[test]
    fn independent_stalls_survive_caller_time() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let budget = Duration::from_millis(100);
        let mut stalls = Stalls {
            read: None,
            write: Some(MonotonicTimeoutBudget { start: now, budget }),
        };
        stalls.pause(now + Duration::from_millis(97));
        let resume = now + Duration::from_secs(2);
        stalls.resume(resume);
        stalls.read_progress();
        assert_eq!(stalls.remaining_ms(resume), Ok(3));
        assert_eq!(
            stalls.remaining_ms(resume + Duration::from_millis(3)),
            Err(AL_TIMEOUT)
        );
    }

    #[test]
    fn multiple_large_heads_do_not_overrun_pending_control_output() {
        let headers = vec![("x".into(), "~".repeat(60_000)); 3];
        let req = HttpRequestView {
            headers: &headers,
            ..http_get_request("https://example.com/")
        };
        let fields = request_fields(req).unwrap().0;
        let mut session = Session::new(Exchange::new(req, Some(1)), true).unwrap();
        for n in 0..5 {
            if n != 0 {
                session.state.get_mut().extra.push(Exchange::new(req, None));
            }
            assert_eq!(session.submit(&fields, false), Ok(2 * n + 1));
        }
        let mut budget = HTTP_MAX_BODY;
        let settings = b"\0\0\0\x04\0\0\0\0\0";
        let mut ack = 0;
        assert_eq!(
            session.receive(settings, &mut budget, |f| {
                ack += f.len();
                Ok(())
            }),
            Ok(false)
        );
        assert!(ack < CHUNK);
        let mut bytes = 0;
        loop {
            let next = session.send().unwrap();
            if next.is_empty() {
                break;
            }
            bytes += next.len();
        }
        assert!(bytes > 512 * 1024);
        assert_eq!(session.state.get_mut().pending_heads, 0);
        // A tiny remaining stream allowance rejects the entire 10-byte
        // HEADERS frame even with ample connection and sibling credit.
        session.state.get_mut().first.wire = 9;
        let end = b"\0\0\x01\x01\x05\0\0\0\x01\x88";
        assert_eq!(
            session.receive(end, &mut budget, |_| Ok(())),
            Err(AL_INVALID)
        );
    }

    fn pair() -> Session {
        let req = http_get_request("https://example.com/");
        let mut session = Session::new(Exchange::new(req, Some(1)), true).unwrap();
        let fields = request_fields(req).unwrap().0;
        session.submit(&fields, false).unwrap();
        session
            .state
            .get_mut()
            .extra
            .push(Exchange::new(req, Some(100)));
        session.submit(&fields, false).unwrap();
        while !session.send().unwrap().is_empty() {}
        session
    }

    #[test]
    fn per_stream_wire_counts_split_ignored_and_padded_frames() {
        let unknown = b"\0\0\0\xff\0\x80\0\0\x01";
        let other_id = b"\0\0\x02\xff\0\0\0\0\x05xy";
        let padded = b"\0\0\x03\x01\x09\0\0\0\x03\x01\x88\0";
        let continuation = b"\0\0\0\x09\x04\0\0\0\x03";
        let bytes = [other_id.as_slice(), unknown, padded, continuation].concat();
        let mut session = pair();
        let batch = session.state.get_mut();
        for split in 0..=bytes.len() {
            let mut cursor = WireCursor::default();
            batch.first.wire = unknown.len();
            batch.extra[0].wire = padded.len() + continuation.len();
            assert_eq!(cursor.admit(&bytes[..split], batch), split);
            assert_eq!(cursor.admit(&bytes[split..], batch), bytes.len() - split);
            assert_eq!((batch.first.wire, batch.extra[0].wire), (0, 0));
            assert_eq!(cursor.admit(unknown, batch), 8);
        }
    }

    #[test]
    fn completed_stream_still_charges_wire_until_global_end() {
        let settings = b"\0\0\0\x04\0\0\0\0\0";
        let end_1 = b"\0\0\x01\x01\x05\0\0\0\x01\x88";
        let end_3 = b"\0\0\x01\x01\x05\0\0\0\x03\x88";
        let ignored = b"\0\0\0\xff\0\x80\0\0\x01";
        for complete in [false, true] {
            let mut session = pair();
            session.state.get_mut().first.wire = end_1.len() + ignored.len() - 1;
            let mut budget = WIRE_ALLOWANCE;
            assert_eq!(
                session.receive(settings, &mut budget, |_| Ok(())),
                Ok(false)
            );
            assert_eq!(session.receive(end_1, &mut budget, |_| Ok(())), Ok(false));
            let last = if complete { end_3.as_slice() } else { &[] };
            let bytes = [last, ignored].concat();
            assert_eq!(
                session.receive(&bytes, &mut budget, |_| Ok(())),
                if complete { Ok(true) } else { Err(AL_INVALID) }
            );
            assert_eq!(
                budget,
                WIRE_ALLOWANCE - settings.len() - end_1.len() - bytes.len()
            );
        }
    }

    #[test]
    fn early_final_releases_unsent_body_before_polling_queued_events() {
        let body = vec![7; 100_000];
        let req = HttpRequestView {
            method: "POST",
            body: &body,
            body_present: true,
            ..http_get_request("https://example.com/")
        };
        let mut session = Session::new(Exchange::new(req, None), true).unwrap();
        session
            .submit(&request_fields(req).unwrap().0, true)
            .unwrap();
        session.state.get_mut().first.upload = body;
        while !session.send().unwrap().is_empty() {}
        assert_eq!(session.state.get_mut().first.sent, 65_535);
        let bytes = b"\0\0\0\x04\0\0\0\0\0\0\0\x01\x01\x05\0\0\0\x01\x88";
        let mut budget = WIRE_ALLOWANCE;
        assert_eq!(session.receive(bytes, &mut budget, |_| Ok(())), Ok(true));
        let state = session.state.get_mut();
        assert_eq!(state.events.len(), 2);
        assert_eq!(state.first.upload.capacity(), 0);
    }

    #[test]
    fn wire_limit_at_completion() {
        let req = http_get_request("https://example.com/");
        let settings = b"\x00\x00\x00\x04\x00\x00\x00\x00\x00";
        let end = b"\x00\x00\x01\x01\x05\x00\x00\x00\x01\x88";
        let reset = b"\x00\x00\x04\x03\x00\x00\x00\x00\x01\x00\x00\x00\x00";
        for trailing in [b"".as_slice(), reset.as_slice()] {
            for short in [false, true] {
                let mut session = Session::new(Exchange::new(req, None), false).unwrap();
                session
                    .submit(&request_fields(req).unwrap().0, false)
                    .unwrap();
                while !session.send().unwrap().is_empty() {}
                let mut cap = settings.len() + end.len() - usize::from(short);
                assert_eq!(session.receive(settings, &mut cap, |_| Ok(())), Ok(false));
                let bytes = [end.as_slice(), trailing].concat();
                assert_eq!(
                    session.receive(&bytes, &mut cap, |_| Ok(())),
                    if short { Err(AL_INVALID) } else { Ok(true) }
                );
                assert_eq!(cap, 0);
            }
        }
    }

    #[test]
    fn canonical_request_fields_and_exact_budgets() {
        for (url, target) in [("https://example.com", "*"), ("https://example.com/", "/")] {
            let input = [
                ("X-Test".into(), "ok".into()),
                ("X-test".into(), "other".into()),
            ];
            let (headers, _) = request_fields(HttpRequestView {
                method: "OPTIONS",
                headers: &input,
                body_present: true,
                ..http_get_request(url)
            })
            .unwrap();
            assert_eq!(
                headers
                    .iter()
                    .map(|(k, v)| (k.as_ref(), v.as_ref()))
                    .collect::<Vec<_>>(),
                [
                    (":method", "OPTIONS"),
                    (":scheme", "https"),
                    (":authority", "example.com"),
                    (":path", target),
                    ("x-test", "ok"),
                    ("x-test", "other"),
                    ("content-length", "0"),
                ]
            );
        }
        let mut fields = Fields::default();
        let large = vec![b'x'; MAX_STRING];
        for _ in 0..3 {
            fields.charge(b"a", &large).unwrap();
        }
        fields.charge(b"a", &large[..MAX_STRING - 4 * 33]).unwrap();
        assert_eq!(fields.bytes, HTTP_MAX_HEADER_BLOCK);
        assert_eq!(fields.charge(b"a", b""), Err(AL_INVALID));
        let req = http_get_request("https://example.com/");
        let mut fields = vec![("k".into(), "v".into()); 128];
        for mode in [0, 1] {
            if mode == 1 {
                fields = vec![("k".into(), "v".repeat(MAX_STRING))];
            }
            let (headers, _) = request_fields(HttpRequestView {
                headers: &fields,
                ..req
            })
            .unwrap();
            let mut session = Session::new(Exchange::new(req, None), false).unwrap();
            session.submit(&headers, false).unwrap();
            let mut chunks = 0;
            while !session.send().unwrap().is_empty() {
                chunks += 1;
            }
            assert!(chunks >= 3);
        }
    }
}
