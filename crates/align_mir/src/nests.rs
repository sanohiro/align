//! One check in front of a loop, or of a nest of loops, for every place which it reads or writes.
//!
//! [`crate::loop_facts`] knows what a place is in each round of one loop, if it is `a * i + b`. This module asks for
//! less: between which two values a place is, whatever the rounds are. That it can say for a nest of loops, for a place
//! which is clamped, for a byte, and for the rest of a division. The two values are computed in front of the loop, from
//! what the loop does not change. If all places between them are there, a copy of the loop without checks runs, and
//! otherwise the loop as it was. So a wrong place is still found in its round, and not before.
//!
//! See `docs/impl/489-one-check-for-a-nest.md`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeBounds;
use std::rc::Rc;

use align_ast::{BinOp, ParamMode, UnOp};
use align_sema::{IntTy, MathFn, Ty};

use crate::cursor::named_slots;
use crate::loop_facts::{
    Analysis, Cfg, Guard, LOOP_FACTS_VERSION_BUDGET, LoopShape, Plan, Preheader, direct_statement_slots, i64_ty, int, is_call, isolated_array_constructors,
    same_operand, successors,
};
use crate::{Apart, BlockId, Const, Function, Operand, Rvalue, Slot, Stmt, Term, ValueId};

/// The most statements in front of the loop, and the most steps to find them.
const FRONT_BUDGET: usize = 128;
const WORK_BUDGET: usize = 4096;

/// How large the values may be which the loop does not change, as powers of two, and whether that has to be asked of a
/// length as well. All arithmetic on them has to stay below 2^62, so the smaller limits are for products.
const SIZES: [(u32, bool); 5] = [(46, false), (46, true), (30, true), (24, true), (19, true)];
const LARGEST: u32 = 62;

/// No view has as many elements: each has at least one byte, and no address has as many bits.
const LENGTH: u32 = 61;

/// The limits of a sum: how many products it has, of how many factors, and how large its numbers are.
const PRODUCTS: usize = 12;
const FACTORS: usize = 4;
const NUMBERS: i128 = 1 << 40;

/// A number which is not below this says nothing of a place: hardly a table is as long. The first is for the largest
/// value of a type, the second for a number of the program.
const LARGE_TYPE: i128 = 1 << 16;
const LARGE: i128 = 1 << 24;

/// A number, or a value in front of the loop plus a number.
#[derive(Clone)]
struct Bound {
    base: Option<Base>,
    offset: i128,
    /// It is not negative.
    natural: bool,
}

#[derive(Clone)]
struct Base {
    at: Operand,
    /// Its magnitude is less than two to the power of this.
    bits: u32,
    natural: bool,
}

/// What a value in the loop is not below and not above, at any time.
#[derive(Clone, Default)]
struct Range {
    low: Option<Bound>,
    high: Option<Bound>,
}

/// Products of values with a number for each. The product of nothing is one. A value which the loop does not change
/// is the one in front of it.
type Sum = BTreeMap<Vec<ValueId>, i128>;

/// Where a statement is.
type Point = (BlockId, usize);

/// A comparison which holds on the edge between two blocks.
struct Compared {
    from: BlockId,
    to: BlockId,
    relation: BinOp,
    a: Operand,
    b: Operand,
}

/// What a comparison says of one slot.
#[derive(Clone)]
struct Fact {
    /// The comparison.
    number: usize,
    from: BlockId,
    to: BlockId,
    relation: BinOp,
    than: Sum,
    /// The slot itself was compared, and not a sum with it, which may have wrapped.
    plain: bool,
}

fn constant(operand: &Operand) -> Option<i128> {
    match operand {
        Operand::Const(Const::Int(value, _)) => Some(*value),
        _ => None,
    }
}

fn width(number: i128) -> u32 {
    128 - number.unsigned_abs().leading_zeros()
}

impl Bound {
    fn int(value: i128) -> Option<Self> {
        (width(value) <= LARGEST).then_some(Self { base: None, offset: value, natural: value >= 0 })
    }

    fn of(base: Base) -> Self {
        Self { natural: base.natural, base: Some(base), offset: 0 }
    }

    fn number(&self) -> Option<i128> {
        self.base.is_none().then_some(self.offset)
    }

    fn bits(&self) -> u32 {
        match &self.base {
            Some(base) if self.offset == 0 => base.bits,
            Some(base) => base.bits.max(width(self.offset)) + u32::from(!base.natural || self.offset > 0),
            None => width(self.offset),
        }
    }

    /// How far it is behind another one, if both are the same value plus a number.
    fn behind(&self, other: &Self) -> Option<i128> {
        let same = match (&self.base, &other.base) {
            (Some(a), Some(b)) => same_operand(&a.at, &b.at),
            (None, None) => true,
            _ => false,
        };
        same.then_some(self.offset - other.offset)
    }

    fn moved(&self, by: i128) -> Option<Self> {
        let offset = self.offset + by;
        let natural = self.natural && by >= 0 || offset >= 0 && self.base.as_ref().is_none_or(|base| base.natural);
        (width(offset) < LARGEST).then(|| Self { base: self.base.clone(), offset, natural })
    }
}

impl Range {
    fn whole(&self) -> Option<(&Bound, &Bound)> {
        self.low.as_ref().zip(self.high.as_ref())
    }

    fn one(bound: Bound) -> Self {
        Self { low: Some(bound.clone()), high: Some(bound) }
    }

    /// The one value which it can have.
    fn single(&self) -> Option<&Bound> {
        self.whole().filter(|(low, high)| low.behind(high) == Some(0)).map(|(low, _)| low)
    }
}

/// The least and the greatest value of a type.
fn limits(ty: Ty) -> Option<(i128, i128)> {
    match ty {
        Ty::Int(IntTy { bits, signed: false }) => Some((0, (1 << bits) - 1)),
        Ty::Int(IntTy { bits, signed: true }) => Some((-(1 << (bits - 1)), (1 << (bits - 1)) - 1)),
        Ty::Bool => Some((0, 1)),
        Ty::Char => Some((0, 0x10_FFFF)),
        _ => None,
    }
}

/// The value which is the whole sum.
fn alone(sum: &Sum) -> Option<ValueId> {
    match sum.first_key_value()? {
        (factors, 1) if sum.len() == 1 && factors.len() == 1 => Some(factors[0]),
        _ => None,
    }
}

fn plus(mut a: Sum, b: &Sum, times: i128) -> Option<Sum> {
    for (product, number) in b {
        let sum = a.entry(product.clone()).or_default();
        *sum += number * times;
        if sum.abs() >= NUMBERS {
            return None;
        }
    }
    a.retain(|_, number| *number != 0);
    (a.len() <= PRODUCTS).then_some(a)
}

fn times(a: &Sum, b: &Sum) -> Option<Sum> {
    let mut all = Sum::new();
    for (left, by) in a {
        let mut product = Sum::new();
        for (right, number) in b {
            let mut factors = [left.as_slice(), right].concat();
            factors.sort_unstable();
            if factors.len() > FACTORS {
                return None;
            }
            product.insert(factors, *number);
        }
        all = plus(all, &product, *by)?;
    }
    Some(all)
}

/// The slots which a statement names outside of its operands and may write, or `None` if a second copy of the statement
/// is not known to be right, or if it may write what no operand names.
fn written_slots(function: &Function, stmt: &Stmt) -> Option<Vec<Slot>> {
    match stmt {
        Stmt::BorrowedElementReservation { .. }
        | Stmt::ArenaEnd(_)
        | Stmt::TgWait(_)
        | Stmt::TgEnd(_)
        | Stmt::RawFree(_)
        | Stmt::RawStore { .. }
        | Stmt::ColumnBatchFinish { .. }
        | Stmt::ColumnBatchDrop { .. }
        | Stmt::DropValue(_) => None,
        Stmt::Let(
            _,
            Rvalue::Load(_)
            | Rvalue::Field(..)
            | Rvalue::Index(..)
            | Rvalue::IndexField(..)
            | Rvalue::MakeSlice(..)
            | Rvalue::MakeFieldSlice(..)
            | Rvalue::SoaColumn { .. }
            | Rvalue::BufferBytes(_)
            | Rvalue::BufferLen(_)
            | Rvalue::BufferPut { .. }
            | Rvalue::BufferAppend { .. }
            | Rvalue::BytesSet { .. }
            | Rvalue::BytesFill { .. }
            | Rvalue::BytesCopyFrom { .. }
            | Rvalue::ArrayBuilderPush { .. }
            | Rvalue::ArrayBuilderAppend { .. }
            | Rvalue::ArrayBuilderLen(_)
            | Rvalue::BuilderWriteStr(..)
            | Rvalue::BuilderWriteInt(..)
            | Rvalue::BuilderWriteBool(..)
            | Rvalue::BuilderWriteChar(..)
            | Rvalue::BuilderWriteFloat(..)
            | Rvalue::BuilderLen(_)
            | Rvalue::BuilderBytes(_)
            | Rvalue::StrPredicate { .. }
            | Rvalue::StrTrim { .. }
            | Rvalue::StrIsTrimmed { .. }
            | Rvalue::Utf8Valid { .. },
        ) => Some(Vec::new()),
        // The elements of what the slot points to, and not where or how many they are.
        Stmt::StoreIndex(slot, ..) if matches!(function.slots.get(*slot as usize), Some(Ty::Slice(_) | Ty::DynArray(_))) => {
            Some(Vec::new())
        }
        _ => direct_statement_slots(stmt),
    }
}

/// The same for a statement which stays where it is. `None` if nothing is known of it.
pub(crate) fn written_in_place(function: &Function, stmt: &Stmt) -> Option<Vec<Slot>> {
    match stmt {
        // It marks a place, and does nothing.
        Stmt::BorrowedElementReservation { .. } => Some(Vec::new()),
        _ => written_slots(function, stmt).or_else(|| named_slots(stmt)),
    }
}

