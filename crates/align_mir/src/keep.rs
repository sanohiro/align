//! Plan 497. An array of bytes behind a `where` is made block by block: a loop, which LLVM computes in vectors, writes
//! the values of a block and which of them are kept to the frame, and the runtime moves the kept ones together.

use super::*;

/// What the loop writes for each element.
pub(super) const KEPT: Ty = Ty::Int(IntTy { bits: 8, signed: false });
/// The widest element of the source. Comparing wider ones takes as long as writing one byte after another.
const WIDEST: u32 = 4;

pub(super) fn is_byte(ty: Ty) -> bool {
    matches!(ty, Ty::Int(IntTy { bits: 8, .. }))
}

/// A block in work.
pub(super) struct Blocks {
    element: Ty,
    /// The new array, how many elements it has, and how many of the source are done.
    out: ValueId,
    end: Slot,
    done: Slot,
    values: Slot,
    kept: Slot,
    /// The place in the block.
    at: Slot,
    header: BlockId,
    full: BlockId,
}

/// Whether the loop over these elements has vectors. All callables are numbers in, numbers out.
pub(super) fn has_blocks(source: Ty, element: Ty, bound: &Operand, vectors: bool) -> bool {
    let number = |ty| matches!(ty, Ty::Int(IntTy { bits, .. }) | Ty::Float(FloatTy { bits }) if bits as u32 <= 8 * WIDEST) || ty == Ty::Char;
    vectors
        && is_byte(element)
        && matches!(source, Ty::Slice(s) | Ty::DynArray(s) | Ty::Array(s, _) if number(align_sema::scalar_to_ty(s)))
        && !matches!(bound, Operand::Const(Const::Int(n, _)) if *n < lanes::BLOCK as i128)
}

impl Blocks {
    pub(super) fn new(b: &mut Builder, element: Ty, out: ValueId, end: Slot, done: Slot) -> Self {
        let array = |ty| Ty::Array(scalar_of(ty), lanes::BLOCK as u32);
        let (values, kept) = (b.new_slot(array(element)), b.new_slot(array(KEPT)));
        Self { element, out, end, done, values, kept, at: b.new_slot(i64_ty()), header: b.new_block(), full: b.new_block() }
    }

    /// From here on, in `body`, the element at the returned place is looked at. What is less than a block is left for
    /// `rest`.
    pub(super) fn begin(&self, b: &mut Builder, bound: &Operand, body: BlockId, rest: BlockId) -> Operand {
        let start = b.new_block();
        b.terminate(Term::Goto(self.header));
        b.cur = self.header;
        let first = load_slot(b, self.done, i64_ty());
        let left = sort_int(b, BinOp::Sub, bound.clone(), first);
        let enough = compare(b, BinOp::Ge, left, index_const(lanes::BLOCK));
        b.terminate(Term::Branch(enough, start, rest));
        b.cur = start;
        b.push(Stmt::Store(self.at, index_const(0)));
        b.terminate(Term::Goto(body));
        b.cur = body;
        let at = load_slot(b, self.at, i64_ty());
        let first = load_slot(b, self.done, i64_ty());
        sort_int(b, BinOp::Add, first, at)
    }

    /// Note the element, and go to the next one or to the next block.
    pub(super) fn end(&self, b: &mut Builder, value: Operand, kept: Operand, body: BlockId) {
        let at = load_slot(b, self.at, i64_ty());
        b.push(Stmt::StoreIndex(self.values, at.clone(), value));
        let number = b.fresh_value(KEPT);
        b.push(Stmt::Let(number, Rvalue::Cast { operand: kept, from: Ty::Bool, to: KEPT }));
        b.push(Stmt::StoreIndex(self.kept, at.clone(), Operand::Value(number)));
        let next = sort_int(b, BinOp::Add, at, index_const(1));
        b.push(Stmt::Store(self.at, next.clone()));
        let more = compare(b, BinOp::Lt, next, index_const(lanes::BLOCK));
        b.terminate(Term::Branch(more, body, self.full));

        b.cur = self.full;
        let mut pointer = |slot, ty| {
            let slice = b.fresh_value(Ty::Slice(scalar_of(ty)));
            b.push(Stmt::Let(slice, Rvalue::MakeSlice(slot, lanes::BLOCK as i128)));
            let pointer = b.fresh_value(Ty::Box(scalar_of(ty)));
            b.push(Stmt::Let(pointer, Rvalue::SlicePtr(Operand::Value(slice))));
            Operand::Value(pointer)
        };
        let (values, kept) = (pointer(self.values, self.element), pointer(self.kept, KEPT));
        let before = load_slot(b, self.end, i64_ty());
        let after = b.fresh_value(i64_ty());
        let arguments = vec![Operand::Value(self.out), before, values, kept, index_const(lanes::BLOCK)];
        b.push(Stmt::Let(after, Rvalue::Call(DirectCall::Runtime(RuntimeKey::KeepBytes), arguments)));
        b.push(Stmt::Store(self.end, Operand::Value(after)));
        let first = load_slot(b, self.done, i64_ty());
        let next = sort_int(b, BinOp::Add, first, index_const(lanes::BLOCK));
        b.push(Stmt::Store(self.done, next));
        b.terminate(Term::Goto(self.header));
    }
}

fn compare(b: &mut Builder, op: BinOp, x: Operand, y: Operand) -> Operand {
    let result = b.fresh_value(Ty::Bool);
    b.push(Stmt::Let(result, Rvalue::Bin(op, x, y)));
    Operand::Value(result)
}
