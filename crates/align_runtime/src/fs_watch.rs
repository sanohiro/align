//! Blocking, non-recursive observation of a retained directory. Native events wake a
//! reconciliation scan. Only completed observations supply names or change kinds.
use super::*;
use std::collections::BTreeMap;

const CREATED: u32 = 0;
const MODIFIED: u32 = 1;
const REMOVED: u32 = 2;
const WAIT_MS: i32 = 250;

#[repr(C)]
pub struct Event {
    path: AlignStr,
    kind: u32,
}

type Snapshot = BTreeMap<Vec<u8>, Metadata>;

fn check_root(root: &Directory) -> Result<(), i32> {
    if beneath_stat_fd(root.fd.0)?.st_nlink == 0 {
        return Err(AL_NOT_FOUND);
    }
    Ok(())
}

fn scan(root: &Directory) -> Result<Snapshot, i32> {
    check_root(root)?;
    let mut cursor = open_cursor(root)?;
    let mut current = Snapshot::new();
    while let Some(name) = cursor.read_name()? {
        let stat = match beneath_stat_at(root.fd.0, name.as_ptr()) {
            Err(AL_NOT_FOUND) => continue,
            other => other?,
        };
        let mut observation = metadata(&stat)?;
        if beneath_is_dir(&stat) {
            // Changes to grandchildren can update all of these fields.
            observation = Metadata {
                device: observation.device,
                inode: observation.inode,
                mode: observation.mode,
                kind: observation.kind,
                ..Metadata::default()
            };
        }
        current.insert(name.to_bytes().to_vec(), observation);
    }
    check_root(root)?;
    Ok(current)
}

struct Watcher {
    hints: BeneathFd,
    root: Directory,
    previous: Snapshot,
    pending: BTreeMap<Vec<u8>, u32>,
    terminal: Option<i32>,
}

impl Watcher {
    fn open(root: Directory) -> Result<Self, i32> {
        let hints = native::register(root.fd.0)?;
        let previous = scan(&root)?;
        Ok(Self {
            hints,
            root,
            previous,
            pending: BTreeMap::new(),
            terminal: None,
        })
    }

    fn reconcile(&mut self) -> Result<(), i32> {
        let current = scan(&self.root)?;
        let mut previous = core::mem::replace(&mut self.previous, current);
        for (name, entry) in &self.previous {
            let kind = match previous.remove(name) {
                None => CREATED,
                Some(old) if old != *entry => MODIFIED,
                Some(_) => continue,
            };
            self.pending.insert(name.clone(), kind);
        }
        self.pending
            .extend(previous.into_keys().map(|name| (name, REMOVED)));
        Ok(())
    }

    fn next(&mut self) -> Result<Event, i32> {
        if let Some(error) = self.terminal {
            return Err(error);
        }
        if self.pending.is_empty() {
            self.reconcile()?;
        }
        loop {
            if let Some((name, kind)) = self.pending.pop_first() {
                return Ok(Event {
                    path: copy_name(&name)?,
                    kind,
                });
            }
            native::wait(self.hints.0)?;
            self.reconcile()?;
        }
    }
}

/// # Safety
/// The path has len readable bytes and out is fresh, disjoint, writable owner scratch.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_fs_watch(
    path: *const u8,
    len: i64,
    out: *mut *mut c_void,
) -> i32 {
    status((|| {
        unsafe { prepare(&[Output::typed(out)], None, Some((path, len)))? };
        let path = unsafe { abi_beneath_path_impl(path, len, true, true)? };
        let watcher = Watcher::open(open_directory(&path)?)?;
        unsafe { out.write(Box::into_raw(Box::new(watcher)).cast()) };
        Ok(())
    })())
}

/// # Safety
/// The watcher is live and exclusive. The output is fresh, disjoint event scratch.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_fs_watcher_next(owner: *mut c_void, out: *mut Event) -> i32 {
    status((|| {
        let owner = owner.cast::<Watcher>();
        unsafe { prepare(&[Output::typed(out)], owner_extent(owner), None)? };
        let watcher = unsafe { &mut *owner };
        let event = watcher
            .next()
            .inspect_err(|error| watcher.terminal = Some(*error))?;
        unsafe { out.write(event) };
        Ok(())
    })())
}

