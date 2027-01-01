#!/usr/bin/env python3
"""Small programs for each area of the language, beside the same work in C or Rust.

  run.py [--alignc FILE] [--runtime FILE] [--only REGEX] [--runs N] [--keep DIR] [--csv]

Every case of cases.py is one function in Align and one control. All stand in one process, get the
same arrays, and must return the same value. The arms take turns, and the lowest count of cycles
(nanoseconds where the system counts none) for one element is kept.
"""
import argparse, os, re, shutil, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import cases

C_TYPES = {'i8': 'int8_t', 'i16': 'int16_t', 'i32': 'int32_t', 'i64': 'int64_t', 'u8': 'uint8_t', 'u16': 'uint16_t',
           'u32': 'uint32_t', 'u64': 'uint64_t', 'f32': 'float', 'f64': 'double', 'bool': 'bool', 'str': 'str'}


def rust_type(t):
    return {'str': '&str'}.get(t, t)


def parameters(case):
    """`xs:i32 out:f64 k=5:i64 s:text` as (name, kind, type, value). `mut_out:f64` is a `borrow mut` of a slice."""
    for word in case.args.split():
        name, type_ = word.split(':')
        name, _, value = name.partition('=')
        kind = 'scalar' if value else 'out' if name.startswith('out') else 'mut' if name.startswith('mut_') else 'text' if type_ == 'text' else 'in'
        yield name, kind, type_, value


def align_function(case):
    parts = []
    for name, kind, type_, _ in parameters(case):
        parts.append({'scalar': f'{name}: {type_}', 'out': f'out {name}: slice<{type_}>', 'mut': f'borrow mut {name}: slice<{type_}>', 'text': f'{name}: str',
                      'in': f'{name}: {case.view}<{type_}>'}[kind])
    return f'pub fn a_{case.name}({", ".join(parts)}) -> {case.ret} {case.align}\n'


def c_parameters(case, plain, arm='c'):
    parts = []
    for name, kind, type_, _ in parameters(case):
        c = C_TYPES.get(type_, type_)
        written = f'{c} *{"restrict " if plain else ""}{name}, int64_t {name}_n'
        parts.append({'scalar': f'{c} {name}', 'out': written, 'mut': f'struct view *{name}' if arm == 'a' else written,
                      'text': f'const char *{name}, int64_t {name}_n', 'in': f'const {c} *{name}, int64_t {name}_n'}[kind])
    return ', '.join(parts)


def c_function(case):
    if not case.c:
        return ''
    # An exported function of Align is entered by a jump, so this one is too.
    ret, names = C_TYPES[case.ret], ', '.join(word.strip().split(' ')[-1].lstrip('*') for word in c_parameters(case, True).split(','))
    return (f'static __attribute__((noinline)) {ret} {case.name}({c_parameters(case, True)}) {{ {case.c} }}\n'
            f'{ret} c_{case.name}({c_parameters(case, True)}) {{ return {case.name}({names}); }}\n')


def rust_function(case):
    parts, heads = [], []
    for name, kind, type_, _ in parameters(case):
        t = rust_type(type_)
        if kind == 'scalar':
            parts.append(f'{name}: {t}')
        elif kind == 'text':
            parts.append(f'{name}: *const u8, {name}_n: usize')
            heads.append(f'let {name}: &str = unsafe {{ std::str::from_utf8_unchecked(std::slice::from_raw_parts({name}, {name}_n)) }};')
        elif kind in ('out', 'mut'):
            parts.append(f'{name}: *mut {t}, {name}_n: usize')
            heads.append(f'let {name} = unsafe {{ std::slice::from_raw_parts_mut({name}, {name}_n) }};')
        else:
            parts.append(f'{name}: *const {t}, {name}_n: usize')
            heads.append(f'let {name} = unsafe {{ std::slice::from_raw_parts({name}, {name}_n) }};')
    return f'#[no_mangle] pub extern "C" fn r_{case.name}({", ".join(parts)}) -> {case.ret} {{ {" ".join(heads)} {case.rust} }}\n'


