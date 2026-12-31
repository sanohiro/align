//! Source locations and file management. Every IR node carries a [`Span`] so
//! diagnostics can point back to the original source
//! (`docs/impl/01-pipeline.md`, cross-cutting crate).

/// Identifier of a source file. Handed out by [`SourceMap`].
pub type FileId = u32;

/// Byte-offset range `[lo, hi)` within a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: FileId,
    pub lo: u32,
    pub hi: u32,
}

impl Span {
    pub fn new(file: FileId, lo: u32, hi: u32) -> Span {
        Span { file, lo, hi }
    }

    /// Smallest span containing both spans. Assumes the same file.
    pub fn merge(self, other: Span) -> Span {
        debug_assert_eq!(self.file, other.file);
        Span {
            file: self.file,
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }
}

/// Name and contents of a single file.
pub struct SourceFile {
    pub id: FileId,
    pub name: String,
    pub src: String,
}

impl SourceFile {
    /// Convert a byte offset to a 1-based (line, column) (for diagnostics).
    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        let off = (offset as usize).min(self.src.len());
        let mut line = 1u32;
        let mut col = 1u32;
        let mut byte_idx = 0usize;
        for c in self.src.chars() {
            if byte_idx >= off {
                break;
            }
            byte_idx += c.len_utf8();
            if c == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        (line, col)
    }
}

/// Holds all source files.
#[derive(Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
    /// Files which have an id but no text yet.
    reserved: std::collections::BTreeMap<String, FileId>,
}

impl SourceMap {
    pub fn new() -> SourceMap {
        SourceMap::default()
    }

    /// Add a file. The first one of a reserved name gets the reserved id.
    pub fn add_file(&mut self, name: impl Into<String>, src: impl Into<String>) -> FileId {
        let name = name.into();
        if let Some(id) = self.reserved.remove(&name) {
            self.files[id as usize].src = src.into();
            return id;
        }
        let id = self.files.len() as FileId;
        self.files.push(SourceFile {
            id,
            name,
            src: src.into(),
        });
        id
    }

    /// Give `name` its id now, so that it does not depend on when the file is added. Until then the
    /// file is empty.
    pub fn reserve_file(&mut self, name: String) {
        if !self.reserved.contains_key(&name) {
            let id = self.add_file(name.clone(), "");
            self.reserved.insert(name, id);
        }
    }

    pub fn get(&self, id: FileId) -> &SourceFile {
        &self.files[id as usize]
    }

    /// All files, in `FileId` order (index == id). Used by MIR lowering to build a byte-offset →
    /// (line, col) table for debug locations (`docs/impl/09-explain-opt.md`, Slice 3b).
    pub fn files(&self) -> &[SourceFile] {
        &self.files
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reserved_file_keeps_its_id() {
        let mut map = SourceMap::new();
        map.reserve_file("b".to_string());
        map.reserve_file("b".to_string());
        assert_eq!(map.add_file("a", "1"), 1);
        assert_eq!(map.add_file("b", "2"), 0);
        // The name is taken once. After that it is a file like others.
        assert_eq!(map.add_file("b", "3"), 2);
        let texts: Vec<&str> = map.files().iter().map(|file| file.src.as_str()).collect();
        assert_eq!(texts, ["2", "1", "3"]);
    }

    #[test]
    fn test_line_col_utf8() {
        // "あ" is 3 bytes (UTF-8).
        // Line 1: "あ\n" (length: 3 + 1 = 4 bytes)
        // Line 2: "い" (length: 3 bytes)
        let sf = SourceFile {
            id: 0,
            name: "test.rs".to_string(),
            src: "あ\nい".to_string(),
        };

        // Offset 0 (before "あ"): line 1, col 1
        assert_eq!(sf.line_col(0), (1, 1));
        // Offset 3 (after "あ", before "\n"): line 1, col 2
        assert_eq!(sf.line_col(3), (1, 2));
        // Offset 4 (after "\n", before "い"): line 2, col 1
        assert_eq!(sf.line_col(4), (2, 1));
        // Offset 7 (after "い"): line 2, col 2
        assert_eq!(sf.line_col(7), (2, 2));
    }
}
