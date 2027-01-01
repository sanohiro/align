//! Plan 461. The part of the walk over the units which any thread can do: from the parsed unit and
//! the interfaces of its imports to its MIR and summary, with no effect outside the result.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use align_diag::Diagnostics;
use align_hash::HashMap;
use align_interface::{Hash128, InterfaceSummary};
use align_mir::Program as MirProgram;
use align_sema::StaticDescriptor;
use align_span::{SourceMap, Span};

use crate::LoadedUnit;
use crate::frontend_diagnostics::Interface;
use crate::interface_use::Used;

/// How many threads of one build may work at once. Checking a unit goes before writing an object,
/// because other units wait for it.
pub(super) struct Slots {
    pub jobs: usize,
    state: Mutex<SlotState>,
    freed: Condvar,
    #[cfg(test)]
    pub panics_in: Option<&'static str>,
    #[cfg(test)]
    pub no_threads: bool,
    #[cfg(test)]
    at_work: Mutex<(usize, usize)>,
}

struct SlotState {
    free: usize,
    checks_waiting: usize,
}

/// A thread at work. The slot is free again when this is dropped, also by a panic.
pub(super) struct Slot<'a>(&'a Slots);

impl Slots {
    pub fn new(jobs: usize) -> Slots {
        let jobs = jobs.max(1);
        Slots {
            jobs,
            state: Mutex::new(SlotState { free: jobs, checks_waiting: 0 }),
            freed: Condvar::new(),
            #[cfg(test)]
            panics_in: None,
            #[cfg(test)]
            no_threads: false,
            #[cfg(test)]
            at_work: Mutex::new((0, 0)),
        }
    }

    fn for_check(&self) -> Slot<'_> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.checks_waiting += 1;
        state = self.freed.wait_while(state, |state| state.free == 0).unwrap_or_else(PoisonError::into_inner);
        state.checks_waiting -= 1;
        state.free -= 1;
        if state.checks_waiting == 0 && state.free > 0 {
            // An object which woke before this, when that slot was freed, went back to sleep.
            self.freed.notify_all();
        }
        Slot(self)
    }

    pub fn for_object(&self) -> Slot<'_> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self
            .freed
            .wait_while(state, |state| state.free == 0 || state.checks_waiting > 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.free -= 1;
        Slot(self)
    }
}

/// Counts the threads at work, whether or not they have a slot.
#[cfg(test)]
pub(super) struct AtWork<'a>(&'a Slots);

#[cfg(test)]
impl Slots {
    pub fn at_work(&self) -> AtWork<'_> {
        let mut at_work = self.at_work.lock().unwrap();
        at_work.0 += 1;
        at_work.1 = at_work.1.max(at_work.0);
        AtWork(self)
    }
}

#[cfg(test)]
impl Drop for AtWork<'_> {
    fn drop(&mut self) {
        self.0.at_work.lock().unwrap_or_else(PoisonError::into_inner).0 -= 1;
    }
}

#[cfg(test)]
std::thread_local! {
    /// The most threads at work in the last build of this thread.
    pub(super) static MOST_AT_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
impl Drop for Slots {
    fn drop(&mut self) {
        MOST_AT_WORK.set(self.at_work.lock().unwrap_or_else(PoisonError::into_inner).1);
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner).free += 1;
        // All of them: one that waits for an object may not go before a check.
        self.0.freed.notify_all();
    }
}

/// All that the check of a unit reads beside the unit.
#[derive(Default)]
pub(super) struct UnitInput {
    /// What it reads of its imports, also of the indirect ones, in the order of the closure.
    pub interfaces: Vec<(String, align_ast::File)>,
    pub effects: HashMap<String, align_sema::FnEffect>,
    pub return_provenance: align_sema::ExternalReturnProvenance,
    pub resources: align_sema::ExternalResourceFacts,
    pub resource_hooks: align_sema::ExternalResourceHookFacts,
}

impl UnitInput {
    /// Add all but the file of an interface.
    pub fn add(&mut self, ordinal: usize, used: &Used, summary: &InterfaceSummary) -> Result<Interface, String> {
        let part = used.part(summary);
        let source = used.source(&part)?;
        self.effects.extend(align_interface::summary_effects(&part, false));
        self.return_provenance.extend(align_interface::summary_return_provenance(&part, false));
        self.resources.extend(align_interface::summary_resource_facts(&part));
        self.resource_hooks.extend(align_interface::summary_resource_hook_facts(&part, false));
        Ok(Interface::new(ordinal, &used.module, source))
    }
}