/// All writes of a function.
#[derive(Default)]
pub(crate) struct AllWrites {
    slots: BTreeMap<Slot, Vec<Point>>,
    /// They may write each slot which the function has lent.
    calls: Vec<Point>,
    /// The statements which may write any slot, because nothing is known of them.
    unknown: Vec<Point>,
}

pub(crate) fn all_writes(function: &Function) -> AllWrites {
    let mut all = AllWrites::default();
    for block in &function.blocks {
        for (position, stmt) in block.stmts.iter().enumerate() {
            let point = (block.id, position);
            if may_call(function, stmt) {
                all.calls.push(point);
            }
            match written_in_place(function, stmt) {
                Some(slots) => slots.into_iter().for_each(|slot| all.slots.entry(slot).or_default().push(point)),
                None => all.unknown.push(point),
            }
        }
    }
    all
}

/// Whether the statement is a call, or one which may have one in it.
fn may_call(function: &Function, stmt: &Stmt) -> bool {
    is_call(stmt) || written_slots(function, stmt).is_none() && !matches!(stmt, Stmt::BorrowedElementReservation { .. })
}

/// The slot from which a handle was loaded, itself or as a field.
fn loaded_slot(analysis: &Analysis<'_>, operand: &Operand) -> Option<Slot> {
    match operand {
        Operand::BorrowedPlace(place) => Some(place.slot),
        _ => match analysis.def(operand)? {
            (_, _, Rvalue::Load(slot) | Rvalue::Field(slot, _)) => Some(*slot),
            (_, _, Rvalue::Use(inner)) => loaded_slot(analysis, inner),
            _ => None,
        },
    }
}

/// Copy the loop with one check in front of it, if that proves all of its checks. `ignore` are the blocks of copies which
/// were made before: they do not run when this loop does.
pub(crate) fn plan(
    function: &Function,
    cfg: &Cfg,
    analysis: &Analysis<'_>,
    loops: &[LoopShape],
    shape: &LoopShape,
    ignore: &BTreeSet<BlockId>,
) -> Option<Plan> {
    let body = &with_ends(cfg, analysis, shape, ignore)?;
    let budget_used = body.iter().map(|block| function.blocks[*block as usize].stmts.len() + 1).sum();
    if budget_used > LOOP_FACTS_VERSION_BUDGET {
        return None;
    }
    let mut guards = Vec::new();
    for &block in body {
        guards.extend(analysis.any_guard(block).ok()?);
    }
    let region = Region::new(function, cfg, analysis, loops, (shape.header, body), ignore, true)?;
    let blocks: Vec<_> = body.iter().copied().collect();
    if !region.constructors_can_be_copied(&blocks) {
        return None;
    }
    let mut found = None;
    for size in SIZES {
        let mut front = Front::new(&region, Some(size))?;
        let proved = guards.iter().all(|guard| front.prove(guard).is_some());
        if proved && front.out.stmts.len() <= FRONT_BUDGET {
            let apart = front.set_apart(views_to_set_apart(&region, &blocks));
            found = Some((front.out, front.conditions, apart));
        }
        if found.is_some() || !front.too_large {
            break;
        }
    }
    let (mut preheader, conditions, apart) = found?;
    let admit = preheader.all(conditions);
    Some(Plan {
        body: blocks,
        preheader,
        admit,
        proved: guards.iter().map(|guard| (guard.block, guard.fail, guard.ok)).collect(),
        budget_used,
        counted: None,
        extents: Vec::new(),
        apart,
    })
}

/// The most views of which a test in front of a loop asks whether they are apart. It asks for each pair with a written one.
const VIEWS: usize = 6;

/// The views from which the loop reads numbers, and to which it writes them, with whether it does. Only those which are the same for as
/// long as the function runs: LLVM may compare two rounds of a loop around this one, where another view would be another
/// place.
fn views_to_set_apart(region: &Region<'_>, blocks: &[BlockId]) -> Vec<(Slot, Operand, bool)> {
    let Region { function, analysis, .. } = region;
    // LLVM asks by itself in front of an innermost loop, and does not for a short one.
    if !region.loops.iter().any(|shape| shape.header != region.header && region.body.contains(&shape.header)) {
        return Vec::new();
    }
    let mut views: Vec<(Slot, Operand, bool)> = Vec::new();
    let mut add = |view: &Operand, written: bool| {
        let slot = match view {
            Operand::BorrowedPlace(place) if place.path.is_empty() => place.slot,
            _ => match analysis.def(view) {
                Some((_, _, Rvalue::Load(slot))) => *slot,
                _ => return,
            },
        };
        let holds_numbers = matches!(function.slots.get(slot as usize), Some(Ty::Slice(element) | Ty::DynArray(element))
            if matches!(align_sema::scalar_to_ty(*element), Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char));
        match views.iter_mut().find(|(other, ..)| *other == slot) {
            Some((_, _, is_written)) => *is_written |= written,
            None if holds_numbers => views.push((slot, view.clone(), written)),
            None => {}
        }
    };
    for stmt in blocks.iter().flat_map(|block| &function.blocks[*block as usize].stmts) {
        match stmt {
            Stmt::Let(_, Rvalue::SliceIndex(view, _)) => add(view, false),
            Stmt::PtrStore(pointer, ..) => {
                if let Some((_, _, Rvalue::SlicePtr(view))) = analysis.def(pointer) {
                    add(view, true);
                }
            }
            _ => {}
        }
    }
    // What is behind the loop may be among the blocks, with views which are not there yet where the test is.
    views.retain(|(slot, ..)| region.is_fixed(*slot) && region.is_fixed_in_the_function(*slot));
    let is_of_use = views.len() > 1 && views.len() <= VIEWS && views.iter().any(|(_, _, written)| *written);
    if is_of_use { views } else { Vec::new() }
}

/// The checks of a loop which are right whatever is in front of it, but for those in `known`. The loop stays where it is, so
/// it may have statements of which there cannot be a second copy.
pub(crate) fn known_guards(
    function: &Function,
    cfg: &Cfg,
    analysis: &Analysis<'_>,
    loops: &[LoopShape],
    shape: &LoopShape,
    known: &BTreeMap<BlockId, BlockId>,
) -> Vec<Guard> {
    let unknown = shape.body.iter().filter(|block| !known.contains_key(block));
    let mut guards: Vec<_> = unknown.filter_map(|block| analysis.any_guard(*block).ok().flatten()).collect();
    if guards.is_empty() {
        return guards;
    }
    let ignore = BTreeSet::new();
    let Some(region) = Region::new(function, cfg, analysis, loops, (shape.header, &shape.body), &ignore, false) else { return Vec::new() };
    let Some(mut front) = Front::new(&region, None) else { return Vec::new() };
    guards.retain(|guard| front.prove(guard).is_some() && !is_of_a_borrowed_element(function, guard));
    guards
}

/// Whether codegen looks for the check again, because an element is borrowed behind it.
fn is_of_a_borrowed_element(function: &Function, guard: &Guard) -> bool {
    let mut found = false;
    let mut look = |operand: &Operand| {
        found |= matches!(operand, Operand::BorrowedElementPlace(place) if same_operand(&place.guard.len, &guard.len));
    };
    for block in &function.blocks {
        block.stmts.iter().for_each(|stmt| stmt.visit_operands(&mut look));
        block.term.visit_operands(&mut look);
    }
    found
}

/// The blocks of the loop, and those to which it leaves and which use what it made, as the end of a `return` does. With
/// two copies of the loop there are two of each value, so such a block needs a copy as well. `None` if there is another
/// way to one.
fn with_ends(
    cfg: &Cfg,
    analysis: &Analysis<'_>,
    shape: &LoopShape,
    ignore: &BTreeSet<BlockId>,
) -> Option<BTreeSet<BlockId>> {
    let mut body = shape.body.clone();
    let uses = analysis.uses();
    while let Some((user, _)) = uses.iter().find(|(user, made)| body.contains(made) && !body.contains(user) && !ignore.contains(user)) {
        if !cfg.preds[*user as usize].iter().all(|pred| body.contains(pred)) {
            return None;
        }
        body.insert(*user);
    }
    Some(body)
}

type Ways = BTreeMap<(BlockId, BlockId), Rc<BTreeSet<BlockId>>>;

/// A loop, and what is known of it before anything is proved.
struct Region<'a> {
    function: &'a Function,
    cfg: &'a Cfg,
    analysis: &'a Analysis<'a>,
    loops: &'a [LoopShape],
    header: BlockId,
    body: &'a BTreeSet<BlockId>,
    ignore: &'a BTreeSet<BlockId>,
    /// Every statement of the loop which writes a slot, with the value if it stores one.
    writes: BTreeMap<Slot, Vec<(Point, Option<&'a Operand>)>>,
    /// The slots whose handles the loop uses for more than to read what they own.
    used_handles: BTreeSet<Slot>,
    /// The slots which a call may write, and where the loop has one.
    lent: &'a BTreeSet<Slot>,
    calls: Vec<Point>,
    compared: Vec<Compared>,
    /// The blocks of the loop to which a way leads from the first block, and not through the second.
    ways: RefCell<Ways>,
    between: RefCell<BTreeMap<BlockId, Rc<BTreeSet<BlockId>>>>,
}

