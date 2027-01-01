//! The handle of a `buffer` (`core.buffer`), an owned and growable run of bytes.

use super::buffer_storage::BufferStorage;

/// The bytes which a `reader.read` fills and which `put_*` and `append` extend. A Move type, freed by its Drop.
///
/// `window` is how many bytes a read may bring, at least as many as the buffer ever held. A program puts a scalar
/// into the free room by itself (plan 469) and moves the length alone, so the field may be behind it. Therefore the
/// fields are private: [`Buffer::window`] is the larger of both, and [`Buffer::storage_mut`], without which nothing
/// becomes shorter, writes it down first.
#[repr(C)]
pub struct Buffer {
    storage: BufferStorage,
    window: usize,
}

/// What a program knows of a live handle: where the address of its bytes, their number, and the room for them are.
pub const BUFFER_LAYOUT: [usize; 3] = BufferStorage::LAYOUT;
const _: () = assert!(core::mem::offset_of!(Buffer, storage) == 0);
const _: () = assert!(core::mem::size_of::<Buffer>() <= 64 && core::mem::align_of::<Buffer>() <= 16);

impl Buffer {
    pub(super) fn new(storage: BufferStorage, window: usize) -> Self {
        Self { storage, window }
    }

    pub(super) fn storage(&self) -> &BufferStorage {
        &self.storage
    }

    pub(super) fn storage_mut(&mut self) -> &mut BufferStorage {
        self.window = self.window();
        &mut self.storage
    }

    pub(super) fn len(&self) -> usize {
        self.storage.len()
    }

    pub(super) fn window(&self) -> usize {
        self.window.max(self.storage.len())
    }

    /// Room for a read of the whole window behind an empty prefix. No byte belongs to the buffer until the system call
    /// has said how many it wrote.
    pub(super) fn prepare_uninit_window(&mut self) -> Option<*mut u8> {
        let window = self.window();
        let storage = self.storage_mut();
        storage.clear();
        if storage.capacity() < window && storage.try_reserve_exact(window).is_err() {
            return None;
        }
        Some(storage.as_mut_ptr())
    }

    #[cfg(test)]
    pub(super) fn set_window(&mut self, window: usize) {
        self.window = window;
    }
}