/// The source positions for a located lowering, and whether the catalog is malformed.
pub(super) type Located<'a> = (&'a SourceMap, align_mir::LocatedPlanSourceCatalog, bool);

pub(super) struct CheckedUnit {
    pub diags: Diagnostics,
    pub static_descriptors: Vec<StaticDescriptor>,
    pub test_overlay: Option<align_sema::TestOverlay>,
    /// `None` if `diags` has errors. An error of its own is one of the stages behind the check.
    pub lowered: Option<Result<LoweredUnit, (String, Span)>>,
}

pub(super) struct LoweredUnit {
    pub mir: MirProgram,
    /// Its `interface_hash` is final. Its `impl_hash` is `mir_hash` unless the unit has descriptors.
    pub summary: InterfaceSummary,
    /// The hash of `mir`, before the data of descriptors is installed.
    pub mir_hash: Hash128,
}

impl CheckedUnit {
    /// Whether all that an importer reads is known: the summary, or that there will be none. The
    /// commit of a unit with descriptors can still fail, and an importer then sees no summary.
    pub fn settled(&self) -> bool {
        self.static_descriptors.is_empty() || !matches!(self.lowered, Some(Ok(_)))
    }
}

pub(super) fn check_unit(unit: &LoadedUnit, input: &UnitInput, located: Option<Located<'_>>) -> CheckedUnit {
    let mut modules: Vec<align_sema::Module> = input
        .interfaces
        .iter()
        .map(|(path, file)| align_sema::Module { path: path.clone(), file, is_entry: false, interface_only: true })
        .collect();
    modules.push(align_sema::Module {
        path: unit.path.clone(),
        file: &unit.ast,
        is_entry: unit.is_entry,
        interface_only: false,
    });
    let mut diags = Diagnostics::new();
    let align_sema::CheckedProgram { program, static_descriptors, test_overlay } =
        align_sema::check_program_with_all_interface_facts_and_static_descriptors(
            &modules,
            &input.effects,
            &input.return_provenance,
            &input.resources,
            &input.resource_hooks,
            &mut diags,
        );
    let lowered = if diags.has_errors() {
        None
    } else {
        lower_unit(unit, &program, &input.effects, &static_descriptors, located).transpose()
    };
    CheckedUnit { diags, static_descriptors, test_overlay, lowered }
}

pub(super) type CheckResult = (usize, std::thread::Result<CheckedUnit>);

/// Check a unit on a thread of its own, or here if there is none to be had. A panic is sent like a
/// result, and the receiver goes on with it.
pub(super) fn spawn_check<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    slots: &'scope Slots,
    results: &Sender<CheckResult>,
    index: usize,
    unit: &'scope LoadedUnit,
    input: UnitInput,
) {
    // As much stack as the main thread has, which did this before.
    const STACK: usize = 8 << 20;
    let input = Arc::new(input);
    let (sender, shared) = (results.clone(), Arc::clone(&input));
    let check = move || {
        let _slot = slots.for_check();
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(test)]
            let _work = slots.at_work();
            #[cfg(test)]
            if slots.panics_in == Some(unit.path.as_str()) {
                panic!("a check of `{}` for a test", unit.path);
            }
            check_unit(unit, &shared, None)
        }));
        // The receiver is gone only when the walk ends by another panic.
        let _ = sender.send((index, checked));
    };
    #[cfg(test)]
    let check = (!slots.no_threads).then_some(check);
    #[cfg(not(test))]
    let check = Some(check);
    let thread = std::thread::Builder::new().name(format!("align-check-{index}")).stack_size(STACK);
    if check.and_then(|check| thread.spawn_scoped(scope, check).ok()).is_none() {
        let _ = results.send((index, Ok(check_unit(unit, &input, None))));
    }
}

