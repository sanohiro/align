//! Primitive output has no userspace buffer. A process-local lock protects a
//! whole record, even when it takes multiple writes. Independent fd writers
//! (including std.io) have their own synchronization, as before.

static mut PRINT_LOCK: libc::pthread_mutex_t = libc::PTHREAD_MUTEX_INITIALIZER;

pub(super) fn line(bytes: &[u8]) {
    write_record(libc::STDOUT_FILENO, bytes, true);
}

pub(super) fn complete(bytes: &[u8]) {
    write_record(libc::STDOUT_FILENO, bytes, false);
}

fn write_record(fd: libc::c_int, bytes: &[u8], append_lf: bool) {
    write_locked(
        bytes,
        append_lf,
        usize::try_from(i32::MAX).unwrap_or(usize::MAX),
        |data, newline| {
            let n = if newline {
                let pieces = [
                    libc::iovec {
                        iov_base: data.as_ptr().cast_mut().cast(),
                        iov_len: data.len(),
                    },
                    libc::iovec {
                        iov_base: b"\n".as_ptr().cast_mut().cast(),
                        iov_len: 1,
                    },
                ];
                // SAFETY: writev only reads these two live ranges, never retains
                // them, and their aggregate length is bounded by drain.
                unsafe { libc::writev(fd, pieces.as_ptr(), 2) }
            } else {
                // SAFETY: bounded, initialized range borrowed only for this write.
                unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) }
            };
            if let Ok(written) = usize::try_from(n) {
                return Ok(written);
            }
            // SAFETY: errno is thread-local and read immediately on failure.
            #[cfg(target_os = "linux")]
            let error = unsafe { *libc::__errno_location() };
            #[cfg(target_os = "macos")]
            let error = unsafe { *libc::__error() };
            Err(error)
        },
    );
}

fn write_locked(
    bytes: &[u8],
    append_lf: bool,
    limit: usize,
    write: impl FnMut(&[u8], bool) -> Result<usize, i32>,
) {
    // SAFETY: a statically initialized, immovable mutex with process lifetime.
    // Only pthread accesses its storage. No reference to the mutex is formed.
    let mutex = &raw mut PRINT_LOCK;
    if unsafe { libc::pthread_mutex_lock(mutex) } != 0 {
        return;
    }
    // Every failure returns from drain to this point. No allocation, panic,
    // user callback or recursive print can occur while holding the lock.
    drain(bytes, append_lf, limit, write);
    // SAFETY: this thread acquired the lock above and has not released it.
    unsafe { libc::pthread_mutex_unlock(mutex) };
}

fn drain(
    mut payload: &[u8],
    append_lf: bool,
    limit: usize,
    mut write: impl FnMut(&[u8], bool) -> Result<usize, i32>,
) {
    while append_lf || !payload.is_empty() {
        let data = payload.get(..limit).unwrap_or(payload);
        // Reserve the final vector only if its byte fits the OS count limit.
        // When a short write ends exactly at the payload, retry with just LF.
        let newline = append_lf && data.len() < limit;
        match write(data, newline) {
            Err(libc::EINTR) => {}
            Ok(0) | Err(_) => return,
            Ok(n) if n > data.len() => return, // LF written, or impossible count
            Ok(n) => {
                let Some(rest) = payload.get(n..) else { return };
                payload = rest;
            }
        }
    }
}

