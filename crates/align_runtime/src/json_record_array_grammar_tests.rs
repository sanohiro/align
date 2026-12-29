//! Plans 187 and 412: full record array grammar, exact selected values and publication.
use super::*;

struct ArenaOwner(*mut Arena);
impl Drop for ArenaOwner {
    fn drop(&mut self) {
        unsafe { align_rt_arena_end(self.0) };
    }
}

fn fields() -> [JsonField; 1] {
    [JsonField {
        name_ptr: b"id".as_ptr(),
        name_len: 2,
        tag: 0x10008,
        offset: 0,
        sub: core::ptr::null(),
        opt_tag: -1,
    }]
}

fn observe(source: &[u8], soa: bool) -> (i32, Vec<i64>, bool) {
    let arena = ArenaOwner(align_rt_arena_begin());
    let sentinel = core::ptr::NonNull::<u8>::dangling().as_ptr().cast_const();
    let mut out = AlignStr {
        ptr: sentinel,
        len: 73,
    };
    let descs = fields();
    let len = i64::try_from(source.len()).expect("bounded fixture");
    let status = unsafe {
        if soa {
            align_rt_json_decode_soa(
                source.as_ptr(),
                len,
                descs.as_ptr(),
                1,
                arena.0,
                &mut out,
                core::ptr::null(),
                0,
                0,
            )
        } else {
            align_rt_json_decode_struct_array(
                source.as_ptr(),
                len,
                descs.as_ptr(),
                1,
                8,
                &mut out,
                core::ptr::null(),
                0,
                0,
                core::ptr::null_mut(),
            )
        }
    };
    let untouched = out.ptr == sentinel && out.len == 73;
    let values = if status == 0 {
        unsafe { safe_slice(out.ptr.cast::<i64>(), out.len) }.to_vec()
    } else {
        Vec::new()
    };
    if !soa && out.ptr != sentinel {
        unsafe { align_rt_free(out.ptr.cast_mut()) };
    }
    (status, values, untouched)
}

