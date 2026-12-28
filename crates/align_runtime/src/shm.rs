//! Named System V mappings pinned by attachments even after IPC_RMID.
//! The payload is accessible only under the shared state word. Scoped
//! actions get a raw address, never a Rust reference into the mapping.
use super::process_live::{disjoint, valid_pointer, valid_range};
use super::{AL_CODE, AL_DENIED, AL_INVALID, io_error_to_status};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

const HEADER: usize = 88;
const MAGIC: u64 = u64::from_le_bytes(*b"ALSHM001");
const MAX: usize = (1 << 30) - HEADER;
const BUSY: u64 = 1 << 63;
const LOCKED: i32 = AL_CODE + libc::EBUSY;

fn error() -> i32 {
    io_error_to_status(&std::io::Error::last_os_error())
}

fn key(name: &[u8], uid: u32) -> Result<libc::key_t, i32> {
    let hash = MAGIC
        .to_le_bytes()
        .into_iter()
        .chain(uid.to_le_bytes())
        .chain(name.iter().copied())
        .fold(2166136261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
    i32::try_from(1 + hash % 2147483647).map_err(|_| AL_INVALID)
}

fn header(name: &[u8], len: usize) -> Result<[u8; HEADER], i32> {
    let mut bytes = [0; HEADER];
    bytes[..8].copy_from_slice(&MAGIC.to_le_bytes());
    bytes[16..24].copy_from_slice(&u64::try_from(len).map_err(|_| AL_INVALID)?.to_le_bytes());
    bytes[24] = u8::try_from(name.len()).map_err(|_| AL_INVALID)?;
    bytes[25..]
        .get_mut(..name.len())
        .ok_or(AL_INVALID)?
        .copy_from_slice(name);
    Ok(bytes)
}

// The first probe might encounter another application's data. Ask the kernel
// to copy from our own mapping into a private array without assuming anything
// about the other application's memory access width or synchronization.
#[cfg(target_os = "linux")]
fn probe(base: *mut u8) -> Result<[u8; HEADER], i32> {
    let mut copy = [0; HEADER];
    let dst = libc::iovec {
        iov_base: copy.as_mut_ptr().cast(),
        iov_len: HEADER,
    };
    let src = libc::iovec {
        iov_base: base.cast(),
        iov_len: HEADER,
    };
    let n = unsafe { libc::process_vm_readv(libc::getpid(), &dst, 1, &src, 1, 0) };
    if n < 0 {
        return Err(error());
    }
    if usize::try_from(n) != Ok(HEADER) {
        return Err(AL_INVALID);
    }
    Ok(copy)
}

#[cfg(target_os = "macos")]
fn probe(base: *mut u8) -> Result<[u8; HEADER], i32> {
    unsafe extern "C" {
        fn mach_vm_read_overwrite(
            task: u32,
            src: u64,
            size: u64,
            dest: u64,
            copied: *mut u64,
        ) -> i32;
    }
    let mut copy = [0; HEADER];
    let from = u64::try_from(base.addr()).map_err(|_| AL_INVALID)?;
    let to = u64::try_from(copy.as_mut_ptr().expose_provenance()).map_err(|_| AL_INVALID)?;
    let mut copied = 0;
    let size = u64::try_from(HEADER).map_err(|_| AL_INVALID)?;
    #[allow(deprecated)] // Darwin's task-self port, no external Mach dependency.
    let result =
        unsafe { mach_vm_read_overwrite(libc::mach_task_self(), from, size, to, &mut copied) };
    if result != 0 || copied != size {
        return Err(AL_INVALID);
    }
    Ok(copy)
}

fn metadata(id: i32, uid: u32) -> Result<libc::shmid_ds, i32> {
    let mut stat = unsafe { std::mem::zeroed::<libc::shmid_ds>() };
    if unsafe { libc::shmctl(id, libc::IPC_STAT, &mut stat) } != 0 {
        return Err(error());
    }
    let mode = stat.shm_perm;
    if mode.uid != uid || mode.cuid != uid || mode.mode & 0o777 != 0o600 {
        return Err(AL_DENIED);
    }
    if !(HEADER + 1..=MAX + HEADER).contains(&{ stat.shm_segsz }) {
        return Err(AL_INVALID);
    }
    Ok(stat)
}

// A failed lookup retains its native status. Only a successful lookup
// resolving to a different segment is an identity mismatch.
fn check_key(id: i32, key: libc::key_t) -> Result<(), i32> {
    let current = unsafe { libc::shmget(key, 0, 0o600) };
    if current < 0 {
        return Err(error());
    }
    if current != id {
        return Err(AL_INVALID);
    }
    Ok(())
}

struct Region {
    id: i32,
    base: *mut u8,
    len: usize,
}

impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            libc::shmdt(self.base.cast());
        }
    }
}