// At most twenty digits, including for unsigned_abs(i64::MIN), plus a sign.
pub(super) fn decimal(storage: &mut [u8; 22], mut value: u64, negative: bool) -> &[u8] {
    storage[21] = b'\n';
    let mut slots = storage[..21].iter_mut().rev();
    for slot in slots.by_ref() {
        *slot = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    if negative && let Some(slot) = slots.next() {
        *slot = b'-';
    }
    let start = slots.len();
    storage.get(start..).unwrap_or_default()
}

#[cfg(test)]
mod print_line_tests {
    use super::*;

    #[test]
    fn decimal_extrema_and_digit_boundaries() {
        let mut scratch = [0; 22];
        let mut check = |value: u64| {
            assert_eq!(
                decimal(&mut scratch, value, false),
                format!("{value}\n").as_bytes()
            );
            let x = i64::from_ne_bytes(value.to_ne_bytes());
            assert_eq!(
                decimal(&mut scratch, x.unsigned_abs(), x < 0),
                format!("{x}\n").as_bytes()
            );
        };
        check(u64::MAX);
        check(i64::MIN.unsigned_abs());
        for power in 0..=19 {
            let v = 10u64.pow(power);
            for n in [v - 1, v, v + 1] {
                check(n);
                check(n.wrapping_neg());
            }
        }
        let mut state = 1u64;
        for _ in 0..4096 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            check(state);
        }
    }

    #[test]
    fn short_writes_never_lose_or_duplicate_the_terminator() {
        for payload in [&b""[..], b"a", b"ab\0cd\nef"] {
            for limit in 1..=10 {
                for width in 1..=limit {
                    let mut delivered = Vec::new();
                    let mut interrupted = false;
                    drain(payload, true, limit, |data, lf| {
                        assert!(data.len() + usize::from(lf) <= limit);
                        if !interrupted {
                            interrupted = true;
                            return Err(libc::EINTR);
                        }
                        let part = data.len().min(width);
                        delivered.extend_from_slice(&data[..part]);
                        if lf && part < width {
                            delivered.push(b'\n');
                            Ok(part + 1)
                        } else {
                            Ok(part)
                        }
                    });
                    assert_eq!(delivered, [payload, b"\n"].concat());
                }
            }
        }
        let mut delivered = Vec::new();
        drain(b"12\n", false, 2, |data, lf| {
            assert!(!lf);
            delivered.push(data[0]);
            Ok(1)
        });
        assert_eq!(delivered, b"12\n");
        for outcome in [Err(libc::EPIPE), Err(libc::EAGAIN), Ok(0), Ok(100)] {
            let mut calls = 0;
            drain(b"abc", true, 3, |_, _| {
                calls += 1;
                assert_eq!(calls, 1);
                outcome
            });
            assert_eq!(calls, 1);
        }
    }

    #[test]
    #[cfg(feature = "alloc-count")]
    fn full_lines_survive_contention_and_a_failed_descriptor() {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        use std::os::unix::net::UnixStream;
        let Some(_guard) = crate::allocation_test::enter() else {
            return;
        };
        write_record(-1, b"bad fd", false);
        // Force separate transfers and synchronize a competitor at every
        // boundary, including the payload/LF split. No scheduler assumptions.
        let mut pieces = Vec::new();
        write_locked(b"abcd", true, 2, |bytes, lf| {
            let status = std::thread::spawn(|| {
                // SAFETY: the process mutex is live throughout this test.
                let mutex = &raw mut PRINT_LOCK;
                let rc = unsafe { libc::pthread_mutex_trylock(mutex) };
                if rc == 0 {
                    // SAFETY: undo an unexpected acquisition on this thread.
                    unsafe { libc::pthread_mutex_unlock(mutex) };
                }
                rc
            })
            .join()
            .unwrap();
            assert_eq!(status, libc::EBUSY);
            pieces.push((bytes.to_vec(), lf));
            Ok(bytes.len() + usize::from(lf))
        });
        assert_eq!(
            pieces,
            [
                (b"ab".to_vec(), false),
                (b"cd".to_vec(), false),
                (vec![], true)
            ]
        );
        let before = crate::align_rt_alloc_count();
        let (mut reader, writer) = UnixStream::pair().unwrap();
        let sink = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).unwrap();
            bytes
        });
        const LEN: usize = 300_000;
        std::thread::scope(|s| {
            for c in b'a'..=b'd' {
                let fd = writer.as_raw_fd();
                s.spawn(move || write_record(fd, &vec![c; LEN], true));
            }
        });
        drop(writer);
        let bytes = sink.join().unwrap();
        assert_eq!(bytes.len(), 4 * (LEN + 1));
        let mut ids = Vec::new();
        for line in bytes.chunks_exact(LEN + 1) {
            ids.push(line[0]);
            assert!(line[..LEN].iter().all(|b| *b == line[0]));
            assert_eq!(line[LEN], b'\n');
        }
        ids.sort_unstable();
        assert_eq!(ids, b"abcd");
        assert_eq!(crate::align_rt_alloc_count(), before);
    }
}
