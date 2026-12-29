use super::*;
use std::collections::HashSet;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn check(input: &str, expected: &str) -> TestResult {
    let output = normalize(input).map_err(|code| format!("NFC refused {input:?}: {code}"))?;
    let _owner = Allocation(output.ptr.cast_mut());
    let len = usize::try_from(output.len)?;
    let actual = if len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(output.ptr, len) }
    };
    assert_eq!(actual, expected.as_bytes(), "input {input:?}");
    if !input.is_empty() {
        assert_ne!(output.ptr, input.as_ptr());
    }
    Ok(())
}

fn text(field: &str) -> Result<String, Box<dyn std::error::Error>> {
    field
        .split_whitespace()
        .map(|value| {
            char::from_u32(u32::from_str_radix(value, 16)?)
                .ok_or_else(|| "non-scalar fixture".into())
        })
        .collect()
}

#[test]
fn unicode_nfc_conformance() -> TestResult {
    let data = include_str!("../../data/unicode-16.0.0/NormalizationTest.txt");
    let mut part = "";
    let mut part1 = HashSet::new();
    let mut rows = 0;
    for line in data.lines() {
        let line = line.split('#').next().ok_or("missing fixture line")?.trim();
        if line.starts_with('@') {
            part = line;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let columns = line
            .split(';')
            .take(5)
            .map(text)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(columns.len(), 5);
        for (column, expected) in [(0, 1), (1, 1), (2, 1), (3, 3), (4, 3)] {
            check(&columns[column], &columns[expected])?;
        }
        if part == "@Part1" {
            assert_eq!(columns[0].chars().count(), 1);
            part1.insert(columns[0].chars().next().ok_or("empty Part1")?);
        }
        rows += 1;
    }
    assert_eq!(rows, 19965);
    assert!(!part1.is_empty());
    let mut unchanged = 0;
    for code in 0..=0x10ffff {
        if let Some(value) = char::from_u32(code)
            && !part1.contains(&value)
        {
            let mut bytes = [0u8; 4];
            let input = value.encode_utf8(&mut bytes);
            check(input, input)?;
            unchanged += 1;
        }
    }
    assert_eq!(unchanged + part1.len(), 0x110000 - 0x800);
    Ok(())
}

#[test]
fn unicode_nfc_starters_match_properties() -> TestResult {
    let mut rejected = HashSet::new();
    for line in include_str!("../../data/unicode-16.0.0/UnicodeData.txt").lines() {
        let mut fields = line.split(';');
        let code = fields.next().ok_or("missing scalar")?;
        if fields.nth(2).ok_or("missing class")? != "0" {
            rejected.insert(u32::from_str_radix(code, 16)?);
        }
    }
    assert_eq!(rejected.len(), 934);

    let mut counts = [0, 0];
    for line in include_str!("../../data/unicode-16.0.0/DerivedNormalizationProps.txt").lines() {
        let mut fields = line
            .split('#')
            .next()
            .ok_or("missing line")?
            .split(';')
            .map(str::trim);
        let range = fields.next().ok_or("missing range")?;
        if fields.next() != Some("NFC_QC") {
            continue;
        }
        let index = match fields.next() {
            Some("N") => 0,
            Some("M") => 1,
            _ => return Err("unknown NFC quick check".into()),
        };
        let (start, end) = range.split_once("..").unwrap_or((range, range));
        for code in u32::from_str_radix(start, 16)?..=u32::from_str_radix(end, 16)? {
            counts[index] += 1;
            rejected.insert(code);
        }
    }
    assert_eq!(counts, [1120, 132]);
    for code in 0..=0x10ffff {
        if let Some(value) = char::from_u32(code) {
            assert_eq!(
                nfc_starter(value),
                !rejected.contains(&code),
                "U+{code:04X}"
            );
        }
    }
    Ok(())
}

/// Normalization of the whole text as one part, without the quick check.
fn reference(input: &str) -> String {
    let mut units = Vec::new();
    for value in input.chars() {
        decompose(value, |part| {
            units.push(Unit { value: part, class: combining_class(part), ordinal: units.len() });
            Ok(())
        })
        .unwrap();
    }
    let count = compose_part(&mut units);
    units[..count].iter().map(|unit| unit.value).collect()
}

#[test]
fn unicode_nfc_parts_match_whole_text_normalization() -> TestResult {
    // Starters that compose, decompose or do neither, marks of several classes, class-zero
    // characters that compose backward, and all Hangul kinds.
    const ALPHABET: [char; 27] = [
        'a', 'e', ' ', '\u{e9}', '\u{1e69}', '\u{212b}', '\u{f900}', '\u{fb1d}', '\u{344}', '\u{301}',
        '\u{300}', '\u{323}', '\u{315}', '\u{327}', '\u{345}', 'か', 'が', '\u{3099}', '日', '\u{1100}',
        '\u{1161}', '\u{11a8}', '가', '각', '\u{9c7}', '\u{9be}', '\u{1d15e}',
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 32).unwrap() % bound
    };
    for &a in &ALPHABET {
        for &b in &ALPHABET {
            for &c in &ALPHABET {
                let input = String::from_iter([a, b, c]);
                check(&input, &reference(&input))?;
            }
        }
    }
    // Text below U+0300 is skipped in blocks. Move the first changing part across their ends.
    for filler in ["x", "é", "xé"] {
        for length in 0..=40 {
            for part in ["e\u{301}", "é\u{323}", "\u{301}", "か\u{3099}", "が", ""] {
                let prefix: String = filler.chars().cycle().take(length).collect();
                let input = format!("{prefix}{part}{prefix}{part}x");
                check(&input, &reference(&input))?;
            }
        }
    }
    for _ in 0..60_000 {
        let input: String = (0..4 + next(20)).map(|_| ALPHABET[next(ALPHABET.len())]).collect();
        check(&input, &reference(&input))?;
    }
    Ok(())
}