impl Region {
    fn connect(name: &[u8], size: Option<i64>) -> Result<Self, i32> {
        if !(1..=63).contains(&name.len())
            || !name
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(b))
        {
            return Err(AL_INVALID);
        }
        let total = match size {
            Some(n) => {
                usize::try_from(n)
                    .ok()
                    .filter(|n| (1..=MAX).contains(n))
                    .ok_or(AL_INVALID)?
                    + HEADER
            }
            None => 0,
        };
        let uid = unsafe { libc::geteuid() };
        let key = key(name, uid)?;
        let mode = if size.is_some() {
            libc::IPC_CREAT | libc::IPC_EXCL | 0o600
        } else {
            0o600
        };
        let id = unsafe { libc::shmget(key, total, mode) };
        if id < 0 {
            return Err(error());
        }
        Self::attach(id, key, uid, name, total)
    }

    fn attach(id: i32, key: libc::key_t, uid: u32, name: &[u8], total: usize) -> Result<Self, i32> {
        Self::attach_with(id, key, uid, name, total, libc::shmat)
    }

    fn attach_with(
        id: i32,
        key: libc::key_t,
        uid: u32,
        name: &[u8],
        total: usize,
        map: unsafe extern "C" fn(i32, *const c_void, i32) -> *mut c_void,
    ) -> Result<Self, i32> {
        metadata(id, uid)?;
        let base = unsafe { map(id, ptr::null(), 0) };
        // Before shmat the numeric ID might already have been recycled.
        // Never remove an unpinned ID, even after a successful exclusive create.
        if base.addr() == usize::MAX {
            return Err(error());
        }
        let mut attached = Self {
            id,
            base: base.cast(),
            len: 0,
        };
        let stat = metadata(id, uid)?;
        if base.is_null() || !base.cast::<u64>().is_aligned() {
            return Err(AL_INVALID);
        }
        check_key(id, key)?;
        attached.len = stat.shm_segsz - HEADER;
        let expected = header(name, attached.len)?;
        if total != 0 {
            if stat.shm_cpid != unsafe { libc::getpid() } || stat.shm_segsz != total {
                return Err(AL_INVALID);
            }
            attached.initialize(&expected)?;
        } else {
            let copy = probe(attached.base)?;
            if copy[..8] != expected[..8]
                || copy[16..] != expected[16..]
                || attached.word(0).load(Ordering::Acquire) != MAGIC
            {
                return Err(AL_INVALID);
            }
        }
        Ok(attached)
    }

    // The attachment pins the allocation. Header words are naturally aligned
    // and never accessed through another atomic width. The only byte offsets
    // are validated payload windows or the immutable identity at 16..HEADER.
    fn word(&self, offset: usize) -> &AtomicU64 {
        unsafe { AtomicU64::from_ptr(self.base.add(offset).cast()) }
    }
    fn byte(&self, offset: usize) -> &AtomicU8 {
        unsafe { AtomicU8::from_ptr(self.base.add(offset)) }
    }
    fn initialize(&self, header: &[u8; HEADER]) -> Result<(), i32> {
        self.word(0)
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| AL_INVALID)?;
        for (index, byte) in header.iter().enumerate().skip(16) {
            self.byte(index).store(*byte, Ordering::Relaxed);
        }
        self.word(0).store(MAGIC, Ordering::Release);
        Ok(())
    }

    fn unlink(&self) -> i32 {
        if unsafe { libc::shmctl(self.id, libc::IPC_RMID, ptr::null_mut()) } != 0 {
            return error();
        }
        0
    }

    fn generation(&self) -> Result<i64, i32> {
        i64::try_from(self.word(8).load(Ordering::Acquire)).map_err(|_| LOCKED)
    }

    fn acquire(&self, expected: Option<i64>) -> Result<i64, i32> {
        let generation = self.generation()?;
        let next = if let Some(expected) = expected {
            if generation != expected {
                return Err(AL_CODE + libc::EAGAIN);
            }
            generation.checked_add(1).ok_or(AL_CODE + libc::EOVERFLOW)?
        } else {
            generation
        };
        let current = generation.cast_unsigned();
        self.word(8)
            .compare_exchange(current, current | BUSY, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| LOCKED)?;
        Ok(next)
    }

    // The pinned size includes HEADER. Check bounds before acquisition, so
    // every successful caller can publish without a fallible intermediate step.
    fn claim(&self, offset: i64, count: usize, expected: Option<i64>) -> Result<(usize, i64), i32> {
        let start = usize::try_from(offset).map_err(|_| AL_INVALID)?;
        if start > self.len || count > self.len - start || expected.is_some_and(|g| g < 0) {
            return Err(AL_INVALID);
        }
        Ok((HEADER + start, self.acquire(expected)?))
    }

    fn finish(&self, generation: i64) {
        self.word(8)
            .store(generation.cast_unsigned(), Ordering::Release);
    }

    // data is valid for count bytes in the indicated direction. A window
    // supplied by another action remains locked throughout this transfer.
    unsafe fn transfer(
        &self,
        offset: i64,
        expected: Option<i64>,
        data: *mut u8,
        count: usize,
    ) -> Result<i64, i32> {
        let (start, next) = self.claim(offset, count, expected)?;
        for n in 0..count {
            let byte = self.byte(start + n);
            if expected.is_some() {
                byte.store(unsafe { data.add(n).read() }, Ordering::Relaxed);
            } else {
                unsafe {
                    data.add(n).write(byte.load(Ordering::Relaxed));
                }
            }
        }
        self.finish(next);
        Ok(next)
    }
}