impl<'a> Region<'a> {
    fn new(
        function: &'a Function,
        cfg: &'a Cfg,
        analysis: &'a Analysis<'a>,
        loops: &'a [LoopShape],
        (header, body): (BlockId, &'a BTreeSet<BlockId>),
        ignore: &'a BTreeSet<BlockId>,
        is_to_be_copied: bool,
    ) -> Option<Self> {
        let mut writes: BTreeMap<Slot, Vec<(Point, Option<&Operand>)>> = BTreeMap::new();
        let mut used_handles = BTreeSet::new();
        let mut calls = Vec::new();
        for &block in body {
            let source = &function.blocks[block as usize];
            // Nothing comes after a call which stops the program.
            let goes_on = !matches!(source.term, Term::Unreachable);
            for (position, stmt) in source.stmts.iter().enumerate() {
                let point = (block, position);
                if goes_on && may_call(function, stmt) {
                    calls.push(point);
                }
                match stmt {
                    Stmt::Store(slot, value) => writes.entry(*slot).or_default().push((point, Some(value))),
                    _ => {
                        let written = match written_slots(function, stmt) {
                            None if is_to_be_copied => return None,
                            None => written_in_place(function, stmt)?,
                            Some(written) => written,
                        };
                        for slot in written {
                            writes.entry(slot).or_default().push((point, None));
                        }
                    }
                }
                if !matches!(stmt, Stmt::Let(_, Rvalue::BufferBytes(_) | Rvalue::BufferLen(_) | Rvalue::SliceLen(_))) {
                    stmt.visit_operands(|operand| used_handles.extend(loaded_slot(analysis, operand)));
                }
            }
            source.term.visit_operands(|operand| used_handles.extend(loaded_slot(analysis, operand)));
        }
        let mut region = Self {
            function,
            cfg,
            analysis,
            loops,
            header,
            body,
            ignore,
            writes,
            used_handles,
            lent: analysis.lent(),
            calls,
            compared: Vec::new(),
            ways: RefCell::default(),
            between: RefCell::default(),
        };
        region.find_comparisons();
        Some(region)
    }

    /// An array which is made of its elements has one place where that happens. A copy of the loop needs a slot of its own
    /// for it, which [`crate::loop_facts`] gives to those which it knows.
    fn constructors_can_be_copied(&self, blocks: &[BlockId]) -> bool {
        let stmts = || blocks.iter().flat_map(|block| &self.function.blocks[*block as usize].stmts);
        let made: BTreeSet<_> = stmts()
            .filter_map(|stmt| match stmt {
                Stmt::StoreIndex(slot, ..) if matches!(self.function.slots.get(*slot as usize), Some(Ty::Array(..))) => Some(*slot),
                _ => None,
            })
            .collect();
        let read = stmts().any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::Load(slot)) if made.contains(slot)));
        !read
            || isolated_array_constructors(self.function, blocks, &[]).is_some_and(|isolated| {
                stmts().all(|stmt| !matches!(stmt, Stmt::Let(_, Rvalue::Load(slot)) if made.contains(slot) && !isolated.contains(slot)))
            })
    }

    /// What the branches of the loop say.
    fn find_comparisons(&mut self) {
        for &from in self.body {
            let Term::Branch(condition, yes, no) = &self.function.blocks[from as usize].term else { continue };
            for (to, holds) in [(*yes, true), (*no, false)] {
                if yes != no && self.body.contains(&to) && self.cfg.preds[to as usize] == [from] {
                    self.find_comparisons_of(condition, holds, from, to);
                }
            }
        }
    }

    fn find_comparisons_of(&mut self, condition: &'a Operand, holds: bool, from: BlockId, to: BlockId) {
        // A condition of another block may be older than the values which this block has.
        let Some((block, _, rvalue)) = self.analysis.def(condition) else { return };
        if block != from {
            return;
        }
        match rvalue {
            Rvalue::Un(UnOp::Not, inner) => self.find_comparisons_of(inner, !holds, from, to),
            Rvalue::Bin(BinOp::Or, a, b) if !holds => [a, b].into_iter().for_each(|side| self.find_comparisons_of(side, holds, from, to)),
            Rvalue::Bin(BinOp::And, a, b) if holds => [a, b].into_iter().for_each(|side| self.find_comparisons_of(side, holds, from, to)),
            Rvalue::Bin(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne), a, b)
                if self.analysis.value_ty(a) == Some(i64_ty()) && self.analysis.value_ty(b) == Some(i64_ty()) =>
            {
                let relation = if holds { *op } else { opposite(*op) };
                self.compared.push(Compared { from, to, relation, a: a.clone(), b: b.clone() });
            }
            _ => {}
        }
    }

    /// Every statement of the loop which writes the slot or may write it.
    fn all_writes_of(&self, slot: Slot) -> impl Iterator<Item = Point> {
        let calls = if self.is_lent(slot) { self.calls.as_slice() } else { &[] };
        self.writes.get(&slot).into_iter().flatten().map(|(point, _)| *point).chain(calls.iter().copied())
    }

    /// Whether one of these statements of a block may write the slot.
    fn is_written_between(&self, slot: Slot, block: BlockId, statements: impl RangeBounds<usize>) -> bool {
        self.all_writes_of(slot).any(|(written, at)| written == block && statements.contains(&at))
    }

    fn makes(&self, value: ValueId) -> bool {
        self.analysis.def(&Operand::Value(value)).is_some_and(|(block, ..)| self.body.contains(&block))
    }

    /// Whether the slot has one value as long as the loop runs, and has it before.
    fn is_fixed(&self, slot: Slot) -> bool {
        !self.writes.contains_key(&slot) && !self.may_be_written_by_a_call(slot) && self.has_value_before(slot)
    }

    /// Whether nothing writes the slot but one statement outside of every loop, so that all rounds of a loop see one value.
    fn is_fixed_in_the_function(&self, slot: Slot) -> bool {
        let all = self.analysis.writes();
        let in_a_loop = |block: BlockId| self.loops.iter().any(|shape| shape.body.contains(&block));
        let calls = || all.calls.iter().any(|(block, _)| !matches!(self.function.blocks[*block as usize].term, Term::Unreachable));
        all.unknown.is_empty()
            && all.slots.get(&slot).is_none_or(|writes| matches!(writes[..], [(block, _)] if !in_a_loop(block)))
            && !(self.lent.contains(&slot) && calls())
    }

    fn may_be_written_by_a_call(&self, slot: Slot) -> bool {
        !self.calls.is_empty() && self.is_lent(slot)
    }

    /// Whether a function which is called may have the address of the slot, and may write there.
    fn is_lent(&self, slot: Slot) -> bool {
        let modes = || self.function.params.iter().zip(&self.function.param_modes);
        self.lent.contains(&slot) && !modes().any(|(param, mode)| *param == slot && *mode == ParamMode::Borrow)
    }

    fn has_value_before(&self, slot: Slot) -> bool {
        self.function.params.contains(&slot) || self.is_written_elsewhere(slot, |block| self.cfg.dominates(block, self.header))
    }

    /// What the slot has in front of the loop, if the store to it is known.
    fn stored_before(&self, slot: Slot) -> Option<&'a Operand> {
        self.analysis.writes().slots.get(&slot)?.iter().find_map(|&(block, position)| {
            let Stmt::Store(_, value) = &self.function.blocks[block as usize].stmts[position] else { return None };
            let is_before = !self.body.contains(&block) && self.cfg.dominates(block, self.header);
            (is_before && self.is_unchanged_since(slot, (block, position))).then_some(value)
        })
    }

    /// Whether a value is made in a loop which ends before this one. If that loop gets a copy, neither of the two makes the
    /// value for what comes behind them.
    fn is_of_another_loop(&self, value: &Operand) -> bool {
        self.analysis
            .def(value)
            .is_some_and(|(block, ..)| self.loops.iter().any(|shape| shape.body.contains(&block) && !shape.body.contains(&self.header)))
    }

    /// Whether the slot has in front of the loop what it had last behind a statement which always runs before.
    fn is_unchanged_since(&self, slot: Slot, (block, position): Point) -> bool {
        let all = self.analysis.writes();
        let is_before = |&(written, at): &Point| if written == block { at <= position } else { !self.between(block).contains(&written) };
        all.unknown.iter().all(is_before)
            && all.slots.get(&slot).is_none_or(|writes| writes.iter().all(is_before))
            && (!self.is_lent(slot) || all.calls.iter().all(is_before))
    }

    /// The blocks which may run after the last run of this one and before the loop begins.
    fn between(&self, block: BlockId) -> Rc<BTreeSet<BlockId>> {
        if let Some(found) = self.between.borrow().get(&block) {
            return Rc::clone(found);
        }
        let reach = |from: Vec<BlockId>, next: &dyn Fn(BlockId) -> Vec<BlockId>| {
            let mut seen = BTreeSet::new();
            let mut open = from;
            while let Some(at) = open.pop() {
                if at != block && seen.insert(at) {
                    open.extend(next(at));
                }
            }
            seen
        };
        let behind = reach(successors(&self.function.blocks[block as usize].term), &|at| successors(&self.function.blocks[at as usize].term));
        let outside = self.cfg.preds[self.header as usize].iter().copied().filter(|pred| !self.body.contains(pred)).collect();
        let before = reach(outside, &|at| self.cfg.preds[at as usize].clone());
        let found = Rc::new(behind.intersection(&before).copied().collect::<BTreeSet<_>>());
        self.between.borrow_mut().insert(block, Rc::clone(&found));
        found
    }

    /// Whether a block which is not of the loop, and for which `also` is true, stores to the slot. A statement which is
    /// not known does not count: a slot without another store has to be written in the loop before it is read there.
    fn is_written_elsewhere(&self, slot: Slot, also: impl Fn(BlockId) -> bool) -> bool {
        self.function.blocks.iter().any(|block| {
            !self.body.contains(&block.id)
                && !self.ignore.contains(&block.id)
                && block.stmts.iter().any(|stmt| match stmt {
                    Stmt::Store(written, _) => *written == slot,
                    _ => written_slots(self.function, stmt).is_some_and(|slots| slots.contains(&slot)),
                })
                && also(block.id)
        })
    }

    /// Whether every load of the slot in the loop comes after a store in the same run of the loop.
    fn is_stored_before_each_load(&self, slot: Slot) -> bool {
        let mut seen = BTreeSet::new();
        let mut open = vec![self.header];
        while let Some(block) = open.pop() {
            if !self.body.contains(&block) || !seen.insert(block) {
                continue;
            }
            let source = &self.function.blocks[block as usize];
            let first = |test: &dyn Fn(&Stmt) -> bool| source.stmts.iter().position(test).unwrap_or(usize::MAX);
            let load = first(&|stmt| matches!(stmt, Stmt::Let(_, Rvalue::Load(loaded)) if *loaded == slot));
            let store = first(&|stmt| matches!(stmt, Stmt::Store(written, _) if *written == slot));
            if load < store {
                return false;
            }
            if store == usize::MAX {
                open.extend(successors(&source.term));
            }
        }
        true
    }

    /// The value which a load of the slot has, if one store of the loop always comes before it.
    fn only_store(&self, slot: Slot, (block, position): Point) -> Option<&'a Operand> {
        let [((stored, at), Some(value))] = self.writes.get(&slot)?.as_slice() else { return None };
        let before = if *stored == block { *at < position } else { self.cfg.dominates(*stored, block) };
        (before && !self.may_be_written_by_a_call(slot)).then_some(*value)
    }

    /// The blocks of the loop to which a way leads from a block, itself included, and not through the other one.
    fn ways(&self, from: BlockId, without: BlockId) -> Rc<BTreeSet<BlockId>> {
        if let Some(found) = self.ways.borrow().get(&(from, without)) {
            return Rc::clone(found);
        }
        let mut seen = BTreeSet::new();
        let mut open = vec![from];
        while let Some(block) = open.pop() {
            if block != without && self.body.contains(&block) && seen.insert(block) {
                open.extend(successors(&self.function.blocks[block as usize].term));
            }
        }
        let seen = Rc::new(seen);
        self.ways.borrow_mut().insert((from, without), Rc::clone(&seen));
        seen
    }

    /// Whether what the edge says of the slot still holds at the point: each way there has the edge, and behind it nothing
    /// writes the slot.
    fn holds_at(&self, (from, to): (BlockId, BlockId), slot: Slot, (block, position): Point) -> bool {
        if !self.cfg.dominates(to, block) {
            return false;
        }
        let behind = self.ways(to, from);
        !self.all_writes_of(slot).any(|(written, at)| {
            (written == block && at < position)
                || behind.contains(&written)
                    && successors(&self.function.blocks[written as usize].term)
                        .into_iter()
                        .any(|next| self.ways(next, from).contains(&block))
        })
    }

    /// The smallest loop with the block in it, which is a part of this one.
    fn loop_around(&self, block: BlockId) -> Option<&'a LoopShape> {
        self.loops.iter().filter(|shape| shape.body.contains(&block) && shape.body.is_subset(self.body)).min_by_key(|shape| shape.body.len())
    }

    /// Whether a value is the same in each round of an inner loop, as long as that runs.
    fn is_same_in(&self, value: ValueId, inner: &LoopShape) -> bool {
        let fixed = |slot: Slot| {
            !self.may_be_written_by_a_call(slot)
                && !self.writes.get(&slot).is_some_and(|writes| writes.iter().any(|((block, _), _)| inner.body.contains(block)))
        };
        match self.analysis.def(&Operand::Value(value)) {
            // One in front of the loop.
            None => true,
            Some((block, ..)) if !inner.body.contains(&block) => true,
            Some((_, _, Rvalue::Load(slot))) => fixed(*slot),
            Some((_, _, Rvalue::SliceLen(view))) => {
                matches!(self.analysis.def(view), Some((_, _, Rvalue::Load(slot))) if fixed(*slot))
            }
            _ => false,
        }
    }

    /// Whether a slot which only `steps` write in the inner loop has a new value each time when the loop begins.
    fn begins_anew(&self, slot: Slot, inner: &LoopShape, steps: &[Point]) -> bool {
        let writes = &self.writes[&slot];
        if !steps.iter().all(|(block, _)| inner.body.contains(block)) {
            return false;
        }
        if inner.header == self.header {
            // What it has in front of the nest is among the values which it begins with.
            return true;
        }
        writes.iter().any(|&((start, _), _)| {
            !inner.body.contains(&start)
                && self.cfg.dominates(start, inner.header)
                && inner
                    .body
                    .iter()
                    .flat_map(|block| successors(&self.function.blocks[*block as usize].term))
                    .filter(|next| !inner.body.contains(next))
                    .all(|next| !self.ways(next, start).contains(&inner.header))
        })
    }
}

