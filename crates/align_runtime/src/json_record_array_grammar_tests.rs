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
        r#","id":18}"#,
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

/// Three declared fields under keys in every order, with unknown, repeated, missing and escaped
/// ones: a row gives the values its text has, whatever the rows around it and wherever it stands.
#[test]
fn json_keys_in_any_order_after_any_row() {
    let names = [&b"a"[..], b"b", b"c"];
    let descs: Vec<JsonField> = names
        .iter()
        .zip(0..)
        .map(|(name, i)| JsonField { name_ptr: name.as_ptr(), offset: 8 * i, name_len: 1, ..fields()[0] })
        .collect();
    // The spellings of a key, and the declared field each one names.
    let spellings = [("\"a\"", Some(0)), ("\"b\"", Some(1)), ("\"c\"", Some(2)), ("\"x\"", None)];
    let escaped = [("\"\\u0061\"", Some(0)), ("\"a\\u0062\"", None), ("\"\"", None)];
    let mut rows: Vec<(String, Option<[i64; 3]>)> = Vec::new();
    let add = |keys: &[(&str, Option<usize>)], rows: &mut Vec<(String, Option<[i64; 3]>)>| {
        let mut values = [None; 3];
        let mut valid = true;
        let mut text = String::from("{");
        for (&(key, field), value) in keys.iter().zip(10 * i64::try_from(rows.len()).unwrap_or(0)..) {
            text += &format!("{}{key}:{value}", if text.len() > 1 { " , " } else { "" });
            if let Some(field) = field {
                valid &= values[field].replace(value).is_none();
            }
        }
        text.push('}');
        let values = values.map(|value| value.unwrap_or(-1));
        rows.push((text, (valid && !values.contains(&-1)).then_some(values)));
    };
    for first in spellings {
        for second in spellings {
            for third in spellings {
                add(&[first, second, third], &mut rows);
                for fourth in [spellings[3], escaped[0], escaped[1]] {
                    add(&[first, second, third, fourth], &mut rows);
                    add(&[fourth, first, second, third], &mut rows);
                }
            }
        }
    }
    add(&[escaped[0], spellings[1], spellings[2]], &mut rows);
    add(&[spellings[1], escaped[2], spellings[2], escaped[0]], &mut rows);
    add(&[], &mut rows);
    // The orders of a, b and c: alone, with an unknown key at either end, and with an unknown key
    // in the place of `a`, which the escaped spelling supplies at either end. Then the two above.
    assert_eq!(rows.iter().filter(|row| row.1.is_some()).count(), 6 + 6 * 4 + 6 * 2 + 2);

    let decode = |text: &str, soa: bool, single: bool| -> Option<Vec<i64>> {
        let arena = ArenaOwner(align_rt_arena_begin());
        let mut out = AlignStr { ptr: core::ptr::null(), len: 0 };
        let mut one = [0i64; 3];
        let (ptr, len) = (text.as_ptr(), i64::try_from(text.len()).expect("bounded fixture"));
        let null = core::ptr::null();
        let status = unsafe {
            if single {
                let out = one.as_mut_ptr().cast();
                align_rt_json_decode(ptr, len, descs.as_ptr(), 3, out, 24, null, 0, 0, arena.0)
            } else if soa {
                align_rt_json_decode_soa(ptr, len, descs.as_ptr(), 3, arena.0, &mut out, null, 0, 0)
            } else {
                let none = core::ptr::null_mut();
                align_rt_json_decode_struct_array(ptr, len, descs.as_ptr(), 3, 24, &mut out, null, 0, 0, none)
            }
        };
        if status != 0 {
            return None;
        }
        if single {
            return Some(one.to_vec());
        }
        let rows = usize::try_from(out.len).expect("row count");
        let cells = unsafe { safe_slice(out.ptr.cast::<i64>(), out.len * 3) };
        // Columns hold the first field of every row, then the second.
        let values = (0..rows * 3)
            .map(|at| if soa { cells[(at % 3) * rows + at / 3] } else { cells[at] })
            .collect();
        if !soa {
            unsafe { align_rt_free(out.ptr.cast_mut()) };
        }
        Some(values)
    };
    for (text, values) in &rows {
        assert_eq!(decode(text, false, true), values.map(|values| values.to_vec()), "{text}");
    }
    // Every row after every valid row, and between two of them.
    let valid: Vec<&(String, Option<[i64; 3]>)> = rows.iter().filter(|row| row.1.is_some()).collect();
    for soa in [false, true] {
        for (before, lead) in valid.iter().step_by(3).map(|row| (&row.0, row.1.unwrap_or_default())) {
            for (text, values) in &rows {
                let want = values.map(|values| [lead, values, lead, values].concat());
                let array = format!("[{before},{text},{before} , {text}]");
                assert_eq!(decode(&array, soa, false), want, "{array}");
            }
        }
    }
}