fn outside<T>(pointer: *const T, (start, end): (usize, usize)) -> bool {
    valid_pointer(pointer)
        && (start == end || end <= pointer.addr() || pointer.addr() + size_of::<T>() <= start)
}

unsafe fn connect(name: *const u8, n: i64, size: Option<i64>, out: *mut *mut c_void) -> i32 {
    let Some(range) = valid_range(name, n) else {
        return AL_INVALID;
    };
    if !outside(out, range) {
        return AL_INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
    }
    if !(1..=63).contains(&n) {
        return AL_INVALID;
    }
    let text = unsafe { std::slice::from_raw_parts(name, range.1 - range.0) };
    match Region::connect(text, size) {
        Ok(region) => {
            unsafe {
                out.write(Box::into_raw(Box::new(region)).cast());
            }
            0
        }
        Err(e) => e,
    }
}

/// # Safety
/// The initialized name and writable pointer output are valid and disjoint.
/// Keep the IPC namespace stable through final Drop of all returned owners.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_create(
    name: *const u8,
    n: i64,
    size: i64,
    out: *mut *mut c_void,
) -> i32 {
    unsafe { connect(name, n, Some(size), out) }
}

/// # Safety
/// The same memory and namespace requirements as align_rt_shm_create apply.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_open(name: *const u8, n: i64, out: *mut *mut c_void) -> i32 {
    unsafe { connect(name, n, None, out) }
}

/// # Safety
/// A live region owner is borrowed for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_len(region: *const c_void) -> i64 {
    let region = region.cast::<Region>();
    if !valid_pointer(region) {
        return 0;
    }
    i64::try_from(unsafe { (*region).len }).unwrap_or(0)
}

unsafe fn run(
    region: *const c_void,
    out: *mut i64,
    data: *mut u8,
    n: i64,
    action: impl FnOnce(&Region, usize) -> Result<i64, i32>,
) -> i32 {
    let region = region.cast::<Region>();
    let Some(range) = valid_range(data, n) else {
        return AL_INVALID;
    };
    if !outside(out, range) || !outside(region, range) || !disjoint(region, out) {
        return AL_INVALID;
    }
    unsafe {
        out.write(0);
    }
    match action(unsafe { &*region }, range.1 - range.0) {
        Ok(generation) => {
            unsafe {
                out.write(generation);
            }
            0
        }
        Err(e) => e,
    }
}

/// # Safety
/// The live owner and writable i64 output are valid and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_generation(region: *const c_void, out: *mut i64) -> i32 {
    unsafe { run(region, out, ptr::null_mut(), 0, |r, _| r.generation()) }
}

/// # Safety
/// The live owner, writable destination and output are valid, disjoint
/// and not accessed concurrently during this operation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_read_into(
    region: *const c_void,
    offset: i64,
    data: *mut u8,
    n: i64,
    out: *mut i64,
) -> i32 {
    unsafe {
        run(region, out, data, n, |r, count| {
            r.transfer(offset, None, data, count)
        })
    }
}

