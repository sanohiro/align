//! Expose target-selected aggregate parameters and results before LLVM
//! optimization. The shim rewrites the complete verified module at once,
//! after LLVM handles used by ordinary lowering have finished their work. No
//! semantic MIR ABI is changed.

use std::ffi::{CStr, c_char, c_int};

use inkwell::attributes::AttributeLoc;
use inkwell::builder::{Builder, BuilderError};
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::targets::TargetMachine;
use inkwell::types::FunctionType;
use inkwell::values::{
    AsValueRef, BasicMetadataValueEnum, CallSiteValue, FunctionValue, PointerValue,
};
use llvm_sys::prelude::{LLVMModuleRef, LLVMValueRef};
use llvm_sys::target_machine::LLVMTargetMachineRef;

use crate::CodegenError;

unsafe extern "C" {
    fn align_normalize_return_transport(
        module: LLVMModuleRef,
        target: LLVMTargetMachineRef,
        owned_functions: *const LLVMValueRef,
        count: usize,
        error: *mut *mut c_char,
    ) -> c_int;
}

/// Only checked program-function and closure/task calls use this helper.
/// Raw descriptor, runtime and foreign ABI calls do not acquire this marker.
pub(super) fn build_indirect_call<'ctx>(
    ctx: &'ctx Context,
    builder: &Builder<'ctx>,
    signature: FunctionType<'ctx>,
    callee: PointerValue<'ctx>,
    args: &[BasicMetadataValueEnum<'ctx>],
    name: &str,
    dynamic_cleanup: bool,
) -> Result<CallSiteValue<'ctx>, BuilderError> {
    let call = builder.build_indirect_call(signature, callee, args, name)?;
    call.add_attribute(
        AttributeLoc::Function,
        ctx.create_string_attribute("align.program.return", ""),
    );
    if dynamic_cleanup {
        call.add_attribute(
            AttributeLoc::Function,
            ctx.create_string_attribute("align.program.cleanup", ""),
        );
    }
    Ok(call)
}

/// Checked native descriptor calls share the mechanical ABI normalization, but
/// receive no source-owned capture or shortened-storage-lifetime contract.
pub(super) fn build_native_indirect_call<'ctx>(
    ctx: &'ctx Context,
    builder: &Builder<'ctx>,
    signature: FunctionType<'ctx>,
    callee: PointerValue<'ctx>,
    args: &[BasicMetadataValueEnum<'ctx>],
    name: &str,
) -> Result<CallSiteValue<'ctx>, BuilderError> {
    let call = builder.build_indirect_call(signature, callee, args, name)?;
    call.add_attribute(
        AttributeLoc::Function,
        ctx.create_string_attribute("align.native.return", ""),
    );
    Ok(call)
}

/// All supplied handles are live members of the same verified module. Call only after
/// ordinary lowering has stopped using its FunctionValue/argument handles. A module
/// which is refused may be rewritten in part. Its caller drops it.
pub(super) fn normalize(
    module: &Module<'_>,
    target: &TargetMachine,
    owned_functions: &[FunctionValue<'_>],
) -> Result<(), CodegenError> {
    let owned: Vec<_> = owned_functions
        .iter()
        .map(AsValueRef::as_value_ref)
        .collect();
    let mut error = std::ptr::null_mut();
    // SAFETY: LLVM owns these call-scoped handles in its one matched library.
    // The shim keeps no handle, leaves a refused module to its owner, and allocates
    // only an optional LLVM error message for us to free below.
    let status = unsafe {
        align_normalize_return_transport(
            module.as_mut_ptr(),
            target.as_mut_ptr(),
            owned.as_ptr(),
            owned.len(),
            &mut error,
        )
    };
    let message = if error.is_null() {
        None
    } else {
        // SAFETY: the shim returned an LLVMCreateMessage allocation, terminated
        // by NUL. Copy it before releasing it with the matching LLVM allocator.
        let message = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        unsafe { llvm_sys::core::LLVMDisposeMessage(error) };
        Some(message)
    };
    if status == 0 {
        Ok(())
    } else {
        let message = message
            .as_deref()
            .unwrap_or("return transport refused without a diagnostic");
        Err(CodegenError::Lowering(format!(
            "return transport: {message}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::memory_buffer::MemoryBuffer;
    use inkwell::values::InstructionOpcode;

    fn parse<'ctx>(ctx: &'ctx Context, source: &str) -> Result<Module<'ctx>, String> {
        ctx.create_module_from_ir(MemoryBuffer::create_from_memory_range_copy(source.as_bytes(), "return-owner"))
            .map_err(|error| error.to_string())
    }

    fn target() -> Result<TargetMachine, String> {
        crate::create_target_machine(
            &crate::BuildTarget::Baseline,
            inkwell::OptimizationLevel::Default,
        )
        .map_err(|error| error.to_string())
    }

    #[test]
    fn materialized_results_forward_without_changing_call_count() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
declare %Big @make(i64)
declare i64 @consume(ptr)
define i64 @probe(i64 %n) {
entry:
  %first = alloca %Big, align 8
  %second = alloca %Big, align 8
  %a = call %Big @make(i64 %n)
  store %Big %a, ptr %first, align 8
  %b = call %Big @make(i64 %n)
  store %Big %b, ptr %second, align 8
  %x = call i64 @consume(ptr %first)
  %y = call i64 @consume(ptr %second)
  %sum = add i64 %x, %y
  ret i64 %sum
}
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned = [module.get_function("make").ok_or("make")?];
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(
            raw.contains("llvm.memcpy"),
            "the full transfer must remain visible: {raw}"
        );
        assert_eq!(raw.matches("call void @make").count(), 2);
        crate::run_opt_pipeline(&module, &tm, "default<O2>").map_err(|error| error.to_string())?;
        let optimized = module.print_to_string().to_string();
        assert_eq!(optimized.matches("alloca %Big").count(), 2, "{optimized}");
        assert_eq!(
            optimized.matches("call void @make").count(),
            2,
            "{optimized}"
        );
        assert!(!optimized.contains("call.result.storage"), "{optimized}");
        assert!(!optimized.contains("llvm.memcpy"), "{optimized}");
        Ok(())
    }

    #[test]
    fn indirect_cleanup_result_splits_value_and_canonical_byte() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
define { %Big, i1 } @make(i1 %live) #0 {
entry:
  %p0 = insertvalue { %Big, i1 } poison, %Big zeroinitializer, 0
  %p1 = insertvalue { %Big, i1 } %p0, i1 %live, 1
  ret { %Big, i1 } %p1
}
define i64 @probe(i1 %live) {
entry:
  %dst = alloca %Big, align 8
  %pair = call { %Big, i1 } @make(i1 %live)
  %value = extractvalue { %Big, i1 } %pair, 0
  store %Big %value, ptr %dst, align 8
  %bit = extractvalue { %Big, i1 } %pair, 1
  %last.ptr = getelementptr inbounds %Big, ptr %dst, i32 0, i32 0, i64 26
  %last = load i64, ptr %last.ptr, align 8
  %owned = zext i1 %bit to i64
  %sum = add i64 %last, %owned
  ret i64 %sum
}
attributes #0 = { "align.program.cleanup" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(
            raw.contains("define void @make(ptr sret(%Big)")
                && raw.contains("align 1 captures(none) %cleanup.destination"),
            "{raw}"
        );
        assert!(raw.contains("%return.cleanup.byte = zext i1 %live to i8"), "{raw}");
        assert!(raw.contains("store i8"), "{raw}");
        assert!(
            raw.contains("call void @make(ptr sret(%Big) align 8 captures(none) %dst"),
            "{raw}"
        );
        assert!(!raw.contains("call.value.storage"), "{raw}");
        assert!(!raw.contains("align.program.cleanup"), "{raw}");
        crate::run_opt_pipeline(&module, &tm, "default<O2>").map_err(|error| error.to_string())?;
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn complete_fresh_cleanup_return_constructs_in_sret_and_incomplete_falls_back()
    -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64], i64 }