fn opposite(relation: BinOp) -> BinOp {
    match relation {
        BinOp::Lt => BinOp::Ge,
        BinOp::Le => BinOp::Gt,
        BinOp::Gt => BinOp::Le,
        BinOp::Ge => BinOp::Lt,
        BinOp::Eq => BinOp::Ne,
        _ => BinOp::Eq,
    }
}

fn mirrored(relation: BinOp) -> BinOp {
    match relation {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        same => same,
    }
}

/// Whether both make the same value in front of the loop.
fn same_rvalue(a: &Rvalue, b: &Rvalue) -> bool {
    match (a, b) {
        (Rvalue::Load(a), Rvalue::Load(b)) => a == b,
        (Rvalue::Field(a, path), Rvalue::Field(b, other)) => a == b && path == other,
        (Rvalue::SliceLen(a), Rvalue::SliceLen(b))
        | (Rvalue::BufferBytes(a), Rvalue::BufferBytes(b))
        | (Rvalue::BufferLen(a), Rvalue::BufferLen(b))
        | (Rvalue::Use(a), Rvalue::Use(b)) => same_operand(a, b),
        (Rvalue::Bin(op, a, b), Rvalue::Bin(other, c, d)) => op == other && same_operand(a, c) && same_operand(b, d),
        (Rvalue::MathOp { fn_, ty: _, operands }, Rvalue::MathOp { fn_: other, ty: _, operands: others }) => {
            fn_ == other && operands.iter().zip(others).all(|(a, b)| same_operand(a, b))
        }
        _ => false,
    }
}

/// One attempt to find the values in front of the loop.
struct Front<'a, 'r> {
    region: &'r Region<'a>,
    /// The one of [`SIZES`] which is asked for in front of the loop, or that nothing is asked there.
    asks: Option<(u32, bool)>,
    out: Preheader,
    conditions: Vec<Operand>,
    work: usize,
    /// Whether a product was too large, which it may not be if the values are smaller.
    too_large: bool,
    /// Whether something was asked for while it was being found.
    circular: bool,
    busy: BTreeSet<Slot>,
    busy_facts: BTreeSet<(Slot, usize)>,
    slots: BTreeMap<Slot, Range>,
    values: BTreeMap<ValueId, Range>,
    copies: BTreeMap<ValueId, Option<Operand>>,
    sums: BTreeMap<(ValueId, bool), Option<Sum>>,
    facts: BTreeMap<Slot, Rc<Vec<Fact>>>,
    /// The comparisons `slot != n` where the slot steps by one toward `n` and never passes it, with whether it steps up,
    /// and the neighbor of `n` on the side from which it comes.
    approached: BTreeMap<(Slot, usize), (bool, Bound)>,
}

impl<'a, 'r> Front<'a, 'r> {
    fn new(region: &'r Region<'a>, asks: Option<(u32, bool)>) -> Option<Self> {
        Some(Self {
            region,
            asks,
            out: Preheader::new(region.function)?,
            conditions: Vec::new(),
            work: WORK_BUDGET,
            too_large: false,
            circular: false,
            busy: BTreeSet::new(),
            busy_facts: BTreeSet::new(),
            slots: BTreeMap::new(),
            values: BTreeMap::new(),
            copies: BTreeMap::new(),
            sums: BTreeMap::new(),
            facts: BTreeMap::new(),
            approached: BTreeMap::new(),
        })
    }

    /// Demand that every place of the guard is there.
    fn prove(&mut self, guard: &Guard) -> Option<()> {
        let start = self.range(&guard.start);
        self.demand_natural(start.low.as_ref()?)?;
        let start_high = start.high.as_ref()?;
        let len = self.length(&guard.len)?;
        let Some(end) = &guard.end else {
            return self.demand(BinOp::Lt, start_high, &len);
        };
        let end = match self.distance(&guard.start, end) {
            Some(width) => self.add(start_high, &Bound::int(width)?)?,
            None => {
                let (first, last) = (self.sum(&guard.start, false)?, self.sum(end, false)?);
                self.demand_order(&first, &last, 0)?;
                self.range(end).high?
            }
        };
        self.demand(BinOp::Le, &end, &len)
    }

    /// How far the end is behind the start, if that is a number which is not negative.
    fn distance(&mut self, start: &Operand, end: &Operand) -> Option<i128> {
        let (start, end) = (self.sum(start, false)?, self.sum(end, false)?);
        let width = plus(end, &start, -1)?;
        match width.len() {
            0 => Some(0),
            1 => width.get(&Vec::new()).copied().filter(|width| *width >= 0),
            _ => None,
        }
    }

    /// Demand that the end is never before the start.
    fn demand_order(&mut self, start: &Sum, end: &Sum, depth: usize) -> Option<()> {
        let region = self.region;
        let (low, high) = (self.evaluate(start), self.evaluate(end));
        if low.single().is_some() || high.single().is_some() {
            return self.demand(BinOp::Le, &low.high?, &high.low?);
        }
        // Both change. If what they are made of is the same, it goes out of the difference.
        low.whole().and(high.whole())?;
        let (start, end) = (self.through(start)?, self.through(end)?);
        if let Some(end) = alone(&end)
            && let Some((_, _, Rvalue::MathOp { fn_: MathFn::Min, ty: _, operands })) = region.analysis.def(&Operand::Value(end))
            && depth < 4
        {
            return operands.iter().try_for_each(|end| {
                let end = self.sum(end, true)?;
                self.demand_order(&start, &end, depth + 1)
            });
        }
        let between = plus(end, &start, -1)?;
        let low = self.evaluate(&between).low?;
        // The least difference of two values which have nothing to do with each other is not one which occurs.
        let is_known = low.number().is_some() || between.keys().flatten().all(|value| !region.makes(*value));
        if is_known { self.demand_natural(&low).map(|_| ()) } else { None }
    }

    /// The sum with each slot replaced by what was stored to it, if one store always comes before.
    fn through(&mut self, sum: &Sum) -> Option<Sum> {
        let mut all = Sum::new();
        for (factors, number) in sum {
            let mut product = Sum::from([(Vec::new(), *number)]);
            for factor in factors {
                let factor = if self.region.makes(*factor) { self.sum(&Operand::Value(*factor), true)? } else { Sum::from([(vec![*factor], 1)]) };
                product = times(&product, &factor)?;
            }
            all = plus(all, &product, 1)?;
        }
        Some(all)
    }