/// # Safety
/// The live owner, initialized input and writable output are valid, disjoint
/// and not accessed concurrently during this operation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_write(
    region: *mut c_void,
    offset: i64,
    expected: i64,
    data: *const u8,
    n: i64,
    out: *mut i64,
) -> i32 {
    unsafe {
        run(region, out, data.cast_mut(), n, |r, count| {
            r.transfer(offset, Some(expected), data.cast_mut(), count)
        })
    }
}

// Compiler-private stack output. The action gets a different descriptor,
// with its requested count instead of the generation to release.
#[repr(C)]
struct Window {
    data: *mut u8,
    generation: i64,
}

unsafe fn begin(
    region: *const c_void,
    offset: i64,
    count: i64,
    expected: Option<i64>,
    out: *mut c_void,
) -> i32 {
    let region = region.cast::<Region>();
    let out = out.cast::<Window>();
    if !valid_pointer(region) || !valid_pointer(out) || !disjoint(region, out) {
        return AL_INVALID;
    }
    unsafe {
        out.write(Window {
            data: ptr::null_mut(),
            generation: 0,
        });
    }
    let Ok(count) = usize::try_from(count) else {
        return AL_INVALID;
    };
    let owner = unsafe { &*region };
    let (start, generation) = match owner.claim(offset, count, expected) {
        Ok(claim) => claim,
        Err(status) => return status,
    };
    // The maximum size includes the header and fits isize on all targets.
    // This is at most one past the pinned segment, even for an empty view.
    unsafe {
        out.write(Window {
            data: owner.base.add(start),
            generation,
        });
    }
    0
}

/// # Safety
/// A live region and a disjoint, private writable Window output are required.
/// On success use exactly the requested range for reading only and finish
/// once with the returned generation. Keep the mapping pinned until then.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_inspect(
    region: *const c_void,
    offset: i64,
    count: i64,
    out: *mut c_void,
) -> i32 {
    unsafe { begin(region, offset, count, None, out) }
}

/// # Safety
/// As for inspect, except the range may also be written. No payload access
/// may escape past finish, including through other tasks or nested calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_edit(
    region: *mut c_void,
    offset: i64,
    count: i64,
    expected: i64,
    out: *mut c_void,
) -> i32 {
    unsafe { begin(region, offset, count, Some(expected), out) }
}

/// # Safety
/// The live attachment holds a successful, still-active grant. Supply its
/// private generation once, after all accesses through the window have ended.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_finish(region: *const c_void, generation: i64) {
    let region = region.cast::<Region>();
    if valid_pointer(region) && generation >= 0 {
        unsafe { (*region).finish(generation) };
    }
}

/// # Safety
/// The owner is live and the current IPC namespace is unchanged.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_unlink(region: *mut c_void) -> i32 {
    let region = region.cast::<Region>();
    if !valid_pointer(region) {
        return AL_INVALID;
    }
    unsafe { (*region).unlink() }
}

