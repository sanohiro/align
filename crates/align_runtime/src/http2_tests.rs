//! Independent TLS peer. Literal HTTP/2 frames and HPACK vectors keep the
//! endpoint independent of the client's nghttp2 state machine.
use super::*;
use crate::{
    AL_HTTP_BODY_LIMIT, HttpRequest, HttpResponse, align_rt_http_client_new,
    align_rt_http_resp_body, align_rt_http_resp_header, align_rt_http_resp_status,
    http2::align_rt_http_client_request_http2 as request,
};

unsafe extern "C" {
    fn SSL_CTX_set_alpn_select_cb(
        ctx: *mut c_void,
        cb: unsafe extern "C" fn(
            *mut c_void,
            *mut *const u8,
            *mut u8,
            *const u8,
            u32,
            *mut c_void,
        ) -> i32,
        arg: *mut c_void,
    );
}

unsafe extern "C" fn select(
    _: *mut c_void,
    out: *mut *const u8,
    len: *mut u8,
    protocols: *const u8,
    size: u32,
    _: *mut c_void,
) -> i32 {
    let list = unsafe { std::slice::from_raw_parts(protocols, usize::try_from(size).unwrap_or(0)) };
    match list {
        b"\x02h2" | b"\x08http/1.1" => unsafe {
            *out = protocols.add(1);
            *len = *protocols;
            0
        },
        _ => 2, // fatal: no fallback offers allowed
    }
}

fn req(url: &str) -> HttpRequest {
    HttpRequest {
        method: "GET".into(),
        url: url.into(),
        headers: vec![],
        body: vec![],
        body_present: false,
        timeout_ns: 3_000_000_000,
        max_response_body_bytes: 0,
    }
}

struct Response(*mut HttpResponse);
impl Drop for Response {
    fn drop(&mut self) {
        unsafe { align_rt_http_resp_free(self.0) };
    }
}
fn send(c: &Client, r: HttpRequest) -> Result<Response, i32> {
    let mut out = ptr::dangling_mut();
    let rc = unsafe { request(c.0, Box::into_raw(Box::new(r)), &mut out) };
    if rc == 0 {
        assert!(!out.is_null());
        Ok(Response(out))
    } else {
        assert!(out.is_null());
        Err(rc)
    }
}