#[test]
fn unicode_nfc_data_identity() {
    assert_eq!(crate::unicode_data::VERSION, "16.0.0");
    assert!(
        include_str!("../../../../apps/unicode/pkg/unicode.align")
            .contains("pub fn version() -> str = \"16.0.0\"")
    );
    assert_eq!(
        (CCC.len(), DECOMPOSITION.len(), COMPOSITION.len()),
        (934, 2081, 961)
    );
    assert!(CCC.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(CCC.iter().all(|entry| entry.1 > 0));
    assert!(DECOMPOSITION.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(
        DECOMPOSITION
            .iter()
            .all(|entry| !entry.1.is_empty() && entry.1.len() <= 4)
    );
    assert!(
        COMPOSITION
            .windows(2)
            .all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1))
    );
    assert_eq!(extent(usize::MAX, 2), None);
    assert_eq!(extent(usize::MAX / 2 + 1, 1), None);
    assert_eq!(extent(usize::MAX / 2, 1), Some(usize::MAX / 2));
    assert_eq!(extent(0, mem::size_of::<Unit>()), Some(0));
}

#[test]
fn unicode_nfc_long_and_boundary_text() -> TestResult {
    for (input, expected) in [
        ("", ""),
        ("abc\0\u{10ffff}\u{0378}", "abc\0\u{10ffff}\u{0378}"),
        ("か\u{3099}くせい", "がくせい"),
        ("e\u{0301}", "é"),
        ("A\u{030a}", "Å"),
        ("각", "각"),
        ("Å", "Å"),
        ("\u{0344}", "\u{0308}\u{0301}"),
        ("a\u{0305}\u{0301}", "a\u{0305}\u{0301}"),
    ] {
        check(input, expected)?;
    }
    let plain = "x".repeat(10000);
    check(&plain, &plain)?;
    check(&format!("{plain}e\u{301}"), &format!("{plain}é"))?;
    let input = format!("x{}{}", "\u{0315}".repeat(9000), "\u{0300}".repeat(9000));
    let expected = format!("x{}{}", "\u{0300}".repeat(9000), "\u{0315}".repeat(9000));
    check(&input, &expected)?;
    Ok(())
}

