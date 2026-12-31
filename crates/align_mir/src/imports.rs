//! What a unit takes from other units, as far as it uses it (plan 466).

use align_hash::{HashMap, HashSet};

use crate::{DirectCall, Function, Program, ProgramCall, Rvalue, StaticData, StaticDataTarget, Stmt};

impl Program {
    /// Drop the imported declarations and the imported bodies for the inliner which no function of
    /// this unit reaches. The interface of a dependency brings everything it offers. Left in, one
    /// function more there would give each unit above another MIR, and so another identity, for the
    /// same object.
    ///
    /// A name which this misses has no declaration, and code generation refuses the program.
    pub(crate) fn retain_used_imports(&mut self) {
        let bodies = self.fns.iter().filter(|function| function.available_externally);
        let bodies: HashMap<&str, &Function> = bodies.map(|function| (function.name.as_str(), function)).collect();
        if bodies.is_empty() && self.imported_fns.is_empty() {
            return;
        }
        let mut used: HashSet<String> = HashSet::default();
        let mut pending: Vec<&Function> = self.fns.iter().filter(|function| !function.available_externally).collect();
        let mut names = self.resources.iter().map(|resource| resource.drop_hook.as_str()).collect::<Vec<_>>();
        loop {
            for name in names.drain(..) {
                if !used.contains(name) {
                    used.insert(name.to_owned());
                    pending.extend(bodies.get(name));
                }
            }
            let Some(function) = pending.pop() else { break };
            named_functions(function, &mut names);
        }
        self.fns.retain(|function| !function.available_externally || used.contains(function.name.as_str()));
        self.imported_fns.retain(|import| used.contains(import.name.as_str()));
        let kept: HashSet<&ProgramCall> = self.fns.iter().map(|function| &function.name).collect();
        self.drop_state_effects.retain(|name, _| kept.contains(name));
        self.authenticated_user_functions.retain(|name| kept.contains(name));
    }
}

fn named_functions<'a>(function: &'a Function, names: &mut Vec<&'a str>) {
    for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
        let Stmt::Let(_, value) = statement else { continue };
        match value {
            Rvalue::Call(DirectCall::Program(target), _)
            | Rvalue::FnAddr { target, .. }
            | Rvalue::Closure { lifted: target, .. }
            | Rvalue::SpawnTask { lifted: target, .. } => names.push(target.as_str()),
            Rvalue::CallWithCleanup(call) => names.push(call.target.as_str()),
            Rvalue::SqliteCallbackDescriptor(descriptor) => names.push(descriptor.target.as_str()),
            Rvalue::StaticData(data) => static_targets(data, names),
            Rvalue::ParMapParallel { func, stages, .. } | Rvalue::ParMapReduce { func, stages, .. } => {
                names.push(func.as_str());
                names.extend(stages.iter().filter_map(|stage| stage.func.as_ref().map(ProgramCall::as_str)));
            }
            _ => {}
        }
    }
}

fn static_targets<'a>(data: &'a StaticData, names: &mut Vec<&'a str>) {
    for relocation in &data.relocations {
        match &relocation.target {
            StaticDataTarget::Function(target) => names.push(target.as_str()),
            StaticDataTarget::Record(record) => static_targets(record, names),
            StaticDataTarget::Bytes { .. } => {}
        }
    }
}
