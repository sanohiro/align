//! Batch contiguous text searches and pre-size straight-line text writes.
use super::*;
use align_sema::BodyEvent;
use hir::{ExprKind as E, Stmt as S, StrPredKind as Pred};

struct Scan {
    text: Slot,
    result: Slot,
    reverse: bool,
    members: [bool; 256],
    consumed: usize,
}

fn sentinel(expr: &hir::Expr, text: Slot, reverse: bool) -> bool {
    if expr.ty != i64_ty() {
        return false;
    }
    if reverse {
        matches!(expr.kind, E::Int(-1))
            || matches!(&expr.kind, E::Unary { op: UnOp::Neg, expr } if matches!(expr.kind, E::Int(1)))
    } else {
        matches!(&expr.kind, E::Len(base) if matches!(base.kind, E::Local(id) if id == text))
    }
}

fn search(stmt: &S) -> Option<(Slot, Slot, bool, u8)> {
    let S::Let { local, init } = stmt else {
        return None;
    };
    let E::ElseUnwrap { opt, fallback } = &init.kind else {
        return None;
    };
    let E::StrPredicate {
        kind,
        haystack,
        needle,
    } = &opt.kind
    else {
        return None;
    };
    let E::Local(text) = haystack.kind else {
        return None;
    };
    let E::Str(word) = &needle.kind else {
        return None;
    };
    let [byte] = word.as_bytes() else { return None };
    let reverse = match kind {
        Pred::Find => false,
        Pred::Rfind => true,
        _ => return None,
    };
    (haystack.ty == Ty::Str && init.ty == i64_ty() && sentinel(fallback, text, reverse))
        .then_some((*local, text, reverse, *byte))
}

fn reduction(stmt: &S, input: Slot, result: Slot, reverse: bool) -> bool {
    let S::Expr(expr) = stmt else { return false };
    let E::If { cond, then, els } = &expr.kind else {
        return false;
    };
    let E::Binary { op, lhs, rhs, .. } = &cond.kind else {
        return false;
    };
    let [
        S::Assign {
            local,
            value,
            drop_old,
            drop_new,
        },
    ] = then.stmts.as_slice()
    else {
        return false;
    };
    let unit = |b: &hir::Block| b.value.as_ref().is_none_or(|v| matches!(v.kind, E::Unit));
    let reads = |expr: &hir::Expr, id| matches!(expr.kind, E::Local(l) if l == id);
    els.stmts.is_empty()
        && unit(then)
        && unit(els)
        && *local == result
        && !drop_old.get()
        && !drop_new.get()
        && *op == if reverse { BinOp::Gt } else { BinOp::Lt }
        && reads(lhs, input)
        && reads(rhs, result)
        && reads(value, input)
}

// Only immutable i64 temporaries disappear. Check the entire function including
// its tail, nested paths, lifted captures and place-based JSON inputs.
fn references(f: &hir::Fn) -> Vec<usize> {
    let mut counts = vec![0; f.locals.len()];
    for event in align_sema::body_events(&f.body) {
        if let BodyEvent::ExprEnter(expr) = event {
            let id = match &expr.kind {
                E::Local(id) => *id,
                E::JsonEncode { source, .. } => source.root,
                _ => continue,
            };
            if let Some(n) = counts.get_mut(id as usize) {
                *n += 1;
            }
        }
    }
    counts
}

fn recognize(f: &hir::Fn, stmts: &[S], refs: &mut Option<Vec<usize>>) -> Option<Scan> {
    const MIN_SEARCHES: usize = 4;
    if stmts.len() < 1 + 2 * MIN_SEARCHES {
        return None;
    }
    let S::Let {
        local: result,
        init,
    } = &stmts[0]
    else {
        return None;
    };
    let acc = f.locals.get(*result as usize)?;
    if !acc.is_mut || acc.is_param || acc.ty != i64_ty() {
        return None;
    }
    let (_, text, reverse, _) = search(&stmts[1])?;
    if !sentinel(init, text, reverse) {
        return None;
    }
    let inputs = &stmts[1..];
    let n = inputs.iter().take_while(|s| search(s).is_some()).count();
    if n < MIN_SEARCHES || n > inputs.len() / 2 {
        return None;
    }
    let mut members = [false; 256];
    let counts = refs.get_or_insert_with(|| references(f));
    for (stmt, update) in inputs[..n].iter().zip(&inputs[n..]) {
        let (id, haystack, backward, byte) = search(stmt)?;
        let temp = f.locals.get(id as usize)?;
        if temp.is_param
            || temp.is_mut
            || temp.ty != i64_ty()
            || counts[id as usize] != 2
            || haystack != text
            || backward != reverse
            || !reduction(update, id, *result, reverse)
        {
            return None;
        }
        members[usize::from(byte)] = true;
    }
    Some(Scan {
        text,
        result: *result,
        reverse,
        members,
        consumed: 1 + n * 2,
    })
}