/// # Safety
/// Owner is null or one exclusive live watcher, released exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_fs_watcher_free(owner: *mut c_void) {
    if !owner.is_null() {
        unsafe { drop(Box::from_raw(owner.cast::<Watcher>())) };
    }
}

fn last_error() -> i32 {
    io_error_to_status(&std::io::Error::last_os_error())
}

fn wait_error(nonblocking: bool) -> Result<(), i32> {
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::Interrupted
        || (nonblocking && error.kind() == std::io::ErrorKind::WouldBlock)
    {
        Ok(())
    } else {
        Err(io_error_to_status(&error))
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;

    const MASK: u32 = libc::IN_ONLYDIR
        | libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_MODIFY
        | libc::IN_ATTRIB
        | libc::IN_CLOSE_WRITE
        | libc::IN_MOVE_SELF
        | libc::IN_DELETE_SELF;

    pub(super) fn register(root: i32) -> Result<BeneathFd, i32> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(last_error());
        }
        let hints = BeneathFd(fd);
        // Follow only the process's own live descriptor, never the caller's original spelling.
        let path =
            std::ffi::CString::new(format!("/proc/self/fd/{root}")).map_err(|_| AL_INVALID)?;
        if unsafe { libc::inotify_add_watch(fd, path.as_ptr(), MASK) } < 0 {
            return Err(last_error());
        }
        Ok(hints)
    }

    pub(super) fn readiness(flags: i16) -> Result<(), i32> {
        if flags & libc::POLLNVAL != 0 {
            Err(AL_CODE + libc::EBADF)
        } else if flags & (libc::POLLERR | libc::POLLHUP) != 0 || flags & libc::POLLIN == 0 {
            Err(AL_CODE + libc::EIO)
        } else {
            Ok(())
        }
    }

    pub(super) fn wait(fd: i32) -> Result<(), i32> {
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        match unsafe { libc::poll(&mut poll, 1, WAIT_MS) } {
            -1 => return wait_error(false),
            0 => return Ok(()),
            _ => readiness(poll.revents)?,
        }
        // One bounded read per scan, including overflow hints. Continuous changes cannot
        // postpone reconciliation by keeping the native queue nonempty.
        let mut hints = [0u8; 4096];
        match unsafe { libc::read(fd, hints.as_mut_ptr().cast(), hints.len()) } {
            -1 => wait_error(true),
            0 => Err(AL_CODE + libc::EIO),
            _ => Ok(()),
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;

    pub(super) fn register(root: i32) -> Result<BeneathFd, i32> {
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return Err(last_error());
        }
        let hints = BeneathFd(fd);
        os_status(unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) })?;
        let mut change: libc::kevent = unsafe { core::mem::zeroed() };
        change.ident = usize::try_from(root).map_err(|_| AL_INVALID)?;
        change.filter = libc::EVFILT_VNODE;
        change.flags = libc::EV_ADD | libc::EV_ENABLE | libc::EV_CLEAR;
        change.fflags = libc::NOTE_WRITE
            | libc::NOTE_ATTRIB
            | libc::NOTE_RENAME
            | libc::NOTE_DELETE
            | libc::NOTE_REVOKE;
        os_status(unsafe {
            libc::kevent(fd, &change, 1, core::ptr::null_mut(), 0, core::ptr::null())
        })?;
        Ok(hints)
    }

    pub(super) fn readiness(flags: u16, notes: u32, data: isize) -> Result<(), i32> {
        if flags & libc::EV_ERROR != 0 {
            let errno = i32::try_from(data)
                .ok()
                .filter(|value| *value > 0)
                .ok_or(AL_INVALID)?;
            Err(io_error_to_status(&std::io::Error::from_raw_os_error(
                errno,
            )))
        } else if notes & libc::NOTE_REVOKE != 0 {
            Err(AL_CODE + libc::EIO)
        } else if notes & libc::NOTE_DELETE != 0 {
            Err(AL_NOT_FOUND)
        } else if flags & libc::EV_EOF != 0 {
            Err(AL_CODE + libc::EIO)
        } else {
            Ok(())
        }
    }

    pub(super) fn wait(fd: i32) -> Result<(), i32> {
        let mut hint: libc::kevent = unsafe { core::mem::zeroed() };
        let timeout = libc::timespec {
            tv_sec: 0,
            tv_nsec: i64::from(WAIT_MS) * 1_000_000,
        };
        match unsafe { libc::kevent(fd, core::ptr::null(), 0, &mut hint, 1, &timeout) } {
            -1 => wait_error(false),
            0 => Ok(()),
            _ => readiness(hint.flags, hint.fflags, hint.data),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::FileFixtureDir;
    use std::fs;
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    use std::path::{Path, PathBuf};

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    struct Live(*mut c_void);
    impl Drop for Live {
        fn drop(&mut self) {
            unsafe { align_rt_fs_watcher_free(self.0) }
        }
    }
    impl Live {
        fn open(path: &Path) -> Result<Self, i32> {
            let bytes = path.as_os_str().as_bytes();
            let mut owner = core::ptr::null_mut();
            let len = i64::try_from(bytes.len()).map_err(|_| AL_INVALID)?;
            let result = unsafe { align_rt_fs_watch(bytes.as_ptr(), len, &mut owner) };
            if result != 0 {
                assert!(owner.is_null());
                return Err(result);
            }
            assert!(!owner.is_null());
            Ok(Self(owner))
        }
        fn get(&mut self) -> &mut Watcher {
            unsafe { &mut *self.0.cast() }
        }
        fn event(&mut self) -> Result<(Vec<u8>, u32), i32> {
            let mut event = core::mem::MaybeUninit::<Event>::uninit();
            let result = unsafe { align_rt_fs_watcher_next(self.0, event.as_mut_ptr()) };
            if result != 0 {
                return Err(result);
            }
            let event = unsafe { event.assume_init() };
            let len = usize::try_from(event.path.len).map_err(|_| AL_INVALID)?;
            let path = unsafe { core::slice::from_raw_parts(event.path.ptr, len) }.to_vec();
            unsafe { align_rt_free(event.path.ptr.cast_mut()) };
            Ok((path, event.kind))
        }
    }

    fn fixture(tag: &str) -> std::io::Result<(FileFixtureDir, PathBuf)> {
        let fixture = FileFixtureDir::new(tag);
        let path = fixture.0.canonicalize()?.join("watched");
        fs::create_dir(&path)?;
        Ok((fixture, path))
    }

    #[test]
    fn layout_and_admission() -> TestResult {
        assert_eq!((size_of::<Event>(), align_of::<Event>()), (24, 8));
        assert_eq!(core::mem::offset_of!(Event, path), 0);
        assert_eq!(core::mem::offset_of!(Event, kind), 16);
        let (fixture, root) = fixture("watch-admission")?;
        symlink(&root, fixture.0.join("link"))?;
        let link = fixture.0.canonicalize()?.join("link");
        for path in [
            link.as_path(),
            Path::new("../root"),
            Path::new("a\0b"),
            Path::new(std::ffi::OsStr::from_bytes(b"bad-\xff")),
        ] {
            assert_eq!(Live::open(path).err(), Some(AL_INVALID));
        }
        let mut live = Live::open(&root).map_err(|_| "open")?;
        let mut marker = 17usize;
        let input = core::ptr::addr_of_mut!(marker);
        assert_eq!(
            unsafe { align_rt_fs_watch(input.cast(), 1, input.cast()) },
            AL_INVALID
        );
        assert_eq!(marker, 17);
        fs::write(root.join("new"), b"")?;
        assert_eq!(live.get().reconcile(), Ok(()));
        assert_eq!(live.get().pending.len(), 1);
        assert_eq!(
            unsafe { align_rt_fs_watcher_next(live.0, live.0.cast()) },
            AL_INVALID
        );
        assert_eq!(
            unsafe { align_rt_fs_watcher_next(live.0, core::ptr::null_mut()) },
            AL_INVALID
        );
        assert_eq!(live.get().pending.len(), 1);
        assert_eq!(live.event(), Ok((b"new".to_vec(), CREATED)));
        unsafe { align_rt_fs_watcher_free(core::ptr::null_mut()) };
        Ok(())
    }

    #[test]
    fn retained_differences() -> TestResult {
        let (_fixture, root) = fixture("watch-differences")?;
        fs::create_dir(root.join("dir"))?;
        fs::write(root.join("old"), b"x")?;
        fs::write(root.join("same"), b"first")?;
        let mut live = Live::open(&root).map_err(|_| "open")?;
        let retained = root.with_file_name("renamed");
        fs::rename(&root, &retained)?;
        fs::create_dir(&root)?;
        fs::write(root.join("ignored"), b"")?;
        fs::write(retained.join("dir/nested"), b"")?;
        fs::write(retained.join("transient"), b"")?;
        fs::remove_file(retained.join("transient"))?;
        assert_eq!(live.get().reconcile(), Ok(()));
        assert!(live.get().pending.is_empty());
        fs::rename(retained.join("old"), retained.join("added"))?;
        fs::write(root.join("replacement"), b"second")?;
        fs::rename(root.join("replacement"), retained.join("same"))?;
        symlink("dir/nested", retained.join("link"))?;
        assert_eq!(live.get().reconcile(), Ok(()));
        let events = [
            ("added", CREATED),
            ("link", CREATED),
            ("old", REMOVED),
            ("same", MODIFIED),
        ];
        assert_eq!(live.get().pending.len(), events.len());
        for (name, kind) in events {
            assert_eq!(live.event(), Ok((name.as_bytes().to_vec(), kind)));
        }
        fs::write(retained.join("dir/nested"), b"ignored")?;
        fs::write(retained.join("same"), b"different size")?;
        assert_eq!(live.get().reconcile(), Ok(()));
        assert_eq!(live.get().pending.len(), 1);
        assert_eq!(live.event(), Ok((b"same".to_vec(), MODIFIED)));
        #[cfg(target_os = "linux")]
        {
            let raw = b"\xff\xfe";
            fs::write(retained.join(std::ffi::OsStr::from_bytes(raw)), b"raw")?;
            assert_eq!(live.get().reconcile(), Ok(()));
            assert_eq!(live.get().pending.len(), 1);
            assert_eq!(live.event(), Ok((raw.to_vec(), CREATED)));
        }
        Ok(())
    }

    #[test]
    fn failures_and_cleanup() -> TestResult {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                FAILURE.with(|slot| slot.set(None));
            }
        }
        let _reset = Reset;
        let (_fixture, root) = fixture("watch-failures")?;
        let mut live = Live::open(&root).map_err(|_| "open")?;
        for failure in [
            Failure::CursorOpen,
            Failure::CursorStat,
            Failure::CursorStream,
            Failure::CursorRead,
        ] {
            FAILURE.with(|slot| slot.set(Some(failure)));
            assert_eq!(Live::open(&root).err(), Some(AL_CODE + libc::EIO));
        }
        let mut event: Event = unsafe { core::mem::zeroed() };
        event.kind = 123;
        assert_eq!(
            unsafe { align_rt_fs_watcher_next(live.0, &mut event) },
            AL_CODE + libc::EIO
        );
        assert!(event.path.ptr.is_null());
        assert_eq!((event.path.len, event.kind), (0, 0));
        FAILURE.with(|slot| slot.set(None));
        fs::write(root.join("after-failure"), b"")?;
        assert_eq!(live.event(), Err(AL_CODE + libc::EIO));
        fs::remove_file(root.join("after-failure"))?;
        let mut deleted = Live::open(&root).map_err(|_| "open")?;
        fs::remove_dir(root)?;
        // APFS retains a positive link count on an unlinked, open directory.
        // The vnode deletion hint carries the terminal observation there.
        #[cfg(target_os = "linux")]
        assert_eq!(deleted.get().reconcile(), Err(AL_NOT_FOUND));
        #[cfg(target_os = "macos")]
        assert_eq!(native::wait(deleted.get().hints.0), Err(AL_NOT_FOUND));
        Ok(())
    }

    #[test]
    fn wake_precedence() {
        #[cfg(target_os = "linux")]
        {
            let readable = libc::POLLIN;
            assert_eq!(native::readiness(readable), Ok(()));
            for flags in [libc::POLLERR, libc::POLLHUP] {
                assert_eq!(
                    native::readiness(readable | flags),
                    Err(AL_CODE + libc::EIO)
                );
                assert_eq!(
                    native::readiness(readable | flags | libc::POLLNVAL),
                    Err(AL_CODE + libc::EBADF)
                );
            }
        }
        #[cfg(target_os = "macos")]
        {
            let both = libc::NOTE_REVOKE | libc::NOTE_DELETE;
            assert_eq!(native::readiness(0, libc::NOTE_RENAME, 0), Ok(()));
            assert_eq!(
                native::readiness(libc::EV_EOF, libc::NOTE_DELETE, 0),
                Err(AL_NOT_FOUND)
            );
            assert_eq!(
                native::readiness(libc::EV_EOF, both, 0),
                Err(AL_CODE + libc::EIO)
            );
            assert_eq!(native::readiness(libc::EV_ERROR, both, 0), Err(AL_INVALID));
            assert_eq!(
                native::readiness(libc::EV_ERROR, both, isize::from(13_i16)),
                Err(AL_DENIED)
            );
        }
    }

    #[test]
    fn delayed_change_and_root_loss() -> TestResult {
        use std::sync::mpsc::{RecvTimeoutError, channel};
        use std::time::Duration;

        let (_fixture, root) = fixture("watch-delayed")?;
        let staged = root.with_file_name("staged");
        fs::write(&staged, b"x")?;
        let item = root.join("item");
        let destination = item.clone();
        let (signal, wait) = channel();
        let worker = std::thread::spawn(move || -> std::io::Result<()> {
            let mut live = Live::open(&root).map_err(|_| std::io::Error::other("open"))?;
            signal.send(()).map_err(std::io::Error::other)?;
            assert_eq!(live.event(), Ok((b"item".to_vec(), CREATED)));
            fs::write(&item, b"longer")?;
            assert_eq!(live.event(), Ok((b"item".to_vec(), MODIFIED)));
            fs::remove_file(item)?;
            assert_eq!(live.event(), Ok((b"item".to_vec(), REMOVED)));
            fs::remove_dir(root)?;
            assert_eq!(live.event(), Err(AL_NOT_FOUND));
            assert_eq!(live.event(), Err(AL_NOT_FOUND));
            signal.send(()).map_err(std::io::Error::other)
        });
        let deadline = Duration::from_secs(5);
        wait.recv_timeout(deadline)?;
        // Install a complete file after the initial scan. This cannot race a partial write.
        assert_eq!(
            wait.recv_timeout(Duration::from_millis(20)),
            Err(RecvTimeoutError::Timeout)
        );
        fs::rename(staged, destination)?;
        wait.recv_timeout(deadline)?;
        worker.join().map_err(|_| "watch worker panicked")??;
        Ok(())
    }

    #[test]
    fn idle_scan_and_timeout() -> TestResult {
        let (_fixture, root) = fixture("watch-idle")?;
        fs::write(root.join("item"), b"x")?;
        let mut live = Live::open(&root).map_err(|_| "open")?;
        let fd = live.get().hints.0;
        assert!(unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC != 0);
        let mut hints = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut hints, 1, 0) }, 0);
        // Drain any native event before reconciliation. An idle timeout must still allow a scan.
        fs::write(root.join("item"), b"multiple bytes")?;
        assert_eq!(native::wait(fd), Ok(()));
        assert_eq!(native::wait(fd), Ok(()));
        assert_eq!(live.get().reconcile(), Ok(()));
        assert_eq!(live.get().pending.len(), 1);
        assert_eq!(live.event(), Ok((b"item".to_vec(), MODIFIED)));
        Ok(())
    }
}
