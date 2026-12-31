//! Copy prefix states, weighted integer sums and ordinary array ownership.
#![cfg(unix)]
mod common;
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use common::*;

fn assert_output(output: std::process::Output, expected: &str) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
}

const MODEL: &str = r#"module model
pub Meta<T> {value:T,fixed:[i64;2],pair:(i64,bool)}
pub Choice {Value(i64),Empty}
pub Acc {sum:i64,count:i64,small:u8,flag:bool,fraction:f64,meta:Meta<i64>,optional:Option<i64>,result:Result<i64,Error>,choice:Choice}
pub Row {value:i64,keep:bool}
pub fn identity<T>(x:T)->T = x
pub fn combine(a:i32,x:i32)->i32 = a+x
pub fn indirect(a:i32,x:i32)->i32 = combine(a,x)
pub fn prefixes<T>(tag:T,xs:slice<i32>,s:i32)->i32 = xs.scan(s,combine).sum()
pub fn state(sum:i64,count:i64)->Acc = Acc {sum:sum,count:count,small:251,flag:count%2==0,fraction:1.5,meta:Meta {value:sum+1,fixed:[sum+2,count+3],pair:(sum+4,true)},optional:if count%2==0 {Some(sum)} else {None},result:if count%2==0 {Ok(sum)} else {Err(Error.Invalid)},choice:if count%2==0 {Choice.Value(sum)} else {Choice.Empty}}
pub fn step(a:Acc,row:Row)->Acc = state(identity(a.sum)+row.value,a.count+1)
pub fn valid(a:Acc,sum:i64,count:i64)->bool {
  expected:=if count%2==0 {sum} else {-1}
  optional:=a.optional else -1
  result:=match a.result {Ok(x)=>x,Err(e)=>-1}
  choice:=match a.choice {Value(x)=>x,Empty=>-1}
  return a.sum==sum && a.count==count && a.small==251 && a.flag==(count%2==0) && a.fraction==1.5 && a.meta.value==sum+1 && a.meta.fixed[0]==sum+2 && a.meta.fixed[1]==count+3 && a.meta.pair.0==sum+4 && a.meta.pair.1 && optional==expected && result==expected && choice==expected
}
pub fn agrees(xs:slice<i64>,expected:slice<i64>)->bool {
  rows:=xs.map(fn n:i64 {Row {value:n,keep:n%2==0}}).to_array()
  prefix:=rows.where(.keep).scan(state(10,0),step)
  if prefix.len()!=expected.len() {return false}
  mut i:=0
  loop {if i==prefix.len() {break};if !valid(prefix[i],expected[i],i+1) {return false};i=i+1}
  return rows.len()==xs.len()
}
"#;