#[test]
fn indexed_json_record_array_grammar_matrix() {
    let valid: &[(&[u8], &[i64])] = &[
        (b"[]", &[]),
        (b" \t[ { \"id\" : 1 } , {\"id\":-2} ]\r\n", &[1, -2]),
        (br#"[{"id":1,"skip":1e100000}]"#, &[1]),
        (
            br#"[{"id":1,"skip":{"x":[null,true,false,{},[],"\uD83D\uDE00"]}}]"#,
            &[1],
        ),
        (br#"[{"\u0069d":1},{"id":2}]"#, &[1, 2]),
        (br#"[{"id":1,"x":0,"x":1},{"x":{},"id":2,"x":[]}]"#, &[1, 2]),
        (br#"[{"id":1,"":1},{"id":2,"" : {"id":3}}]"#, &[1, 2]),
        (
            br#"[{"z\"q":0,"id":1},{"z\"q":[],"id":2},{"q":3,"id":4}]"#,
            &[1, 2, 4],
        ),
        (
            br#"[{"id":1,"skip":{}},{"id":2,"skip":[{"id":9}]},{"id":3}]"#,
            &[1, 2, 3],
        ),
        (
            br#"[{"id":1},{"id":2,"extra":{}},{"id":3,"other":0}]"#,
            &[1, 2, 3],
        ),
        (
            br#"[{"aaa":0,"aaaaaaaaa":0,"aaaaaaaaaaaaaaa":0,"id":1},{"aaa":0,"x":0,"x":0,"id":2}]"#,
            &[1, 2],
        ),
    ];
    let invalid: &[&[u8]] = &[
        b"",
        b"{}",
        b"null",
        b"true",
        b"42",
        b"[",
        b"]",
        b"[][]",
        b"[]x",
        b"x[]",
        b"[42]",
        b"[true]",
        b"[false]",
        b"[null]",
        b"[\"text\"]",
        b"[[]]",
        b"[,]",
        b"[{},]",
        b"[{},,{}]",
        b"[{}{}]",
        b"[{}",
        b"[{]}",
        br#"[{"id":1},,{"id":2}]"#,
        br#"[{"id":1},]"#,
        br#"[{"id":1} {"id":2}]"#,
        br#"[{"id":1,"skip":bogus}]"#,
        br#"[{"id":1,"skip":truefalse}]"#,
        br#"[{"id":1,"skip":nullx}]"#,
        br#"[{"id":1,"skip":01}]"#,
        br#"[{"id":1,"skip":1e+}]"#,
        br#"[{"id":1,"skip":1.}]"#,
        br#"[{"id":1,"skip":[1,]}]"#,
        br#"[{"id":1,"skip":{"x":0,}}]"#,
        br#"[{"id":1,"skip":{"x" 0}}]"#,
        br#"[{"id":1,"skip":{"x"::0}}]"#,
        br#"[{"id":1,"skip":{"x":}}]"#,
        br#"[{"id":1,"skip":{x:0}}]"#,
        br#"[{"id":1,"skip":"\uD800"}]"#,
        br#"[{"id":1,"skip":"\x00"}]"#,
        b"[{\"id\":1,\"skip\":\"\xff\"}]",
        b"[{\"id\":1,\"skip\":\"\n\"}]",
        // Valid syntax still requires exact schema and selected-value consumption.
        b"[{}]",
        br#"[{"id":1.5}]"#,
        br#"[{"id":1e2}]"#,
        br#"[{"id":null}]"#,
        br#"[{"id":true}]"#,
        br#"[{"id":1,"id":2}]"#,
        br#"[{"id":9223372036854775808}]"#,
        br#"[{"id":1,"skip":0},{"id":2,"skip":bogus}]"#,
        br#"[{"id":1,"skip":0},{"id":2,"id":3}]"#,
        br#"[{"id":1,"skip":0},{"id":2,"\u0069d":3}]"#,
        br#"[{"id":1,"skip":0},{"x\"id":2,"skip":3}]"#,
        br#"[{"id":1},{}]"#,
        br#"[{"id":1},{"id":2.5}]"#,
        br#"[{"id":1},{"id":2e3}]"#,
        br#"[{"id":1},{"id":2}] trailing"#,
    ];
    for soa in [false, true] {
        for &(source, expected) in valid {
            let (status, values, _) = observe(source, soa);
            assert_eq!(status, 0, "soa={soa}: {source:?}");
            assert_eq!(values, expected, "soa={soa}: {source:?}");
        }
        for source in invalid {
            let (status, _, untouched) = observe(source, soa);
            assert_eq!(status, 1, "soa={soa}: {source:?}");
            assert!(untouched, "error published output: soa={soa}: {source:?}");
        }
        // No new recursive-stack limit for deeply nested projected data.
        let nested = format!(
            "[{{\"id\":7,\"skip\":{}0{}}}]",
            "[".repeat(4096),
            "]".repeat(4096)
        );
        assert_eq!(observe(nested.as_bytes(), soa).0, 0);
        let malformed = nested.replacen('0', "0,", 1);
        assert_eq!(observe(malformed.as_bytes(), soa).0, 1);

        // Each unwind visits siblings in both kinds of container before
        // reaching a second row. Neither closer is legal after a comma.
        let prefix = r#"[{"skip":"#.to_owned() + &r#"[{"a":"#.repeat(1024);
        let suffix = r#","b":2},true]"#.repeat(1024) + r#","id":7},{"id":8}]"#;
        let mixed = format!("{prefix}0{suffix}");
        let (status, values, _) = observe(mixed.as_bytes(), soa);
        assert_eq!(status, 0);
        assert_eq!(values, [7, 8]);
        for bad in ["2],true}", "2,},true]", "2},true,]"] {
            let malformed = mixed.replacen("2},true]", bad, 1);
            let (status, _, untouched) = observe(malformed.as_bytes(), soa);
            assert_eq!(status, 1);
            assert!(untouched);
        }
    }
}

#[test]
fn indexed_json_record_array_optional_value_boundary() {
    let descs = [JsonField {
        opt_tag: 8,
        ..fields()[0]
    }];
    for (source, expected) in [
        (br#"[{"id":null}]"#.as_slice(), Some(None)),
        (br#"[{}]"#.as_slice(), Some(None)),
        (br#"[{"id":7}]"#.as_slice(), Some(Some(7i64))),
        (br#"[{"id":1.5}]"#.as_slice(), None),
        (br#"[{"id":1e2}]"#.as_slice(), None),
        (br#"[{"id":nullx}]"#.as_slice(), None),
    ] {
        let mut out = AlignStr {
            ptr: core::ptr::null(),
            len: 0,
        };
        let status = unsafe {
            align_rt_json_decode_struct_array(
                source.as_ptr(),
                i64::try_from(source.len()).expect("bounded fixture"),
                descs.as_ptr(),
                1,
                16,
                &mut out,
                core::ptr::null(),
                0,
                0,
                core::ptr::null_mut(),
            )
        };
        let observed = if status == 0 && out.len == 1 && !out.ptr.is_null() {
            let present = unsafe { *out.ptr.add(8) };
            Some((present, unsafe { out.ptr.cast::<i64>().read_unaligned() }))
        } else {
            None
        };
        unsafe { align_rt_free(out.ptr.cast_mut()) };
        match expected {
            Some(value) => {
                assert_eq!(status, 0, "{source:?}");
                assert_eq!(
                    observed,
                    Some((u8::from(value.is_some()), value.unwrap_or(0)))
                );
            }
            None => {
                assert_eq!(status, 1, "{source:?}");
                assert!(out.ptr.is_null());
                assert_eq!(out.len, 0);
            }
        }
    }
}

/// A row is read alike whatever the spelling and the order of the keys in the row before it.
#[test]
fn json_rows_do_not_depend_on_the_row_before() {
    let rows = [
        r#"{"id":1}"#,
        r#"{"id":2,"x":0}"#,
        r#"{"x":0,"id":3}"#,
        r#"{ "x" : [{"id":9}] , "id" : 4 }"#,
        r#"{"\u0069d":5}"#,
        r#"{"i\u0064":6,"x":0}"#,
        r#"{"i":0,"id":7}"#,
        r#"{"id2":0,"id":8}"#,
        r#"{"x\u0000":0,"id":9}"#,
        r#"{"x":0,"y":"\"","id":10}"#,
        r#"{"y":0,"x":0,"id":11,"z":{}}"#,
        r#"{"id":12,"\u0078":null}"#,
        r#"{"id":13,"id":13}"#,
        r#"{"id":14,"\u0069d":14}"#,
        r#"{"x":0}"#,
        r#"{}"#,
        r#"{"id"}"#,
        r#"{"id:15}"#,
        r#"{"id":16,}"#,
        r#"{id:17}"#,
    ];
    for soa in [false, true] {
        let alone = rows.map(|row| observe(format!("[{row}]").as_bytes(), soa));
        assert_eq!(alone.iter().filter(|one| one.0 == 0).count(), 12);
        for (first, one) in rows.iter().zip(&alone) {
            for (second, two) in rows.iter().zip(&alone) {
                let pair = observe(format!("[{first},{second},{first}]").as_bytes(), soa);
                let status = one.0 | two.0;
                let values = if status == 0 {
                    [&one.1[..], &two.1, &one.1].concat()
                } else {
                    Vec::new()
                };
                assert_eq!(pair, (status, values, status != 0), "{first} {second}");
            }
        }
    }
}

#[cfg(feature = "alloc-count")]
#[test]
fn indexed_json_record_array_grammar_and_schema_cleanup() {
    let Some(_isolated) = crate::allocation_test::enter() else {
        return;
    };
    align_rt_requested_live_reset();
    let descs = [
        JsonField {
            name_ptr: b"text".as_ptr(),
            name_len: 4,
            tag: 0x810,
            offset: 0,
            sub: core::ptr::null(),
            opt_tag: -1,
        },
        JsonField {
            offset: 16,
            ..fields()[0]
        },
    ];
    // The allocations made before the refusal, all of which must be released: the storage of the
    // rows and one text for each row begun with one.
    let cases: &[(&[u8], i64)] = &[
        (br#"[,{"text":"a","id":1}]"#, 1),
        (br#"[{"text":"a","id":1},]"#, 2),
        (br#"[{"text":"a","id":1}"#, 2),
        (br#"[{"text":"a","id":1}] x"#, 2),
        (br#"[{"text":"a","id":1},{"text":"b","id":bogus}]"#, 3),
        (br#"[{"text":"a","id":1},{"text":"b","id":2,"z":[{"q":}]}]"#, 3),
        (br#"[{"text":"a","id":1},{"text":"b","id":"bad"}]"#, 3),
        (br#"[{"text":"a","id":1},{"text":"b","id":1.5}]"#, 3),
        (br#"[{"text":"a","id":1},{"text":"b","missing":2}]"#, 3),
    ];
    for &(source, allocated) in cases {
        let before = (align_rt_alloc_count(), align_rt_free_count());
        let mut out = AlignStr {
            ptr: core::ptr::null(),
            len: 0,
        };
        let status = unsafe {
            align_rt_json_decode_struct_array(
                source.as_ptr(),
                i64::try_from(source.len()).expect("bounded fixture"),
                descs.as_ptr(),
                2,
                24,
                &mut out,
                core::ptr::null(),
                0,
                0,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(status, 1);
        assert!(out.ptr.is_null());
        assert_eq!(out.len, 0);
        let allocations = align_rt_alloc_count() - before.0;
        assert_eq!(allocations, allocated, "{}", String::from_utf8_lossy(source));
        assert_eq!(allocations, align_rt_free_count() - before.1);
        assert_eq!(align_rt_requested_live_bytes(), 0);
    }
}

/// A record of more than 64 fields marks its keys in storage which the rows share.
#[test]
fn json_rows_of_many_fields_check_each_row_alone() {
    let names: Vec<String> = (0..70).map(|i| format!("f{i}")).collect();
    let descs: Vec<JsonField> = names
        .iter()
        .zip(0..)
        .map(|(name, i)| JsonField {
            name_ptr: name.as_ptr(),
            name_len: i64::try_from(name.len()).unwrap_or(0),
            offset: 8 * i,
            ..fields()[0]
        })
        .collect();
    let row = |keys: &mut dyn Iterator<Item = usize>| {
        let members: Vec<String> = keys.map(|key| format!("\"f{key}\":{key}")).collect();
        format!("{{{}}}", members.join(","))
    };
    let whole = row(&mut (0..70));
    let reversed = row(&mut (0..70).rev());
    let short = row(&mut (0..69));
    let repeated = row(&mut (0..70).chain([69]));
    for (second, status) in [(&whole, 0), (&reversed, 0), (&short, 1), (&repeated, 1)] {
        let text = format!("[{whole},{second},{whole}]");
        let mut out = AlignStr { ptr: core::ptr::null(), len: 0 };
        let len = i64::try_from(text.len()).expect("bounded fixture");
        let got = unsafe {
            align_rt_json_decode_struct_array(
                text.as_ptr(),
                len,
                descs.as_ptr(),
                70,
                560,
                &mut out,
                core::ptr::null(),
                0,
                0,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(got, status);
        if status == 0 {
            assert_eq!(out.len, 3);
            let values = unsafe { core::slice::from_raw_parts(out.ptr.cast::<i64>(), 210) };
            assert!(values.iter().zip((0..70).cycle()).all(|(value, want)| *value == want));
            unsafe { align_rt_free(out.ptr.cast_mut()) };
        }
    }
}
