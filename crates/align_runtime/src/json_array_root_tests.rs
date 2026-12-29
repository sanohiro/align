//! Plan183: direct ABI ownership, exact tags and complete-root validation.
use super::*;

#[test]
fn borrowed_json_array_publishes_only_valid_headers() -> Result<(), Box<dyn std::error::Error>> {
    let marker = b"sentinel";
    let mut out = AlignStr { ptr: marker.as_ptr(), len: 8 };
    let null = core::ptr::null_mut();
    for bytes in [b"".as_slice(), b"null", br#"["ok",false]"#, br#"["ok"] trailing"#,
        br#"["\n"]"#, br#"["\uD800"]"#, b"[\"\xff\"]", b"[\"a\0b\"]"] {
        assert_eq!(unsafe {
            align_rt_json_decode_str_array(bytes.as_ptr(), i64::try_from(bytes.len())?, &mut out, null)
        }, 1, "{bytes:?}");
        assert_eq!((out.ptr, out.len), (marker.as_ptr(), 8));
    }
    for (ptr, len) in [(core::ptr::null(), 0), (core::ptr::null(), 5), (marker.as_ptr(), -1)] {
        assert_eq!(unsafe { align_rt_json_decode_str_array(ptr, len, &mut out, null) }, 1);
        assert_eq!((out.ptr, out.len), (marker.as_ptr(), 8));
    }
    assert_eq!(unsafe { align_rt_json_decode_str_array(b"[]".as_ptr(), 2, core::ptr::null_mut(), null) }, 1);
    assert_eq!(unsafe { align_rt_json_decode_str_array(b"[]".as_ptr(), 2, &mut out, null) }, 0);
    assert_eq!((out.ptr, out.len), (core::ptr::null(), 0));

    let arena = align_rt_arena_begin();
    let input = br#"["clean","\uD83D\uDE80\u0000"]"#;
    assert_eq!(unsafe {
        align_rt_json_decode_str_array(input.as_ptr(), i64::try_from(input.len())?, &mut out, arena)
    }, 0);
    assert_eq!(out.len, 2);
    let fields = unsafe { core::slice::from_raw_parts(out.ptr.cast::<AlignStr>(), 2) };
    assert_eq!(fields[0].ptr, input[2..].as_ptr());
    assert_eq!(fields[0].len, 5);
    let escaped = &fields[1];
    let (ptr, len) = (escaped.ptr, escaped.len);
    unsafe { align_rt_free(out.ptr.cast_mut()) };
    assert_eq!(unsafe { safe_slice(ptr, len) }, "🚀\0".as_bytes());
    unsafe { align_rt_arena_end(arena) };
    Ok(())
}