#[test]
fn record_scan_order_layout_and_replay() {
    owned_fixture::run("record_scan_order_layout_and_replay", |_| {
        assert!(backend_available(), "record scan owner requires LLVM");
        let mut source = String::from(
            "module main\nimport model\nWrap {row:model.Row}\nView {text:str}\n\
             fn imported(xs:slice<i32>,s:i32)->i32 = xs.scan(s,model.indirect).sum()\nfn main(){\n",
        );
        let mut expected = String::new();
        for n in [0, 1, 2, 17, 65] {
            let xs: Vec<i64> = (0..n).map(|i| (i * 7 + 3) % 13 - 6).collect();
            let mut sum = 10;
            let prefix: Vec<_> = xs
                .iter()
                .filter(|x| *x % 2 == 0)
                .map(|x| {
                    sum += x;
                    sum
                })
                .collect();
            let view = |values: &[i64]| {
                if values.is_empty() {
                    "[0][0..0]".to_string()
                } else {
                    format!(
                        "[{}][..]",
                        values
                            .iter()
                            .map(i64::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                }
            };
            source.push_str(&format!(
                "print(model.agrees({},{}))\n",
                view(&xs),
                view(&prefix)
            ));
            expected.push_str("true\n");
        }
        source.push_str(
            r#"
  rows:=[model.Row {value:2,keep:true},model.Row {value:3,keep:false}]
  fixed:=rows.scan(model.state(10,0),model.step)
  sliced:=rows[..].scan(model.state(10,0),model.step)
  mapped:=[2,3].map(fn x:i64 {model.Row {value:x,keep:true}}).scan(model.state(10,0),model.step)
  scalar:=[2,3].scan(model.state(10,0),fn a:model.Acc,x:i64 {model.state(a.sum+x,a.count+1)})
  wraps:=[Wrap {row:model.Row {value:2,keep:true}},Wrap {row:model.Row {value:3,keep:true}}]
  projected:=wraps.row.scan(model.state(10,0),model.step)
  print(model.valid(fixed[0],12,1) && model.valid(fixed[1],15,2))
  print(model.valid(sliced[1],15,2) && model.valid(mapped[1],15,2))
  print(model.valid(scalar[1],15,2) && model.valid(projected[1],15,2))
  projected_scalar:=rows.value.scan(0,fn a:i64,x:i64 {a+x})
  print(projected_scalar[0]==2 && projected_scalar[1]==5)
  views:=[View {text:"ab"},View {text:"xyz"}]
  lengths:=views.scan(0,fn a:i64,row:View {a+row.text.len()})
  print(lengths[0]==2 && lengths[1]==5)
  arena {
    columns:=rows.to_soa()
    from_columns:=columns.scan(model.state(10,0),model.step)
    print(model.valid(from_columns[0],12,1) && model.valid(from_columns[1],15,2))
  }
  input:[i32;2]:=[3,5]
  print(model.prefixes(true,input[..],4))
  print(imported(input[..],4))
}
"#,
        );
        expected.push_str(&"true\n".repeat(6));
        let files = [("main.align", source.as_str()), ("model.align", MODEL)];
        assert_output(
            build_and_run_multi("record-scan-whole", &files, "main.align"),
            &format!("{expected}19\n19\n"),
        );
        let project = Proj::new("record-scan-replay", &files, "main.align");
        let edited = MODEL.replace("= a+x", "= a-x");
        for round in 0..3 {
            if round != 1 {
                let model = if round == 0 { MODEL } else { &edited };
                project.write("model.align", model);
                let files = [("main.align", source.as_str()), ("model.align", model)];
                let built = build_per_unit_multi("scan-import", &files, "main.align");
                let mir = &built.unit("main").mir;
                // The concrete addition is rechecked in the consumer. The wrapper
                // that calls a sibling function crosses as a declaration alone.
                assert!(
                    mir.imported_fns
                        .iter()
                        .any(|f| f.name.as_str() == "model$indirect")
                );
                assert_scan_shape(mir, "model$prefixes$bool", (round == 0).then_some(2));
                assert_scan_shape(mir, "imported", None);
            }
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
                .args(["run", "main.align", "--cache-stats", "-j", "1"])
                .current_dir(&project.dir)
                .env("ALIGNC_CACHE", project.cache_root())
                .env_remove("ALIGN_BUFFER_DONATE")
                .output()
                .unwrap();
            let cache = if round == 1 {
                "2 frontend: 2 hit, 0 miss"
            } else {
                "2 frontend: 0 hit, 2 miss"
            };
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(cache),
                "{output:?}"
            );
            let sum = if round == 2 { -3 } else { 19 };
            assert_output(output, &format!("{expected}{sum}\n{sum}\n"));
        }
    });
}

const COUNTERS: &str = r#"extern "C" fn align_rt_alloc_count()->i64
extern "C" fn align_rt_free_count()->i64
extern "C" fn align_rt_requested_live_reset()
extern "C" fn align_rt_requested_live_bytes()->i64
fn allocated()->i64 = unsafe {align_rt_alloc_count()}
fn freed()->i64 = unsafe {align_rt_free_count()}
fn live()->i64 = unsafe {align_rt_requested_live_bytes()}
"#;
const _: extern "C" fn() -> i64 = align_runtime::align_rt_alloc_count;
const _: extern "C" fn() -> i64 = align_runtime::align_rt_requested_live_bytes;