/// Rows which come from one another by small changes of their keys, of the blanks around them and of
/// their number, on both sides of the keys which are kept without storage: an array gives for each
/// row what the row gives alone, and is refused where one of them is.
#[test]
fn json_rows_with_small_changes_match_each_row_alone() {
    const FIELDS: usize = 24;
    const WIDTH: usize = 16 * FIELDS;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % u64::try_from(below).unwrap_or(1)).unwrap_or(0)
    };
    // Names of the declared fields and, behind them, of others. The first two fields are required.
    let names: Vec<String> = (0..FIELDS + 4).map(|i| ["k", "key_", "a_long_name_of_field_"][i % 3].to_string() + &i.to_string()).collect();
    let descs: Vec<JsonField> = names
        .iter()
        .zip(0..)
        .take(FIELDS)
        .map(|(name, i)| JsonField {
            name_ptr: name.as_ptr(),
            name_len: i64::try_from(name.len()).unwrap_or(0),
            offset: 16 * i,
            opt_tag: if i < 2 { -1 } else { 16 * i + 8 },
            ..fields()[0]
        })
        .collect();
    let count = i64::try_from(FIELDS).unwrap_or(0);
    let width = i64::try_from(WIDTH).unwrap_or(0);
    let null = core::ptr::null();
    let none = core::ptr::null_mut();
    let alone = |text: &str| -> Option<[u8; WIDTH]> {
        let mut row = [0_u8; WIDTH];
        let len = i64::try_from(text.len()).expect("bounded fixture");
        let status = unsafe { align_rt_json_decode(text.as_ptr(), len, descs.as_ptr(), count, row.as_mut_ptr(), width, null, 0, 0, none) };
        (status == 0).then_some(row)
    };
    let blanks = ["", "", "", " ", "\n  ", "\t"];
    let (mut accepted, mut refused, mut wide) = (0, 0, 0);
    for round in 0..20_000 {
        // A key and the blanks before its comma and its name, and around its colon.
        let mut keys: Vec<(usize, [&str; 4])> = (0..2 + random(FIELDS)).map(|key| (key, [""; 4])).collect();
        let mut rows = Vec::new();
        for _ in 0..1 + random(7) {
            // Most rows are like the one before.
            for _ in 0..[0, 0, 0, 1, 2][random(5)] {
                let at = random(keys.len());
                match random(8) {
                    0 if keys[at].0 >= 2 => drop(keys.remove(at)),
                    1 => keys.insert(at, (FIELDS + random(4), [""; 4])),
                    2 => {
                        // Also a second time, which is refused for a declared one.
                        let key = if round % 4 == 0 { random(FIELDS) } else { FIELDS };
                        keys.insert(at, (key, [""; 4]));
                    }
                    3 => {
                        let other = random(keys.len());
                        keys.swap(at, other);
                    }
                    4 => keys.truncate(keys.len().min(2 + random(FIELDS))),
                    5 => {
                        if let Some(key) = (2..FIELDS).find(|key| keys.iter().all(|have| have.0 != *key)) {
                            keys.push((key, [""; 4]));
                        }
                    }
                    _ => keys[at].1[random(4)] = blanks[random(blanks.len())],
                }
            }
            wide += usize::from(keys.len() > FEW_KEYS);
            let members: Vec<String> = keys
                .iter()
                .enumerate()
                .map(|(at, &(key, [before, open, close, after]))| {
                    let comma = if at > 0 { format!("{before},") } else { String::new() };
                    let value = match random(12) {
                        0 if key >= 2 => "null".to_string(),
                        1 if key >= FIELDS => "[{\"k0\":[]},\"}\"]".to_string(),
                        _ => random(100_000).to_string(),
                    };
                    let name = if random(40) == 0 { names[key].replacen('k', "\\u006b", 1) } else { names[key].clone() };
                    format!("{comma}{open}\"{name}\"{close}:{after}{value}")
                })
                .collect();
            rows.push(format!("{{{}{}}}", members.concat(), blanks[random(blanks.len())]));
        }
        let want: Option<Vec<u8>> = rows.iter().map(|row| alone(row)).collect::<Option<Vec<_>>>().map(|rows| rows.concat());
        let text = format!("[{}]", rows.join(","));
        let mut out = AlignStr { ptr: null.cast(), len: 0 };
        let len = i64::try_from(text.len()).expect("bounded fixture");
        let status = unsafe { align_rt_json_decode_struct_array(text.as_ptr(), len, descs.as_ptr(), count, width, &mut out, null, 0, 0, none) };
        let got = (status == 0).then(|| {
            let bytes = unsafe { safe_slice(out.ptr, out.len * width) }.to_vec();
            unsafe { align_rt_free(out.ptr.cast_mut()) };
            bytes
        });
        assert!(got == want, "{text}");
        if want.is_some() { accepted += 1 } else { refused += 1 }
    }
    assert!(accepted > 10_000 && refused > 500 && wide > 10_000, "{accepted} {refused} {wide}");
}