define { %Big, i1 } @complete(i64 %value) #0 {
entry:
  %slot = alloca %Big, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  %f0 = getelementptr inbounds %Big, ptr %slot, i32 0, i32 0
  store [27 x i64] zeroinitializer, ptr %f0, align 8
  %f1 = getelementptr inbounds %Big, ptr %slot, i32 0, i32 1
  store i64 %value, ptr %f1, align 8
  %loaded = load %Big, ptr %slot, align 8
  %p0 = insertvalue { %Big, i1 } poison, %Big %loaded, 0
  %p1 = insertvalue { %Big, i1 } %p0, i1 true, 1
  ret { %Big, i1 } %p1
}
define { %Big, i1 } @incomplete(i64 %value) #0 {
entry:
  %slot = alloca %Big, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  %f0 = getelementptr inbounds %Big, ptr %slot, i32 0, i32 0
  store [27 x i64] zeroinitializer, ptr %f0, align 8
  %loaded = load %Big, ptr %slot, align 8
  %p0 = insertvalue { %Big, i1 } poison, %Big %loaded, 0
  %p1 = insertvalue { %Big, i1 } %p0, i1 true, 1
  ret { %Big, i1 } %p1
}
attributes #0 = { "align.program.cleanup" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        let complete = raw
            .split("define void @complete(")
            .nth(1)
            .and_then(|body| body.split("\n}").next())
            .ok_or_else(|| raw.clone())?;
        assert!(complete.contains("ptr sret(%Big)"), "{raw}");
        assert!(!complete.contains("alloca %Big"), "{complete}");
        assert!(!complete.contains("load %Big"), "{complete}");
        assert!(!complete.contains("store %Big"), "{complete}");
        assert!(complete.contains("ptr %result.destination"), "{complete}");
        let incomplete = raw
            .split("define void @incomplete(")
            .nth(1)
            .and_then(|body| body.split("\n}").next())
            .ok_or_else(|| raw.clone())?;
        assert!(incomplete.contains("alloca %Big"), "{incomplete}");
        assert!(
            incomplete.contains("llvm.memcpy.p0.p0.i64(ptr align 8 %result.destination, ptr align 8 %slot, i64 224"),
            "{incomplete}"
        );
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn cleanup_transport_keeps_direct_pairs_and_splits_direct_values() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Mid = type { [8 x i64] }
define { i64, i1 } @small(i64 %value, i1 %live) #0 {
entry:
  %p0 = insertvalue { i64, i1 } poison, i64 %value, 0
  %p1 = insertvalue { i64, i1 } %p0, i1 %live, 1
  ret { i64, i1 } %p1
}
define { %Mid, i1 } @middle(%Mid %value, i1 %live) #0 {
entry:
  %p0 = insertvalue { %Mid, i1 } poison, %Mid %value, 0
  %p1 = insertvalue { %Mid, i1 } %p0, i1 %live, 1
  ret { %Mid, i1 } %p1
}
attributes #0 = { "align.program.cleanup" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("define { i64, i1 } @small("), "{raw}");
        assert!(
            raw.contains("define %Mid @middle(ptr align 1 captures(none) %cleanup.destination")
                || raw.contains("define void @middle(ptr sret(%Mid)"),
            "{raw}"
        );
        if tm
            .get_triple()
            .as_str()
            .to_string_lossy()
            .starts_with("aarch64")
            || tm
                .get_triple()
                .as_str()
                .to_string_lossy()
                .starts_with("arm64")
        {
            assert!(
                raw.contains("define %Mid @middle(ptr align 1 captures(none) %cleanup.destination"),
                "AArch64 must cover DirectValueCleanupOut: {raw}"
            );
        }
        assert!(!raw.contains("align.program.cleanup"), "{raw}");
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn parameter_replacements_follow_module_order() -> Result<(), String> {
        let ctx = Context::create();
        let mut source = String::from("%Big = type { [27 x i64] }\n");
        for index in 0..8 {
            source.push_str(&format!(
                "define i64 @f{index}(%Big %value) #0 {{\nentry:\n  ret i64 {index}\n}}\n"
            ));
        }
        source.push_str("attributes #0 = { \"align.program.parameters\" }\n");
        let module = parse(&ctx, &source)?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let mut owned = module.get_functions().collect::<Vec<_>>();
        owned.reverse();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        let positions = (0..8)
            .map(|index| raw.find(&format!("define i64 @f{index}(")).ok_or("missing function"))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{raw}");
        Ok(())
    }

    /// The target's answers are shared between modules, but each module names its own types.
    #[test]
    fn equal_type_names_in_two_modules_keep_their_own_transport() -> Result<(), String> {
        let tm = target()?;
        for (fields, indirect) in [("i64", false), ("[27 x i64]", true), ("i64", false), ("[27 x i64]", true)] {
            let ctx = Context::create();
            let source = format!(
                "%T = type {{ {fields} }}\n\
                 define %T @same(%T %value) #0 {{\nentry:\n  ret %T %value\n}}\n\
                 attributes #0 = {{ \"align.program.parameters\" }}\n"
            );
            let module = parse(&ctx, &source)?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            let owned = module.get_functions().collect::<Vec<_>>();
            normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
            let raw = module.print_to_string().to_string();
            assert_eq!(raw.contains("byval(%T)"), indirect, "{raw}");
            assert_eq!(raw.contains("sret(%T)"), indirect, "{raw}");
        }
        Ok(())
    }

    #[test]
    fn target_stack_aggregate_parameter_becomes_byval() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
