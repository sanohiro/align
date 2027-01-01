//! `sort_by` with a comparator of which nobody can tell how often it is called (plan 482).
//!
//! The language fixes what is compared when, which [`super::lower_comparator_sort`] does. Where that cannot be seen, the
//! elements are split by pivots first, without a branch on a comparison. The result is the same for every order.

use super::*;

/// So many elements are sorted by insertion.
const FEW: usize = SORT_INSERTION_THRESHOLD;
/// A pivot is chosen among nine from so many elements on, and among three before.
const MANY: usize = 256;
/// If the direction changes less than once in so many elements, the merges foresee what they compare. Large elements are
/// moved less often by them, so there half as many are few too.
const ORDERED: usize = 4;
/// So many bytes are a large element, and with more than so many a split takes longer than the merges.
const LARGE: u32 = 33;
const SPLIT: u32 = 128;
/// Elements this far apart are in different runs of the insertion, and about so many pairs of them are looked at.
const FAR: usize = FEW;
const PAIRS: usize = 64;
/// A side which waits is the larger one, so the other has at most half of the elements.
const WAITING: u32 = 64;
/// Each element is moved at most so often. Pivots of an input which was made for that are bad every time.
const MOVES: usize = 40;

/// Whether `f` is `<` or `>` of the two elements: `Some(true)` for the highest first. Equal numbers, characters and
/// texts cannot be told apart, so `<=` and `>=` give the same for them. Zeros of two signs can be.
pub(super) fn direct_order(f: &hir::Fn) -> Option<bool> {
    let [first, second] = f.params.as_slice() else { return None };
    if f.param_modes != [align_ast::ParamMode::ByValue; 2] {
        return None;
    }
    let value = match (f.body.stmts.as_slice(), f.body.value.as_deref()) {
        ([], Some(value)) | ([hir::Stmt::Return(Some(value))], None) => value,
        _ => return None,
    };
    let hir::ExprKind::Binary { op, lhs, rhs, .. } = &value.kind else { return None };
    let turned = match (op, lhs.ty) {
        (BinOp::Lt, _) => false,
        (BinOp::Gt, _) => true,
        (BinOp::Le, Ty::Int(_) | Ty::Char | Ty::Str) => false,
        (BinOp::Ge, Ty::Int(_) | Ty::Char | Ty::Str) => true,
        _ => return None,
    };
    match (&lhs.kind, &rhs.kind) {
        (hir::ExprKind::Local(l), hir::ExprKind::Local(r)) if (l, r) == (first, second) => Some(turned),
        (hir::ExprKind::Local(l), hir::ExprKind::Local(r)) if (l, r) == (second, first) => Some(!turned),
        _ => None,
    }
}

fn choose(b: &mut Builder, cond: Operand, ty: Ty, x: Operand, y: Operand) -> Operand {
    let value = b.fresh_value(ty);
    b.push(Stmt::Let(value, Rvalue::Select { cond, a: x, b: y }));
    Operand::Value(value)
}

/// Whether the element at `i` stands before the one `distance` in front of it.
fn falls(
    b: &mut Builder,
    elements: &Elements,
    i: Operand,
    distance: usize,
    before: &impl Fn(&mut Builder, Operand, Operand) -> Operand,
) -> Operand {
    let front = sort_int(b, BinOp::Sub, i.clone(), index_const(distance));
    let (front, current) = (elements.read(b, front), elements.read(b, i));
    before(b, current, front)
}

/// `body(b, i)` for each `i` from `from` below `to`.
fn each(b: &mut Builder, from: usize, to: &Operand, body: impl FnOnce(&mut Builder, Operand)) {
    let index = b.new_slot(i64_ty());
    b.push(Stmt::Store(index, index_const(from)));
    let (head, inside, behind) = (b.new_block(), b.new_block(), b.new_block());
    b.terminate(Term::Goto(head));

    b.cur = head;
    let i = sort_load(b, index);
    let more = sort_cmp(b, BinOp::Lt, i.clone(), to.clone());
    b.terminate(Term::Branch(more, inside, behind));

    b.cur = inside;
    body(b, i.clone());
    let next = sort_int(b, BinOp::Add, i, index_const(1));
    b.push(Stmt::Store(index, next));
    b.terminate(Term::Goto(head));

    b.cur = behind;
}