#[test]
fn reject_before_connect_and_consume_even_on_error() {
    let ordinary = Client(align_rt_http_client_new());
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let scoped = private(&url, false);
    let mut out = ptr::dangling_mut();
    unsafe {
        let owned = || Box::into_raw(Box::new(req(&url)));
        assert_eq!(request(ordinary.0, owned(), ptr::null_mut()), AL_INVALID);
        assert_eq!(request(ptr::null_mut(), owned(), &mut out), AL_INVALID);
        assert!(out.is_null());
        assert_eq!(request(ordinary.0, ptr::null_mut(), &mut out), AL_INVALID);
        assert!(out.is_null());
    }
    let bad = |r| assert_eq!(send(&ordinary, r).err(), Some(AL_INVALID));
    bad(req(&url.replace("https:", "http:")));
    assert_eq!(
        send(&scoped, req(&url.replace("https:", "http:"))).err(),
        Some(AL_DENIED)
    );
    for name in [
        "Host",
        "Content-Length",
        "Transfer-Encoding",
        "Connection",
        "Upgrade",
        "TE",
        "HTTP2-Settings",
        "Keep-Alive",
        "Proxy-Connection",
        ":authority",
        "Trailer",
        "bad key",
    ] {
        bad(HttpRequest {
            headers: vec![(name.into(), "v".into())],
            ..req(&url)
        });
    }
    for value in ["\tx", " x", "x ", "x\t", "x\0", "x\n", "x\x7f"] {
        bad(HttpRequest {
            headers: vec![("x".into(), value.into())],
            ..req(&url)
        });
    }
    for method in ["", "GET ", "CONNECT", "TRACE"] {
        bad(HttpRequest {
            method: method.into(),
            body_present: true,
            ..req(&url)
        });
    }
    bad(req(&format!("{url}/x#fragment")));
    bad(req(&format!("{url}/a\0")));
    bad(HttpRequest {
        headers: vec![("k".into(), "v".into()); 128],
        body_present: true,
        ..req(&url)
    });
    bad(HttpRequest {
        headers: vec![("k".into(), "v".repeat(65537))],
        ..req(&url)
    });
    bad(HttpRequest {
        headers: vec![("k".into(), "v".repeat(65536)); 4],
        ..req(&url)
    });
    bad(HttpRequest {
        max_response_body_bytes: -1,
        ..req(&url)
    });
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

struct Socket(*mut c_void);
impl Drop for Socket {
    fn drop(&mut self) {
        unsafe {
            crate::SSL_shutdown(self.0);
            SSL_free(self.0);
        }
    }
}
impl Socket {
    fn read(&self, buf: &mut [u8]) -> i32 {
        unsafe {
            SSL_read(
                self.0,
                buf.as_mut_ptr().cast(),
                i32::try_from(buf.len()).unwrap(),
            )
        }
    }
    fn exact(&self, mut buf: &mut [u8]) {
        while !buf.is_empty() {
            let n = self.read(buf);
            assert!(n > 0);
            buf = &mut buf[usize::try_from(n).unwrap()..];
        }
    }
    fn write(&self, data: &[u8]) {
        let n = i32::try_from(data.len()).unwrap();
        assert_eq!(unsafe { SSL_write(self.0, data.as_ptr().cast(), n) }, n);
    }
    fn frame(&self) -> (u8, u8, u8, Vec<u8>) {
        let mut header = [0; 9];
        self.exact(&mut header);
        assert_eq!(&header[5..8], &[0; 3]);
        let len = u32::from_be_bytes([0, header[0], header[1], header[2]]);
        let mut data = vec![0; usize::try_from(len).unwrap()];
        self.exact(&mut data);
        (header[3], header[4], header[8], data)
    }
    fn preface(&self) {
        let mut bytes = [0; 24];
        self.exact(&mut bytes);
        assert_eq!(&bytes, b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
        assert_eq!(self.frame(), (4, 0, 0, vec![0, 2, 0, 0, 0, 0]));
        let (kind, flags, id, _) = self.frame();
        assert_eq!((kind, flags & 4, id), (1, 4, 1));
    }
}

fn frame(kind: u8, flags: u8, stream: u8, data: &[u8]) -> Vec<u8> {
    let len = u16::try_from(data.len()).unwrap().to_be_bytes();
    let mut bytes = vec![0, len[0], len[1], kind, flags, 0, 0, 0, stream];
    bytes.extend_from_slice(data);
    bytes
}
fn settings() -> Vec<u8> {
    frame(4, 0, 0, &[])
}
fn head(payload: &[u8]) -> Vec<u8> {
    frame(1, 4, 1, payload)
}
fn end(payload: &[u8]) -> Vec<u8> {
    frame(0, 1, 1, payload)
}

fn endpoint(
    version: c_long,
    steps: usize,
    run: impl Fn(usize, &Socket) + Send + 'static,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let ctx = context(
            version,
            false,
            &format!("{}\n{}", dated("server"), dated("mid")),
            dated("server_key"),
            0,
        );
        unsafe {
            SSL_CTX_set_alpn_select_cb(ctx.0, select, ptr::null_mut());
        }
        let _signals = crate::SigpipeBlock::new();
        for i in 0..steps {
            let tcp = accept(&listener);
            let ssl = unsafe { SSL_new(ctx.0) };
            assert!(!ssl.is_null());
            let socket = Socket(ssl);
            assert_eq!(unsafe { SSL_set_fd(ssl, tcp.as_raw_fd()) }, 1);
            assert_eq!(unsafe { SSL_accept(ssl) }, 1);
            run(i, &socket);
        }
    });
    (url, worker)
}

fn configured(url: &str) -> Client {
    client_mode([url, dated("root"), "", "", ""], 1).unwrap()
}