%Small = type { i64, i64 }
define i64 @consume(%Big %value) #0 {
entry:
  %slot = alloca %Big, align 8
  store %Big %value, ptr %slot, align 8
  %field = getelementptr inbounds %Big, ptr %slot, i32 0, i32 0, i64 26
  %last = load i64, ptr %field, align 8
  ret i64 %last
}
define i64 @probe(i64 %n) #0 {
entry:
  %slot = alloca %Big, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  %field = getelementptr inbounds %Big, ptr %slot, i32 0, i32 0, i64 26
  store i64 %n, ptr %field, align 8
  %value = load %Big, ptr %slot, align 8
  %result = call i64 @consume(%Big %value)
  ret i64 %result
}
define i64 @probe_snapshot(i64 %n) #0 {
entry:
  %slot = alloca %Big, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  %snapshot = load %Big, ptr %slot, align 8
  %replacement = insertvalue %Big zeroinitializer, i64 %n, 0, 26
  store %Big %replacement, ptr %slot, align 8
  %result = call i64 @consume(%Big %snapshot)
  ret i64 %result
}
define i64 @small_direct(%Small %value) #0 {
entry:
  %slot = alloca %Small, align 8
  store %Small %value, ptr %slot, align 8
  %field = getelementptr inbounds %Small, ptr %slot, i32 0, i32 1
  %last = load i64, ptr %field, align 8
  ret i64 %last
}
define i64 @small_after_pressure(i64 %a0, i64 %a1, i64 %a2, i64 %a3, i64 %a4, i64 %a5, i64 %a6, i64 %a7, %Small %value) #0 {
entry:
  %slot = alloca %Small, align 8
  store %Small %value, ptr %slot, align 8
  %field = getelementptr inbounds %Small, ptr %slot, i32 0, i32 1
  %last = load i64, ptr %field, align 8
  ret i64 %last
}
define %Big @small_after_sret(i64 %a0, i64 %a1, i64 %a2, i64 %a3, i64 %a4, %Small %value) #0 {
entry:
  %slot = alloca %Small, align 8
  store %Small %value, ptr %slot, align 8
  ret %Big zeroinitializer
}
define i64 @native_shape(%Big %value) {
entry:
  %slot = alloca %Big, align 8
  store %Big %value, ptr %slot, align 8
  %field = getelementptr inbounds %Big, ptr %slot, i32 0, i32 0, i64 26
  %last = load i64, ptr %field, align 8
  ret i64 %last
}
attributes #0 = { "align.program.parameters" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("define i64 @consume(ptr byval(%Big)"), "{raw}");
        let body = raw
            .split("define i64 @consume(")
            .nth(1)
            .and_then(|text| text.split("\n}").next())
            .ok_or("consume body")?;
        assert!(!body.contains("alloca %Big"), "{body}");
        assert!(!body.contains("store %Big"), "{body}");
        assert!(raw.contains("call i64 @consume(ptr byval(%Big)"), "{raw}");
        let probe = raw
            .split("define i64 @probe(")
            .nth(1)
            .and_then(|text| text.split("\n}").next())
            .ok_or("probe body")?;
        assert!(!probe.contains("call.byval.storage"), "{probe}");
        let snapshot = raw
            .split("define i64 @probe_snapshot(")
            .nth(1)
            .and_then(|text| text.split("\n}").next())
            .ok_or("probe_snapshot body")?;
        assert!(
            snapshot.contains("call.byval.storage"),
            "a pre-call write must preserve the earlier SSA snapshot: {snapshot}"
        );
        assert!(raw.contains("define i64 @small_direct(%Small"), "{raw}");
        assert!(
            raw.contains("define i64 @native_shape(%Big"),
            "an unmarked native-shaped boundary must retain its ABI: {raw}"
        );
        assert!(
            raw.contains("i64 %a7, ptr byval(%Small)"),
            "preceding arguments must participate in target register pressure: {raw}"
        );
        let triple = tm.get_triple().as_str().to_string_lossy().into_owned();
        if triple.starts_with("x86_64") {
            assert!(
                raw.contains("i64 %a4, ptr byval(%Small)"),
                "the target's sret register must participate in parameter pressure: {raw}"
            );
        }
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn result_transport_preserves_parameter_contracts_and_indirect_edges() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
declare %Big @make(ptr nonnull readonly captures(none))
define %Big @probe(ptr %input, ptr %callee) {
entry:
  %a = call %Big @make(ptr nonnull readonly %input)
  %b = call %Big %callee(ptr %input) #0
  ret %Big %a
}
attributes #0 = { "align.program.return" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let make = module.get_function("make").ok_or("rewritten make")?;
        assert!(make.get_type().get_return_type().is_none());
        for name in ["nonnull", "readonly"] {
            let id = inkwell::attributes::Attribute::get_named_enum_kind_id(name);
            assert!(
                make.get_enum_attribute(AttributeLoc::Param(1), id)
                    .is_some(),
                "{name}"
            );
        }
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("call void %callee(ptr sret(%Big)"), "{raw}");
        assert!(
            !raw.contains("align.program.return"),
            "markers must not persist"
        );
        let rewritten: Vec<_> = module
            .get_functions()
            .filter(|f| !f.get_name().to_bytes().starts_with(b"llvm."))
            .collect();
        normalize(&module, &tm, &rewritten).map_err(|error| error.to_string())?;
        assert_eq!(module.print_to_string().to_string(), raw);
        Ok(())
    }

    #[test]
    fn observable_aliases_and_native_calls_keep_their_contracts() -> Result<(), String> {
        for owned_make in [false, true] {
            let ctx = Context::create();
            let module = parse(
                &ctx,
                r#"
%Big = type { [27 x i64] }
declare %Big @make(ptr)
declare i64 @consume(ptr)
define i64 @probe() {
entry:
  %dst = alloca %Big, align 8
  store %Big zeroinitializer, ptr %dst, align 8
  %value = call %Big @make(ptr %dst)
  store %Big %value, ptr %dst, align 8
  %r = call i64 @consume(ptr %dst)
  ret i64 %r
}
"#,
            )?;
            let tm = target()?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            let owned = if owned_make {
                vec![module.get_function("make").ok_or("make")?]
            } else {
                vec![]
            };
            normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
            crate::run_opt_pipeline(&module, &tm, "default<O2>")
                .map_err(|error| error.to_string())?;
            let text = module.print_to_string().to_string();
            if owned_make {
                assert_eq!(
                    text.matches("alloca %Big").count(),
                    2,
                    "old destination is observable: {text}"
                );
            } else {
                assert!(
                    text.contains("call %Big @make"),
                    "native ABI must be untouched: {text}"
                );
                assert!(!text.contains("sret(%Big)"), "{text}");
            }
        }
        Ok(())
    }

    #[test]
    fn loop_result_storage_is_entry_allocated_on_the_fallback_path() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
declare %Big @make(i64)
define i64 @probe(i64 %n) {
entry:
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %loop ]
  %value = call %Big @make(i64 %i)
  %first = extractvalue %Big %value, 0, 0
  %last = extractvalue %Big %value, 0, 26
  %next = add i64 %i, 1
  %more = icmp ult i64 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  %sum = add i64 %first, %last
  ret i64 %sum
}
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        normalize(&module, &tm, &[module.get_function("make").ok_or("make")?])
            .map_err(|error| error.to_string())?;
        let probe = module.get_function("probe").ok_or("probe")?;
        let entry = probe.get_first_basic_block().ok_or("entry")?;
        let mut allocations = 0;
        for block in probe.get_basic_blocks() {
            for instruction in block.get_instructions() {
                if instruction.get_opcode() == InstructionOpcode::Alloca {
                    allocations += 1;
                    assert_eq!(block, entry, "loop execution must not grow the frame");
                }
            }
        }
        assert_eq!(allocations, 1);
        let text = module.print_to_string().to_string();
        assert!(text.contains("llvm.lifetime.start"));
        assert!(text.contains("llvm.lifetime.end"));
        Ok(())
    }

    #[test]
    fn unsupported_call_edges_refuse_before_module_mutation() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
declare %Big @make(i64)
define %Big @forward(i64 %n) {
entry:
  %r = musttail call %Big @make(i64 %n)
  ret %Big %r
}
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let before = module.print_to_string().to_string();
        let owned: Vec<_> = module.get_functions().collect();
        let error =
            normalize(&module, &tm, &owned).expect_err("musttail cannot point into this frame");
        assert!(
            error
                .to_string()
                .contains("unsupported indirect return call edge"),
            "{error}"
        );
        assert_eq!(module.print_to_string().to_string(), before);
        let other = parse(&ctx, "declare i64 @other()\n")?;
        let wrong_owner = other.get_function("other").ok_or("other")?;
        assert!(normalize(&module, &tm, &[wrong_owner]).is_err());
        assert_eq!(module.print_to_string().to_string(), before);

        let parameter_module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