#[test]
fn record_scan_lifetimes_and_cleanup() {
    owned_fixture::run("record_scan_lifetimes_and_cleanup", |_| {
        let declarations = "Acc {sum:i64,count:i64,pad:u8}\nView {text:str}\n";
        for body in [
            "fn bad()->array<Acc> = arena {[1].scan(Acc {sum:0,count:0,pad:251},fn a:Acc,x:i64 {a})}",
            "fn bad()->array<str> {owner:=\"local\".clone();view:str:=owner;return [1].scan(\"\",fn a:str,x:i64 {view})}",
            "Choice {Text(str),Empty}\nfn bad()->array<Choice> {owner:=\"local\".clone();view:str:=owner;return [1].scan(Choice.Empty,fn a:Choice,x:i64 {Choice.Text(view)})}",
            "fn main(){mut owner:=\"local\".clone();values:=[1].scan(\"\",fn a:str,x:i64 {owner.trim()});owner=\"new\".clone();print(values[0])}",
            "fn main(){mut rows:=[1,2].to_array();result:=rows.scan({rows=[3,4].to_array();0},fn a:i64,x:i64 {a+x});print(result.sum())}",
            "fn main(){mut owner:=\"local\".clone();view:str:=owner;result:=[1].map(fn x:i64 {x+view.len()}).scan({owner=\"new\".clone();0},fn a:i64,x:i64 {a+x});print(result.sum())}",
            "fn main(){mut result:=[1].scan(0,fn a:i64,x:i64 {a+x});view:=result[..];result=[2].scan(0,fn a:i64,x:i64 {a+x});print(view[0])}",
            "fn main(){mut result:=[1].scan(Acc {sum:0,count:0,pad:251},fn a:Acc,x:i64 {a});view:=result[..];result=[2].scan(Acc {sum:0,count:0,pad:251},fn a:Acc,x:i64 {a});print(view[0].sum)}",
            "Owned {text:string}\nfn bad(xs:slice<Owned>)->array<i64> = xs.scan(0,fn a:i64,x:Owned {a})",
            "fn noisy(a:Acc,x:i64)->Acc {print(x);return a}\nfn worker(x:i64)->i64 {a:=[x].scan(Acc {sum:0,count:0,pad:251},noisy);return a.len()}\nfn main(){print([1].par_map(worker).sum())}",
        ] {
            let source = format!("{declarations}{body}");
            let checked = diff_check_multi(
                "record-scan-invalid",
                &[("main.align", &source)],
                "main.align",
            );
            assert!(
                checked.whole_errors && checked.per_unit_errors,
                "{source}\n{}\n{}",
                checked.whole_diags,
                checked.per_unit_diags
            );
        }
        for declaration in [
            "Acc {value:str}",
            "Acc {value:string}",
            "Acc {value:[str;0]}",
            "Choice {Text(str),Empty}\nAcc {value:Choice}",
            "Acc {value:fn(i64)->i64}",
            "layout(C) Acc {value:raw}",
            "align(32) Acc {value:i64}",
        ] {
            let source = format!(
                "{declaration}\nfn bad(a:Acc) {{values:=[1].scan(a,fn previous:Acc,x:i64 {{previous}})}}"
            );
            let checked = diff_check_multi(
                "record-scan-domain",
                &[("main.align", &source)],
                "main.align",
            );
            assert!(
                checked.whole_errors && checked.per_unit_errors,
                "{source}\n{}\n{}",
                checked.whole_diags,
                checked.per_unit_diags
            );
        }
        assert!(backend_available(), "record scan owner requires LLVM");
        let source = format!("{COUNTERS}\n{declarations}\n{LIFETIMES}");
        let expected = format!(
            "{}100\n2\n3\ntrue\n100\ntrue\n100\ntrue\n",
            "true\n".repeat(8)
        );
        let files = [("main.align", source.as_str())];
        assert_output(build_and_run("record-scan-lifetime", &source), &expected);
        assert_output(
            build_per_unit_multi("record-scan-lifetime-units", &files, "main.align").link_and_run(),
            &expected,
        );
    });
}