/// Turns the order of all elements over.
pub(super) fn turn(b: &mut Builder, elements: &Elements, len: &Operand) {
    let half = sort_int(b, BinOp::Div, len.clone(), index_const(2));
    let last = sort_int(b, BinOp::Sub, len.clone(), index_const(1));
    each(b, 0, &half, |b, i| {
        let other = sort_int(b, BinOp::Sub, last, i.clone());
        let (x, y) = (elements.read(b, i.clone()), elements.read(b, other.clone()));
        elements.write(b, i, y);
        elements.write(b, other, x);
    });
}

/// A buffer of elements, as what is read and as what is written.
pub(super) struct Elements {
    pub(super) view: Operand,
    pub(super) data: Operand,
    pub(super) ty: Ty,
}

impl Elements {
    fn read(&self, b: &mut Builder, at: Operand) -> Operand {
        sort_read(b, &self.view, at, self.ty)
    }

    fn write(&self, b: &mut Builder, at: Operand, value: Operand) {
        b.push(Stmt::PtrStore(self.data.clone(), at, value));
    }
}

/// Sorts `elements` and jumps to `sorted`, or goes on if merges do it better: with at most [`FEW`] elements, with
/// longer runs which rise or fall, with elements which are near their places or very large, and with a comparator which
/// is no order. `before` is the comparator without
/// branches, and `chooses` the one for the insertion, which branches on it.
pub(super) fn split(
    b: &mut Builder,
    elements: &Elements,
    len: &Operand,
    before: &impl Fn(&mut Builder, Operand, Operand) -> Operand,
    chooses: &impl Fn(&mut Builder, Operand, Operand) -> Operand,
    sorted: BlockId,
) {
    let int = i64_ty();
    let (test, look, merges) = (b.new_block(), b.new_block(), b.new_block());
    let many = sort_cmp(b, BinOp::Gt, len.clone(), index_const(FEW));
    b.terminate(Term::Branch(many, test, merges));

    // `<=` says that an element stands before itself. Then equal elements get another order than from the merges.
    b.cur = test;
    let x = elements.read(b, index_const(0));
    let itself = before(b, x.clone(), x);
    b.terminate(Term::Branch(itself, merges, look));

    // Which elements stand before the one in front of them, and how often does that change?
    b.cur = look;
    let (direction, changes) = (b.new_slot(Ty::Bool), b.new_slot(int));
    let first = falls(b, elements, index_const(1), 1, before);
    b.push(Stmt::Store(direction, first));
    b.push(Stmt::Store(changes, index_const(0)));
    each(b, 2, len, |b, i| {
        let now = falls(b, elements, i, 1, before);
        let former = load_slot(b, direction, Ty::Bool);
        b.push(Stmt::Store(direction, now.clone()));
        let other = sort_cmp(b, BinOp::Ne, now, former);
        count(b, changes, other);
    });
    let [one, all, several] = [(); 3].map(|()| b.new_block());
    let changed = sort_load(b, changes);
    let never = sort_cmp(b, BinOp::Eq, changed.clone(), index_const(0));
    b.terminate(Term::Branch(never, one, several));
    b.cur = one;
    let falling = load_slot(b, direction, Ty::Bool);
    b.terminate(Term::Branch(falling, all, sorted));
    b.cur = all;
    turn(b, elements, len);
    b.terminate(Term::Goto(sorted));
    b.cur = several;
    let size = early_exit::size(elements.ty, &b.structs);
    if size > SPLIT {
        b.terminate(Term::Goto(merges));
        b.cur = merges;
        return;
    }
    let share = if size >= LARGE { ORDERED / 2 } else { ORDERED };
    let (far, unordered) = (b.new_block(), b.new_block());
    let share = sort_int(b, BinOp::Div, len.clone(), index_const(share));
    let few = sort_cmp(b, BinOp::Lt, changed, share);
    b.terminate(Term::Branch(few, merges, far));

    // Are only near ones in no order? The insertion puts these right, and the merges foresee the rest.
    b.cur = far;
    let step = sort_int(b, BinOp::Div, len.clone(), index_const(PAIRS));
    let step = sort_int(b, BinOp::Add, step, index_const(1));
    let pairs = sort_int(b, BinOp::Sub, len.clone(), index_const(FAR));
    let pairs = sort_int(b, BinOp::Div, pairs, step.clone());
    let found = b.new_slot(int);
    b.push(Stmt::Store(found, index_const(0)));
    each(b, 0, &pairs, |b, i| {
        let at = sort_int(b, BinOp::Mul, i, step);
        let at = sort_int(b, BinOp::Add, at, index_const(FAR));
        let now = falls(b, elements, at, FAR, before);
        count(b, found, now);
    });
    let found = sort_load(b, found);
    let others = sort_int(b, BinOp::Sub, pairs.clone(), found.clone());
    let rarer = sort_cmp(b, BinOp::Lt, found.clone(), others.clone());
    let rarer = choose(b, rarer, int, found, others);
    let eight = sort_int(b, BinOp::Mul, rarer, index_const(8));
    let same = sort_cmp(b, BinOp::Lt, eight, pairs);
    b.terminate(Term::Branch(same, merges, unordered));

    b.cur = unordered;
    let (data, view) = sort_alloc_buf(b, elements.ty, len);
    let scratch = Elements { view: view.clone(), data, ty: elements.ty };
    let waiting = || Ty::Array(align_sema::Scalar::Int(IntTy { bits: 64, signed: true }), WAITING);
    let (waiting_lo, waiting_n) = (b.new_slot(waiting()), b.new_slot(waiting()));
    let [lo, n, top, moves, left] = [(); 5].map(|()| b.new_slot(int));
    let least = b.new_slot(Ty::Bool);
    b.push(Stmt::Store(lo, index_const(0)));
    b.push(Stmt::Store(n, len.clone()));
    b.push(Stmt::Store(top, index_const(0)));
    let all_moves = sort_int(b, BinOp::Mul, len.clone(), index_const(MOVES));
    b.push(Stmt::Store(moves, all_moves));
    let [part, large, pivot, again, copy, skip, push, small, done, spent] = [(); 10].map(|()| b.new_block());
    b.terminate(Term::Goto(part));

    b.cur = part;
    let size = sort_load(b, n);
    let start = sort_load(b, lo);
    let is_large = sort_cmp(b, BinOp::Gt, size.clone(), index_const(FEW));
    b.terminate(Term::Branch(is_large, large, small));

    b.cur = large;
    let rest = sort_load(b, moves);
    let rest = sort_int(b, BinOp::Sub, rest, size.clone());
    b.push(Stmt::Store(moves, rest.clone()));
    let too_often = sort_cmp(b, BinOp::Lt, rest, index_const(0));
    b.terminate(Term::Branch(too_often, spent, pivot));

    b.cur = pivot;
    let middle = pivot_place(b, elements, &start, &size, before);
    let middle = elements.read(b, middle);
    distribute(b, elements, &scratch, &start, &size, left, |b, x| before(b, x, middle.clone()));
    let less = sort_load(b, left);
    let nothing = sort_cmp(b, BinOp::Eq, less, index_const(0));
    b.push(Stmt::Store(least, nothing.clone()));
    b.terminate(Term::Branch(nothing, again, copy));

    // Nothing stands before the pivot, so all which equal it are the first ones.
    b.cur = again;
    distribute(b, elements, &scratch, &start, &size, left, |b, x| {
        let behind = before(b, middle.clone(), x);
        let value = b.fresh_value(Ty::Bool);
        b.push(Stmt::Let(value, Rvalue::Un(UnOp::Not, behind)));
        Operand::Value(value)
    });
    b.terminate(Term::Goto(copy));

    b.cur = copy;
    let less = sort_load(b, left);
    let more = sort_int(b, BinOp::Sub, size.clone(), less.clone());
    let second = sort_int(b, BinOp::Add, start.clone(), less.clone());
    each(b, 0, &less, |b, i| {
        let x = scratch.read(b, i.clone());
        let to = sort_int(b, BinOp::Add, start.clone(), i);
        elements.write(b, to, x);
    });
    let last = sort_int(b, BinOp::Sub, size.clone(), index_const(1));
    each(b, 0, &more, |b, i| {
        let from = sort_int(b, BinOp::Sub, last, i.clone());
        let x = scratch.read(b, from);
        let to = sort_int(b, BinOp::Add, second.clone(), i);
        elements.write(b, to, x);
    });
    let equal = load_slot(b, least, Ty::Bool);
    b.terminate(Term::Branch(equal, skip, push));

    b.cur = skip;
    b.push(Stmt::Store(lo, second.clone()));
    b.push(Stmt::Store(n, more.clone()));
    b.terminate(Term::Goto(part));

    // The larger part waits.
    b.cur = push;
    let first_is_small = sort_cmp(b, BinOp::Lt, less.clone(), more.clone());
    let place = sort_load(b, top);
    for (slot, next, x, y) in [(waiting_lo, lo, &start, &second), (waiting_n, n, &less, &more)] {
        let waits = choose(b, first_is_small.clone(), int, y.clone(), x.clone());
        b.push(Stmt::StoreIndex(slot, place.clone(), waits));
        let goes_on = choose(b, first_is_small.clone(), int, x.clone(), y.clone());
        b.push(Stmt::Store(next, goes_on));
    }
    let place = sort_int(b, BinOp::Add, place, index_const(1));
    b.push(Stmt::Store(top, place));
    b.terminate(Term::Goto(part));

    b.cur = small;
    let behind = sort_int(b, BinOp::Add, start.clone(), size);
    sort_insertion(b, elements.ty, &elements.view, &elements.data, start, behind, chooses);
    let place = sort_load(b, top);
    let empty = sort_cmp(b, BinOp::Eq, place.clone(), index_const(0));
    let take = b.new_block();
    b.terminate(Term::Branch(empty, done, take));
    b.cur = take;
    let place = sort_int(b, BinOp::Sub, place, index_const(1));
    b.push(Stmt::Store(top, place.clone()));
    for (slot, next) in [(waiting_lo, lo), (waiting_n, n)] {
        let value = b.fresh_value(int);
        b.push(Stmt::Let(value, Rvalue::Index(slot, place.clone())));
        b.push(Stmt::Store(next, Operand::Value(value)));
    }
    b.terminate(Term::Goto(part));

    for (from, to) in [(done, sorted), (spent, merges)] {
        b.cur = from;
        b.push(Stmt::DropValue(view.clone()));
        b.terminate(Term::Goto(to));
    }
    b.cur = merges;
}