#[test]
fn tls_and_session_isolation_with_final_headers_and_trailers() {
    let _network = network();
    for version in [TLS12, TLS13] {
        let (url, worker) = endpoint(version, 3, |i, s| {
            assert_eq!(unsafe { SSL_session_reused(s.0) }, i32::from(i == 2));
            if i != 1 {
                let mut buf = [0; 4096];
                assert!(s.read(&mut buf) > 0 && buf.starts_with(b"GET / HTTP/1.1"));
                s.write(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
            s.preface();
            s.write(
                &[
                    settings(),
                    head(b"\x08\x03103\x00\x06x-test\x04hint"),
                    head(b"\x8d\x00\x06x-test\x02ok\x00\x06x-test\x02no\x0f\x0d\x013"),
                    frame(0, 0, 1, b"a\0b"),
                    frame(1, 5, 1, b"\x00\x06x-tail\x01v"),
                ]
                .concat(),
            );
            // A SETTINGS ack may precede the TLS close_notify.
            loop {
                crate::crypto_asymmetric::clear_errors();
                let rc = s.read(&mut [0; 128]);
                if rc <= 0 {
                    assert_eq!(
                        unsafe { crate::SSL_get_error(s.0, rc) },
                        crate::SSL_ERROR_ZERO_RETURN
                    );
                    break;
                }
            }
        });
        let c = configured(&url);
        assert_eq!(get(&c, &url), 0);
        let response = send(
            &c,
            HttpRequest {
                max_response_body_bytes: 3,
                ..req(&url)
            },
        )
        .unwrap();
        assert_eq!(get(&c, &url), 0);
        drop(c);
        worker.join().unwrap();
        unsafe {
            assert_eq!(align_rt_http_resp_status(response.0), 404);
            let mut value = align_rt_http_resp_body(response.0);
            assert_eq!(crate::bytes_view(value.ptr, value.len), b"a\0b");
            assert_eq!(
                align_rt_http_resp_header(response.0, b"X-Test".as_ptr(), 6, &mut value),
                1
            );
            assert_eq!(crate::bytes_view(value.ptr, value.len), b"ok");
            assert_eq!(
                align_rt_http_resp_header(response.0, b"x-tail".as_ptr(), 6, &mut value),
                0
            );
        }
    }
}

#[test]
fn upload_flow_control_and_early_final_response() {
    let _network = network();
    let (url, worker) = endpoint(TLS13, 2, |i, s| {
        s.preface();
        if i == 1 {
            s.write(
                &[
                    settings(),
                    frame(1, 5, 1, b"\x08\x03413"),
                    frame(3, 0, 1, &[0; 4]),
                ]
                .concat(),
            );
            let mut buf = [0; 8192];
            while s.read(&mut buf) > 0 {}
            return;
        }
        s.write(&settings());
        let mut total = 0;
        loop {
            let (kind, flags, id, data) = s.frame();
            if kind != 0 {
                continue;
            }
            assert_eq!(id, 1);
            assert!(data.iter().all(|&b| b == 7));
            total += data.len();
            if flags & 1 != 0 {
                break;
            }
            if total == 65535 {
                for stream in [0, 1] {
                    s.write(&frame(8, 0, stream, &65535u32.to_be_bytes()));
                }
            }
        }
        assert_eq!(total, 100_000);
        s.write(&[head(b"\x88"), frame(7, 0, 0, &[0, 0, 0, 1, 0, 0, 0, 0])].concat());
        for _ in 0..4 {
            s.write(&frame(0, 0, 1, &[1; 16383]));
        }
        let mut windows = [false; 2];
        while windows != [true, true] {
            let (kind, _, id, _) = s.frame();
            if kind == 8 {
                windows[usize::from(id)] = true;
            }
        }
        s.write(&end(&[2; 8192]));
    });
    let c = configured(&url);
    for status in [200, 413] {
        let r = send(
            &c,
            HttpRequest {
                method: "POST".into(),
                body: vec![7; 100_000],
                body_present: true,
                ..req(&url)
            },
        )
        .unwrap();
        assert_eq!(unsafe { align_rt_http_resp_status(r.0) }, status);
        if status == 200 {
            assert_eq!(unsafe { align_rt_http_resp_body(r.0) }.len, 73724);
        }
    }
    worker.join().unwrap();
}

#[test]
fn protocol_and_body_boundaries() {
    let _network = network();
    let samples = [
        (vec![frame(1, 5, 1, b"\x89")], 0),
        (vec![head(b"\x88"), end(b"abc")], AL_HTTP_BODY_LIMIT),
        (vec![head(b"\x88\x0f\x0d\x013")], AL_HTTP_BODY_LIMIT),
        (vec![head(b"\x88\x0f\x0d\x011"), end(b"")], AL_INVALID),
        (vec![head(b"\x88"), frame(3, 0, 1, &[0; 4])], AL_INVALID),
        (vec![frame(7, 0, 0, &[0; 8])], AL_INVALID),
        (vec![head(b"\x88"), frame(0, 0, 1, b"x")], AL_INVALID),
        (vec![frame(1, 5, 1, b"\x08\x03101")], AL_INVALID),
        (vec![frame(1, 5, 1, b"\x08\x03103")], AL_INVALID),
        (vec![frame(1, 5, 1, b"\x88\x00\x01x\x01\xff")], AL_INVALID),
        (vec![frame(1, 5, 1, b"\x88\x00\x03x y\x01v")], AL_INVALID),
        (
            vec![head(b"\x88"), frame(1, 5, 1, b"\x0f\x0d\x010")],
            AL_INVALID,
        ),
        (vec![head(b"\x89"), end(b"z")], AL_INVALID),
        (
            vec![frame(
                1,
                5,
                1,
                &[vec![0x88], b"\x00\x01a\x01x".repeat(128)].concat(),
            )],
            0,
        ),
        (
            vec![frame(
                1,
                5,
                1,
                &[vec![0x88], b"\x00\x01a\x01x".repeat(129)].concat(),
            )],
            AL_INVALID,
        ),
    ];
    let expected: Vec<_> = samples.iter().map(|(_, code)| *code).collect();
    let (url, worker) = endpoint(TLS13, samples.len(), move |i, s| {
        s.preface();
        s.write(&[settings(), samples[i].0.concat()].concat());
    });
    let c = configured(&url);
    unsafe { &*c.0 }
        .max_response_body_bytes
        .store(2, std::sync::atomic::Ordering::Relaxed);
    for (index, status) in expected.iter().enumerate() {
        let got = send(
            &c,
            HttpRequest {
                max_response_body_bytes: 8,
                ..req(&url)
            },
        );
        assert_eq!(got.err().unwrap_or(0), *status, "sample {index}");
    }
    worker.join().unwrap();
}

#[test]
fn strict_alpn_trust_expiry_and_stalled_response() {
    let _network = network();
    let peer = serve(2, &[], false);
    for (root, status) in [("root", AL_INVALID), ("other_root", AL_DENIED)] {
        let c = client([&peer.url, fixture(root), "", "", ""]).unwrap();
        assert_eq!(send(&c, req(&peer.url)).err(), Some(status));
    }
    assert_eq!(peer.handle.join().unwrap(), vec![None, None]);
    let (url, worker) = endpoint(TLS13, 2, |i, s| {
        if i == 1 {
            s.preface();
        }
        assert!(s.read(&mut [0; 24]) <= 0);
    });
    let c = client_mode(
        [
            &url,
            dated("root"),
            dated("client_short"),
            dated("client_key"),
            "",
        ],
        1,
    )
    .unwrap();
    clock(&c, &[(2_208_988_800, 1)]);
    assert_eq!(send(&c, req(&url)).err(), Some(AL_DENIED));
    let c = configured(&url);
    assert_eq!(
        send(
            &c,
            HttpRequest {
                timeout_ns: 250_000_000,
                ..req(&url)
            }
        )
        .err(),
        Some(AL_TIMEOUT)
    );
    worker.join().unwrap();
}

#[test]
fn bodyless_lengths_and_wire_work() {
    let _network = network();
    let samples = [
        ("HEAD", b"\x88\x0f\x0d\x019".as_slice(), 0),
        ("GET", b"\x8b\x0f\x0d\x019", 0),
        ("GET", b"\x89\x0f\x0d\x010", 0),
        ("GET", b"\x88\x0f\x0d\x139223372036854775808", AL_INVALID),
        ("GET", b"\x88\x0f\x0d\x011\x0f\x0d\x011", AL_INVALID),
    ];
    let (url, worker) = endpoint(TLS13, samples.len() + 1, move |i, s| {
        s.preface();
        if let Some((_, response, _)) = samples.get(i) {
            s.write(&[settings(), frame(1, 5, 1, response)].concat());
            return;
        }
        s.write(&settings());
        // Ignored extensions consume the wire budget even with no application body.
        // Include a valid final response after the excess to catch an absent limit.
        let ignored = frame(0xfe, 0, 0, &[0; 16_375]);
        for _ in 0..512 {
            s.write(&ignored);
        }
        let last = frame(1, 5, 1, b"\x88");
        unsafe {
            SSL_write(
                s.0,
                last.as_ptr().cast(),
                i32::try_from(last.len()).unwrap(),
            );
        }
    });
    let c = configured(&url);
    for (method, _, status) in samples {
        let got = send(
            &c,
            HttpRequest {
                method: method.into(),
                max_response_body_bytes: 1,
                ..req(&url)
            },
        );
        assert_eq!(got.err().unwrap_or(0), status, "{method}");
    }
    assert_eq!(
        send(
            &c,
            HttpRequest {
                max_response_body_bytes: 1,
                ..req(&url)
            }
        )
        .err(),
        Some(AL_INVALID)
    );
    worker.join().unwrap();
}