/// After a row which leaves a key out, those behind it are not expected at their old positions: a
/// row which has the last key twice is refused, whether the keys are kept on the stack or not.
#[test]
fn json_rows_forget_the_keys_behind_a_changed_one() {
    let names: Vec<String> = (0..20).map(|i| format!("f{i}")).collect();
    let descs: Vec<JsonField> = names
        .iter()
        .zip(0..)
        .map(|(name, i)| JsonField {
            name_ptr: name.as_ptr(),
            name_len: i64::try_from(name.len()).unwrap_or(0),
            offset: 16 * i,
            opt_tag: 16 * i + 8,
            ..fields()[0]
        })
        .collect();
    let row = |keys: &[usize]| {
        let members: Vec<String> = keys.iter().map(|key| format!("\"f{key}\":{key}")).collect();
        format!("{{{}}}", members.join(","))
    };
    for last in 2..20 {
        let all: Vec<usize> = (0..=last).collect();
        let short: Vec<usize> = (0..=last).filter(|key| *key != last - 1).collect();
        let twice = [&short[..], &[last]].concat();
        for (third, status) in [(&all, 0), (&short, 0), (&twice, 1)] {
            let text = format!("[{},{},{}]", row(&all), row(&short), row(third));
            let mut out = AlignStr { ptr: core::ptr::null(), len: 0 };
            let len = i64::try_from(text.len()).expect("bounded fixture");
            let null = core::ptr::null();
            let none = core::ptr::null_mut();
            let got = unsafe { align_rt_json_decode_struct_array(text.as_ptr(), len, descs.as_ptr(), 20, 320, &mut out, null, 0, 0, none) };
            assert_eq!(got, status, "{text}");
            unsafe { align_rt_free(out.ptr.cast_mut()) };
        }
    }
}

/// An array in a field grows with its rows, and the rows keep their order.
#[test]
fn json_nested_record_array_of_many_rows() {
    let inner = fields();
    let sub = JsonSubTable {
        descs: inner.as_ptr(),
        n_fields: 1,
        store_size: 8,
        phf: core::ptr::null(),
        phf_len: 0,
        phf_seed: 0,
    };
    let outer = [JsonField { name_ptr: b"rows".as_ptr(), name_len: 4, tag: 0x510, sub: &sub, ..fields()[0] }];
    for count in [0i64, 1, 2, 3, 5, 100] {
        let rows: Vec<String> = (0..count).map(|id| format!("{{\"id\":{id},\"x\":[{id}]}}")).collect();
        let text = format!("{{\"rows\":[{}]}}", rows.join(","));
        let mut out = AlignStr { ptr: core::ptr::null(), len: 0 };
        let status = unsafe {
            align_rt_json_decode(
                text.as_ptr(),
                i64::try_from(text.len()).expect("bounded fixture"),
                outer.as_ptr(),
                1,
                (&raw mut out).cast(),
                16,
                core::ptr::null(),
                0,
                0,
                core::ptr::null_mut(),
            )
        };
        assert_eq!((status, out.len), (0, count));
        assert_eq!(out.ptr.is_null(), count == 0);
        let values = unsafe { safe_slice(out.ptr.cast::<i64>(), out.len) };
        assert!(values.iter().copied().eq(0..count));
        unsafe { align_rt_free(out.ptr.cast_mut()) };
    }
}