/// `slot += found as i64`
fn count(b: &mut Builder, slot: Slot, found: Operand) {
    let one = choose(b, found, i64_ty(), index_const(1), index_const(0));
    let sum = sort_load(b, slot);
    let sum = sort_int(b, BinOp::Add, sum, one);
    b.push(Stmt::Store(slot, sum));
}

/// Writes the `n` elements from `start` on into `to`: those for which `first` holds from the front, all others from the
/// end, the last one first. `left` is how many the first ones are. Each place is written once, whatever `first` says.
fn distribute(
    b: &mut Builder,
    from: &Elements,
    to: &Elements,
    start: &Operand,
    n: &Operand,
    left: Slot,
    first: impl FnOnce(&mut Builder, Operand) -> Operand,
) {
    b.push(Stmt::Store(left, index_const(0)));
    let last = sort_int(b, BinOp::Sub, n.clone(), index_const(1));
    each(b, 0, n, |b, i| {
        let at = sort_int(b, BinOp::Add, start.clone(), i.clone());
        let x = from.read(b, at);
        let is_first = first(b, x.clone());
        let end = sort_int(b, BinOp::Sub, last, i);
        let base = choose(b, is_first.clone(), i64_ty(), index_const(0), end);
        let found = sort_load(b, left);
        let place = sort_int(b, BinOp::Add, base, found);
        to.write(b, place, x);
        count(b, left, is_first);
    });
}