declare i64 @consume(%Big %value) #0
define i64 @malformed(%Big %value) #0 {
entry:
  %result = musttail call i64 @consume(%Big %value)
  ret i64 %result
}
attributes #0 = { "align.program.parameters" }
"#,
        )?;
        parameter_module.set_data_layout(&tm.get_target_data().get_data_layout());
        parameter_module.set_triple(&tm.get_triple());
        let parameter_before = parameter_module.print_to_string().to_string();
        let parameter_owned: Vec<_> = parameter_module.get_functions().collect();
        let parameter_error = normalize(&parameter_module, &tm, &parameter_owned)
            .expect_err("target-indirect parameters cannot retain musttail");
        assert!(
            parameter_error
                .to_string()
                .contains("unsupported target-indirect parameter call edge"),
            "{parameter_error}"
        );
        assert_eq!(
            parameter_module.print_to_string().to_string(),
            parameter_before,
            "parameter refusal must leave the original module untouched"
        );
        Ok(())
    }

    /// A step refuses when others have already changed the module, which then has one use left.
    #[test]
    fn a_module_refused_after_a_change_can_be_dropped() -> Result<(), String> {
        let ctx = Context::create();
        let tm = target()?;
        for (source, message) in [
            (
                r#"
%Big = type { [27 x i64] }
declare { %Big, i1 } @make() #0
define %Big @probe() {
entry:
  %dst = alloca %Big, align 8
  %pair = call { %Big, i1 } @make()
  %value = extractvalue { %Big, i1 } %pair, 0
  store %Big %value, ptr %dst, align 8
  br label %next
next:
  %later = phi %Big [ %value, %entry ]
  ret %Big %later
}
attributes #0 = { "align.program.cleanup" }
"#,
                "materialized cleanup value has a nonlocal SSA user",
            ),
            (
                r#"
%Big = type { [27 x i64] }
declare %Big @make()
declare i64 @consume(%Big %value) #0
define i64 @probe(%Big %value) #0 {
entry:
  %dst = alloca %Big, align 8
  %made = call %Big @make()
  store %Big %made, ptr %dst, align 8
  %result = musttail call i64 @consume(%Big %value)
  ret i64 %result
}
attributes #0 = { "align.program.parameters" }
"#,
                "unsupported target-indirect parameter call edge",
            ),
        ] {
            let module = parse(&ctx, source)?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            let before = module.print_to_string().to_string();
            let owned: Vec<_> = module.get_functions().collect();
            let error = normalize(&module, &tm, &owned).expect_err(message).to_string();
            assert!(error.contains(message), "{error}");
            assert_ne!(module.print_to_string().to_string(), before);
            drop(module);
        }
        Ok(())
    }

    #[test]
    fn target_mismatch_and_nonlocal_materialization_do_not_guess() -> Result<(), String> {
        let ctx = Context::create();
        let tm = target()?;
        for (layout, triple) in [(false, false), (true, false), (false, true)] {
            let module = parse(&ctx, "declare { [27 x i64] } @make()\n")?;
            if layout {
                module.set_data_layout(&tm.get_target_data().get_data_layout());
            }
            if triple {
                module.set_triple(&tm.get_triple());
            }
            let before = module.print_to_string().to_string();
            let error = normalize(&module, &tm, &[module.get_function("make").ok_or("make")?])
                .expect_err("missing target context");
            assert!(
                error
                    .to_string()
                    .contains("module and target return context disagree")
            );
            assert_eq!(module.print_to_string().to_string(), before);
        }
        // The result always completes its own storage first. A block copy may then move it.
        for (store, copied) in [
            ("store %Big %r, ptr %destination, align 8", true),
            ("store volatile %Big %r, ptr %local, align 8", false),
            ("call void @effect()\n store %Big %r, ptr %local, align 8", true),
            ("%field = getelementptr { i64, %Big }, ptr %outer, i32 0, i32 1\n store %Big %r, ptr %field, align 8", true),
        ] {
            let ctx = Context::create();
            let source = format!(
                r#"
%Big = type {{ [27 x i64] }}
declare %Big @make()
declare void @effect()
declare void @look(ptr, ptr)
define void @probe(ptr %destination) {{
entry:
 %local = alloca %Big, align 8
 %outer = alloca {{ i64, %Big }}, align 8
 %r = call %Big @make()
 {store}
 call void @look(ptr %local, ptr %outer)
 ret void
}}
"#
            );
            let module = parse(&ctx, &source)?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            normalize(&module, &tm, &[module.get_function("make").ok_or("make")?])
                .map_err(|error| error.to_string())?;
            let text = module.print_to_string().to_string();
            assert!(
                text.contains("call void @make(ptr sret(%Big) align 8 captures(none) %call.result.storage)"),
                "not a sole adjacent local materialization: {text}"
            );
            assert_eq!(text.contains("load %Big, ptr %call.result.storage"), !copied, "{text}");
            assert_eq!(text.contains("ptr align 8 %call.result.storage, i64 216"), copied, "{text}");
        }
        Ok(())
    }

    #[test]
    fn tagged_reload_does_not_cross_an_intervening_write() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Tagged = type { i8, [31 x i64] }