/// A skipped value may be 128 levels deep wherever an object is read: in a record, a record in a
/// field, an element of an array in a field, the object of a union and a scanned row. Only
/// directly in a row of a root array, decoded as rows or as columns, is there no limit.
#[test]
fn json_skipped_value_depth_at_every_entry() {
    let id = fields();
    let sub = JsonSubTable {
        descs: id.as_ptr(),
        n_fields: 1,
        store_size: 8,
        phf: core::ptr::null(),
        phf_len: 0,
        phf_seed: 0,
    };
    // A union whose only arm is that record: the tag at 0 and the payload at 8.
    let arms = [JsonField { name_ptr: b"".as_ptr(), name_len: 0, tag: 0x400, offset: 8, sub: &sub, ..fields()[0] }];
    let (class_to_arm, enum_tags) = ([-1i32, -1, -1, 0, -1], [0i32]);
    let union = JsonUnion {
        arms: arms.as_ptr(),
        class_to_arm: class_to_arm.as_ptr(),
        enum_tags: enum_tags.as_ptr(),
        n_arms: 1,
        store_size: 16,
    };
    let field = |name: &'static [u8; 1], tag, sub| [JsonField { name_ptr: name.as_ptr(), name_len: 1, tag, sub, ..fields()[0] }];
    let nested = field(b"n", 0x400, &sub);
    let array = field(b"v", 0x510, &sub);
    let in_union = field(b"u", 0x610, (&raw const union).cast());
    let (null, none) = (core::ptr::null(), core::ptr::null_mut());
    // Whether the record with `value` under an unknown key is accepted at each entry.
    let accepted = |value: &str| -> [bool; 8] {
        let row = format!("{{\"skip\":{value},\"id\":1}}");
        let decode = |text: String, descs: &[JsonField; 1]| {
            let mut out = AlignStr { ptr: core::ptr::null(), len: 0 };
            let len = i64::try_from(text.len()).expect("bounded fixture");
            let status = unsafe {
                align_rt_json_decode(text.as_ptr(), len, descs.as_ptr(), 1, (&raw mut out).cast(), 16, null, 0, 0, none)
            };
            if status == 0 && descs[0].tag == 0x510 {
                unsafe { align_rt_free(out.ptr.cast_mut()) };
            }
            status == 0
        };
        let len = i64::try_from(row.len()).expect("bounded fixture");
        let mut out = [0u8; 16];
        let as_union = unsafe { align_rt_json_decode_union(row.as_ptr(), len, &union, out.as_mut_ptr(), none) };
        let mut cursor = 0;
        let scanned = unsafe {
            align_rt_json_scan_next(row.as_ptr(), len, &mut cursor, id.as_ptr(), 1, out.as_mut_ptr(), 8, null, 0, 0)
        };
        let rows = observe(format!("[{row}]").as_bytes(), false).0;
        let columns = observe(format!("[{row}]").as_bytes(), true).0;
        [
            decode(row.clone(), &id),
            decode(format!("{{\"n\":{row}}}"), &nested),
            decode(format!("{{\"v\":[{row}]}}"), &array),
            decode(format!("{{\"u\":{row}}}"), &in_union),
            as_union == 0,
            scanned == 0,
            rows == 0,
            columns == 0,
        ]
    };
    for (open, close, empty, full) in [("[", "]", "[]", "[1]"), ("{\"k\":", "}", "{}", "{\"k\":1}")] {
        let deep = |levels: usize, leaf: &str| format!("{}{leaf}{}", open.repeat(levels), close.repeat(levels));
        for (levels, leaf, limited) in [(127, full, true), (128, "1", true), (128, empty, true), (128, full, false), (129, "1", false), (129, empty, false)] {
            let want = [limited, limited, limited, limited, limited, limited, true, true];
            assert_eq!(accepted(&deep(levels, leaf)), want, "{levels} of {open} around {leaf}");
        }
    }
}