/// The place of the middle one of three elements, or of the middle ones of three times three.
fn pivot_place(
    b: &mut Builder,
    elements: &Elements,
    start: &Operand,
    n: &Operand,
    before: &impl Fn(&mut Builder, Operand, Operand) -> Operand,
) -> Operand {
    let int = i64_ty();
    let eighth = sort_int(b, BinOp::Div, n.clone(), index_const(8));
    let third = sort_int(b, BinOp::Div, eighth.clone(), index_const(3));
    let slots = [(); 3].map(|()| b.new_slot(int));
    for (slot, eighths) in slots.into_iter().zip([0, 4, 7]) {
        let at = sort_int(b, BinOp::Mul, eighth.clone(), index_const(eighths));
        let at = sort_int(b, BinOp::Add, start.clone(), at);
        b.push(Stmt::Store(slot, at));
    }
    // Three rounds put the middle one of three neighbours in place of the first of them, and the last one compares
    // what stands there.
    let round = b.new_slot(int);
    let few = sort_cmp(b, BinOp::Lt, n.clone(), index_const(MANY));
    let first = choose(b, few, int, index_const(3), index_const(0));
    b.push(Stmt::Store(round, first));
    let (head, shift, found) = (b.new_block(), b.new_block(), b.new_block());
    b.terminate(Term::Goto(head));

    b.cur = head;
    let r = sort_load(b, round);
    let is_last = sort_cmp(b, BinOp::Eq, r.clone(), index_const(3));
    let places = slots.map(|slot| sort_load(b, slot));
    let [x, y, z] = [0, 1, 2].map(|i| {
        let offset = sort_int(b, BinOp::Mul, third.clone(), index_const(i));
        let near = sort_int(b, BinOp::Add, places[0].clone(), offset);
        choose(b, is_last.clone(), int, places[i].clone(), near)
    });
    let [vx, vy, vz] = [&x, &y, &z].map(|at| elements.read(b, at.clone()));
    let xy = before(b, vx.clone(), vy.clone());
    let xz = before(b, vx, vz.clone());
    let yz = before(b, vy, vz);
    let outside = sort_cmp(b, BinOp::Eq, xy.clone(), xz);
    let z_is = sort_cmp(b, BinOp::Ne, yz, xy);
    let other = choose(b, z_is, int, z, y);
    let middle = choose(b, outside, int, other, x);
    b.terminate(Term::Branch(is_last, found, shift));

    b.cur = shift;
    b.push(Stmt::Store(slots[0], places[1].clone()));
    b.push(Stmt::Store(slots[1], places[2].clone()));
    b.push(Stmt::Store(slots[2], middle.clone()));
    let next = sort_int(b, BinOp::Add, r, index_const(1));
    b.push(Stmt::Store(round, next));
    b.terminate(Term::Goto(head));

    b.cur = found;
    middle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comparison_of_the_two_elements_is_a_direct_order() {
        let cases = [
            ("i64", "fn a, b { a < b }", Some(false)),
            ("i64", "fn a, b { b < a }", Some(true)),
            ("u8", "fn a, b { a > b }", Some(true)),
            ("i64", "fn a, b { a >= b }", Some(true)),
            ("char", "fn a, b { b >= a }", Some(false)),
            ("str", "fn a, b { a <= b }", Some(false)),
            ("i64", "fn a, b { return a < b }", Some(false)),
            ("f64", "fn a, b { a > b }", Some(true)),
            // Zeros of two signs are equal, and each stands before the other then.
            ("f64", "fn a, b { a >= b }", None),
            ("i64", "fn a, b { a != b }", None),
            ("i64", "fn a, b { a < a }", None),
            ("i64", "fn a, b { a + 1 < b }", None),
            ("i64", "fn a, b { a < b && n > 0 }", None),
            ("i64", "fn a, b { print(a); a < b }", None),
            ("i64", "named", Some(true)),
        ];
        for (ty, comparator, order) in cases {
            let source = format!("fn named(a: i64, b: i64) -> bool = a > b\nfn f(xs: slice<{ty}>, n: i64) -> array<{ty}> = xs.sort_by({comparator})\nfn main() -> i32 = 0\n");
            let mut diagnostics = align_diag::Diagnostics::new();
            let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
            let file = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&file, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{source}{:?}", diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>());
            let f = hir.fns.iter().rfind(|f| f.params.len() >= 2 && f.ret == Ty::Bool && (f.name.contains("named") == (comparator == "named"))).unwrap();
            assert_eq!(direct_order(f), order, "{source}");
        }
    }
}
