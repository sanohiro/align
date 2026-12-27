//! Blocking filesystem Unix streams. No operation unlinks the socket name.
use super::{
    AL_INVALID, LISTEN_BACKLOG, TcpConn, TcpListener, accept_errno_is_noise, io_error_to_status,
};
use std::io;
use std::mem::{self, offset_of};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::ptr;

type Address = (libc::sockaddr_un, libc::socklen_t);

/// The caller guarantees readability for admitted lengths only.
unsafe fn address(path: *const u8, len: i64) -> Result<Address, i32> {
    // SAFETY: the C address consists entirely of integers and byte arrays.
    let mut addr: libc::sockaddr_un = unsafe { mem::zeroed() };
    let n = usize::try_from(len).map_err(|_| AL_INVALID)?;
    if path.is_null() || n == 0 || n >= addr.sun_path.len() {
        return Err(AL_INVALID);
    }
    let bytes = unsafe { std::slice::from_raw_parts(path, n) };
    if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
        return Err(AL_INVALID);
    }
    let size = offset_of!(libc::sockaddr_un, sun_path) + n + 1;
    addr.sun_family = libc::sa_family_t::try_from(libc::AF_UNIX).map_err(|_| AL_INVALID)?;
    #[cfg(target_os = "macos")]
    {
        addr.sun_len = u8::try_from(size).map_err(|_| AL_INVALID)?;
    }
    // Leave the terminator in the pre-zeroed tail.
    unsafe { ptr::copy_nonoverlapping(path, addr.sun_path.as_mut_ptr().cast(), n) };
    Ok((
        addr,
        libc::socklen_t::try_from(size).map_err(|_| AL_INVALID)?,
    ))
}

fn check(rc: i32) -> io::Result<()> {
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn prepare(fd: OwnedFd, setup: impl FnOnce(i32) -> io::Result<()>) -> io::Result<OwnedFd> {
    setup(fd.as_raw_fd())?;
    Ok(fd)
}

fn close_on_exec(fd: i32) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        // Both socket and accept4 set this atomically.
        let _ = fd;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        check(flags)?;
        check(unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) })
    }
}

fn stream_socket() -> io::Result<OwnedFd> {
    #[cfg(target_os = "linux")]
    let kind = libc::SOCK_STREAM | libc::SOCK_CLOEXEC;
    #[cfg(not(target_os = "linux"))]
    let kind = libc::SOCK_STREAM;
    let fd = unsafe { libc::socket(libc::AF_UNIX, kind, 0) };
    check(fd)?;
    // SAFETY: socket returned a new fd. Own it before any fallible setup.
    prepare(unsafe { OwnedFd::from_raw_fd(fd) }, close_on_exec)
}

fn bind(addr: &Address, listen: impl FnOnce(i32) -> io::Result<()>) -> io::Result<OwnedFd> {
    let fd = stream_socket()?;
    check(unsafe { libc::bind(fd.as_raw_fd(), ptr::from_ref(&addr.0).cast(), addr.1) })?;
    prepare(fd, listen)
}

fn accept(listener: i32) -> io::Result<OwnedFd> {
    loop {
        #[cfg(target_os = "linux")]
        let fd = unsafe {
            libc::accept4(
                listener,
                ptr::null_mut(),
                ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            )
        };
        #[cfg(not(target_os = "linux"))]
        let fd = unsafe { libc::accept(listener, ptr::null_mut(), ptr::null_mut()) };
        if fd >= 0 {
            return prepare(unsafe { OwnedFd::from_raw_fd(fd) }, close_on_exec);
        }
        let error = io::Error::last_os_error();
        if !accept_errno_is_noise(&error) {
            return Err(error);
        }
    }
}

unsafe fn publish<T>(out: *mut *mut T, open: impl FnOnce() -> Result<T, i32>) -> i32 {
    if out.is_null() {
        return AL_INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    match open() {
        Ok(handle) => {
            unsafe { out.write(Box::into_raw(Box::new(handle))) };
            0
        }
        Err(status) => status,
    }
}

/// Open a connected stream. Its fd shell uses the existing stream reader, writer and free calls.
///
/// # Safety
/// For an admitted positive length, a non-null path must be readable for that length.
/// A non-null out must point to fresh, aligned, writable storage disjoint from the input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_unix_connect(
    path: *const u8,
    len: i64,
    out: *mut *mut TcpConn,
) -> i32 {
    let open = || {
        let (addr, size) = unsafe { address(path, len) }?;
        let fd = stream_socket().map_err(|e| io_error_to_status(&e))?;
        check(unsafe { libc::connect(fd.as_raw_fd(), ptr::from_ref(&addr).cast(), size) })
            .map_err(|e| io_error_to_status(&e))?;
        Ok(TcpConn {
            fd: fd.into_raw_fd(),
        })
    };
    unsafe { publish(out, open) }
}

/// Bind a new listener without replacing any directory entry.
///
/// # Safety
/// Same path and output contract as [`align_rt_unix_connect`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_unix_listen(
    path: *const u8,
    len: i64,
    out: *mut *mut TcpListener,
) -> i32 {
    let open = || {
        let addr = unsafe { address(path, len) }?;
        let fd = bind(&addr, |fd| {
            check(unsafe { libc::listen(fd, LISTEN_BACKLOG) })
        })
        .map_err(|e| io_error_to_status(&e))?;
        Ok(TcpListener {
            fd: fd.into_raw_fd(),
        })
    };
    unsafe { publish(out, open) }
}