    /// The length which a guard compares with, or a value which is not above it.
    fn length(&mut self, len: &Operand) -> Option<Bound> {
        if let Some(len) = constant(len) {
            return Bound::int(len);
        }
        match self.copy(len) {
            // It is only compared, so its size does not matter.
            Some(at) => Some(Bound::of(Base { natural: self.is_length(&at), at, bits: 63 })),
            None => self.range(len).low,
        }
    }

    fn is_length(&self, at: &Operand) -> bool {
        let made = self.out.stmts.iter().find_map(|stmt| match stmt {
            Stmt::Let(value, rvalue) if same_operand(&Operand::Value(*value), at) => Some(rvalue),
            _ => None,
        });
        let made = made.or_else(|| self.region.analysis.def(at).map(|(_, _, rvalue)| rvalue));
        matches!(made, Some(Rvalue::SliceLen(_) | Rvalue::BufferLen(_)))
    }

    /// Demand a relation in front of the loop, `Lt` or `Le`. `None` if it is known not to be there, or if nothing is to be
    /// asked.
    fn demand(&mut self, relation: BinOp, a: &Bound, b: &Bound) -> Option<()> {
        let enough = i128::from(relation == BinOp::Lt);
        if let Some(behind) = b.behind(a) {
            return (behind >= enough).then_some(());
        }
        if let Some(a) = a.number()
            && (a + enough <= 0 && b.natural || b.base.as_ref().is_some_and(|base| base.natural) && b.offset - a >= enough)
        {
            return Some(());
        }
        self.asks?;
        // The number goes to the side which is not a length.
        let (a, b) = if b.base.is_some() { (a.moved(-b.offset)?, b.moved(-b.offset)?) } else { (a.moved(-a.offset)?, b.moved(-a.offset)?) };
        let (a, b) = (self.made(&a)?, self.made(&b)?);
        self.ask(relation, a, b);
        Some(())
    }

    fn ask(&mut self, relation: BinOp, a: Operand, b: Operand) {
        let holds = self.emit(Ty::Bool, Rvalue::Bin(relation, a, b));
        if !self.conditions.iter().any(|condition| same_operand(condition, &holds)) {
            self.conditions.push(holds);
        }
    }

    /// Ask that no element of a written view is one of another view.
    fn set_apart(&mut self, views: Vec<(Slot, Operand, bool)>) -> Option<Apart> {
        let mut before = Vec::new();
        for (slot, view, written) in &views {
            let view = match view {
                Operand::Value(_) => self.emit(self.region.function.slots[*slot as usize], Rvalue::Load(*slot)),
                place => place.clone(),
            };
            before.push((view, *written));
        }
        for (number, (a, a_written)) in before.iter().enumerate() {
            for (b, b_written) in &before[number + 1..] {
                if *a_written || *b_written {
                    let holds = self.out.emit(Ty::Bool, Rvalue::ViewsApart(a.clone(), b.clone()));
                    self.conditions.push(holds);
                }
            }
        }
        let of = |written: bool| views.iter().filter(|view| view.2 == written).map(|view| view.0).collect();
        (!views.is_empty()).then(|| Apart { front: self.region.header, blocks: self.region.body.iter().copied().collect(), written: of(true), read: of(false) })
    }

    fn demand_natural(&mut self, bound: &Bound) -> Option<Bound> {
        self.demand(BinOp::Le, &Bound::int(0)?, bound)?;
        Some(Bound { natural: true, ..bound.clone() })
    }

    /// A statement in front of the loop, or the one which is already there.
    fn emit(&mut self, ty: Ty, rvalue: Rvalue) -> Operand {
        for stmt in &self.out.stmts {
            if let Stmt::Let(value, made) = stmt
                && same_rvalue(made, &rvalue)
            {
                return Operand::Value(*value);
            }
        }
        self.out.emit(ty, rvalue)
    }

    fn fits(&mut self, bits: u32) -> Option<()> {
        self.too_large |= bits > LARGEST;
        (bits <= LARGEST).then_some(())
    }

    /// The bound as one value.
    fn made(&mut self, bound: &Bound) -> Option<Operand> {
        let Some(base) = &bound.base else { return Some(int(bound.offset)) };
        if bound.offset == 0 {
            return Some(base.at.clone());
        }
        self.fits(bound.bits())?;
        Some(self.emit(i64_ty(), Rvalue::Bin(BinOp::Add, base.at.clone(), int(bound.offset))))
    }

    /// The result of an operation on two values, with a number to add to it.
    fn based(&mut self, op: BinOp, a: Operand, b: Operand, bits: u32, natural: bool, offset: i128) -> Option<Bound> {
        self.fits(bits)?;
        let at = self.emit(i64_ty(), Rvalue::Bin(op, a, b));
        Bound::of(Base { at, bits, natural }).moved(offset)
    }

    fn add(&mut self, a: &Bound, b: &Bound) -> Option<Bound> {
        let (Some(left), Some(right)) = (&a.base, &b.base) else {
            return if a.base.is_none() { b.moved(a.offset) } else { a.moved(b.offset) };
        };
        let natural = left.natural && right.natural;
        let bits = left.bits.max(right.bits) + 1;
        let sum = self.based(BinOp::Add, left.at.clone(), right.at.clone(), bits, natural, a.offset + b.offset)?;
        Some(Bound { natural: sum.natural || a.natural && b.natural, ..sum })
    }

    fn sub(&mut self, a: &Bound, b: &Bound) -> Option<Bound> {
        if let Some(behind) = a.behind(b) {
            return Bound::int(behind);
        }
        let offset = a.offset - b.offset;
        match (&a.base, &b.base) {
            (_, None) => a.moved(-b.offset),
            (None, Some(right)) => self.based(BinOp::Sub, int(0), right.at.clone(), right.bits, false, offset),
            (Some(left), Some(right)) => {
                let bits = left.bits.max(right.bits) + u32::from(!(left.natural && right.natural));
                self.based(BinOp::Sub, left.at.clone(), right.at.clone(), bits, false, offset)
            }
        }
    }

    fn mul(&mut self, a: &Bound, b: &Bound) -> Option<Bound> {
        let (a, by) = match (a.number(), b.number()) {
            (Some(a), Some(b)) => return Bound::int(a.checked_mul(b)?),
            (_, Some(by)) => (a, by),
            (Some(by), _) => (b, by),
            _ => {
                let (left, right) = (self.made(a)?, self.made(b)?);
                return self.based(BinOp::Mul, left, right, a.bits() + b.bits(), a.natural && b.natural, 0);
            }
        };
        match (by, &a.base) {
            (0, _) => Bound::int(0),
            (1, _) => Some(a.clone()),
            (_, Some(base)) => {
                let offset = a.offset.checked_mul(by).filter(|offset| width(*offset) < LARGEST)?;
                let product = self.based(BinOp::Mul, base.at.clone(), int(by), base.bits + width(by), base.natural && by > 0, offset)?;
                Some(Bound { natural: product.natural || a.natural && by > 0, ..product })
            }
            (_, None) => None,
        }
    }

    /// The smaller of the two, or the larger one.
    fn choose(&mut self, fn_: MathFn, a: &Bound, b: &Bound) -> Option<Bound> {
        let larger = matches!(fn_, MathFn::Max);
        let is_below = |a: &Bound, b: &Bound| {
            b.behind(a).is_some_and(|behind| behind >= 0)
                || a.number().is_some_and(|a| a <= 0 && b.natural || b.base.as_ref().is_some_and(|base| base.natural) && a <= b.offset)
        };
        if is_below(a, b) {
            return Some(if larger { b.clone() } else { a.clone() });
        }
        if is_below(b, a) {
            return Some(if larger { a.clone() } else { b.clone() });
        }
        let natural = if larger { a.natural || b.natural } else { a.natural && b.natural };
        let ty = i64_ty();
        let operands = vec![self.made(a)?, self.made(b)?];
        let at = self.emit(ty, Rvalue::MathOp { fn_, ty, operands });
        Some(Bound::of(Base { at, bits: a.bits().max(b.bits()), natural }))
    }

    /// Both ranges, and what is between them.
    fn hull(&mut self, a: Range, b: Range) -> Range {
        Range {
            low: a.low.zip(b.low).and_then(|(a, b)| self.choose(MathFn::Min, &a, &b)),
            high: a.high.zip(b.high).and_then(|(a, b)| self.choose(MathFn::Max, &a, &b)),
        }
    }

    /// A value which the loop does not change, made in front of it.
    fn copy(&mut self, value: &Operand) -> Option<Operand> {
        match value {
            Operand::Const(_) | Operand::Arg(_) => Some(value.clone()),
            Operand::BorrowedPlace(place) => self.region.is_fixed(place.slot).then(|| value.clone()),
            Operand::Value(id) => {
                if !self.copies.contains_key(id) {
                    let copy = self.find_copy(value, *id);
                    self.copies.insert(*id, copy);
                }
                self.copies[id].clone()
            }
            _ => None,
        }
    }