#[cfg(feature = "alloc-count")]
#[test]
fn json_string_root_grammar_and_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    let Some(_isolated) = crate::allocation_test::enter() else {
        return Ok(());
    };
    align_rt_requested_live_reset();
    for (source, expected) in [
        (br#""""#.as_slice(), b"".as_slice()),
        (b" \n\"plain\"\t", b"plain"),
        ("\"が\"".as_bytes(), "が".as_bytes()),
        (br#""\"\\\/\b\f\n\r\t""#, b"\"\\/\x08\x0c\n\r\t"),
        (br#""\u0000""#, b"\0"),
        (br#""\uD83D\uDE00""#, "😀".as_bytes()),
        (br#""\u304c""#, "が".as_bytes()),
    ] {
        let mut input = source.to_vec();
        let mut out = AlignStr {
            ptr: core::ptr::null(),
            len: 0,
        };
        let (a, f) = (align_rt_alloc_count(), align_rt_free_count());
        assert_eq!(
            unsafe {
                align_rt_json_decode_scalar(
                    input.as_ptr(),
                    i64::try_from(input.len())?,
                    0x810,
                    (&mut out as *mut AlignStr).cast(),
                )
            },
            0
        );
        input.fill(b'x');
        drop(input);
        assert_eq!(unsafe { safe_slice(out.ptr, out.len) }, expected);
        assert_eq!(out.ptr.is_null(), expected.is_empty());
        assert_eq!(align_rt_alloc_count() - a, i64::from(!expected.is_empty()));
        assert_eq!(
            align_rt_requested_live_bytes(),
            i64::try_from(expected.len())?
        );
        unsafe { align_rt_free(out.ptr.cast_mut()) };
        assert_eq!(align_rt_free_count() - f, i64::from(!expected.is_empty()));
        assert_eq!(align_rt_requested_live_bytes(), 0);
    }
    for (source, allocations) in [
        (b"".as_slice(), 0),
        (b"null", 0),
        (b"true", 0),
        (b"false", 0),
        (b"1", 0),
        (b"1.5", 0),
        (b"[]", 0),
        (b"{}", 0),
        (br#""unterminated"#, 0),
        (br#""\x""#, 0),
        (br#""\u12""#, 0),
        (br#""\ud800""#, 0),
        (br#""\udc00""#, 0),
        (br#""\udc00\ud800""#, 0),
        (br#""\ud800\u0041""#, 0),
        (b"\"raw\n\"", 0),
        (b"\"\0\"", 0),
        (b"\"\xff\"", 0),
        (b"\"a\"\xff", 0),
        (br#""a" x"#, 1),
        (br#""a""b""#, 1),
        (br#""a"[]"#, 1),
        (br#""\u304c" {}"#, 1),
        (br#""" x"#, 0),
        (b"\x0b\"a\"", 0),
        (b"\"a\"\x0b", 1),
    ] {
        let marker = b"sentinel";
        let mut out = AlignStr {
            ptr: marker.as_ptr(),
            len: 8,
        };
        let (a, f) = (align_rt_alloc_count(), align_rt_free_count());
        assert_eq!(
            unsafe {
                align_rt_json_decode_scalar(
                    source.as_ptr(),
                    i64::try_from(source.len())?,
                    0x810,
                    (&mut out as *mut AlignStr).cast(),
                )
            },
            1,
            "{source:?}"
        );
        assert_eq!((out.ptr, out.len), (marker.as_ptr(), 8), "{source:?}");
        assert_eq!(align_rt_alloc_count() - a, allocations, "{source:?}");
        assert_eq!(align_rt_free_count() - f, allocations, "{source:?}");
        assert_eq!(align_rt_requested_live_bytes(), 0, "{source:?}");
    }
    for tag in [
        -1,
        0,
        3,
        0x108,
        0x201,
        0x310,
        0x800,
        0x808,
        0x910,
        0x10810,
        0x100101,
        i32::MAX,
    ] {
        for source in [b"".as_slice(), b"1", br#""a""#] {
            let mut out = [0xfeed_u64; 2];
            let before = align_rt_alloc_count();
            assert_eq!(
                unsafe {
                    align_rt_json_decode_scalar(
                        source.as_ptr(),
                        i64::try_from(source.len())?,
                        tag,
                        out.as_mut_ptr().cast(),
                    )
                },
                1
            );
            assert_eq!(out, [0xfeed; 2]);
            assert_eq!(align_rt_alloc_count(), before);
        }
    }
    for tag in [
        1, 2, 4, 8, 0x10001, 0x10002, 0x10004, 0x10008, 0x101, 0x204, 0x208,
    ] {
        let input = if tag == 0x101 {
            b"true".as_slice()
        } else {
            b"1"
        };
        let mut out = [0_u64; 2];
        let before = align_rt_alloc_count();
        assert_eq!(
            unsafe {
                align_rt_json_decode_scalar(
                    input.as_ptr(),
                    i64::try_from(input.len())?,
                    tag,
                    out.as_mut_ptr().cast(),
                )
            },
            0
        );
        assert_ne!(out[0], 0);
        assert_eq!(align_rt_alloc_count(), before);
    }
    Ok(())
}

/// Every kind of array keeps its bytes across the limit of its stage and the growth of the vector
/// after it, as a root and in a field, and publishes nothing when text follows it.
#[test]
fn json_decode_array_inline_and_spill_bytes() -> Result<(), Box<dyn std::error::Error>> {
    for (tag, token, element) in [
        (0x101, "true", vec![1]),
        (0x204, "-1.5", (-1.5_f32).to_le_bytes().to_vec()),
        (0x208, "1.25", 1.25_f64.to_le_bytes().to_vec()),
        (1, "255", vec![255]),
        (0x10002, "-257", (-257_i16).to_le_bytes().to_vec()),
        (4, "65537", 65537_u32.to_le_bytes().to_vec()),
        (8, "18446744073709551615", u64::MAX.to_le_bytes().to_vec()),
        // A view is compared by the text it borrows.
        (0x310, "\"view\"", vec![0; size_of::<AlignStr>()]),
    ] {
        let boundary = if tag == 0x310 { JSON_STR_STAGE_VIEWS } else { JSON_SCALAR_STAGE_BYTES / element.len() };
        for n in [boundary - 1, boundary, boundary + 1, 2 * boundary, 2 * boundary + 1, 5 * boundary + 3] {
            let array = format!("[ {} ]", vec![token; n].join(", "));
            for field in [false, true] {
                let mut output = AlignStr { ptr: core::ptr::null(), len: 0 };
                for (suffix, expected) in [(" x", 1), ("", 0)] {
                    let text = if field { format!("{{\"a\":{array}{suffix}}}") } else { format!("{array}{suffix}") };
                    let (ptr, len) = (text.as_ptr(), i64::try_from(text.len())?);
                    let status = unsafe {
                        if field {
                            let element = (tag >> 8 & 0xf) << 20 | (tag & 0xff) << 24 | (tag & 0x1_0000);
                            let desc = JsonField { name_ptr: b"a".as_ptr(), name_len: 1, tag: 0x710 | element, offset: 0, sub: core::ptr::null(), opt_tag: -1 };
                            let (out, null, arena) = ((&raw mut output).cast(), core::ptr::null(), core::ptr::null_mut());
                            align_rt_json_decode(ptr, len, &desc, 1, out, 16, null, 0, 0, arena)
                        } else if tag == 0x310 {
                            align_rt_json_decode_str_array(ptr, len, &mut output, core::ptr::null_mut())
                        } else {
                            align_rt_json_decode_array(ptr, len, tag, &mut output)
                        }
                    };
                    assert_eq!(status, expected, "{text}");
                    if status != 0 {
                        assert!(output.ptr.is_null() && output.len == 0, "{text}");
                        continue;
                    }
                    assert_eq!(output.len, i64::try_from(n)?, "{text}");
                    if tag == 0x310 {
                        let views = unsafe { safe_slice(output.ptr.cast::<AlignStr>(), output.len) };
                        assert!(views.iter().all(|view| unsafe { safe_slice(view.ptr, view.len) } == b"view"), "{text}");
                    } else {
                        let got = unsafe { safe_slice(output.ptr, i64::try_from(n * element.len())?) };
                        assert_eq!(got, element.repeat(n), "{text}");
                    }
                    unsafe { align_rt_free(output.ptr.cast_mut()) };
                }
            }
        }
    }
    Ok(())
}

/// An array which fits its staging leaves the stack only when it is published: four owned
/// strings, sixty-four bytes of scalars and eight borrowed strings, as a root and in a field.
#[cfg(feature = "alloc-count")]
fn json_array_inline_staging() -> Result<(), Box<dyn std::error::Error>> {
    let strings = |n: i64| format!("[{}]", (1..=n).map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(","));
    let numbers = |n: i64| format!("[{}]", (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    // The element tag, the text, its elements, and whether it is decoded as a field.
    let mut cases = Vec::new();
    for (tag, fits) in [(0x810, 4), (0x10008, 8), (0x10004, 16), (0x101, 64), (0x310, 8)] {
        for count in [fits, fits + 1] {
            let text = match tag {
                0x810 | 0x310 => strings(count),
                0x101 => format!("[{}]", vec!["true"; usize::try_from(count)?].join(",")),
                _ => numbers(count),
            };
            cases.extend([(tag, text.clone(), count, false), (tag, format!("{{\"a\":{text}}}"), count, true)]);
        }
    }
    for (tag, input, count, field) in cases {
        let fits = count % 2 == 0;
        let mut out = AlignStr { ptr: core::ptr::null(), len: 0 };
        let (ptr, len) = (input.as_ptr(), i64::try_from(input.len())?);
        let before = global_alloc_count();
        let status = unsafe {
            if field {
                let element = (tag >> 8 & 0xf) << 20 | (tag & 0xff) << 24 | (tag & 0x1_0000);
                let tag = if tag == 0x810 { 0x910 } else { 0x710 | element };
                let desc = JsonField { name_ptr: b"a".as_ptr(), name_len: 1, tag, offset: 0, sub: core::ptr::null(), opt_tag: -1 };
                let (out, null, arena) = ((&raw mut out).cast(), core::ptr::null(), core::ptr::null_mut());
                align_rt_json_decode(ptr, len, &desc, 1, out, 16, null, 0, 0, arena)
            } else if tag == 0x310 {
                align_rt_json_decode_str_array(ptr, len, &mut out, core::ptr::null_mut())
            } else {
                align_rt_json_decode_array(ptr, len, tag, &mut out)
            }
        };
        assert_eq!(global_alloc_count() - before, u64::from(!fits), "{tag:#x} {input}");
        assert_eq!((status, out.len), (0, count), "{tag:#x} {input}");
        match tag {
            0x810 => {
                for text in unsafe { safe_slice(out.ptr.cast::<AlignStr>(), count) } {
                    unsafe { align_rt_free(text.ptr.cast_mut()) };
                }
            }
            0x310 => {
                let texts = unsafe { safe_slice(out.ptr.cast::<AlignStr>(), count) };
                let texts = texts.iter().map(|text| unsafe { safe_slice(text.ptr, text.len) });
                assert!(texts.eq((1..=count).map(|i| i.to_string().into_bytes())), "{input}");
            }
            0x10008 => {
                assert_eq!(unsafe { safe_slice(out.ptr.cast::<i64>(), count) }, &(1..=count).collect::<Vec<_>>());
            }
            0x10004 => {
                let values = unsafe { safe_slice(out.ptr.cast::<i32>(), count) };
                assert!(values.iter().map(|&value| i64::from(value)).eq(1..=count), "{input}");
            }
            _ => assert!(unsafe { safe_slice(out.ptr, count) }.iter().all(|&value| value == 1), "{input}"),
        }
        unsafe { align_rt_free(out.ptr.cast_mut()) };
    }
    Ok(())
}

#[cfg(feature = "alloc-count")]
#[test]
fn json_string_array_root_grammar_and_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    let Some(_isolated) = crate::allocation_test::enter() else {
        return Ok(());
    };
    // The requested-live map uses Rust allocations. Check staging before activating it.
    json_array_inline_staging()?;
    align_rt_requested_live_reset();
    let success: &[(&[u8], &[&[u8]])] = &[
        (b"[]", &[]),
        (b" \n[\"\"]\t", &[b""]),
        (br#"["a","b","","c","d"]"#, &[b"a", b"b", b"", b"c", b"d"]),
        (
            "[\"が\",\"voice\",\"が\"]".as_bytes(),
            &["が".as_bytes(), b"voice", "が".as_bytes()],
        ),
        (
            br#"["\"\\\/\b\f\n\r\t","\u0000","\uD83D\uDE00","\u304c"]"#,
            &[
                b"\"\\/\x08\x0c\n\r\t",
                b"\0",
                "😀".as_bytes(),
                "が".as_bytes(),
            ],
        ),
    ];
    for (source, expected) in success {
        let mut input = source.to_vec();
        let mut output = AlignStr {
            ptr: core::ptr::null(),
            len: 0,
        };
        let (a, f) = (align_rt_alloc_count(), align_rt_free_count());
        assert_eq!(
            unsafe {
                align_rt_json_decode_array(
                    input.as_ptr(),
                    i64::try_from(input.len())?,
                    0x810,
                    &mut output,
                )
            },
            0
        );
        input.fill(b'x');
        drop(input);
        assert_eq!(output.len, i64::try_from(expected.len())?);
        let allocation_count = i64::from(!expected.is_empty())
            + i64::try_from(expected.iter().filter(|v| !v.is_empty()).count())?;
        assert_eq!(align_rt_alloc_count() - a, allocation_count);
        let headers = unsafe { safe_slice(output.ptr.cast::<AlignStr>(), output.len) };
        for (header, bytes) in headers.iter().zip(*expected) {
            assert_eq!(unsafe { safe_slice(header.ptr, header.len) }, *bytes);
        }
        // Independent identical values must still have separate owned payloads.
        if headers.len() == 3 {
            assert_ne!(headers[0].ptr, headers[2].ptr);
        }
        for header in headers {
            unsafe { align_rt_free(header.ptr.cast_mut()) };
        }
        unsafe { align_rt_free(output.ptr.cast_mut()) };
        assert_eq!(align_rt_free_count() - f, allocation_count);
        assert_eq!(align_rt_requested_live_bytes(), 0);
    }
    let failures: &[(&[u8], i64)] = &[
        (b"", 0),
        (b"null", 0),
        (b"{}", 0),
        (b"[", 0),
        (br#"[7]"#, 0),
        (br#"["a",7]"#, 1),
        (br#"["a","b",null]"#, 2),
        (br#"["a","b","c","d","e",null]"#, 5),
        (br#"["a",[]]"#, 1),
        (br#"["a",{}]"#, 1),
        (br#"["a" "b"]"#, 1),
        (br#"["a",]"#, 1),
        (br#"["a",,"b"]"#, 1),
        (br#"["a""#, 1),
        (br#"["a"] x"#, 1),
        (br#"["a"][]"#, 1),
        (br#"["a","\x"]"#, 1),
        (br#"["a","\u12"]"#, 1),
        (br#"["a","\ud800"]"#, 1),
        (br#"["a","\udc00"]"#, 1),
        (br#"["a","\udc00\ud800"]"#, 1),
        (br#"["a","\ud800\u0041"]"#, 1),
        (b"[\"a\",\"raw\n\"]", 1),
        (b"[\"a\",\"\0\"]", 1),
        (b"[\"a\",\"\xff\"]", 0),
        (b"[\"a\"]\xff", 0),
        (br#"["a","unterminated"#, 1),
        (b"\x0b[]", 0),
    ];
    for (source, allocations) in failures {
        // An unchanged nonzero sentinel distinguishes no publication from zeroing on failure.
        let marker = b"sentinel";
        let mut output = AlignStr {
            ptr: marker.as_ptr(),
            len: 8,
        };
        let (a, f) = (align_rt_alloc_count(), align_rt_free_count());
        assert_eq!(
            unsafe {
                align_rt_json_decode_array(
                    source.as_ptr(),
                    i64::try_from(source.len())?,
                    0x810,
                    &mut output,
                )
            },
            1,
            "{source:?}"
        );
        assert_eq!((output.ptr, output.len), (marker.as_ptr(), 8));
        assert_eq!(align_rt_alloc_count() - a, *allocations, "{source:?}");
        assert_eq!(align_rt_free_count() - f, *allocations, "{source:?}");
        assert_eq!(align_rt_requested_live_bytes(), 0);
    }
    // Full private tag validation cannot be skipped by an empty container.
    for tag in [
        -1,
        0,
        3,
        0x108,
        0x201,
        0x310,
        0x800,
        0x808,
        0x910,
        0x10810,
        0x100101,
        i32::MAX,
    ] {
        for source in [b"[]".as_slice(), br#"["a"]"#] {
            let mut output = AlignStr {
                ptr: core::ptr::null(),
                len: 0,
            };
            let before = align_rt_alloc_count();
            assert_eq!(
                unsafe {
                    align_rt_json_decode_array(
                        source.as_ptr(),
                        i64::try_from(source.len())?,
                        tag,
                        &mut output,
                    )
                },
                1
            );
            assert!(output.ptr.is_null() && output.len == 0);
            assert_eq!(align_rt_alloc_count(), before);
        }
    }
    for tag in [
        1, 2, 4, 8, 0x10001, 0x10002, 0x10004, 0x10008, 0x101, 0x204, 0x208, 0x810,
    ] {
        let mut output = AlignStr {
            ptr: core::ptr::null(),
            len: 0,
        };
        assert_eq!(
            unsafe { align_rt_json_decode_array(b"[]".as_ptr(), 2, tag, &mut output) },
            0
        );
        assert!(output.ptr.is_null() && output.len == 0);
    }
    assert_eq!(align_rt_requested_live_bytes(), 0);
    Ok(())
}