const LIFETIMES: &str = r#"
Zero {empty:[i64;0]}
fn seed()->Acc = Acc {sum:0,count:0,pad:251}
fn step(a:Acc,x:i64)->Acc = Acc {sum:a.sum+x,count:a.count+1,pad:251}
fn produced()->array<Acc> {
  owner:="ab".clone();view:str:=owner
  rows:=[View {text:view},View {text:view}]
  return rows.map(fn row:View {row.text.len()+view.len()}).scan(seed(),fn a:Acc,x:i64 {step(a,x+view.len())})
}
fn scalar()->array<i64> {owner:="ab".clone();view:str:=owner;return [1,2].scan(0,fn a:i64,x:i64 {a+x+view.len()})}
fn fallible(fail:bool)->Result<array<Acc>,Error> {if fail {return Err(Error.Invalid)};return Ok(produced())}
fn propagate()->Result<i64,Error> {a:=fallible(false).map_err(fn e:Error {e})?;return Ok(a[1].sum)}
fn early(flag:bool)->i64 {a:=[1].scan(if flag {return 7} else {seed()},step);return a[0].sum}
fn early_source(flag:bool)->i64 {xs:=[1];a:=(if flag {return 8} else {xs[..]}).scan(seed(),step);return a[0].sum}
fn initial()->Acc {print(100);return seed()}
fn noisy(a:Acc,x:i64)->Acc {print(x);return step(a,x)}
fn effects(){
  a:=[1,2,3].where(fn x:i64 {x>1}).scan(initial(),noisy);print(a.len()==2 && a[0].sum==2 && a[1].sum==5)
  b:=[1,2].where(fn x:i64 {false}).scan(initial(),noisy);print(b.len()==0)
  c:=[1][0..0].scan(initial(),noisy);print(c.len()==0)
}
fn transitions()->bool {
  selected:=if true {produced()} else {produced()}
  fallback:=fallible(true) else produced()
  optional:Option<array<Acc>>:=Some(produced())
  matched:=match optional {Some(a)=>a,None=>produced()}
  looped:=loop {break produced()}
  mut replaced:=produced();replaced=produced()
  moved:=replaced
  produced()
  temp:=[1,2,3].to_array().scan(seed(),step)
  return selected[1].sum==12 && fallback[1].count==2 && matched[1].pad==251 && looped[0].sum==6 && moved[1].sum==12 && temp[2].sum==6
}
fn independent()->bool {
  mut owner:="ab".clone();view:str:=owner
  a:=[1,2].scan(seed(),fn acc:Acc,x:i64 {step(acc,x+view.len())})
  b:=[1,2].scan(0,fn acc:i64,x:i64 {acc+x+view.len()})
  owner="new".clone()
  return a[0].sum==3 && a[1].sum==7 && b[1]==7
}
fn arena_check()->bool = arena {values:=[1,2,3].scan(seed(),step);values[0].sum==1 && values[2].sum==6}
fn zeros()->bool {
  a:=[1,2,3].scan(Zero {empty:[]},fn z:Zero,x:i64 {z})
  empty:=[1][0..0].scan(seed(),step)
  filtered:=[1,2].where(fn x:i64 {false}).scan(seed(),step)
  return a.len()==3 && empty.len()==0 && filtered.len()==0
}
fn main(){
  unsafe {align_rt_requested_live_reset()}
  a:=allocated();f:=freed()
  print(transitions());print(independent());print(arena_check());print(zeros())
  scalar_result:=scalar();print(scalar_result[0]==3 && scalar_result[1]==7)
  value:=propagate() else -1;print(value==12)
  print(early(true)==7 && early(false)==1 && early_source(true)==8 && early_source(false)==1)
  print(allocated()-a==freed()-f+1 && live()==16)
  effects()
}
"#;