    fn find_copy(&mut self, value: &Operand, id: ValueId) -> Option<Operand> {
        let region = self.region;
        let Some((block, position, rvalue)) = region.analysis.def(value) else {
            // One which was made in front of the loop.
            return Some(value.clone());
        };
        let ty = *region.function.value_tys.get(id as usize)?;
        if !region.body.contains(&block) {
            if !region.cfg.dominates(block, region.header) {
                return None;
            }
            // The program may have the same value more than once. The one which stands for all is made again.
            return Some(match rvalue {
                Rvalue::Use(inner) => self.copy(inner)?,
                Rvalue::Load(slot) if region.is_unchanged_since(*slot, (block, position)) => self.slot_before(*slot, ty)?,
                Rvalue::Field(slot, _) if region.is_unchanged_since(*slot, (block, position)) => self.emit(ty, rvalue.clone()),
                Rvalue::SliceLen(view) => {
                    let view = self.copy(view)?;
                    self.emit(ty, Rvalue::SliceLen(view))
                }
                _ => value.clone(),
            });
        }
        Some(match rvalue {
            Rvalue::Use(inner) => self.copy(inner)?,
            Rvalue::Load(slot) if region.is_fixed(*slot) => self.slot_before(*slot, ty)?,
            Rvalue::Field(slot, _) if region.is_fixed(*slot) => self.emit(ty, rvalue.clone()),
            Rvalue::SliceLen(view) => {
                let view = self.copy(view)?;
                self.emit(ty, Rvalue::SliceLen(view))
            }
            Rvalue::BufferBytes(handle) | Rvalue::BufferLen(handle) => {
                if region.used_handles.contains(&loaded_slot(region.analysis, handle)?) {
                    return None;
                }
                let handle = self.copy(handle)?;
                self.emit(ty, if matches!(rvalue, Rvalue::BufferLen(_)) { Rvalue::BufferLen(handle) } else { Rvalue::BufferBytes(handle) })
            }
            _ => return None,
        })
    }

    /// What a slot has in front of the loop.
    fn slot_before(&mut self, slot: Slot, ty: Ty) -> Option<Operand> {
        match self.region.stored_before(slot) {
            Some(value @ Operand::Const(_)) => Some(value.clone()),
            Some(value @ Operand::Value(_)) if !self.region.is_of_another_loop(value) => self.copy(value),
            _ => Some(self.emit(ty, Rvalue::Load(slot))),
        }
    }

    /// Demand that a value in front of the loop is small enough for the arithmetic there and in the loop.
    fn sized(&mut self, id: ValueId) -> Range {
        let at = Operand::Value(id);
        let natural = self.is_length(&at);
        let bits = match self.asks {
            None | Some((_, false)) if natural => LENGTH,
            None => return Range::default(),
            Some((size, _)) => {
                self.ask(BinOp::Lt, at.clone(), int(1 << size));
                if !natural {
                    self.ask(BinOp::Gt, at.clone(), int(-(1 << size)));
                }
                size
            }
        };
        Range::one(Bound::of(Base { at, bits, natural }))
    }

    /// Count a step, and say whether there is one left.
    fn step(&mut self) -> bool {
        self.work = self.work.saturating_sub(1);
        self.work > 0
    }

    /// An `i64` as a sum of products, in the arithmetic which wraps. With `through` a slot is what was stored to it, if one
    /// store always comes before.
    fn sum(&mut self, value: &Operand, through: bool) -> Option<Sum> {
        let region = self.region;
        let id = match value {
            // One which was made in front of the loop.
            Operand::Value(id) if region.analysis.def(value).is_none() => return Some(Sum::from([(vec![*id], 1)])),
            Operand::Const(Const::Int(value, ty)) if *ty == i64_ty() => {
                let number = if *value == 0 { Sum::new() } else { Sum::from([(Vec::new(), *value)]) };
                return (value.abs() < NUMBERS).then_some(number);
            }
            Operand::Value(id) if region.function.value_tys.get(*id as usize) == Some(&i64_ty()) => *id,
            _ => return None,
        };
        if let Some(sum) = self.sums.get(&(id, through)) {
            return sum.clone();
        }
        if !self.step() {
            return None;
        }
        // Where the value is known by another name, that one counts.
        let known = self.copy(value).filter(|copy| !same_operand(copy, value));
        let sum = match known.and_then(|copy| self.sum(&copy, through)).or_else(|| self.find_sum(value, through)) {
            Some(sum) => Some(sum),
            None => self.leaf(value, id).map(|leaf| Sum::from([(vec![leaf], 1)])),
        };
        self.sums.insert((id, through), sum.clone());
        sum
    }

