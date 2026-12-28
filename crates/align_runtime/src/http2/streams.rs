//! One independent HTTP/2 session, advanced only by its exclusive owner.

use super::*;

struct Head {
    status: i64,
    headers: HttpHeaderSpans,
    bytes: Vec<u8>,
}

// Once any head is exposed, admission is closed. Retained bytes are never
// mutated or reallocated, even if another stream subsequently fails.
pub struct Http2Streams {
    channel: Option<Box<Channel>>,
    policy: Snapshot,
    started: bool,
    error: Option<i32>,
    heads: Vec<Option<Head>>,
    current: Option<(usize, bool)>,
}

impl Http2Streams {
    fn open(client: &HttpClient, request: HttpRequest) -> Result<Self, i32> {
        let policy = Snapshot::new(client);
        let channel = Channel::connect(client, request, &policy, true)?;
        Ok(Self {
            channel: Some(Box::new(channel)),
            policy,
            started: false,
            error: None,
            heads: vec![None],
            current: None,
        })
    }

    fn fail(&mut self, status: i32) -> i32 {
        self.error = Some(status);
        self.channel = None;
        status
    }

    fn submit(&mut self, request: HttpRequest) -> Result<i64, i32> {
        if self.started || self.heads.len() >= MAX_STREAMS {
            return Err(AL_INVALID);
        }
        let channel = self.channel.as_mut().ok_or(AL_INVALID)?;
        let req = request.as_view();
        let (fields, origin) = request_fields(req)?;
        let limit =
            http_selected_stream_body_limit(self.policy.limit, req.max_response_body_bytes)?;
        if channel.origin != origin {
            return Err(AL_DENIED);
        }
        if channel.timeout != self.policy.timeout(req.timeout_ns) {
            return Err(AL_INVALID);
        }
        // Offline CRLs require a fresh handshake for every request.
        if self.policy.revocation {
            return Err(AL_DENIED);
        }
        let exchange = Exchange::new(req, limit);
        let budget = channel
            .budget
            .checked_add(exchange.wire)
            .ok_or(AL_INVALID)?;
        let session = &mut channel.session;
        session.state.get_mut().extra.push(exchange);
        let id = match session.submit(&fields, !req.body.is_empty()) {
            Ok(id) => id,
            Err(status) => return Err(self.fail(status)),
        };
        let Some(stream) = session.state.get_mut().extra.last_mut() else {
            return Err(self.fail(AL_INVALID));
        };
        stream.upload = request.body;
        self.heads.push(None);
        channel.budget = budget;
        Ok(i64::from(id))
    }

    fn next(&mut self, buffer: &mut Buffer) -> Result<i64, i32> {
        if let Some(error) = self.error {
            return Err(error);
        }
        self.started = true;
        let Some(channel) = self.channel.as_mut() else {
            return Ok(0);
        };
        if channel.session.state.get_mut().events.is_empty() {
            if channel.conn.is_none() {
                self.channel = None;
                return Ok(0);
            }
            channel.advance()?;
        }
        let state = channel.session.state.get_mut();
        let event = state.events.pop_front().ok_or(AL_INVALID)?;
        let id = match event {
            Event::Head(id) | Event::Data(id, _) | Event::End(id) => id,
        };
        let index = usize::try_from(id / 2).map_err(|_| AL_INVALID)?;
        let ended = matches!(event, Event::End(_));
        match event {
            Event::Head(_) => {
                let stream = state.stream(id)?;
                let head = self.heads.get_mut(index).ok_or(AL_INVALID)?;
                if head.is_some() {
                    return Err(AL_INVALID);
                }
                *head = Some(Head {
                    status: stream.status.ok_or(AL_INVALID)?,
                    headers: std::mem::replace(&mut stream.headers, HttpHeaderSpans::new()),
                    bytes: std::mem::take(&mut stream.buf),
                });
            }
            Event::Data(_, mut range) => {
                let bytes = channel.input.get(range.clone()).ok_or(AL_INVALID)?;
                let n = bytes.len().min(buffer.cap);
                buffer
                    .data
                    .with_mut(|data| data.extend_from_slice(&bytes[..n]));
                buffer.len = n;
                range.start += n;
                if !range.is_empty() {
                    state.events.push_front(Event::Data(id, range));
                }
            }
            Event::End(_) => {}
        }
        self.current = Some((index, ended));
        Ok(i64::from(id))
    }

    fn head(&self) -> Option<&Head> {
        self.heads.get(self.current?.0)?.as_ref()
    }
}