fn assert_scan_shape(mir: &align_mir::Program, name: &str, fused_products: Option<usize>) {
    use align_mir::{DirectCall, Rvalue, Stmt};
    let f = mir
        .fns
        .iter()
        .find(|f| f.name.as_str() == name)
        .unwrap_or_else(|| panic!("missing scan owner {name}"));
    let mut calls = 0;
    let mut fills = 0;
    let mut products = 0;
    for stmt in f.blocks.iter().flat_map(|b| &b.stmts) {
        match stmt {
            Stmt::Let(_, Rvalue::Call(DirectCall::Program(_), _)) => calls += 1,
            Stmt::PtrStore(..) => fills += 1,
            Stmt::Let(_, Rvalue::Bin(align_ast::BinOp::Mul, ..)) => products += 1,
            _ => {}
        }
    }
    let expected = if let Some(count) = fused_products {
        calls == 0 && fills == 0 && products == count
    } else {
        calls > 0 && fills > 0 && products == 0
    };
    assert!(
        expected,
        "{name} fused_products={fused_products:?}\n{}",
        align_mir::print::function_to_string(f)
    );
}

#[test]
fn weighted_scan_shapes() {
    let source = r#"
fn add(a:i32,x:i32)->i32 = a+x
fn swapped(a:i32,x:i32)->i32 { return x+a }
fn noisy(a:i32,x:i32)->i32 { print(x);return a+x }
fn extra(a:i32,x:i32)->i32 { y:=x;return a+x }
fn named(xs:slice<i32>,s:i32)->i32 = xs.scan(0,add).sum()
fn reversed(xs:slice<i32>,s:i32)->i32 = xs.scan(s,swapped).sum()
fn lifted(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {a+x}).sum()
fn same(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {x+x}).sum()
fn subtract(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {a-x}).sum()
fn casted(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {((a as i64)+(x as i64)) as i32}).sum()
fn quotient(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {a/x}).sum()
fn helper(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {add(a,x)}).sum()
fn effect(xs:slice<i32>,s:i32)->i32 = xs.scan(s,noisy).sum()
fn statements(xs:slice<i32>,s:i32)->i32 = xs.scan(s,extra).sum()
fn captured(xs:slice<i32>,s:i32)->i32 = xs.scan(s,fn a:i32,x:i32 {a+x+s}).sum()
fn before(xs:slice<i32>,s:i32)->i32 = xs.where(fn x:i32 {x>0}).scan(s,add).sum()
fn after(xs:slice<i32>,s:i32)->i32 = xs.scan(s,add).map(fn x:i32 {x+1}).sum()
fn owned(xs:array<i32>,s:i32)->i32 = xs.scan(s,add).sum()
fn temporary(xs:slice<i32>,s:i32)->i32 = xs.to_array().scan(s,add).sum()
fn fixed(xs:[i32;2],s:i32)->i32 = xs.scan(s,add).sum()
fn anonymous(xs:slice<i32>,s:i32)->i32 = arena {xs.scan(s,add).sum()}
fn regioned(xs:slice<i32>,s:i32)->i32 = arena out {xs.scan(s,add).sum()}
fn wide(xs:slice<i64>,s:i64)->i64 = xs.scan(s,fn a:i64,x:i64 {a+x}).sum()
fn wide_bound(xs:slice<i64>,s:i64)->i64 {ys:=xs.scan(s,fn a:i64,x:i64 {a+x});return ys.sum()}
fn wide_subtract(xs:slice<i64>,s:i64)->i64 = xs.scan(s,fn a:i64,x:i64 {a-x}).sum()
fn mixed(xs:slice<i32>,s:i64)->i64 = xs.scan(s,fn a:i64,x:i32 {a+(x as i64)}).sum()
fn unsigned_wide(xs:slice<u64>,s:u64)->u64 = xs.scan(s,fn a:u64,x:u64 {a+x}).sum()
fn real(xs:slice<f32>,s:f32)->f32 = xs.scan(s,fn a:f32,x:f32 {a+x}).sum()
fn unsigned(xs:slice<u32>,s:u32)->u32 = xs.scan(s,fn a:u32,x:u32 {a+x}).sum()
fn bound(xs:slice<i32>,s:i32)->i32 {ys:=xs.scan(s,add);return ys.sum()}
fn kept(xs:slice<i32>,s:i32)->array<i32> = xs.scan(s,add)
fn alias(xs:slice<i32>,s:i32)->i32 {ys:=xs.scan(s,add);zs:=ys[..];return ys.sum()+zs[0]}
fn indexed(xs:slice<i32>,s:i32)->i32 = xs.scan(s,add)[0]
fn sliced(xs:slice<i32>,s:i32)->i32 = xs[..].scan(s,add).sum()
fn compound(xs:slice<i32>,s:i32)->i32 = xs.scan(s+1,add).sum()
fn choose(xs:slice<i32>,s:i32)->i32 = (if s>0 {xs.scan(s,add)} else {xs.scan(s,add)}).sum()
fn optional(xs:slice<i32>,s:i32)->i32 {p:Option<array<i32>>:=Some(xs.scan(s,add));return (p else xs.scan(s,add)).sum()}
fn matched(xs:slice<i32>,s:i32)->i32 {p:Option<i32>:=Some(s);ys:=match p {Some(v)=>xs.scan(v,add),None=>xs.scan(s,add)};return ys.sum()}
fn looped(xs:slice<i32>,s:i32)->i32 = (loop {break xs.scan(s,add)}).sum()
fn fallible(xs:slice<i32>,s:i32)->Result<i32,Error> {
  p:Result<array<i32>,Error>:=Ok(xs.scan(s,add))
  return Ok((p.map_err(fn e:Error {e})?).sum())
}
"#;
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "main.align", source);
    assert!(
        !checked.diags.has_errors(),
        "{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let units = build_per_unit_multi("scan-shapes", &[("main.align", source)], "main.align");
    for mir in [&lower_to_mir(&checked.hir), &units.unit("main").mir] {
        for name in ["named", "reversed", "lifted"] {
            assert_scan_shape(mir, name, Some(2));
        }
        assert_scan_shape(mir, "wide", Some(0));
        for name in [
            "same",
            "subtract",
            "casted",
            "quotient",
            "helper",
            "effect",
            "statements",
            "captured",
            "before",
            "after",
            "owned",
            "temporary",
            "fixed",
            "anonymous",
            "regioned",
            "wide_bound",
            "wide_subtract",
            "mixed",
            "unsigned_wide",
            "real",
            "unsigned",
            "bound",
            "kept",
            "alias",
            "indexed",
            "sliced",
            "compound",
            "choose",
            "optional",
            "matched",
            "looped",
            "fallible",
        ] {
            assert_scan_shape(mir, name, None);
        }
    }
}