declare void @fill(ptr sret(%Tagged))
define i8 @probe() {
entry:
  %slot = alloca %Tagged, align 8
  call void @fill(ptr sret(%Tagged) %slot)
  %snapshot = load %Tagged, ptr %slot, align 8
  store %Tagged zeroinitializer, ptr %slot, align 8
  %tag = extractvalue %Tagged %snapshot, 0
  ret i8 %tag
}
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("%snapshot = load %Tagged"), "{raw}");
        assert!(raw.contains("extractvalue %Tagged %snapshot, 0"), "{raw}");
        assert!(!raw.contains("call.tag.pointer"), "{raw}");
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn tagged_reload_keeps_storage_live_through_selected_users() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Tagged = type { i8, [31 x i64] }
declare void @llvm.lifetime.start.p0(i64, ptr nocapture)
declare void @llvm.lifetime.end.p0(i64, ptr nocapture)
declare void @fill(ptr sret(%Tagged))
define i8 @probe() {
entry:
  %slot = alloca %Tagged, align 8
  call void @llvm.lifetime.start.p0(i64 256, ptr %slot)
  call void @fill(ptr sret(%Tagged) %slot)
  %snapshot = load %Tagged, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(i64 256, ptr %slot)
  %tag = extractvalue %Tagged %snapshot, 0
  ret i8 %tag
}
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("call.tag = load i8"), "{raw}");
        assert!(!raw.contains("llvm.lifetime.end.p0(i64 256"), "{raw}");
        assert!(module.verify().is_ok());
        Ok(())
    }

    const BIG: &str = "%Big = type { [9 x i64] }";

    #[test]
    fn large_clears_become_block_clears() -> Result<(), String> {
        // (stored value, what stands there afterwards)
        let cases = [
            ("store [32 x i64] zeroinitializer, ptr %to, align 8", "store [32 x i64] zeroinitializer"),
            ("store { [32 x i64], i8 } zeroinitializer, ptr %to, align 8", "call void @llvm.memset.p0.i64(ptr align 8 %to, i8 0, i64 264, i1 false)"),
            ("store [257 x i8] zeroinitializer, ptr %to, align 1", "call void @llvm.memset.p0.i64(ptr align 1 %to, i8 0, i64 257, i1 false)"),
            ("store volatile [40 x i64] zeroinitializer, ptr %to, align 8", "store volatile [40 x i64] zeroinitializer"),
            ("store <40 x i64> zeroinitializer, ptr %to, align 8", "store <40 x i64> zeroinitializer"),
            ("store [2 x [40 x i64]] [[40 x i64] zeroinitializer, [40 x i64] poison], ptr %to, align 8", "store [2 x [40 x i64]] ["),
            ("store [40 x i64] poison, ptr %to, align 8", "store [40 x i64] poison"),
            ("store { [40 x i64], i8 } { [40 x i64] zeroinitializer, i8 1 }, ptr %to, align 8", "store { [40 x i64], i8 } {"),
        ];
        let tm = target()?;
        for (stored, expected) in cases {
            let ctx = Context::create();
            let module = parse(&ctx, &format!("define void @probe(ptr %to) {{\n  {stored}\n  ret void\n}}\n"))?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            let owned: Vec<_> = module.get_functions().collect();
            normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
            let text = module.print_to_string().to_string();
            assert!(text.contains(expected), "{stored}: {text}");
            assert_eq!(text.matches("%to").count(), 2, "{stored}: {text}");
        }
        Ok(())
    }

    #[test]
    fn large_aggregate_copies_become_block_copies_only_when_the_source_is_unchanged()
    -> Result<(), String> {
        // (name, type, body, expected copies in order). Most bodies move one value from %from to %to.
        let cases = [
            ("overlap", "%Big", "%v = load %Big, ptr %from, align 8
  store %Big %v, ptr %to, align 8", &["memmove"][..]),
            ("from_slot", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  store %Big %v, ptr %to, align 8", &["memcpy"][..]),
            ("to_slot", "%Big", "%v = load %Big, ptr %from, align 8
  store %Big %v, ptr %slot, align 8
  call void @fill(ptr %slot)", &["memcpy"][..]),
            ("part_of_slot", "%Big", "call void @fill(ptr %wide)
  %part = getelementptr i8, ptr %wide, i64 8
  %v = load %Big, ptr %part, align 8
  store %Big %v, ptr %wide, align 8
  call void @fill(ptr %wide)", &["memmove"][..]),
            ("source_ends", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &["memcpy"][..]),
            ("other_slot_restarts", "%Big", "%v = load %Big, ptr %from, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  call void @llvm.lifetime.start.p0(ptr %slot)
  store %Big %v, ptr %to, align 8
  call void @fill(ptr %slot)", &["memmove"][..]),
            ("source_restarts", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  call void @llvm.lifetime.start.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &[]),
            ("source_starts", "%Big", "%v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.start.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &[]),
            ("source_ends_twice", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  call void @llvm.lifetime.end.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &[]),
            ("unknown_source", "%Big", "%p = load ptr, ptr %from, align 8
  %v = load %Big, ptr %p, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &["memmove"]),
            ("array_slot", "%Big", "%many = alloca %Big, i32 2, align 8
  call void @fill(ptr %many)
  %part = getelementptr i8, ptr %many, i64 8
  %v = load %Big, ptr %part, align 8
  store %Big %v, ptr %many, align 8
  call void @fill(ptr %many)", &["memmove"][..]),
            ("escaped_source_ends", "%Big", "call void @keep(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &[]),
            ("private_across_effects", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @look(ptr %slot)
  store i8 1, ptr %from, align 1
  call void @other()
  br label %next
next:
  store %Big %v, ptr %to, align 8", &["memcpy"][..]),
            ("escaped_across_effects", "%Big", "call void @keep(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @other()
  store %Big %v, ptr %to, align 8", &[]),
            ("stored_address", "%Big", "store ptr %slot, ptr %from, align 8
  %v = load %Big, ptr %slot, align 8
  call void @other()
  store %Big %v, ptr %to, align 8", &[]),
            ("other_address_use", "%Big", "call void @fill(ptr %slot)
  %c = icmp eq ptr %from, %to
  %either = select i1 %c, ptr %slot, ptr %wide
  %v = load %Big, ptr %slot, align 8
  store i64 7, ptr %either, align 8
  store %Big %v, ptr %to, align 8", &[]),
            ("other_address_use_before_the_end", "%Big", "call void @fill(ptr %slot)
  %c = icmp eq ptr %from, %to
  %either = select i1 %c, ptr %slot, ptr %wide
  %v = load %Big, ptr %slot, align 8
  store i64 7, ptr %either, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &[]),
            ("field_escapes", "%Big", "%part = getelementptr i8, ptr %slot, i64 8
  call void @keep(ptr %part)
  %v = load %Big, ptr %slot, align 8
  call void @other()
  store %Big %v, ptr %to, align 8", &[]),
            ("source_ends_before_another_block", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  br label %next
next:
  store %Big %v, ptr %to, align 8", &["memcpy"]),
            ("private_field_changes", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  %part = getelementptr i8, ptr %slot, i64 8
  store i64 7, ptr %part, align 8
  store %Big %v, ptr %to, align 8", &[]),
            ("private_changes_on_one_path", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  %c = icmp eq ptr %from, %to
  br i1 %c, label %change, label %next
change:
  call void @fill(ptr %slot)
  br label %next
next:
  store %Big %v, ptr %to, align 8", &[]),
            ("private_changes_before_the_next_load", "%Big", "br label %again
again:
  %v = load %Big, ptr %slot, align 8
  call void @other()
  br label %next
next:
  store %Big %v, ptr %to, align 8
  %c = icmp eq ptr %from, %to
  br i1 %c, label %change, label %done
change:
  call void @fill(ptr %slot)
  br label %again
done:", &["memcpy"][..]),
            ("private_changes_before_the_next_store", "%Big", "%v = load %Big, ptr %slot, align 8
  br label %again
again:
  store %Big %v, ptr %to, align 8
  call void @fill(ptr %slot)
  %c = icmp eq ptr %from, %to
  br i1 %c, label %again, label %done
done:", &[]),
            ("cleanup_pair", "%Big", "call void @fill(ptr %slot)
  %w = load %Big, ptr %slot, align 8
  %p0 = insertvalue { %Big, i1 } poison, %Big %w, 0
  %p1 = insertvalue { %Big, i1 } %p0, i1 true, 1
  call void @llvm.lifetime.end.p0(ptr %slot)
  %v = extractvalue { %Big, i1 } %p1, 0
  store i8 1, ptr %from, align 1
  store %Big %v, ptr %to, align 8", &["memcpy"][..]),
            ("source_changes", "%Big", "%v = load %Big, ptr %from, align 8
  store i64 7, ptr %from, align 8
  store %Big %v, ptr %to, align 8", &[]),
            ("call_between", "%Big", "%v = load %Big, ptr %from, align 8
  call void @fill(ptr %from)
  store %Big %v, ptr %to, align 8", &[]),
            ("two_uses", "%Big", "%v = load %Big, ptr %from, align 8
  store %Big %v, ptr %to, align 8
  store %Big %v, ptr %slot, align 8
  call void @fill(ptr %slot)", &[]),
            ("volatile_load", "%Big", "%v = load volatile %Big, ptr %from, align 8
  store %Big %v, ptr %to, align 8", &[]),
            ("volatile_store", "%Big", "%v = load %Big, ptr %from, align 8
  store volatile %Big %v, ptr %to, align 8", &[]),
            ("other_block", "%Big", "%v = load %Big, ptr %from, align 8
  br label %next
next:
  store %Big %v, ptr %to, align 8", &["memmove"]),
            ("escaped_other_slot_ends", "%Big", "call void @keep(ptr %slot)
  %p = load ptr, ptr %from, align 8
  %v = load %Big, ptr %p, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  store %Big %v, ptr %to, align 8", &[]),
            ("region_ends", "%Big", "%r = call ptr @region()
  call void @fill(ptr %r)
  %v = load %Big, ptr %r, align 8
  call void @other()
  store %Big %v, ptr %to, align 8", &[]),
            ("region_ends_later", "%Big", "%r = call ptr @region()
  call void @fill(ptr %r)
  %v = load %Big, ptr %r, align 8
  store %Big %v, ptr %to, align 8
  call void @other()", &["memcpy"]),
            ("written_in_another_block", "%Big", "%v = load %Big, ptr %from, align 8
  %c = icmp eq ptr %from, %to
  br i1 %c, label %change, label %next
change:
  store i64 7, ptr %from, align 8
  br label %next
next:
  store %Big %v, ptr %to, align 8", &[]),
            ("two_stores", "%Big", "%v = load %Big, ptr %from, align 8
  store %Big %v, ptr %slot, align 8
  store %Big %v, ptr %to, align 8
  call void @fill(ptr %slot)", &["memcpy", "memmove"]),
            ("second_store_after_a_write", "%Big", "%v = load %Big, ptr %from, align 8
  store %Big %v, ptr %slot, align 8
  store i64 7, ptr %from, align 8
  store %Big %v, ptr %to, align 8
  call void @fill(ptr %slot)", &[]),
            ("arguments", "%Big", "%p = getelementptr i8, ptr %from, i64 80
  %v = load %Big, ptr %from, align 8
  %w = load %Big, ptr %p, align 8
  %other = alloca %Big, align 8
  call void @llvm.lifetime.start.p0(ptr %slot)
  store %Big %v, ptr %slot, align 8
  call void @llvm.lifetime.start.p0(ptr %other)
  store %Big %w, ptr %other, align 8
  call void @fill(ptr %slot)
  call void @fill(ptr %other)", &["memcpy", "memcpy"]),
            ("result_of_two_arms", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %slot)
  %tag = extractvalue %Big %v, 0, 1
  %c = icmp eq i64 %tag, 0
  br i1 %c, label %left, label %right
left:
  store %Big %v, ptr %to, align 8
  ret void
right:
  store %Big %v, ptr %from, align 8", &["memcpy", "memcpy"]),
            ("moved_out", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  store i8 0, ptr %from, align 1
  store %Big %v, ptr %to, align 8
  call void @fill(ptr %slot)", &["memcpy"]),
            ("large_moved_out", "[33 x i64]", "%large = alloca [33 x i64], align 8
  call void @fill(ptr %large)
  %v = load [33 x i64], ptr %large, align 8
  store [33 x i64] zeroinitializer, ptr %large, align 8
  store i8 0, ptr %from, align 1
  store [33 x i64] %v, ptr %to, align 8
  call void @fill(ptr %large)", &["memcpy", "memset"]),
            ("moved_out_and_read", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  call void @look(ptr %slot)
  store %Big %v, ptr %to, align 8
  call void @fill(ptr %slot)", &[]),
            ("moved_out_and_refilled", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  call void @fill(ptr %slot)
  store %Big zeroinitializer, ptr %slot, align 8
  store %Big %v, ptr %to, align 8", &[]),
            ("moved_into_itself", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  store %Big zeroinitializer, ptr %slot, align 8
  store %Big %v, ptr %slot, align 8
  call void @fill(ptr %slot)", &[]),
            ("moved_out_in_part", "%Big", "call void @fill(ptr %slot)
  %v = load %Big, ptr %slot, align 8
  store [8 x i64] zeroinitializer, ptr %slot, align 8
  store %Big %v, ptr %to, align 8", &[]),
            ("frozen_union", "%Union", "%v = load %Union, ptr %from, align 8
  %t = extractvalue %Union %v, 0
  %tf = freeze i8 %t
  %p0 = insertvalue %Union poison, i8 %tf, 0
  %b = extractvalue %Union %v, 1
  %bf = freeze { [0 x i64], [9 x <8 x i8>] } %b
  %p1 = insertvalue %Union %p0, { [0 x i64], [9 x <8 x i8>] } %bf, 1
  store %Union %p1, ptr %to, align 8", &["memmove"]),
            ("frozen_lanes", "%Lanes", "%w = load %Lanes, ptr %from, align 8
  %t = extractvalue %Lanes %w, 0
  %tf = freeze i8 %t
  %p0 = insertvalue %Lanes poison, i8 %tf, 0
  %b = extractvalue %Lanes %w, 1
  %bf = freeze { [0 x i64], [9 x i64] } %b
  %v = insertvalue %Lanes %p0, { [0 x i64], [9 x i64] } %bf, 1
  store %Lanes %v, ptr %to, align 8", &[]),
            ("short", "[8 x i64]", "%v = load [8 x i64], ptr %from, align 8
  store [8 x i64] %v, ptr %to, align 8", &[]),
            ("many_fields", "%Many", "%v = load %Many, ptr %from, align 8
  store %Many %v, ptr %to, align 8", &["memmove"]),
            ("many_fields_into_fresh_memory", "%Many", "%r = call ptr @region()
  %v = load %Many, ptr %from, align 8
  store %Many %v, ptr %r, align 8
  call void @keep(ptr %r)", &["memcpy"]),
            ("many_fields_which_change", "%Many", "%v = load %Many, ptr %from, align 8
  call void @fill(ptr %from)
  store %Many %v, ptr %to, align 8", &[]),
            ("many_fields_read_too", "%Nested", "%v = load %Nested, ptr %from, align 8
  %part = extractvalue %Nested %v, 1, 2
  store i8 %part, ptr %slot, align 1
  store %Nested %v, ptr %to, align 8", &["memmove"]),
            ("four_fields", "%Few", "%v = load %Few, ptr %from, align 8
  store %Few %v, ptr %to, align 8", &[]),
            ("many_fields_of_a_slot", "%Many", "%small = alloca %Many, align 8
  call void @fill(ptr %small)
  %v = load %Many, ptr %small, align 8
  store %Many %v, ptr %to, align 8", &[]),
            ("many_fields_read_from_a_slot", "%Many", "%small = alloca %Many, align 8
  %v = load %Many, ptr %from, align 8
  store %Many %v, ptr %small, align 8
  %part = load i64, ptr %small, align 8
  store i64 %part, ptr %to, align 8", &[]),
        ];
        let tm = target()?;
        for (name, ty, body, expected) in cases {
            let ctx = Context::create();
            let module = parse(
                &ctx,
                &format!(
                    "{BIG}
%Union = type {{ i8, {{ [0 x i64], [9 x <8 x i8>] }} }}
%Lanes = type {{ i8, {{ [0 x i64], [9 x i64] }} }}
%Many = type {{ i64, i32, i16, i8, i8 }}
%Few = type {{ i64, i8, i64, i8 }}
%Nested = type {{ i64, [8 x i8] }}
declare void @fill(ptr captures(none))
declare void @keep(ptr)
declare void @look(ptr readonly captures(none))
declare void @other()
declare noalias ptr @region()
declare void @llvm.lifetime.start.p0(ptr)
declare void @llvm.lifetime.end.p0(ptr)
define void @probe(ptr %from, ptr %to) {{
  %slot = alloca %Big, align 8
  %wide = alloca [2 x %Big], align 8
  {body}
  ret void
}}
"
                ),
            )?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            let owned: Vec<_> = module.get_functions().collect();
            normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
            let text = module.print_to_string().to_string();
            let copies: Vec<_> = text
                .lines()
                .filter_map(|line| line.trim().strip_prefix("call void @llvm.mem")?.split_once('.'))
                .map(|(kind, _)| format!("mem{kind}"))
                .collect();
            assert_eq!(copies, expected, "{name}: {text}");
            assert_eq!(text.contains(&format!("store {ty} %v")) || text.contains(&format!("store volatile {ty} %v")), expected.is_empty(), "{name}: {text}");
            if name == "result_of_two_arms" {
                assert_eq!(text.matches("call void @llvm.lifetime.end").count(), 2, "{text}");
                assert!(!text.contains("load %Big"), "{text}");
            }
            if name == "moved_out" {
                assert!(text.find("@llvm.memcpy") < text.find("store %Big zeroinitializer"), "{text}");
            }
            if matches!(name, "source_ends" | "cleanup_pair" | "source_ends_before_another_block" | "result_of_two_arms") {
                assert!(text.find("@llvm.memcpy") < text.find("call void @llvm.lifetime.end"), "{text}");
            }
        }
        Ok(())
    }

    #[test]
    fn slots_between_two_copies_disappear_only_when_nothing_can_tell() -> Result<(), String> {
        const FULL: &str = "%v = load %Big, ptr %slot, align 8
  store %Big %v, ptr %to, align 8";
        const KEEP: &str = "%v = load %Big, ptr %from, align 8
  store %Big %v, ptr %slot, align 8
  %second = getelementptr i8, ptr %slot, i64 8";
        // (name, body, text that must appear, whether the slot stays).
        let cases = [
            ("built", format!("store i64 7, ptr %slot, align 8
  {FULL}"), "store i64 7, ptr %to", false),
            ("built_at_a_later_address", format!("store i64 7, ptr %slot, align 8
  %v = load %Big, ptr %slot, align 8
  %place = getelementptr i8, ptr %wide, i64 72
  store %Big %v, ptr %place, align 8
  call void @fill(ptr %wide)"), "store i64 7, ptr %place", false),
            ("built_from_the_target", format!("store i64 7, ptr %slot, align 8
  %tail = getelementptr i8, ptr %slot, i64 8
  call void @llvm.memcpy.p0.p0.i64(ptr align 8 %tail, ptr align 8 %to, i64 64, i1 false)
  {FULL}"), "store i64 7, ptr %slot", true),
            ("target_read_while_building", format!("store i64 7, ptr %slot, align 8
  %old = load i64, ptr %to, align 8
  store i64 %old, ptr %from, align 8
  {FULL}"), "store i64 7, ptr %slot", true),
            ("call_while_building", format!("store i64 7, ptr %slot, align 8
  call void @other()
  {FULL}"), "store i64 7, ptr %slot", true),
            ("read_after_building", format!("store i64 7, ptr %slot, align 8
  {FULL}
  %again = load i64, ptr %slot, align 8
  store i64 %again, ptr %from, align 8"), "store i64 7, ptr %slot", true),
            ("target_not_yet_known", format!("store i64 7, ptr %slot, align 8
  %place = load ptr, ptr %from, align 8
  %v = load %Big, ptr %slot, align 8
  store %Big %v, ptr %place, align 8"), "store i64 7, ptr %slot", true),
            ("read", format!("{KEEP}
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8"), "getelementptr i8, ptr %from, i64 8", false),
            ("read_into_an_overlapping_place", format!("{KEEP}
  %w = load %Big, ptr %slot, align 8
  %place = getelementptr i8, ptr %from, i64 8
  store %Big %w, ptr %place, align 8"), "call void @llvm.memmove.p0.p0.i64(ptr align 8 %place, ptr align 8 %from", false),
            ("read_without_a_way_there", format!("{KEEP}
  ret void
nowhere:
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8"), "getelementptr i8, ptr %slot, i64 8", true),
            ("read_in_another_block", format!("{KEEP}
  br label %next
next:
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8"), "getelementptr i8, ptr %from, i64 8", false),
            ("original_changes", format!("{KEEP}
  store i64 1, ptr %from, align 8
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8"), "getelementptr i8, ptr %slot, i64 8", true),
            ("original_changes_on_one_path", format!("{KEEP}
  %c = icmp eq ptr %from, %to
  br i1 %c, label %change, label %next
change:
  store i64 1, ptr %from, align 8
  br label %next
next:
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8"), "getelementptr i8, ptr %slot, i64 8", true),
            ("original_changes_in_a_loop", format!("{KEEP}
  br label %again
again:
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8
  %c = icmp eq i64 %part, 0
  br i1 %c, label %again, label %done
done:"), "getelementptr i8, ptr %slot, i64 8", true),
            ("copy_changes", format!("{KEEP}
  store i64 1, ptr %slot, align 8
  %part = load i64, ptr %second, align 8
  store i64 %part, ptr %to, align 8"), "getelementptr i8, ptr %slot, i64 8", true),
            ("copy_escapes", format!("{KEEP}
  call void @look(ptr %second)"), "getelementptr i8, ptr %slot, i64 8", true),
            ("region_ends", "%r = call ptr @region()
  call void @fill(ptr %r)
  %v = load %Big, ptr %r, align 8
  store %Big %v, ptr %slot, align 8
  call void @other()
  %part = load i64, ptr %slot, align 8
  store i64 %part, ptr %to, align 8".into(), "load i64, ptr %slot", true),
            ("original_ends", "call void @llvm.lifetime.start.p0(ptr %wide)
  call void @fill(ptr %wide)
  %v = load %Big, ptr %wide, align 8
  store %Big %v, ptr %slot, align 8
  call void @llvm.lifetime.end.p0(ptr %wide)
  %part = load i64, ptr %slot, align 8
  store i64 %part, ptr %to, align 8".into(), "load i64, ptr %slot", true),
        ];
        let tm = target()?;
        for (name, body, expected, stays) in cases {
            let ctx = Context::create();
            let module = parse(
                &ctx,
                &format!(
                    "{BIG}
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
declare void @fill(ptr captures(none))
declare void @look(ptr readonly captures(none))
declare void @other()
declare noalias ptr @region()
declare void @llvm.lifetime.start.p0(ptr)
declare void @llvm.lifetime.end.p0(ptr)
define void @probe(ptr %from, ptr %to) {{
  %slot = alloca %Big, align 8
  %wide = alloca [2 x %Big], align 8
  {body}
  ret void
}}
"
                ),
            )?;
            module.set_data_layout(&tm.get_target_data().get_data_layout());
            module.set_triple(&tm.get_triple());
            let owned: Vec<_> = module.get_functions().collect();
            normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
            let text = module.print_to_string().to_string();
            assert!(text.contains(expected), "{name}: {text}");
            assert_eq!(text.contains("%slot = alloca"), stays, "{name}: {text}");
        }
        Ok(())
    }

    #[test]
    fn cleanup_forwarding_rejects_transitive_destination_aliases() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
define { %Big, i1 } @make(i1 %live) #0 {
entry:
  %p0 = insertvalue { %Big, i1 } poison, %Big zeroinitializer, 0
  %p1 = insertvalue { %Big, i1 } %p0, i1 %live, 1
  ret { %Big, i1 } %p1
}
define i64 @probe(i1 %live, i64 %replacement) {
entry:
  %dst = alloca %Big, align 8
  %pair = call { %Big, i1 } @make(i1 %live)
  %value = extractvalue { %Big, i1 } %pair, 0
  store %Big %value, ptr %dst, align 8
  %alias = getelementptr inbounds %Big, ptr %dst, i32 0, i32 0, i64 26
  store i64 %replacement, ptr %alias, align 8
  %original = extractvalue %Big %value, 0, 26
  ret i64 %original
}
attributes #0 = { "align.program.cleanup" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("%call.value.storage = alloca %Big"), "{raw}");
        assert!(
            raw.contains("call void @make(ptr sret(%Big) align 8 captures(none) %call.value.storage"),
            "{raw}"
        );
        assert!(!raw.contains("ptr sret(%Big) align 8 captures(none) %dst"), "{raw}");
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn cleanup_forwarding_keeps_destination_live_for_ssa_users() -> Result<(), String> {
        let ctx = Context::create();
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
declare void @llvm.lifetime.end.p0(i64, ptr nocapture)
define { %Big, i1 } @make(i1 %live) #0 {
entry:
  %p0 = insertvalue { %Big, i1 } poison, %Big zeroinitializer, 0
  %p1 = insertvalue { %Big, i1 } %p0, i1 %live, 1
  ret { %Big, i1 } %p1
}
define i64 @probe(i1 %live) {
entry:
  %dst = alloca %Big, align 8
  %pair = call { %Big, i1 } @make(i1 %live)
  %value = extractvalue { %Big, i1 } %pair, 0
  store %Big %value, ptr %dst, align 8
  call void @llvm.lifetime.end.p0(i64 216, ptr %dst)
  %original = extractvalue %Big %value, 0, 26
  ret i64 %original
}
attributes #0 = { "align.program.cleanup" }
"#,
        )?;
        let tm = target()?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        assert!(raw.contains("ptr sret(%Big) align 8 captures(none) %dst"), "{raw}");
        assert!(!raw.contains("llvm.lifetime.end.p0(i64 216"), "{raw}");
        assert!(!raw.contains("call.value.storage"), "{raw}");
        assert!(module.verify().is_ok());
        Ok(())
    }

    #[test]
    fn native_descriptor_edges_match_generated_definitions_without_new_effect_facts()
    -> Result<(), String> {
        let ctx = Context::create();
        let tm = target()?;
        let module = parse(
            &ctx,
            r#"
%Big = type { [27 x i64] }
@descriptor = internal constant ptr @make
define internal %Big @make(i64 %n) {
entry:
 %value = insertvalue %Big zeroinitializer, i64 %n, 0, 26
 ret %Big %value
}
define i64 @probe() {
entry:
 %callee = load ptr, ptr @descriptor
 %result = call %Big %callee(i64 93) #0
 %last = extractvalue %Big %result, 0, 26
 ret i64 %last
}
attributes #0 = { "align.native.return" }
"#,
        )?;
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module.set_triple(&tm.get_triple());
        let owned: Vec<_> = module.get_functions().collect();
        normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
        let raw = module.print_to_string().to_string();
        let call = raw
            .lines()
            .find(|line| line.contains("call void %callee"))
            .ok_or("native edge")?;
        assert!(call.contains("sret(%Big)"), "{raw}");
        assert!(
            !call.contains("captures("),
            "no native capture assertion: {raw}"
        );
        assert!(
            !raw.contains("llvm.lifetime"),
            "native fallback keeps the implicit storage lifetime: {raw}"
        );
        assert!(!raw.contains("align.native.return"));
        crate::run_opt_pipeline(&module, &tm, "default<O2>").map_err(|error| error.to_string())?;
        let optimized = module.print_to_string().to_string();
        assert!(
            optimized.contains("ret i64 93"),
            "generated target and native caller must agree after devirtualization: {optimized}"
        );
        Ok(())
    }

    /// Link independently emitted implicit and explicit objects in both
    /// directions. This is a native ABI test, including register-return reverse
    /// controls; checking only two rewritten modules could hide ABI drift.
    #[test]
    fn native_implicit_explicit_return_abi_matrix() -> Result<(), String> {
        use inkwell::targets::FileType;
        use std::process::Command;
        let shapes = [
            ("i64", "41", "", "i64", "41"),
            (
                "{ i64, double }",
                "{ i64 41, double 2.0 }",
                ", 0",
                "i64",
                "41",
            ),
            (
                "{ double, double, double }",
                "{ double 1.0, double 2.0, double 3.0 }",
                ", 2",
                "double",
                "3.0",
            ),
            (
                "{ i8, [3 x i64], double }",
                "{ i8 7, [3 x i64] [i64 11, i64 22, i64 33], double 4.0 }",
                ", 1, 2",
                "i64",
                "33",
            ),
            ("{ [27 x i64] }", "big", ", 0, 26", "i64", "93"),
            (
                "{ i64, { i8, [4 x i64] } }",
                "{ i64 1, { i8, [4 x i64] } { i8 2, [4 x i64] [i64 3, i64 4, i64 5, i64 6] } }",
                ", 1, 1, 3",
                "i64",
                "6",
            ),
            (
                "{ <4 x i64>, i64 }",
                "{ <4 x i64> <i64 1, i64 2, i64 3, i64 4>, i64 57 }",
                ", 1",
                "i64",
                "57",
            ),
            (
                "{ {}, i64 }",
                "{ {} zeroinitializer, i64 71 }",
                ", 1",
                "i64",
                "71",
            ),
        ];
        let mut provider = String::new();
        let mut caller = String::new();
        for (i, (ty, value, path, leaf, expected)) in shapes.iter().enumerate() {
            let value = if *value == "big" {
                format!(
                    "{{ [27 x i64] [{}] }}",
                    (0..27).map(|_| "i64 93").collect::<Vec<_>>().join(", ")
                )
            } else {
                (*value).to_owned()
            };
            // The trailing integer/float arguments detect an erroneous shift of
            // physical argument registers when the hidden result is introduced.
            provider.push_str(&format!("define {ty} @make{i}(i64 %a, double %b, i64 %c) {{\nentry:\n %aok = icmp eq i64 %a, 17\n %bok = fcmp oeq double %b, 19.0\n %cok = icmp eq i64 %c, 93\n %ab = and i1 %aok, %bok\n %ok = and i1 %ab, %cok\n %r = select i1 %ok, {ty} {value}, {ty} zeroinitializer\n ret {ty} %r\n}}\n"));
            caller.push_str(&format!("declare {ty} @make{i}(i64, double, i64)\n"));
            caller.push_str(&format!("define i32 @check{i}() {{\nentry:\n %r = call {ty} @make{i}(i64 17, double 19.0, i64 93)\n"));
            let operand = if path.is_empty() {
                "%r"
            } else {
                caller.push_str(&format!(" %v = extractvalue {ty} %r{path}\n"));
                "%v"
            };
            let compare = if *leaf == "double" {
                "fcmp oeq"
            } else {
                "icmp eq"
            };
            caller.push_str(&format!(" %ok = {compare} {leaf} {operand}, {expected}\n %bad = xor i1 %ok, true\n %code = zext i1 %bad to i32\n ret i32 %code\n}}\n"));
        }
        provider.push_str("define {} @empty() { ret {} zeroinitializer }\n");
        caller.push_str(
            "declare {} @empty()\ndefine i32 @main() {\nentry:\n %empty = call {} @empty()\n",
        );
        for i in 0..shapes.len() {
            caller.push_str(&format!(" %c{i} = call i32 @check{i}()\n"));
            if i == 0 {
                caller.push_str(" %sum0 = add i32 %c0, 0\n");
            } else {
                caller.push_str(&format!(" %sum{i} = add i32 %sum{}, %c{i}\n", i - 1));
            }
        }
        caller.push_str(&format!(" ret i32 %sum{}\n}}\n", shapes.len() - 1));
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("align-return-abi-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|error| error.to_string())?;
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        for explicit_provider in [false, true] {
            let ctx = Context::create();
            let tm = target()?;
            for (name, source, explicit) in [
                ("provider", &provider, explicit_provider),
                ("caller", &caller, !explicit_provider),
            ] {
                let module = parse(&ctx, source)?;
                module.set_data_layout(&tm.get_target_data().get_data_layout());
                module.set_triple(&tm.get_triple());
                if explicit {
                    let owned: Vec<_> = module.get_functions().collect();
                    normalize(&module, &tm, &owned).map_err(|error| error.to_string())?;
                }
                module.verify().map_err(|error| error.to_string())?;
                tm.write_to_file(&module, FileType::Object, &dir.join(format!("{name}.o")))
                    .map_err(|error| error.to_string())?;
            }
            let exe = dir.join("probe");
            let link = run_bounded(
                Command::new("cc")
                    .arg(dir.join("provider.o"))
                    .arg(dir.join("caller.o"))
                    .arg("-o")
                    .arg(&exe),
            )?;
            assert!(link.success(), "native ABI link: {link}");
            let run = run_bounded(&mut Command::new(&exe))?;
            assert_eq!(
                run.code(),
                Some(0),
                "explicit provider={explicit_provider}: {run:?}"
            );
        }
        Ok(())
    }

    fn run_bounded(
        command: &mut std::process::Command,
    ) -> Result<std::process::ExitStatus, String> {
        use std::time::{Duration, Instant};
        struct Child(std::process::Child);
        impl Drop for Child {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut child = Child(command.spawn().map_err(|error| error.to_string())?);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match child.0.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(format!("ABI child status: {error}")),
            }
            assert!(
                Instant::now() < deadline,
                "ABI owner exceeded its execution deadline"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