fn emit(b: &mut Builder, scan: &Scan) {
    let input = b.fresh_value(Ty::Str);
    b.push(Stmt::Let(input, Rvalue::Load(scan.text)));
    let len = b.fresh_value(i64_ty());
    b.push(Stmt::Let(len, Rvalue::SliceLen(Operand::Value(input))));
    let len = Operand::Value(len);
    let table = b.fresh_value(Ty::Str);
    let bits = scan
        .members
        .iter()
        .map(|&set| if set { '\x01' } else { '\0' })
        .collect();
    b.push(Stmt::Let(table, Rvalue::StrLit(bits)));
    let int = |i| Operand::Const(Const::Int(i, i64_ty()));
    // The terminating index is exactly the source sentinel on a miss.
    let start = if scan.reverse {
        sort_int(b, BinOp::Sub, len.clone(), int(1))
    } else {
        int(0)
    };
    b.push(Stmt::Store(scan.result, start));
    let check = b.new_block();
    let test = b.new_block();
    let next = b.new_block();
    let done = b.new_block();
    b.terminate(Term::Goto(check));
    b.cur = check;
    let i = sort_load(b, scan.result);
    let valid = if scan.reverse {
        sort_cmp(b, BinOp::Ge, i.clone(), int(0))
    } else {
        sort_cmp(b, BinOp::Lt, i.clone(), len)
    };
    b.terminate(Term::Branch(valid, test, done));
    b.cur = test;
    let byte_ty = Ty::Int(IntTy {
        bits: 8,
        signed: false,
    });
    let byte = sort_read(b, &Operand::Value(input), i.clone(), byte_ty);
    let index = b.fresh_value(i64_ty());
    b.push(Stmt::Let(
        index,
        Rvalue::Cast {
            operand: byte,
            from: byte_ty,
            to: i64_ty(),
        },
    ));
    let hit = sort_read(b, &Operand::Value(table), Operand::Value(index), byte_ty);
    let found = sort_cmp(b, BinOp::Ne, hit, Operand::Const(Const::Int(0, byte_ty)));
    b.terminate(Term::Branch(found, done, next));
    b.cur = next;
    let step = sort_int(
        b,
        if scan.reverse { BinOp::Sub } else { BinOp::Add },
        i,
        int(1),
    );
    b.push(Stmt::Store(scan.result, step));
    b.terminate(Term::Goto(check));
    b.cur = done;
}

pub(super) fn lower(
    b: &mut Builder,
    f: &hir::Fn,
    stmts: &[S],
    refs: &mut Option<Vec<usize>>,
) -> Option<usize> {
    let scan = recognize(f, stmts, refs)?;
    if let Some(span) = stmt_span(&stmts[0]) {
        b.set_span(span);
    }
    emit(b, &scan);
    Some(scan.consumed)
}

// The first pair already reserves together. A third write can force another allocation.
pub(super) fn concat_capacity(b: &mut Builder, stmts: &[S], tail: Option<&hir::Expr>) -> Option<Operand> {
    let (S::Let { local, init }, rest) = stmts.split_first()? else { return None };
    if !matches!(init.kind, E::BuilderNew { capacity: None }) {
        return None;
    }
    enum Part {
        View(Slot),
        Bytes(i64),
    }
    let receiver = |e: &hir::Expr| matches!(e.kind, E::Local(id) if id == *local);
    let parts = rest.iter().map_while(|s| {
        let S::Expr(e) = s else { return None };
        let E::BuilderWrite { builder, arg, kind: hir::BuilderWriteKind::Str } = &e.kind else { return None };
        if !receiver(builder) || arg.ty != Ty::Str {
            return None;
        }
        match &arg.kind {
            E::Local(id) => Some(Part::View(*id)),
            E::Str(word) => Some(Part::Bytes(i64::try_from(word.len()).ok()?)),
            _ => None,
        }
    });
    let count = parts.clone().count();
    if count < 3 {
        return None;
    }
    let finish = match &rest[count..] {
        [S::Return(Some(e)), ..] => e,
        [] => tail?,
        _ => return None,
    };
    if !matches!(&finish.kind, E::BuilderToString(inner) if receiver(inner)) {
        return None;
    }
    b.set_span(init.span);
    // A wrapping total is only a reservation hint. Writes check the actual
    // growing length and never trust the hint as a bound.
    let mut total = None;
    for part in parts {
        let bytes = match part {
            Part::View(id) => {
                let view = lower_local(b, id, Ty::Str);
                let len = b.fresh_value(i64_ty());
                b.push(Stmt::Let(len, Rvalue::SliceLen(view)));
                Operand::Value(len)
            }
            Part::Bytes(n) => Operand::Const(Const::Int(i128::from(n), i64_ty())),
        };
        total = Some(if let Some(lhs) = total {
            let sum = b.fresh_value(i64_ty());
            b.push(Stmt::Let(sum, Rvalue::Bin(BinOp::Add, lhs, bytes)));
            Operand::Value(sum)
        } else {
            bytes
        });
    }
    total
}