/// # Safety
/// The owner is null or uniquely transferred once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_shm_free(owner: *mut c_void) {
    if valid_pointer(owner.cast::<Region>()) {
        unsafe {
            drop(Box::from_raw(owner.cast::<Region>()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    // The original attachment stays pinned through every assertion, including
    // failure paths and explicit name reuse.
    struct Fixture(String, Region);
    impl Fixture {
        fn new() -> Self {
            let name = format!(
                "align_{}_{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let region = Region::connect(name.as_bytes(), Some(16)).unwrap();
            Self(name, region)
        }
        fn open(&self) -> Result<Region, i32> {
            Region::connect(self.0.as_bytes(), None)
        }
        fn attachments(&self) -> libc::shmatt_t {
            metadata(self.1.id, unsafe { libc::geteuid() })
                .unwrap()
                .shm_nattch
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            self.1.unlink();
        }
    }

    #[test]
    fn attachment_lifecycle() {
        // Other libtest workers can fork and transiently inherit all of this
        // process's attachments. Keep the exact kernel count checks isolated.
        const MARKER: &str = "ALIGN_280_ATTACHMENT_OWNER";
        if std::env::var_os(MARKER).is_none() {
            crate::process_launch::tests::isolated("shm::tests::attachment_lifecycle", MARKER);
            return;
        }
        let uid = unsafe { libc::geteuid() };
        assert_eq!(key(b"demo-1", 501), Ok(1347879775));
        let mut expected = [0; HEADER];
        expected[..31].copy_from_slice(b"ALSHM001\0\0\0\0\0\0\0\0\0\x10\0\0\0\0\0\0\x06demo-1");
        assert_eq!(header(b"demo-1", 4096), Ok(expected));
        for invalid in [b"".as_slice(), b"slash/", b"n\0ul", b"\xff", &[b'a'; 64]] {
            assert_eq!(Region::connect(invalid, Some(1)).err(), Some(AL_INVALID));
        }
        for n in [0, -1, 1_073_741_737, i64::MAX] {
            assert_eq!(
                Region::connect(b"invalid-size", Some(n)).err(),
                Some(AL_INVALID)
            );
        }
        let owner = Fixture::new();
        let name = owner.0.as_bytes();
        let id = owner.1.id;
        let k = key(name, uid).unwrap();
        assert_eq!(owner.attachments(), 1);
        assert_eq!(
            Region::connect(name, Some(16)).err(),
            Some(AL_CODE + libc::EEXIST)
        );
        assert_eq!(owner.attachments(), 1);
        let mut peer = ptr::null_mut();
        let n = i64::try_from(name.len()).unwrap();
        assert_eq!(unsafe { align_rt_shm_open(name.as_ptr(), n, &mut peer) }, 0);
        assert_eq!(unsafe { align_rt_shm_len(peer) }, 16);
        assert_eq!(owner.attachments(), 2);
        unsafe {
            align_rt_shm_free(peer);
            align_rt_shm_free(ptr::null_mut());
        }
        assert_eq!(owner.attachments(), 1);
        // Simulate a recycled ID, a wrong-name collision, a second creator,
        // and a failure before a mapping exists. No path can remove the peer.
        let foreign = Fixture::new();
        assert_eq!(
            Region::attach(foreign.1.id, k, uid, name, HEADER + 16).err(),
            Some(AL_INVALID)
        );
        assert_eq!(
            Region::attach(id, k, uid, b"wrong", 0).err(),
            Some(AL_INVALID)
        );
        assert_eq!(
            Region::attach(id, k, uid, name, HEADER + 16).err(),
            Some(AL_INVALID)
        );
        unsafe extern "C" fn fail_mapping(_: i32, _: *const c_void, _: i32) -> *mut c_void {
            libc::MAP_FAILED
        }
        assert!(Region::attach_with(id, k, uid, name, HEADER + 16, fail_mapping).is_err());
        assert_eq!(
            Region::attach(id, k, uid.wrapping_add(1), name, 0).err(),
            Some(AL_DENIED)
        );
        let mut stat = metadata(id, uid).unwrap();
        for mode in [0o640, 0o600] {
            stat.shm_perm.mode = mode;
            assert_eq!(unsafe { libc::shmctl(id, libc::IPC_SET, &mut stat) }, 0);
            if mode == 0o640 {
                assert_eq!(owner.open().err(), Some(AL_DENIED));
            }
        }
        assert_eq!(foreign.open().unwrap().generation(), Ok(0));
        assert_eq!(owner.attachments(), 1);
        owner.1.byte(87).store(1, Ordering::Relaxed);
        assert_eq!(owner.open().err(), Some(AL_INVALID));
        owner.1.byte(87).store(0, Ordering::Relaxed);
        owner.1.word(0).store(0, Ordering::Release);
        let address = owner.1.base.expose_provenance();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let base = ptr::with_exposed_provenance_mut::<u64>(address);
                for i in 0..4096 {
                    unsafe { AtomicU64::from_ptr(base) }.store(i, Ordering::Relaxed);
                }
            });
            for _ in 0..32 {
                assert_eq!(owner.open().err(), Some(AL_INVALID));
            }
        });
        owner.1.word(0).store(MAGIC, Ordering::Release);
        assert_eq!(owner.open().unwrap().generation(), Ok(0));
        let old = owner.open().unwrap();
        assert_eq!(check_key(old.id, k), Ok(()));
        assert_eq!(owner.1.unlink(), 0);
        assert_eq!(owner.open().err(), Some(super::super::AL_NOT_FOUND));
        assert_eq!(check_key(old.id, k), Err(super::super::AL_NOT_FOUND));
        // Model removal after IPC_STAT using an independently live ID.
        // IPC_STAT on the removed ID itself is not portable.
        assert_eq!(
            Region::attach(foreign.1.id, k, uid, name, 0).err(),
            Some(super::super::AL_NOT_FOUND)
        );
        assert_eq!(foreign.attachments(), 1);
        let new = Fixture(owner.0.clone(), Region::connect(name, Some(16)).unwrap());
        assert_eq!(check_key(old.id, k), Err(AL_INVALID));
        assert_eq!(check_key(new.1.id, k), Ok(()));
        old.unlink();
        assert_eq!(new.open().unwrap().id, new.1.id);
        assert_eq!(old.generation(), Ok(0));
        assert_ne!(old.id, new.1.id);
    }

    #[test]
    fn window_and_native_errors() {
        let mut owner = Fixture::new();
        let region = (&raw mut owner.1).cast::<c_void>();
        let mut bytes = [42u8; 16];
        let ptr = bytes.as_mut_ptr();
        let mut generation = -1i64;
        let slot = &raw mut generation;
        unsafe {
            assert_eq!(align_rt_shm_read_into(region, 0, ptr, 16, slot), 0);
            assert_eq!(bytes, [0; 16]);
            assert_eq!(generation, 0);
            assert_eq!(
                align_rt_shm_write(region, 13, 0, b"a\0z".as_ptr(), 3, slot),
                0
            );
            assert_eq!(generation, 1);
            assert_eq!(
                align_rt_shm_write(region, 13, 0, b"bad".as_ptr(), 3, slot),
                AL_CODE + libc::EAGAIN
            );
            assert_eq!(generation, 0);
            assert_eq!(align_rt_shm_read_into(region, 14, ptr, 3, slot), AL_INVALID);
            assert_eq!(bytes, [0; 16]);
            assert_eq!(align_rt_shm_read_into(region, 13, ptr, 3, slot), 0);
            assert_eq!(&bytes[..3], b"a\0z");
            assert_eq!(generation, 1);
            for (offset, count) in [(-1, 0), (16, 1), (17, 0), (0, -1), (i64::MAX, 1)] {
                assert_eq!(
                    align_rt_shm_write(region, offset, 1, ptr, count, slot),
                    AL_INVALID
                );
            }
            assert_eq!(align_rt_shm_write(region, 0, -1, ptr, 1, slot), AL_INVALID);
            assert_eq!(align_rt_shm_write(region, 16, 1, ptr::null(), 0, slot), 0);
            assert_eq!(generation, 2);
            assert_eq!(
                align_rt_shm_read_into(region, 16, ptr::null_mut(), 0, slot),
                0
            );
            assert_eq!(generation, 2);
            assert_eq!(align_rt_shm_generation(ptr::null(), slot), AL_INVALID);
            assert_eq!(align_rt_shm_generation(region, ptr::null_mut()), AL_INVALID);
            assert_eq!(align_rt_shm_generation(region, region.cast()), AL_INVALID);
            assert_eq!(
                align_rt_shm_generation(region, slot.byte_add(1)),
                AL_INVALID
            );
            assert_eq!(
                align_rt_shm_read_into(region, 0, slot.cast(), 1, slot),
                AL_INVALID
            );
            assert_eq!(
                align_rt_shm_write(region, 0, 2, region.cast(), 1, slot),
                AL_INVALID
            );
            assert_eq!(
                align_rt_shm_write(region, 0, 2, ptr::null(), 1, slot),
                AL_INVALID
            );
            assert_eq!(
                align_rt_shm_create(slot.cast(), 1, 3, slot.cast()),
                AL_INVALID
            );
            assert_eq!(generation, 2);
            owner
                .1
                .word(8)
                .store(i64::MAX.cast_unsigned(), Ordering::Release);
            assert_eq!(
                align_rt_shm_write(region, 0, i64::MAX, ptr, 1, slot),
                AL_CODE + libc::EOVERFLOW
            );
            assert_eq!(align_rt_shm_read_into(region, 13, ptr, 3, slot), 0);
            assert_eq!(&bytes[..3], b"a\0z");
            assert_eq!(generation, i64::MAX);
        }
    }

    #[test]
    fn windows() {
        assert_eq!(size_of::<Window>(), 16);
        assert_eq!(align_of::<Window>(), 8);
        assert_eq!(std::mem::offset_of!(Window, generation), 8);
        let mut fixture = Fixture::new();
        let peer = fixture.open().unwrap();
        let owner = (&raw mut fixture.1).cast::<c_void>();
        let second = (&raw const peer).cast::<c_void>();
        let mut window = Window {
            data: ptr::dangling_mut(),
            generation: -1,
        };
        let out = (&raw mut window).cast::<c_void>();
        let mut declined = Window {
            data: ptr::null_mut(),
            generation: 0,
        };
        let reentrant = (&raw mut declined).cast::<c_void>();
        // SAFETY: the fixture pins both attachments. Invalid addresses fail
        // before access. Payload access stays strictly inside one grant.
        unsafe {
            for bad in [
                ptr::null_mut(),
                owner,
                out.byte_add(1),
                ptr::without_provenance_mut(usize::MAX - 7),
            ] {
                assert_eq!(align_rt_shm_inspect(owner, -1, -1, bad), AL_INVALID);
            }
            assert_eq!(
                align_rt_shm_edit(ptr::null_mut(), 0, 0, -1, out),
                AL_INVALID
            );
            assert_eq!(window.generation, -1);
            for (start, n) in [(-1, 1), (0, -1), (16, 1), (17, 0), (1, i64::MAX)] {
                assert_eq!(align_rt_shm_inspect(owner, start, n, out), AL_INVALID);
                assert!(window.data.is_null());
                assert_eq!(window.generation, 0);
            }
            assert_eq!(align_rt_shm_edit(owner, 0, 1, -1, out), AL_INVALID);
            assert_eq!(
                align_rt_shm_edit(owner, 3, 13, 1, out),
                AL_CODE + libc::EAGAIN
            );
            assert_eq!(align_rt_shm_edit(owner, 3, 13, 0, out), 0);
            assert_eq!(window.data, fixture.1.base.add(HEADER + 3));
            assert_eq!(window.generation, 1);
            window.data.write(7);
            window.data.add(12).write(99);
            assert_eq!(align_rt_shm_inspect(second, 16, 0, reentrant), LOCKED);
            assert_eq!(align_rt_shm_inspect(owner, 3, 1, reentrant), LOCKED);
            assert_eq!(align_rt_shm_inspect(second, 16, 1, reentrant), AL_INVALID);
            assert!(declined.data.is_null());
            assert_eq!(peer.generation(), Err(LOCKED));
            align_rt_shm_finish(owner, window.generation);
            assert_eq!(align_rt_shm_inspect(second, 0, 16, out), 0);
            assert_eq!(window.data, peer.base.add(HEADER));
            assert_eq!(window.data.add(2).read(), 0);
            assert_eq!(window.data.add(3).read(), 7);
            assert_eq!(window.data.add(15).read(), 99);
            assert_eq!(align_rt_shm_edit(owner, 0, 0, 0, reentrant), LOCKED);
            assert_eq!(fixture.1.unlink(), 0);
            let fresh = Fixture(
                fixture.0.clone(),
                Region::connect(fixture.0.as_bytes(), Some(16)).unwrap(),
            );
            assert_eq!(fresh.1.generation(), Ok(0));
            assert_eq!(window.data.add(3).read(), 7);
            align_rt_shm_finish(second, window.generation);
            assert_eq!(peer.generation(), Ok(1));
            assert_eq!(align_rt_shm_edit(owner, 16, 0, 1, out), 0);
            assert_eq!(window.data, fixture.1.base.add(HEADER + 16));
            assert_eq!(peer.generation(), Err(LOCKED));
            align_rt_shm_finish(owner, window.generation);
            assert_eq!(peer.generation(), Ok(2));
            fixture
                .1
                .word(8)
                .store(i64::MAX.cast_unsigned(), Ordering::Release);
            assert_eq!(
                align_rt_shm_edit(owner, 0, 1, i64::MAX, out),
                AL_CODE + libc::EOVERFLOW
            );
            assert_eq!(align_rt_shm_inspect(second, 0, 0, out), 0);
            assert_eq!(window.generation, i64::MAX);
            align_rt_shm_finish(second, window.generation);
            assert_eq!(peer.generation(), Ok(i64::MAX));
        }
    }

    #[test]
    fn publication_and_crash() {
        const MARKER: &str = "ALIGN_280_PUBLICATION_OWNER";
        if std::env::var_os(MARKER).is_none() {
            crate::process_launch::tests::isolated("shm::tests::publication_and_crash", MARKER);
            return;
        }
        const PEER: &str = "ALIGN_280_CRASH_PEER";
        if let Ok(spec) = std::env::var(PEER) {
            let (role, name) = spec.split_once(':').unwrap();
            let uid = unsafe { libc::geteuid() };
            let k = key(name.as_bytes(), uid).unwrap();
            let id = unsafe { libc::shmget(k, 0, 0o600) };
            let info = metadata(id, uid).unwrap();
            let parent = info.shm_cpid;
            assert_eq!(parent, unsafe { libc::getppid() });
            assert_eq!({ info.shm_segsz }, HEADER + 16);
            if role == "init" {
                let base = unsafe { libc::shmat(id, ptr::null(), 0) };
                assert_ne!(base.addr(), usize::MAX);
                let claim = unsafe { AtomicU64::from_ptr(base.cast()) };
                assert_eq!(
                    claim.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire),
                    Ok(0)
                );
            } else {
                let peer = Region::connect(name.as_bytes(), None).unwrap();
                match role {
                    "read" => assert_eq!(peer.acquire(None), Ok(0)),
                    "write" => {
                        assert_eq!(peer.acquire(Some(0)), Ok(1));
                        peer.byte(HEADER).store(11, Ordering::Relaxed);
                    }
                    "publish" => {
                        let mut bytes = [7u8; 16];
                        assert_eq!(
                            unsafe { peer.transfer(0, Some(0), bytes.as_mut_ptr(), 16) },
                            Ok(1)
                        );
                    }
                    _ => panic!("unknown peer mode"),
                }
                std::mem::forget(peer);
            }
            unsafe {
                libc::_exit(46);
            }
        }
        struct Child(Option<std::process::Child>);
        impl Drop for Child {
            fn drop(&mut self) {
                if let Some(child) = &mut self.0 {
                    let _ = child.kill();
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        }
        // Leave time for the child and fixture guards to retire before
        // the isolated owner's ten-second process-group deadline.
        let deadline = Instant::now() + Duration::from_secs(5);
        for role in ["init", "read", "write", "publish"] {
            let owner = Fixture::new();
            // Restore the all-zero header before any peer can observe it.
            if role == "init" {
                owner.1.word(0).store(0, Ordering::Release);
                for offset in 16..HEADER {
                    owner.1.byte(offset).store(0, Ordering::Relaxed);
                }
            }
            let mut guard = Child(Some(
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "shm::tests::publication_and_crash",
                        "--nocapture",
                    ])
                    .env(PEER, format!("{role}:{}", owner.0))
                    .spawn()
                    .unwrap(),
            ));
            let status = loop {
                if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
                    break status;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            };
            guard.0.take();
            assert_eq!(status.code(), Some(46));
            assert_eq!(owner.attachments(), 1);
            if role == "init" {
                assert_eq!(owner.open().err(), Some(AL_INVALID));
                continue;
            }
            let peer = owner.open().unwrap();
            let mut bytes = [42u8; 16];
            let read = unsafe { peer.transfer(0, None, bytes.as_mut_ptr(), 16) };
            if role == "publish" {
                assert_eq!(read, Ok(1));
                assert_eq!(bytes, [7; 16]);
            } else {
                assert_eq!(read, Err(LOCKED));
                assert_eq!(bytes, [42; 16]);
                assert_eq!(peer.generation(), Err(LOCKED));
                assert_eq!(peer.acquire(Some(0)), Err(LOCKED));
            }
            assert_eq!(peer.unlink(), 0);
            let fresh = Fixture(
                owner.0.clone(),
                Region::connect(owner.0.as_bytes(), Some(16)).unwrap(),
            );
            assert_eq!(fresh.1.generation(), Ok(0));
        }

        let owner = Fixture::new();
        let barrier = std::sync::Barrier::new(2);
        let name = owner.0.clone();
        std::thread::scope(|scope| {
            let worker = |value| {
                let peer = Region::connect(name.as_bytes(), None);
                let mut bytes = [value; 16];
                barrier.wait();
                let peer = peer.unwrap();
                unsafe { peer.transfer(0, Some(0), bytes.as_mut_ptr(), 16) }
            };
            let other = scope.spawn(move || worker(9));
            let first = worker(7);
            let second = other.join().unwrap();
            assert_ne!(first.is_ok(), second.is_ok());
            let mut bytes = [0u8; 16];
            assert_eq!(
                unsafe { owner.1.transfer(0, None, bytes.as_mut_ptr(), 16) },
                Ok(1)
            );
            assert_eq!(bytes, [if first.is_ok() { 7 } else { 9 }; 16]);
        });
    }
}