/// Create a streaming HTTP/2 batch and admit its first request.
///
/// # Safety
/// Non-null inputs must be a live borrowed client and a uniquely owned
/// request. Ownership transfers even on failure. A non-null output must
/// be fresh writable storage disjoint from all inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_open(
    client: *const HttpClient,
    req: *mut HttpRequest,
    out: *mut *mut Http2Streams,
) -> i32 {
    let request = (!req.is_null()).then(|| unsafe { Box::from_raw(req) });
    if out.is_null() {
        return AL_INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    let (Some(client), Some(request)) = (unsafe { client.as_ref() }, request) else {
        return AL_INVALID;
    };
    match Http2Streams::open(client, *request) {
        Ok(streams) => {
            unsafe { out.write(Box::into_raw(Box::new(streams))) };
            0
        }
        Err(status) => status,
    }
}

/// Admit another request before the first advance.
///
/// # Safety
/// A non-null streams pointer is live and exclusive. A non-null request
/// transfers unique ownership on entry. A non-null out slot is writable,
/// aligned and disjoint from all inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_submit(
    streams: *mut Http2Streams,
    req: *mut HttpRequest,
    out: *mut i64,
) -> i32 {
    let request = (!req.is_null()).then(|| unsafe { Box::from_raw(req) });
    if out.is_null() {
        return AL_INVALID;
    }
    unsafe { out.write(0) };
    let (Some(streams), Some(request)) = (unsafe { streams.as_mut() }, request) else {
        return AL_INVALID;
    };
    match streams.submit(*request) {
        Ok(id) => {
            unsafe { out.write(id) };
            0
        }
        Err(status) => status,
    }
}

/// Advance one response event and fill at most the caller's buffer.
///
/// # Safety
/// Non-null handles are live, properly aligned, disjoint and exclusive.
/// A non-null out slot is writable and disjoint from both handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_next(
    streams: *mut Http2Streams,
    buffer: *mut Buffer,
    out: *mut i64,
) -> i32 {
    // Every failed advance clears the selection, even if the ID slot is
    // absent. No event is consumed until all arguments have been validated.
    let mut streams = unsafe { streams.as_mut() };
    if let Some(s) = &mut streams {
        s.current = None;
    }
    if out.is_null() {
        return AL_INVALID;
    }
    unsafe { out.write(0) };
    let mut buffer = unsafe { buffer.as_mut() };
    if let Some(b) = &mut buffer {
        // Empty events, exhaustion and errors must also leave a valid
        // initialized prefix for subsequent positional reads.
        b.data.clear();
        b.len = 0;
    }
    let (Some(streams), Some(buffer)) = (streams, buffer) else {
        return AL_INVALID;
    };
    if buffer.cap == 0 || buffer.data.capacity() < buffer.cap {
        return AL_INVALID;
    }
    match streams.next(buffer) {
        Ok(id) => {
            unsafe { out.write(id) };
            0
        }
        Err(status) => streams.fail(status),
    }
}

/// # Safety
/// A non-null handle denotes a live shared owner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_status(streams: *const Http2Streams) -> i64 {
    unsafe { streams.as_ref() }
        .and_then(Http2Streams::head)
        .map_or(0, |head| head.status)
}

/// # Safety
/// A non-null handle denotes a live shared owner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_ended(streams: *const Http2Streams) -> i32 {
    i32::from(
        unsafe { streams.as_ref() }
            .and_then(|streams| streams.current)
            .is_some_and(|(_, end)| end),
    )
}

/// # Safety
/// A non-null handle denotes a live shared owner. A non-null output
/// is writable, aligned and independent. A positive length requires a
/// readable name range. Returned text borrows the owner until Drop.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_header(
    streams: *const Http2Streams,
    name: *const u8,
    len: i64,
    out: *mut AlignStr,
) -> i32 {
    if out.is_null() {
        return 0;
    }
    unsafe {
        out.write(AlignStr {
            ptr: ptr::null(),
            len: 0,
        })
    };
    let Some(head) = (unsafe { streams.as_ref() }).and_then(Http2Streams::head) else {
        return 0;
    };
    let Ok(length) = safe_len(len) else {
        return 0;
    };
    if length == 0 || length > MAX_STRING || name.is_null() {
        return 0;
    }
    let key = unsafe { std::slice::from_raw_parts(name, length) };
    for field in head.headers.as_slice() {
        let bytes = &head.bytes;
        if bytes[field.name_start..field.name_start + field.name_len].eq_ignore_ascii_case(key) {
            let value = &bytes[field.value_start..field.value_start + field.value_len];
            let Ok(len) = i64::try_from(value.len()) else {
                return 0;
            };
            unsafe {
                out.write(AlignStr {
                    ptr: value.as_ptr(),
                    len,
                })
            };
            return 1;
        }
    }
    0
}

/// # Safety
/// A non-null handle transfers the unique live owner and all views must
/// be retired before this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_http2_free(streams: *mut Http2Streams) {
    if !streams.is_null() {
        drop(unsafe { Box::from_raw(streams) });
    }
}