    fn find_sum(&mut self, value: &Operand, through: bool) -> Option<Sum> {
        let region = self.region;
        let (block, position, rvalue) = region.analysis.def(value)?;
        if !region.body.contains(&block) {
            // Of what is in front of the loop only a distance is of interest.
            let is_moved = |a: &Operand, b: &Operand| constant(a).is_some() || constant(b).is_some();
            if !matches!(rvalue, Rvalue::Bin(BinOp::Add | BinOp::Sub, a, b) if is_moved(a, b)) {
                return None;
            }
        }
        match rvalue {
            Rvalue::Use(a) => self.sum(a, through),
            Rvalue::Cast { operand, from, to: _ } if *from == i64_ty() => self.sum(operand, through),
            Rvalue::Un(UnOp::Neg, a) => plus(Sum::new(), &self.sum(a, through)?, -1),
            Rvalue::Bin(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), a, b) => {
                let (a, b) = (self.sum(a, through)?, self.sum(b, through)?);
                match op {
                    BinOp::Add => plus(a, &b, 1),
                    BinOp::Sub => plus(a, &b, -1),
                    _ => times(&a, &b),
                }
            }
            Rvalue::Bin(BinOp::Shl, a, by) => {
                let by = constant(by).filter(|by| (0..40).contains(by))?;
                plus(Sum::new(), &self.sum(a, through)?, 1 << by)
            }
            Rvalue::Load(slot) if through => self.sum(region.only_store(*slot, (block, position))?, true),
            Rvalue::SliceLen(view) if self.copy(value).is_none() => {
                let len = self.view_length(view, 0)?;
                self.sum(&len, true)
            }
            _ => None,
        }
    }

    /// The length with which a part of a view was made.
    fn view_length(&mut self, view: &Operand, depth: usize) -> Option<Operand> {
        let region = self.region;
        let (block, position, rvalue) = region.analysis.def(view)?;
        if depth > 8 || !region.body.contains(&block) {
            return None;
        }
        match rvalue {
            Rvalue::Use(inner) => self.view_length(inner, depth + 1),
            Rvalue::Load(slot) => self.view_length(region.only_store(*slot, (block, position))?, depth + 1),
            Rvalue::SubSlice { base: _, start: _, len, elem: _ } => Some(len.clone()),
            _ => None,
        }
    }

    /// The value which stands for this one in a sum: the one in front of the loop if there is one, and the first load of
    /// a slot for those behind it which have the same value.
    fn leaf(&mut self, value: &Operand, id: ValueId) -> Option<ValueId> {
        let region = self.region;
        match self.copy(value) {
            Some(Operand::Value(copy)) => return Some(copy),
            Some(copy) => match self.emit(i64_ty(), Rvalue::Use(copy)) {
                Operand::Value(copy) => return Some(copy),
                _ => return None,
            },
            None => {}
        }
        let (block, position, rvalue) = region.analysis.def(value)?;
        let Rvalue::Load(slot) = rvalue else { return Some(id) };
        let mut first = id;
        for (at, stmt) in region.function.blocks[block as usize].stmts[..position].iter().enumerate().rev() {
            match stmt {
                Stmt::Let(earlier, Rvalue::Load(loaded)) if loaded == slot => first = *earlier,
                _ if region.is_written_between(*slot, block, at..=at) => break,
                _ => {}
            }
        }
        Some(first)
    }

    /// Between which values an `i64` is.
    fn range(&mut self, value: &Operand) -> Range {
        match self.sum(value, false) {
            Some(sum) => self.evaluate(&sum),
            None => Range::default(),
        }
    }

    /// Between which values a sum is. If it is more than one value, both ends have to be known: only then it did not wrap.
    fn evaluate(&mut self, sum: &Sum) -> Range {
        if let Some(value) = alone(sum) {
            return self.value(value);
        }
        self.find_evaluated(sum).unwrap_or_default()
    }

    fn find_evaluated(&mut self, sum: &Sum) -> Option<Range> {
        let mut total = Range::one(Bound::int(0)?);
        // The number comes last, so that the others are the same for places next to each other.
        let numbers = sum.iter().filter(|(factors, _)| !factors.is_empty()).chain(sum.get_key_value(&Vec::new()));
        for (factors, number) in numbers {
            let mut product = Range::one(Bound::int(number.abs())?);
            for factor in factors {
                let factor = self.value(*factor);
                product = self.product(&factor, &product)?;
            }
            let ((low, high), (least, most)) = (total.whole()?, product.whole()?);
            total = if *number < 0 {
                Range { low: Some(self.sub(low, most)?), high: Some(self.sub(high, least)?) }
            } else {
                Range { low: Some(self.add(low, least)?), high: Some(self.add(high, most)?) }
            };
        }
        Some(total)
    }

    /// The product of a value with one which is demanded not to be negative.
    fn product(&mut self, a: &Range, b: &Range) -> Option<Range> {
        let ((a_low, a_high), (b_low, b_high)) = (a.whole()?, b.whole()?);
        // The one of which a negative value is known goes first.
        let negative = |bound: &Bound| bound.number().is_some_and(|number| number < 0);
        if negative(b_low) {
            return if negative(a_low) { None } else { self.product(b, a) };
        }
        let b_low = self.demand_natural(b_low)?;
        let single = b_low.behind(b_high) == Some(0);
        let b_high = if single { &b_low } else { b_high };
        let low = if negative(a_low) {
            self.mul(a_low, b_high)?
        } else if single {
            self.mul(a_low, &b_low)?
        } else {
            let a_low = self.demand_natural(a_low)?;
            self.mul(&a_low, &b_low)?
        };
        if negative(a_high) && !single {
            return None;
        }
        // The high end is not below the low one, so with a low end which is not negative it is not negative either. With a
        // negative one it may be, and then it is below zero for each value of the other.
        let high = if single || a_low.natural || !negative(a_low) {
            self.mul(a_high, b_high)?
        } else {
            let zero = Bound::int(0)?;
            let a_high = self.choose(MathFn::Max, a_high, &zero)?;
            self.mul(&a_high, b_high)?
        };
        Some(Range { low: Some(low), high: Some(high) })
    }

    /// Between which values one factor of a sum is.
    fn value(&mut self, id: ValueId) -> Range {
        if let Some(range) = self.values.get(&id) {
            return range.clone();
        }
        if !self.step() {
            return Range::default();
        }
        let around = std::mem::take(&mut self.circular);
        let range = self.find_value(id).unwrap_or_default();
        if !self.circular {
            self.values.insert(id, range.clone());
        }
        self.circular |= around;
        range
    }

    fn find_value(&mut self, id: ValueId) -> Option<Range> {
        let region = self.region;
        let (block, position, rvalue) = match region.analysis.def(&Operand::Value(id)) {
            Some(def) if region.body.contains(&def.0) => def,
            _ => return Some(self.sized(id)),
        };
        match rvalue {
            Rvalue::Load(slot) => Some(self.slot_at(*slot, (block, position))),
            Rvalue::Cast { operand, from, to: _ } => {
                if let Some(range) = self.rest_of_unsigned(operand) {
                    return Some(range);
                }
                let of_type = limits(*from)?;
                let (low, high) = self.small(operand)?;
                if high > i128::from(i64::MAX) {
                    // A large one is negative now, so nothing is known of the least one either.
                    return None;
                }
                let side = |number: i128| {
                    let says_much = number.abs() < if number == of_type.0 || number == of_type.1 { LARGE_TYPE } else { LARGE };
                    says_much.then(|| Bound::int(number)).flatten()
                };
                Some(Range { low: side(low), high: side(high) })
            }
            Rvalue::Select { cond, a, b } => self.selected(cond, a, b),
            Rvalue::MathOp { fn_: fn_ @ (MathFn::Min | MathFn::Max), ty: _, operands } => {
                let [a, b] = operands.as_slice() else { return None };
                Some(self.chosen(*fn_, a, b))
            }
            Rvalue::Bin(op, a, b) => {
                let (a, b) = (self.range(a), self.range(b));
                self.divided(*op, &a, &b)
            }
            _ => None,
        }
    }

    fn chosen(&mut self, fn_: MathFn, a: &Operand, b: &Operand) -> Range {
        let (a, b) = (self.range(a), self.range(b));
        let mut side = |a: Option<Bound>, b: Option<Bound>, one_is_enough: bool| match (a, b) {
            (Some(a), Some(b)) => self.choose(fn_, &a, &b),
            (a, b) if one_is_enough => a.or(b),
            _ => None,
        };
        let larger = matches!(fn_, MathFn::Max);
        Range { low: side(a.low, b.low, larger), high: side(a.high, b.high, !larger) }
    }

    /// One of two values. If the condition compares just these, it is the smaller one or the larger one.
    fn selected(&mut self, condition: &Operand, a: &Operand, b: &Operand) -> Option<Range> {
        if let Some((_, _, Rvalue::Bin(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), left, right))) = self.region.analysis.def(condition)
            && self.region.analysis.value_ty(left) == Some(i64_ty())
        {
            let sums = [left, right, a, b].map(|value| self.sum(value, false));
            if let [Some(left), Some(right), Some(first), Some(second)] = &sums {
                let smaller_first = matches!(op, BinOp::Lt | BinOp::Le);
                if left == first && right == second {
                    return Some(self.chosen(if smaller_first { MathFn::Min } else { MathFn::Max }, a, b));
                }
                if left == second && right == first {
                    return Some(self.chosen(if smaller_first { MathFn::Max } else { MathFn::Min }, a, b));
                }
            }
        }
        let (a, b) = (self.range(a), self.range(b));
        Some(self.hull(a, b))
    }

    /// Division and what is like it.
    fn divided(&mut self, op: BinOp, a: &Range, b: &Range) -> Option<Range> {
        let number = b.single().and_then(Bound::number);
        match op {
            // Both round toward one side, so they keep the order of the values.
            BinOp::Div | BinOp::Shr => {
                let by = number.filter(|by| if op == BinOp::Div { *by > 0 } else { (0..64).contains(by) })?;
                let fold = |value: i128| if op == BinOp::Div { value / by } else { value >> by };
                let mut side = |bound: &Option<Bound>| {
                    let bound = bound.as_ref()?;
                    if let Some(value) = bound.number() {
                        return Bound::int(fold(value));
                    }
                    let value = self.made(bound)?;
                    self.based(op, value, int(by), bound.bits(), bound.natural, 0)
                };
                Some(Range { low: side(&a.low), high: side(&a.high) })
            }
            BinOp::Rem => {
                let (low, high) = b.whole()?;
                let one = Bound::int(1)?;
                self.demand(BinOp::Le, &one, low)?;
                // It is not negative if a division is made at all, but the end is used as well where none is.
                let high = self.sub(high, &one)?;
                let natural = a.low.as_ref().is_some_and(|low| low.natural);
                let low = if natural { Bound::int(0)? } else { self.sub(&Bound::int(0)?, &high)? };
                Some(Range { low: Some(low), high: Some(high) })
            }
            BinOp::BitAnd => {
                let natural = |range: &Range| range.low.as_ref().is_some_and(|low| low.natural).then(|| range.high.clone()).flatten();
                let high = match (natural(a), natural(b)) {
                    (Some(a), Some(b)) => self.choose(MathFn::Min, &a, &b)?,
                    (a, b) => a.or(b)?,
                };
                Some(Range { low: Bound::int(0), high: Some(high) })
            }
            _ => None,
        }
    }

    /// The rest of an unsigned division by an `i64`, or the low bits of a value with an `i64` as the mask.
    fn rest_of_unsigned(&mut self, value: &Operand) -> Option<Range> {
        let analysis = self.region.analysis;
        let (_, _, Rvalue::Bin(op, a, b)) = analysis.def(value)? else { return None };
        let any = Range { low: Bound::int(0), high: None };
        match op {
            BinOp::Rem => {
                let by = self.range(analysis.unsigned_cast_source(b)?);
                self.divided(BinOp::Rem, &any, &by)
            }
            BinOp::BitAnd => {
                let mask = analysis.unsigned_cast_source(b).or_else(|| analysis.unsigned_cast_source(a))?;
                let mask = self.range(mask);
                let low = self.demand_natural(mask.low.as_ref()?)?;
                self.divided(BinOp::BitAnd, &any, &Range { low: Some(low), high: mask.high })
            }
            _ => None,
        }
    }

    /// Between which numbers a value of any integer type is. Only its own numbers and its type say that.
    fn small(&mut self, value: &Operand) -> Option<(i128, i128)> {
        let analysis = self.region.analysis;
        if let Operand::Const(Const::Int(value, _)) = value {
            return Some((*value, *value));
        }
        let of_type = limits(analysis.value_ty(value)?)?;
        let found = if self.step() { self.find_small(value, of_type) } else { None };
        Some(found.filter(|found| of_type.0 <= found.0 && found.1 <= of_type.1).unwrap_or(of_type))
    }

    fn find_small(&mut self, value: &Operand, (least, most): (i128, i128)) -> Option<(i128, i128)> {
        match self.region.analysis.def(value)?.2 {
            Rvalue::Use(a) | Rvalue::Cast { operand: a, .. } => self.small(a),
            Rvalue::Select { cond: _, a, b } => {
                let (a, b) = (self.small(a)?, self.small(b)?);
                Some((a.0.min(b.0), a.1.max(b.1)))
            }
            Rvalue::Bin(op, a, b) => {
                let (a, b) = (self.small(a)?, self.small(b)?);
                let by = (b.0 == b.1).then_some(b.0);
                match op {
                    BinOp::Add => Some((a.0 + b.0, a.1 + b.1)),
                    BinOp::Sub => Some((a.0 - b.1, a.1 - b.0)),
                    BinOp::BitAnd if a.0 >= 0 && b.0 >= 0 => Some((0, a.1.min(b.1))),
                    BinOp::BitAnd if b.0 >= 0 => Some((0, b.1)),
                    BinOp::BitAnd if a.0 >= 0 => Some((0, a.1)),
                    BinOp::BitOr | BinOp::BitXor if a.0 >= 0 && b.0 >= 0 => {
                        Some((0, (1 << (128 - (a.1 | b.1).leading_zeros())) - 1))
                    }
                    // By as many places as the type has is not by that many.
                    BinOp::Shr => by.filter(|by| *by >= 0 && *by < 128 && (most - least) >> by > 0).map(|by| (a.0 >> by, a.1 >> by)),
                    BinOp::Div => by.filter(|by| *by > 0).map(|by| (a.0 / by, a.1 / by)),
                    BinOp::Rem => by.filter(|by| *by > 0).map(|by| (if a.0 >= 0 { 0 } else { 1 - by }, a.1.clamp(0, by - 1))),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What the comparisons of the loop say of a slot.
    fn facts(&mut self, slot: Slot) -> Rc<Vec<Fact>> {
        if let Some(facts) = self.facts.get(&slot) {
            return Rc::clone(facts);
        }
        let region = self.region;
        let mut facts = Vec::new();
        for (number, compared) in region.compared.iter().enumerate() {
            let loaded = |value: &Operand| loads(region.analysis, value, slot, 0);
            if loaded(&compared.a) || loaded(&compared.b) {
                facts.extend(self.fact(number, compared, slot));
            }
        }
        let facts = Rc::new(facts);
        self.facts.insert(slot, Rc::clone(&facts));
        facts
    }

    /// The comparison with the slot alone on one side.
    fn fact(&mut self, number: usize, compared: &Compared, slot: Slot) -> Option<Fact> {
        let region = self.region;
        let (a, b) = (self.sum(&compared.a, false)?, self.sum(&compared.b, false)?);
        let products = |sum: &Sum| sum.keys().filter(|factors| !factors.is_empty()).count();
        let mut rest = plus(a.clone(), &b, -1)?;
        // What stands on both sides goes, and nothing is left which says that the sides did not wrap.
        if products(&rest) != products(&a) + products(&b) {
            return None;
        }
        let is_slot = |id: ValueId| {
            matches!(region.analysis.def(&Operand::Value(id)), Some((block, position, Rvalue::Load(loaded)))
                if *loaded == slot && block == compared.from && !region.is_written_between(slot, block, position..))
        };
        let own = rest.iter().find_map(|(factors, number)| match factors.as_slice() {
            [id] if number.abs() == 1 && is_slot(*id) => Some((factors.clone(), *number)),
            _ => None,
        })?;
        if rest.keys().any(|factors| factors.len() > 1 && factors.contains(&own.0[0])) {
            return None;
        }
        rest.remove(&own.0);
        let is_it = |sum: &Sum| alone(sum) == Some(own.0[0]);
        Some(Fact {
            number,
            from: compared.from,
            to: compared.to,
            relation: if own.1 > 0 { compared.relation } else { mirrored(compared.relation) },
            than: plus(Sum::new(), &rest, -own.1)?,
            plain: is_it(&a) || is_it(&b),
        })
    }

    /// What the slot may have at a point of the loop.
    fn slot_at(&mut self, slot: Slot, point: Point) -> Range {
        let mut range = self.slot(slot);
        for fact in self.facts(slot).iter() {
            if !fact.plain && range.whole().is_none() || !self.region.holds_at((fact.from, fact.to), slot, point) {
                continue;
            }
            let (low, high) = match fact.relation {
                // It has not passed this value, and is another one.
                BinOp::Ne => match self.approached.get(&(slot, fact.number)).cloned() {
                    Some((true, last)) => (None, Some(last)),
                    Some((false, last)) => (Some(last), None),
                    None => self.beside(slot, fact, &range),
                },
                _ => self.side(slot, fact),
            };
            range = Range { low: self.tighter(MathFn::Max, range.low, low), high: self.tighter(MathFn::Min, range.high, high) };
        }
        range
    }

    /// A slot which is not the least value that it may have is above it, and the same for the greatest one.
    fn beside(&mut self, slot: Slot, fact: &Fact, range: &Range) -> (Option<Bound>, Option<Bound>) {
        let than = self.other_side(slot, fact);
        let Some(than) = than.single() else { return (None, None) };
        let is = |end: &Option<Bound>| end.as_ref().is_some_and(|end| end.behind(than) == Some(0));
        let next = |by: i128| than.moved(by);
        (if is(&range.low) { next(1) } else { None }, if is(&range.high) { next(-1) } else { None })
    }

    fn tighter(&mut self, fn_: MathFn, a: Option<Bound>, b: Option<Bound>) -> Option<Bound> {
        match (a, b) {
            // Of the smaller one of two values nothing is known but by asking. A comparison says more than all rounds do.
            (Some(a), Some(b)) if self.asks.is_none() && a.behind(&b).is_none() => Some(b),
            // If both cannot be made into one, each says enough.
            (Some(a), Some(b)) => self.choose(fn_, &a, &b).or(Some(b)),
            (a, b) => a.or(b),
        }
    }

    /// Between which values the slot was compared with.
    fn other_side(&mut self, slot: Slot, fact: &Fact) -> Range {
        if !self.busy_facts.insert((slot, fact.number)) {
            self.circular = true;
            return Range::default();
        }
        let than = self.evaluate(&fact.than);
        self.busy_facts.remove(&(slot, fact.number));
        // A sum with the slot may have wrapped if the other value in it is not known on both sides.
        if fact.plain || than.whole().is_some() { than } else { Range::default() }
    }

    /// The least and the greatest value of the slot of a fact which is not `Ne`.
    fn side(&mut self, slot: Slot, fact: &Fact) -> (Option<Bound>, Option<Bound>) {
        let than = self.other_side(slot, fact);
        let moved = |bound: Option<Bound>, by: i128| bound?.moved(by);
        match fact.relation {
            BinOp::Lt => (None, moved(than.high, -1)),
            BinOp::Le => (None, than.high),
            BinOp::Gt => (moved(than.low, 1), None),
            BinOp::Ge => (than.low, None),
            BinOp::Eq => (than.low, than.high),
            _ => (None, None),
        }
    }

    /// What the slot may have at any time.
    fn slot(&mut self, slot: Slot) -> Range {
        if let Some(range) = self.slots.get(&slot) {
            return range.clone();
        }
        if !self.busy.insert(slot) {
            self.circular = true;
            return Range::default();
        }
        let around = std::mem::take(&mut self.circular);
        let range = self.find_slot(slot).unwrap_or_default();
        self.busy.remove(&slot);
        if !self.circular {
            self.slots.insert(slot, range.clone());
        }
        self.circular |= around;
        range
    }

    fn find_slot(&mut self, slot: Slot) -> Option<Range> {
        let region = self.region;
        if region.may_be_written_by_a_call(slot) || region.function.slots.get(slot as usize) != Some(&i64_ty()) {
            return None;
        }
        // A slot which nothing writes is a value in front of the loop.
        let writes = region.writes.get(&slot)?;
        let mut start: Option<Range> = None;
        if region.function.params.contains(&slot) || region.is_written_elsewhere(slot, |_| true) {
            if !region.has_value_before(slot) {
                return None;
            }
            let before = self.slot_before(slot, i64_ty())?;
            start = Some(self.range(&before));
        } else if !region.is_stored_before_each_load(slot) {
            return None;
        }
        let mut steps = Vec::new();
        let mut others = Vec::new();
        for (point, value) in writes {
            let value = (*value)?;
            if let Some(by) = self.step_of(slot, value, *point) {
                steps.push((*point, by));
                continue;
            }
            others.push((*point, value));
            let range = self.range(value);
            start = Some(match start {
                Some(start) => self.hull(start, range),
                None => range,
            });
        }
        let start = start?;
        if steps.is_empty() {
            return Some(start);
        }
        // Each step comes from a value which a branch has let through. So no value is beyond the last of these by more
        // than the step, and none is on the other side of the first one.
        let (low, high) = start.whole()?;
        let up = !steps.iter().any(|(_, by)| by.get(&Vec::new()).is_some_and(|number| *number < 0) && by.len() == 1);
        let mut end = if up { high.clone() } else { low.clone() };
        for (point, by) in &steps {
            let by = self.evaluate(by);
            let (least, most) = by.whole()?;
            let most = if up {
                self.demand_natural(least)?;
                most
            } else {
                most.number().filter(|number| *number <= 0)?;
                least
            };
            let last = self.last_before(slot, *point, up, &start, &others, &steps)?;
            let next = self.add(&last, most)?;
            end = self.choose(if up { MathFn::Max } else { MathFn::Min }, &end, &next)?;
        }
        Some(if up { Range { low: Some(low.clone()), high: Some(end) } } else { Range { low: Some(end), high: Some(high.clone()) } })
    }

    /// By how much a store moves the slot, if it stores what the slot has plus something.
    fn step_of(&mut self, slot: Slot, value: &Operand, (block, position): Point) -> Option<Sum> {
        let region = self.region;
        let mut by = self.sum(value, false)?;
        let own = by.iter().find_map(|(factors, number)| match (factors.as_slice(), number) {
            ([id], 1) => match region.analysis.def(&Operand::Value(*id)) {
                Some((found, at, Rvalue::Load(loaded))) if *loaded == slot && found == block && !region.is_written_between(slot, block, at..position) => {
                    Some(*id)
                }
                _ => None,
            },
            _ => None,
        })?;
        by.remove(&vec![own]);
        (!by.keys().any(|factors| factors.contains(&own))).then_some(by)
    }

    /// The last value from which a step at the point is made.
    fn last_before(
        &mut self,
        slot: Slot,
        point: Point,
        up: bool,
        start: &Range,
        others: &[(Point, &Operand)],
        steps: &[(Point, Sum)],
    ) -> Option<Bound> {
        let region = self.region;
        for fact in self.facts(slot).iter() {
            if !region.holds_at((fact.from, fact.to), slot, point) {
                continue;
            }
            if fact.relation != BinOp::Ne {
                let (low, high) = self.side(slot, fact);
                if let Some(last) = if up { high } else { low } {
                    return Some(last);
                }
                continue;
            }
            // A slot which steps by one toward a value does not pass it if it asks before each step, and does not begin
            // behind it.
            let points: Vec<_> = steps.iter().map(|(point, _)| *point).collect();
            let inner = region.loop_around(point.0)?;
            let one = if up { 1 } else { -1 };
            if !steps.iter().all(|(_, by)| by.len() == 1 && by.get(&Vec::new()) == Some(&one))
                || !points.iter().all(|point| region.holds_at((fact.from, fact.to), slot, *point))
                || !fact.than.keys().flatten().all(|value| region.is_same_in(*value, inner))
                || !region.begins_anew(slot, inner, &points)
            {
                continue;
            }
            let than = self.other_side(slot, fact);
            let Range { low: Some(low), high: Some(high) } = &than else { continue };
            let one_begin = match others {
                [((block, _), value)] if inner.header != region.header && region.cfg.dominates(*block, inner.header) => Some(*value),
                _ => None,
            };
            match one_begin {
                Some(value) if start.single().is_none() && than.single().is_none() => {
                    let begin = self.sum(value, false)?;
                    if up { self.demand_order(&begin, &fact.than, 0)? } else { self.demand_order(&fact.than, &begin, 0)? }
                }
                _ if up => self.demand(BinOp::Le, start.high.as_ref()?, low)?,
                _ => self.demand(BinOp::Le, high, start.low.as_ref()?)?,
            }
            let last = if up { high.moved(-1)? } else { low.moved(1)? };
            self.approached.insert((slot, fact.number), (up, last.clone()));
            return Some(last);
        }
        None
    }
}

/// Whether a value is made of a load of the slot.
fn loads(analysis: &Analysis<'_>, value: &Operand, slot: Slot, depth: usize) -> bool {
    depth < 8
        && match analysis.def(value) {
            Some((_, _, Rvalue::Load(loaded))) => *loaded == slot,
            Some((_, _, Rvalue::Use(a) | Rvalue::Un(_, a) | Rvalue::Cast { operand: a, .. })) => loads(analysis, a, slot, depth + 1),
            Some((_, _, Rvalue::Bin(_, a, b))) => loads(analysis, a, slot, depth + 1) || loads(analysis, b, slot, depth + 1),
            _ => false,
        }
}