/// Everything behind a check without errors.
fn lower_unit(
    unit: &LoadedUnit,
    program: &align_sema::Program,
    effects: &HashMap<String, align_sema::FnEffect>,
    static_descriptors: &[StaticDescriptor],
    located: Option<Located<'_>>,
) -> Result<Option<LoweredUnit>, (String, Span)> {
    let nowhere = Span::new(0, 0, 0);
    // Per-unit MIR (S2): the unit's own fns + in-consumer monomorphs, with the
    // separate-compilation visibility bits set (`pub` fns external, public declarations from
    // interface-only dependencies carried as external declares). The per-unit `impl_hash`
    // below fingerprints this exact codegen input, including its type tables, declarations,
    // linkage, and alignment. The legacy
    // whole-program summary producer still partitions function MIR for its multi-unit
    // inspection surface; only per-unit summaries feed the object cache.
    // MIR lowering fails closed on validator-rejected HIR; for a CHECKED unit that still
    // has functions this is a compiler defect, and shipping it silently produced an empty
    // object (`_main` undefined at link) with exit 0. Surface the shared rejection as a
    // loud internal error at the one walk every CLI verb shares.
    let mir = match located {
        Some((source_map, catalog, malformed)) => {
            crate::try_lower_to_mir_per_unit_located_with_plan_catalog(program, source_map, &catalog).map(|mut mir| {
                if malformed {
                    mir.mark_current_plan_malformed();
                }
                mir
            })
        }
        None => crate::try_lower_to_mir_per_unit(program),
    }
    .map_err(|rejected| (crate::vanished_lowering_message(&unit.path, rejected), nowhere))?;
    let target = crate::current_owned_json_target().map_err(|reason| (reason, nowhere))?;
    let certifications = align_mir::producer::validate_mir_producers(&mir)
        .map_err(|reason| (format!("cannot certify MIR producers: {reason}"), nowhere))?;
    // Re-derive THIS unit's own summary from its per-unit check. Only the unit's real module is
    // passed, so exactly one summary is built. Its `interface_hash` folds cross-unit effect bits.
    let module = [align_sema::Module {
        path: unit.path.clone(),
        file: &unit.ast,
        is_entry: unit.is_entry,
        interface_only: false,
    }];
    let sources = HashMap::from_iter([(unit.path.clone(), unit.src.clone())]);
    let mut built = align_interface::build_summaries_with_effects(
        &module, program, &mir, &sources, effects, &certifications, &target,
    )
    .map_err(|reason| (format!("cannot form owned JSON interface descriptor: {reason}"), nowhere))?;
    let Some(mut summary) = built.pop() else { return Ok(None) };
    // Static-input resolution is keyed by the producer before its descriptor bodies are replaced.
    let mir_hash = align_interface::codegen_impl_hash(&mir);
    summary.impl_hash = mir_hash;
    summary.interface_hash = crate::static_interface_hash(summary.interface_hash, &unit.path, static_descriptors)
        .map_err(|reason| {
            let span = static_descriptors.first().map_or(nowhere, |descriptor| descriptor.constructor_span);
            (format!("cannot form static descriptor interface identity: {reason}"), span)
        })?;
    Ok(Some(LoweredUnit { mir, summary, mir_hash }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_goes_before_an_object() {
        for _ in 0..20 {
            let slots = Slots::new(1);
            let order = Mutex::new(Vec::new());
            std::thread::scope(|scope| {
                let first = slots.for_object();
                scope.spawn(|| {
                    let _slot = slots.for_object();
                    order.lock().unwrap().push("object");
                });
                scope.spawn(|| {
                    let _slot = slots.for_check();
                    order.lock().unwrap().push("check");
                });
                while slots.state.lock().unwrap().checks_waiting == 0 {
                    std::thread::yield_now();
                }
                drop(first);
            });
            assert_eq!(*order.lock().unwrap(), ["check", "object"]);
            assert_eq!(slots.state.lock().unwrap().free, 1);
        }
    }

    #[test]
    fn an_object_takes_the_slot_beside_a_check() {
        for _ in 0..50 {
            let slots = Slots::new(2);
            let (started, object) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                let both = (slots.for_object(), slots.for_object());
                let slots = &slots;
                scope.spawn(move || {
                    let _slot = slots.for_object();
                    started.send(()).unwrap();
                });
                let check = scope.spawn(move || {
                    let _slot = slots.for_check();
                    object.recv_timeout(std::time::Duration::from_secs(5))
                });
                while slots.state.lock().unwrap().checks_waiting == 0 {
                    std::thread::yield_now();
                }
                drop(both);
                assert!(check.join().unwrap().is_ok(), "the object waits for the end of the check");
            });
        }
    }
}
