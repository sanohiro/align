//! Slots which are constant data: an array literal writes them, whole, and all else only reads them.

use crate::cursor::named_slots;
use crate::loop_facts::lent_slots;
use crate::{ConstElem, Function, Rvalue, Slot, Stmt};
use align_sema::Ty;
use std::collections::BTreeMap;

/// The elements of each of these slots, and their type. Code generation gives such a slot the address of the constant,
/// so it has no place in the frame, and nothing is copied where the literal stands.
///
/// LLVM does the same for a slot with one copy. A loop which is there twice has two, and then it copies in each round.
pub fn constant_slots(function: &Function) -> BTreeMap<Slot, (&[ConstElem], Ty)> {
    let statements = || function.blocks.iter().flat_map(|block| &block.stmts);
    let mut constant = BTreeMap::new();
    for statement in statements() {
        if let Stmt::StoreConstArray { slot, elems, elem } = statement {
            constant.entry(*slot).or_insert((elems.as_slice(), *elem));
        }
    }
    if constant.is_empty() {
        return constant;
    }
    for slot in function.params.iter().copied().chain(lent_slots(function)) {
        constant.remove(&slot);
    }
    constant.retain(|slot, _| function.slot_align.get(*slot as usize).copied().flatten().is_none());
    for statement in statements() {
        match statement {
            Stmt::StoreConstArray { slot, elems, elem } => {
                if constant.get(slot).is_some_and(|known| *known != (elems.as_slice(), *elem)) {
                    constant.remove(slot);
                }
            }
            // Not `MakeSlice`: `mut s: slice<T> := xs` and `out` write through the view of a name which does not change.
            Stmt::Let(_, Rvalue::Load(_) | Rvalue::Index(..)) => {}
            other => match named_slots(other) {
                Some(slots) => constant.retain(|slot, _| !slots.contains(slot)),
                // It may name any slot.
                None => return BTreeMap::new(),
            },
        }
    }
    constant
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Const, Operand};

    fn array(numbers: &[i128]) -> Stmt {
        let elem = crate::loop_facts::i64_ty();
        Stmt::StoreConstArray { slot: 0, elems: numbers.iter().map(|number| ConstElem::Int(*number)).collect(), elem }
    }

    #[test]
    fn only_slots_which_are_read_are_constant() {
        let mut function = crate::loop_facts::tests::unchecked_source("fn run(at: i64) -> i64 { xs := [1, 2]; return xs[at] + xs[0] }");
        let slot = function.blocks.iter().flat_map(|block| &block.stmts).find_map(|statement| match statement {
            Stmt::StoreConstArray { slot, .. } => Some(*slot),
            _ => None,
        });
        let slot = slot.expect("the literal is constant");
        let found = |function: &Function| constant_slots(function).keys().copied().collect::<Vec<_>>();
        assert_eq!(found(&function), [slot]);
        let zero = Operand::Const(Const::Int(0, crate::loop_facts::i64_ty()));
        let ty = function.slots[slot as usize];
        let value = function.value_tys.len() as u32;
        function.value_tys.push(crate::loop_facts::i64_ty());
        let mut with = |mut statement: Stmt| {
            if let Stmt::StoreConstArray { slot: place, .. } = &mut statement {
                *place = slot;
            }
            let entry = function.entry as usize;
            function.blocks[entry].stmts.push(statement);
            let found = found(&function);
            function.blocks[entry].stmts.pop();
            found
        };
        // The same elements once more, and a read, change nothing.
        assert_eq!(with(array(&[1, 2])), [slot]);
        assert_eq!(with(Stmt::Let(value, Rvalue::Index(slot, zero.clone()))), [slot]);
        for other in [
            array(&[1, 3]),
            array(&[1]),
            Stmt::StoreIndex(slot, zero.clone(), zero.clone()),
            Stmt::Let(value, Rvalue::MakeSlice(slot, 2)),
        ] {
            assert_eq!(with(other.clone()), [], "{other:?}");
        }
        // A statement which `named_slots` does not know may name any slot.
        let unknown = Stmt::Let(value, Rvalue::MakeError { enum_id: 0, tag: zero.clone(), code: zero.clone() });
        assert!(named_slots(&unknown).is_none());
        assert_eq!(with(unknown), []);
        let place = crate::BorrowedPlace { slot, path: Vec::new(), ty, cleanup: None };
        let lent = Operand::BorrowedPlace(Box::new(place));
        assert_eq!(with(Stmt::Let(value, Rvalue::Use(lent))), []);
        let aligned = std::mem::replace(&mut function.slot_align[slot as usize], Some(64));
        assert_eq!(found(&function), []);
        function.slot_align[slot as usize] = aligned;
        function.params.push(slot);
        assert_eq!(found(&function), []);
    }

    #[test]
    fn floats_are_the_same_only_with_the_same_bits() {
        let float = |value| ConstElem::Float(crate::FloatValue(value));
        assert!(float(0.0) != float(-0.0) && float(f64::NAN) == float(f64::NAN));
    }
}