#[test]
fn unicode_nfc_native_admission() -> TestResult {
    let mut output = AlignStr {
        ptr: ptr::dangling(),
        len: 99,
    };
    let out = &mut output as *mut AlignStr;
    unsafe {
        assert_eq!(
            align_rt_unicode_nfc(ptr::null_mut(), ptr::null(), -1),
            AL_INVALID
        );
        assert_eq!(
            align_rt_unicode_nfc(1usize as *mut AlignStr, ptr::null(), -1),
            AL_INVALID
        );
        let wrapping = usize::MAX & !(mem::align_of::<AlignStr>() - 1);
        assert_eq!(
            align_rt_unicode_nfc(wrapping as *mut AlignStr, ptr::null(), -1),
            AL_INVALID
        );
        for (input, length) in [
            (ptr::null(), -1),
            (ptr::null(), 1),
            (usize::MAX as *const u8, i64::MAX),
            (usize::MAX as *const u8, 1),
            (out.cast(), 1),
        ] {
            output.ptr = ptr::dangling();
            output.len = 99;
            assert_eq!(align_rt_unicode_nfc(out, input, length), AL_INVALID);
            assert!(output.ptr.is_null());
            assert_eq!(output.len, 0);
        }
        for bytes in [
            &b"\xff"[..],
            &b"\xc0\x80"[..],
            &b"\xed\xa0\x80"[..],
            &b"\xf4\x90\x80\x80"[..],
        ] {
            assert_eq!(
                align_rt_unicode_nfc(out, bytes.as_ptr(), i64::try_from(bytes.len())?),
                AL_INVALID
            );
            assert!(output.ptr.is_null());
            assert_eq!(output.len, 0);
        }
        assert_eq!(align_rt_unicode_nfc(out, ptr::null(), 0), 0);
        assert!(output.ptr.is_null());
        assert_eq!(output.len, 0);
        assert_eq!(align_rt_unicode_nfc(out, "e\u{301}".as_ptr(), 3), 0);
        let _guard = Allocation(output.ptr.cast_mut());
        assert_eq!(
            slice::from_raw_parts(output.ptr, usize::try_from(output.len)?),
            "é".as_bytes()
        );
    }
    Ok(())
}

#[cfg(feature = "alloc-count")]
#[test]
fn unicode_nfc_allocation_lifecycle() -> TestResult {
    use crate::{
        OWNED_ALLOC_FAIL_AFTER, align_rt_alloc_count, align_rt_free_count,
        align_rt_requested_live_bytes, align_rt_requested_live_reset,
    };
    use core::sync::atomic::Ordering::Relaxed;
    let Some(_completion) = crate::allocation_test::enter() else {
        return Ok(());
    };
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            OWNED_ALLOC_FAIL_AFTER.store(-1, Relaxed);
        }
    }
    let _reset = Reset;
    for (source, expected, allocations) in [
        ("ASCII\0\x7f", "ASCII\0\x7f", 1),
        ("日本語\0🙂が", "日本語\0🙂が", 1),
        ("é", "é", 1),
        ("각", "각", 1),
        ("e\u{301}", "é", 2),
        ("日本語か\u{3099}", "日本語が", 2),
        ("\u{1100}\u{1161}", "가", 2),
    ] {
        // Fail at every allocation, then allow exactly the expected count.
        for permitted in 0..=allocations {
            let mut input = source.as_bytes().to_owned();
            let length = i64::try_from(input.len())?;
            let mut output = AlignStr {
                ptr: ptr::dangling(),
                len: 99,
            };
            align_rt_requested_live_reset();
            let (alloc, free) = (align_rt_alloc_count(), align_rt_free_count());
            OWNED_ALLOC_FAIL_AFTER.store(permitted, Relaxed);
            let result = unsafe { align_rt_unicode_nfc(&mut output, input.as_ptr(), length) };
            OWNED_ALLOC_FAIL_AFTER.store(-1, Relaxed);
            assert_eq!(input, source.as_bytes());
            if permitted < allocations {
                assert_eq!(result, AL_CODE + libc::ENOMEM);
                assert!(output.ptr.is_null());
                assert_eq!(output.len, 0);
            } else {
                assert_eq!(result, 0);
                assert_eq!(output.len, i64::try_from(expected.len())?);
                assert!(!output.ptr.is_null());
                assert_ne!(output.ptr, input.as_ptr());
                let _owner = Allocation(output.ptr.cast_mut());
                assert_eq!(align_rt_requested_live_bytes(), output.len);
                assert_eq!(align_rt_free_count() - free, allocations - 1);
                input.fill(0);
                assert_eq!(
                    unsafe { slice::from_raw_parts(output.ptr, expected.len()) },
                    expected.as_bytes()
                );
            }
            assert_eq!(align_rt_alloc_count() - alloc, permitted);
            assert_eq!(align_rt_free_count() - free, permitted);
            assert_eq!(align_rt_requested_live_bytes(), 0);
        }
    }
    for bytes in [&b""[..], &b"\xff"[..]] {
        OWNED_ALLOC_FAIL_AFTER.store(0, Relaxed);
        let mut output = AlignStr {
            ptr: ptr::dangling(),
            len: 99,
        };
        let result = unsafe {
            align_rt_unicode_nfc(&mut output, bytes.as_ptr(), i64::try_from(bytes.len())?)
        };
        assert_eq!(result, if bytes.is_empty() { 0 } else { AL_INVALID });
        assert_eq!(OWNED_ALLOC_FAIL_AFTER.load(Relaxed), 0);
        assert!(output.ptr.is_null());
        assert_eq!(output.len, 0);
    }
    Ok(())
}