#[test]
fn weighted_scan_execution() {
    owned_fixture::run("weighted_scan_execution", |_| {
        assert!(backend_available(), "weighted scan owner requires LLVM");
        let values: Vec<_> = [3, 5, i32::MIN, 0, i32::MAX, -7, 8, -23238, 619]
            .into_iter()
            .cycle()
            .take(67)
            .collect();
        let wide: Vec<_> = [3, 5, i64::MIN, 0, i64::MAX, -7, 1_i64 << 33, -23238, 619]
            .into_iter()
            .cycle()
            .take(values.len())
            .collect();
        let mut expected = String::new();
        for n in 0..=values.len() {
            for mut state in [i32::MIN, i32::MAX, 0] {
                let mut total = 0_i32;
                for &x in &values[..n] {
                    state = state.wrapping_add(x);
                    total = total.wrapping_add(state);
                }
                expected.push_str(&format!("{total}\n"));
            }
            for mut state in [i64::MIN, i64::MAX, 0] {
                let mut total = 0_i64;
                for &x in &wide[..n] {
                    state = state.wrapping_add(x);
                    total = total.wrapping_add(state);
                }
                expected.push_str(&format!("{total}\n"));
            }
        }
        expected.push_str("101\n102\n15\n101\n102\n0\n8\n-1\n9\ntrue\n15\n15\n15\ntrue\n");
        let body = r#"
extern "C" fn align_rt_requested_live_peak()->i64
fn add(a:i32,x:i32)->i32 = a+x
fn probe(xs:slice<i32>,seed:i32,kind:i64)->i32 {
  if kind==0 {return xs.scan(seed,add).sum()}
  if kind==1 {xs.scan(seed,fn a:i32,x:i32 {x+a}).sum()} else {xs.scan(0,add).sum()}
}
fn reservation(a:i64,f:i64,bytes:i64) {
  pairs:=if bytes==0 {0} else {1}
  peak:=unsafe {align_rt_requested_live_peak()}
  if allocated()-a!=pairs || freed()-f!=pairs || live()!=0 || peak!=bytes {print("bad reservation")}
}
fn verify(xs:slice<i32>,seed:i32,kind:i64) {
  unsafe {align_rt_requested_live_reset()}
  a:=allocated();f:=freed()
  total:=probe(xs,seed,kind)
  reservation(a,f,4*xs.len())
  print(total)
}
fn verify_wide(xs:slice<i64>,seed:i64) {
  unsafe {align_rt_requested_live_reset()}
  a:=allocated();f:=freed()
  total:=xs.scan(seed,fn acc:i64,x:i64 {x+acc}).sum()
  reservation(a,f,8*xs.len())
  print(total)
}
fn ordered(xs:slice<i32>)->i32 = ({print(101);xs}).scan({print(102);"ab".clone().len() as i32},add).sum()
fn early(xs:slice<i32>,stop:bool)->i32 = xs.scan({if stop {return 8};2},add).sum()
fn fallible(stop:bool)->Result<i32,Error> {if stop {return Err(Error.Invalid)};return Ok(2)}
fn propagate(xs:slice<i32>,stop:bool)->Result<i32,Error> = Ok(xs.scan(fallible(stop)?,add).sum())
fn exited(xs:slice<i32>,stop:bool)->i32 = loop {break xs.scan({if stop {break 9};2},add).sum()}
fn main(){
  input:[i32;67]:=VALUES
  wide:[i64;67]:=WIDE
  mut n:=0
  loop {
    if n>input.len() {break}
    xs:=input[0..n]
    verify(xs,-2147483648,0)
    verify(xs,2147483647,1)
    verify(xs,0,2)
    verify_wide(wide[0..n],-9223372036854775808)
    verify_wide(wide[0..n],9223372036854775807)
    verify_wide(wide[0..n],0)
    n=n+1
  }
  ys:=input[0..2]
  print(ordered(ys));print(ordered(input[0..0]))
  a:=allocated();f:=freed()
  print(early(ys,true));print(propagate(ys,true) else -1);print(exited(ys,true))
  print(allocated()==a && freed()==f && live()==0)
  print(early(ys,false));print(propagate(ys,false) else -1);print(exited(ys,false))
  print(allocated()-a==3 && freed()-f==3 && live()==0)
}
"#.replace("VALUES", &format!("{values:?}")).replace("WIDE", &format!("{wide:?}"));
        let source = format!("{COUNTERS}{body}");
        assert_output(build_and_run("weighted-scan-execution", &source), &expected);
    });
}