/// Accept an independent stream without TCP options.
///
/// # Safety
/// The listener is null or a live Unix listener for the call. A non-null out must
/// point to fresh, aligned, writable storage disjoint from the input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_unix_accept(
    listener: *const TcpListener,
    out: *mut *mut TcpConn,
) -> i32 {
    let open = || {
        let listener = unsafe { listener.as_ref() }.ok_or(AL_INVALID)?;
        let fd = accept(listener.fd).map_err(|e| io_error_to_status(&e))?;
        Ok(TcpConn {
            fd: fd.into_raw_fd(),
        })
    };
    unsafe { publish(out, open) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{align_rt_tcp_conn_free, align_rt_tcp_listener_free};
    use std::fs;
    use std::os::unix::{fs::FileTypeExt, net::UnixStream};

    #[test]
    fn address_and_failure_boundaries() {
        let limit = if cfg!(target_os = "macos") { 104 } else { 108 };
        let bytes = vec![b'x'; limit];
        let max = i64::try_from(limit - 1).unwrap();
        let (addr, size) = unsafe { address(bytes.as_ptr(), max) }.unwrap();
        assert_eq!(addr.sun_path[limit - 1], 0);
        assert_eq!(
            usize::try_from(size).unwrap(),
            mem::size_of::<libc::sockaddr_un>()
        );
        #[cfg(target_os = "macos")]
        assert_eq!(u32::from(addr.sun_len), size);
        assert!(unsafe { address(ptr::null(), 1) }.is_err());
        for (path, n) in [
            (bytes.as_slice(), max + 1),
            (b"", -1),
            (b"", 0),
            (b"", i64::MAX),
            (b"a\0b", 3),
            (b"\0abc", 4),
            (b"\xff", 1),
        ] {
            let mut out = ptr::dangling_mut();
            assert_eq!(
                unsafe { align_rt_unix_connect(path.as_ptr(), n, &mut out) },
                AL_INVALID
            );
            assert!(out.is_null());
        }
        let mut out = ptr::dangling_mut();
        unsafe {
            assert_eq!(align_rt_unix_accept(ptr::null(), &mut out), AL_INVALID);
            assert!(out.is_null());
            assert_eq!(
                align_rt_unix_listen(ptr::null(), 0, ptr::null_mut()),
                AL_INVALID
            );
        }
        let (fd, peer) = UnixStream::pair().unwrap();
        let err = prepare(fd.into(), |_| Err(io::Error::from_raw_os_error(libc::EIO))).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EIO));
        peer.set_nonblocking(true).unwrap();
        assert_eq!(std::io::Read::read(&mut &peer, &mut [0]).unwrap(), 0);
    }

    #[test]
    fn filesystem_names_and_independent_owners() {
        let root = format!(
            "/tmp/align-unix-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        fs::create_dir(&root).unwrap();
        let path = format!("{root}/入力");
        let p = path.as_ptr();
        let n = i64::try_from(path.len()).unwrap();
        let mut l = ptr::null_mut();
        let mut client = ptr::null_mut();
        let mut server = ptr::null_mut();
        unsafe {
            assert_eq!(
                align_rt_unix_connect(p, n, &mut client),
                crate::AL_NOT_FOUND
            );
            fs::write(&path, b"keep").unwrap();
            assert_ne!(align_rt_unix_listen(p, n, &mut l), 0);
            assert!(l.is_null());
            assert_eq!(fs::read(&path).unwrap(), b"keep");
            fs::remove_file(&path).unwrap();
            let addr = address(p, n).unwrap();
            assert!(bind(&addr, |_| Err(io::Error::from_raw_os_error(libc::EIO))).is_err());
            assert!(fs::metadata(&path).unwrap().file_type().is_socket());
            fs::remove_file(&path).unwrap();
            assert_eq!(align_rt_unix_listen(p, n, &mut l), 0);
            let mut other = ptr::null_mut();
            assert_ne!(align_rt_unix_listen(p, n, &mut other), 0);
            assert!(other.is_null());
            for _ in 0..2 {
                assert_eq!(align_rt_unix_connect(p, n, &mut client), 0);
                assert_eq!(align_rt_unix_accept(l, &mut server), 0);
                for fd in [(*l).fd, (*server).fd, (*client).fd] {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
                }
                align_rt_tcp_conn_free(client);
                let writer = crate::align_rt_tcp_conn_writer(server);
                assert_ne!(crate::align_rt_io_writer_write(writer, b"x".as_ptr(), 1), 0);
                crate::align_rt_io_writer_free(writer);
                align_rt_tcp_conn_free(server);
            }
            align_rt_tcp_listener_free(l);
            assert!(fs::metadata(&path).unwrap().file_type().is_socket());
            fs::remove_file(&path).unwrap();
            assert_eq!(align_rt_unix_listen(p, n, &mut l), 0);
            fs::remove_file(&path).unwrap();
            fs::write(&path, b"replacement").unwrap();
            align_rt_tcp_listener_free(l);
            assert_eq!(fs::read(&path).unwrap(), b"replacement");
        }
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