def harness(chosen):
    out = [cases.C_HEAD, open(f'{HERE}/harness.c').read(), cases.INPUTS]
    table = []
    for case in chosen:
        ret = C_TYPES[case.ret]
        arms = [('a', True)] + ([('c', case.c)] if case.c else []) + ([('r', case.rust)] if case.rust else [])
        for arm, _ in arms:
            out.append(f'extern {ret} {arm}_{case.name}({c_parameters(case, False, arm)});')
            values = []
            for name, kind, type_, value in parameters(case):
                c = C_TYPES.get(type_, type_)
                count = str(case.counts.get(name, 'n'))
                written = f'({c} *)out_area_{name.removeprefix("mut_")}, {count}'
                values.append({'scalar': f'({c}){value}', 'text': f'texts_{name}, n', 'out': written,
                               'mut': f'&(struct view){{{written}}}' if arm == 'a' else written,
                               'in': f'in_{name}_{type_}({count}), {count}'}[kind])
            pack = {'float': 'bits_f((double)', 'double': 'bits_f('}.get(ret, '(uint64_t)(')
            out.append(f'static uint64_t call_{arm}_{case.name}(int64_t n) {{ return {pack}{arm}_{case.name}({", ".join(values)})); }}')
        for n in case.sizes:
            calls = ', '.join(f'call_{arm}_{case.name}' for arm, _ in arms)
            kinds = ''.join(arm for arm, _ in arms)
            table.append(f'  {{"{case.area}", "{case.name}", {n}, {case.per}, "{kinds}", {{{calls}}}}},')
    out.append('static const struct test tests[] = {\n' + '\n'.join(table) + '\n};')
    out.append('int main(int argc, char **argv) { return run(tests, sizeof tests / sizeof *tests, argc > 1 ? atoi(argv[1]) : 7); }\n')
    return '\n'.join(out)


def command(*words, **more):
    done = subprocess.run(words, capture_output=True, text=True, **more)
    if done.returncode:
        sys.exit(f'{" ".join(words)[:400]}\n{done.stdout[-4000:]}{done.stderr[-6000:]}')
    return done.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--alignc', default=f'{REPO}/target/release/alignc')
    parser.add_argument('--runtime')
    parser.add_argument('--only', default='')
    parser.add_argument('--runs', default='7')
    parser.add_argument('--keep')
    parser.add_argument('--csv', action='store_true')
    parser.add_argument('--time', action='store_true', help='nanoseconds and not cycles, which count every thread')
    parser.add_argument('--align-cpu', default='baseline', help='--target-cpu of alignc')
    options = parser.parse_args()
    runtime = options.runtime or f'{os.path.dirname(os.path.abspath(options.alignc))}/libalign_runtime.a'
    chosen = [case for case in cases.CASES if re.search(options.only, f'{case.area}/{case.name}')]
    clang = os.environ.get('CLANG', 'clang-23' if shutil.which('clang-23') else '/opt/homebrew/opt/llvm@23/bin/clang')
    work = options.keep or tempfile.mkdtemp(prefix='align-areas-')
    os.makedirs(work, exist_ok=True)
    try:
        for name, text in (('kernels.align', cases.ALIGN_HEAD + ''.join(map(align_function, chosen))),
                           ('controls.c', cases.C_HEAD + ''.join(map(c_function, chosen))),
                           ('controls.rs', cases.RUST_HEAD + ''.join(rust_function(c) for c in chosen if c.rust)),
                           ('main.c', harness(chosen))):
            open(f'{work}/{name}', 'w').write(text)
        exports = [word for case in chosen for word in ('--export', f'a_{case.name}')]
        command(options.alignc, 'emit-obj', 'kernels.align', 'kernels.o', '--target-cpu', options.align_cpu, *exports, cwd=work, env=dict(os.environ, ALIGNC_CACHE='off'))
        command(clang, '-O2', '-fwrapv', '-c', 'controls.c', '-o', 'controls.o', cwd=work)
        command('rustc', '-O', '--edition', '2021', '--crate-type', 'cdylib', '-A', 'warnings', 'controls.rs', '-o', 'libcontrols.so', cwd=work)
        libraries = os.environ.get('ALIGN_BENCH_LIBS', '-lssl -lcrypto -lz -lzstd -lblake3 -lm').split()
        dead = '-Wl,-dead_strip' if sys.platform == 'darwin' else '-Wl,--gc-sections'
        command(clang, '-O2', 'main.c', 'kernels.o', 'controls.o', './libcontrols.so', runtime, dead, f'-Wl,-rpath,{work}',
                *[f'-L{p}' for p in os.environ.get('LIBRARY_PATH', '').split(':') if p], *libraries, '-o', 'main', cwd=work)
        rows = [line.split('\t') for line in command(os.path.abspath(f'{work}/main'), options.runs, cwd=work, env=dict(os.environ, ALIGN_BENCH_TIME='1' if options.time else '')).splitlines()]
    finally:
        if not options.keep:
            shutil.rmtree(work)
    if options.csv:
        print('area,case,n,align,c,rust,equal')
    for area, name, n, equal, kinds, *values in rows:
        found = dict(zip(kinds, map(float, values)))
        best = min(found[k] for k in kinds if k != 'a')
        if options.csv:
            print(','.join([area, name, n, *(f'{found[k]:.4f}' if k in found else '' for k in 'acr'), equal]))
        else:
            others = '  '.join(f'{dict(c="C", r="Rust").get(k)} {found[k]:9.3f}' for k in kinds if k != 'a')
            print(f'{area:9} {name:28} {n:>7}  Align {found["a"]:9.3f}  {others:30} {found["a"] / best:6.2f}{"" if equal == "1" else "  DIFFERENT"}')


if __name__ == '__main__':
    main()