#[test]
fn weighted_scan_ir() {
    assert!(backend_available(), "weighted scan owner requires LLVM");
    assert_weighted_scan_ir(4);
    assert_weighted_scan_ir(8);
}

fn assert_weighted_scan_ir(bytes: i64) {
    let ty = format!("i{}", bytes * 8);
    let src = format!(
        "fn add(a:{ty},x:{ty})->{ty} = a+x\n\
         pub fn kernel(xs:slice<{ty}>,s:{ty})->{ty} = xs.scan(s,add).sum()"
    );
    for (optimized, ir) in [
        (false, emit_llvm_with_exports(&src, &["kernel"])),
        (true, emit_llvm_optimized(&src, &["kernel"])),
    ] {
        // The export may only forward to the internal definition. This kernel
        // is the sole allocator. Do not count declarations or wrapper calls.
        let body = ir
            .split("\ndefine ")
            .skip(1)
            .filter_map(|f| f.split_once("\n}").map(|(body, _)| body))
            .find(|f| f.contains("@align_rt_alloc("))
            .unwrap_or_else(|| panic!("missing reservation:\n{ir}"));
        let entry = body.split("\n\n").next().unwrap();
        // The length is a parameter. Before optimization it is read out of the view.
        let n = if optimized {
            entry.split_once("i64 range(i64 0, 4611686018427387904) ").map(|(_, rest)| &rest[..2])
        } else {
            entry
                .lines()
                .find(|l| l.contains("extractvalue { ptr, i64 }") && l.ends_with(", 1"))
                .and_then(|l| l.split_whitespace().next())
        }
        .expect("input length");
        assert!(
            entry.contains(&format!(
                "%alloc.count.too.large = icmp {}ugt i64 {n}, {}",
                if optimized { "samesign " } else { "" },
                i64::MAX / bytes
            )),
            "{body}"
        );
        assert!(
            entry.contains(
                "br i1 %alloc.count.too.large, label %alloc.size.fail, label %alloc.size.ok"
            ),
            "{body}"
        );
        let block = |name: &str| body.split("\n\n").find(|b| b.starts_with(name)).unwrap();
        assert!(
            block("alloc.size.fail:")
                .split_once("@align_rt_alloc_size_fail()")
                .is_some_and(|(_, rest)| rest.lines().nth(1) == Some("  unreachable")),
            "{body}"
        );
        let ok = block("alloc.size.ok:");
        let (before, _) = ok
            .split_once("@align_rt_alloc(i64 %bytes)")
            .expect("checked allocation");
        let size = if optimized {
            format!("shl nuw nsw i64 {n}, {}", bytes.ilog2())
        } else {
            format!("mul i64 {n}, {bytes}")
        };
        assert!(before.contains(&format!("%bytes = {size}")), "{body}");
        // Only parameter slots may be read on the way to the reservation.
        // A first-element load can use the raw pointer without a GEP.
        for prefix in [entry, before] {
            assert!(
                !prefix.contains("getelementptr")
                    && prefix
                        .lines()
                        .filter(|l| l.contains(" = load "))
                        .all(|l| l.contains(", ptr %_")),
                "{body}"
            );
        }
        assert_eq!(body.matches("@align_rt_alloc(").count(), 1, "{body}");
        assert_eq!(body.matches("@align_rt_free(").count(), 1, "{body}");
        assert!(
            !body
                .lines()
                .any(|l| l.contains("call ") && l.contains("align_fn$")),
            "{body}"
        );
        if optimized {
            assert!(body.contains("@align_rt_free(ptr %buf)"), "{body}");
            assert_eq!(body.matches("%buf").count(), 2, "{body}");
            assert!(!body.contains("store "), "{body}");
            if cfg!(target_arch = "aarch64") && bytes == 4 {
                assert!(
                    body.contains("mul <") && body.contains("llvm.vector.reduce.add."),
                    "{body}"
                );
            }
        } else {
            let count = |op: &str| body.matches(&format!("{op} {ty}")).count();
            assert_eq!(count("getelementptr inbounds"), 1, "{body}");
            // The byte count and induction increment also use i64.
            let (muls, adds) = if bytes == 4 { (2, 1) } else { (1, 3) };
            assert_eq!(count(" = mul"), muls, "{body}");
            assert_eq!(count(" = add"), adds, "{body}");
            let truncations = if bytes == 4 { 2 } else { 0 };
            assert_eq!(body.matches("trunc i64 ").count(), truncations, "{body}");
        }
    }
}
