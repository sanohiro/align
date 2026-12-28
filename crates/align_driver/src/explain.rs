//! `alignc explain-opt` — translate LLVM's optimization remarks into Align's diagnostic voice
//! (`docs/impl/09-explain-opt.md`, Slice 3b).
//!
//! Pipeline: front end → located MIR → codegen(+debug locations) → selected profile with remark
//! capture → parse each flat `"<file>:<line>:<col>: <message>"` string → classify into a
//! [`Vec<OptRecord>`] (build first) → render the human report (render second). The default view is
//! the missed/actionable records plus a one-line success summary plus a bucket count; `--verbose`
//! adds the passed records, the untranslated remarks as raw `[llvm …]` passthrough, and the
//! suppressed internal-location remarks.
//!
//! Keying reality (empirically pinned against LLVM 19, `docs/impl/09-explain-opt.md`): the C API
//! yields only a flat message string, so the table matches on message *patterns*, re-verified at the
//! LLVM upgrade. Each row carries our own stable [`ReasonCode`] so the human text (and a future JSON
//! view) never depends on LLVM prose. Honesty rule: a record asserts only what the remark justifies
//! — a cost-model decline says only that; no fabricated aliasing story, no invented suggestions.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use align_mir::{PlanKind, PlanReason, PlanRecord, PlanState, PlanStrategy};
use align_span::SourceMap;

use crate::{
    build_per_unit_located, collect_opt_inspection, format_diagnostics, BuildTarget, DebugInfo,
    MathProvider, MathVisibilityRecord, MathVisibilityState,
};

/// What LLVM did to a construct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Vectorized,
    NotVectorized,
    Inlined,
    NotInlined,
    Other,
}

/// Whether the optimizer succeeded, declined, or merely analyzed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    Missed,
    Analysis,
}

/// A stable, LLVM-prose-independent reason for a verdict. The human text and any future JSON key off
/// this, not the raw remark string. (`FpReorder` extends the `09-explain-opt.md` list: the
/// FP-reassociation decline is a distinct, mappable cause with a concrete remedy — recorded as a
/// deliberate deviation.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReasonCode {
    /// The optimizer succeeded — no decline reason.
    None,
    MemoryDependence,
    UnknownArrayBounds,
    CostModel,
    CallNotVectorizable,
    ReductionNotRecognized,
    FpReorder,
    UnknownTripCount,
    Unspecified,
}

/// One optimization event on a user-source construct, built from a raw remark. The report printer
/// consumes a `Vec<OptRecord>`; a future `--format json` / optimization score / CI count-gate are
/// second consumers of the same vector (`docs/impl/09-explain-opt.md`, deferrals).
#[derive(Clone, Debug)]
pub struct OptRecord {
    pub kind: Kind,
    pub verdict: Verdict,
    /// The LLVM pass that produced the remark (`loop-vectorize`, `inline`, `slp-vectorize`, …).
    pub pass: String,
    pub reason: ReasonCode,
    pub file: String,
    pub line: u32,
    pub col: u32,
    /// The rendered Align-voice sentence (empty for a summary-only record).
    pub message: String,
    /// The raw LLVM remark text (`--verbose` passthrough).
    pub llvm_detail: String,
}

/// A remark we do not translate into a record — counted, and shown raw under `--verbose`.
/// (Compiler-internal `<unknown>:0:0` remarks are handled before classification, so they are not a
/// bucket here.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bucket {
    /// A remark about runtime/std code (`align_rt_*`). Counted separately; raw under `--verbose`.
    LibraryRuntime,
    /// Everything else LLVM emitted that v1 does not translate (unroll, GVN, interleave cost, SLP
    /// analysis, the redundant bare `loop not vectorized`). Raw under `--verbose`.
    Other,
}

/// The classification of a raw remark: either a translated record or a bucket.
enum Class {
    Record(OptRecord),
    /// A passed record that only feeds the summary (SLP stores, inline successes) — not shown as an
    /// itemized line in the default view, but counted.
    Summary(SummaryHit),
    Bucketed(Bucket),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SummaryHit {
    Inlined,
    SlpStores,
}

/// A raw remark split into its location and message.
struct RawRemark {
    file: String,
    line: u32,
    col: u32,
    message: String,
    raw: String,
}

impl RawRemark {
    /// Parse `"<file>:<line>:<col>: <message>"`. The location has no spaces (colon-joined), so the
    /// first `": "` (colon-space) separates it from the message. Returns `None` if the shape does
    /// not match (then the whole line is kept as raw, bucketed Other).
    fn parse(s: &str) -> Option<RawRemark> {
        let (loc, message) = s.split_once(": ")?;
        // loc = file:line:col — split the two trailing numeric fields off the right.
        let mut it = loc.rsplitn(3, ':');
        let col = it.next()?.parse::<u32>().ok()?;
        let line = it.next()?.parse::<u32>().ok()?;
        let file = it.next()?.to_string();
        if file.is_empty() {
            return None;
        }
        Some(RawRemark { file, line, col, message: message.to_string(), raw: s.to_string() })
    }
}

/// The built report: records + bucket counts, ready to render.
pub struct Report {
    pub records: Vec<OptRecord>,
    inlined: u32,
    slp_stores: u32,
    internal: Vec<String>,
    library_runtime: Vec<String>,
    other: Vec<String>,
}

impl Report {
    /// Build the report from LLVM's raw remark strings (build first, render second).
    pub fn build(remarks: &[String]) -> Report {
        let mut records = Vec::new();
        let mut inlined = 0u32;
        let mut slp_stores = 0u32;
        let mut internal = Vec::new();
        let mut library_runtime = Vec::new();
        let mut other = Vec::new();

        for r in remarks {
            let Some(raw) = RawRemark::parse(r) else {
                other.push(r.clone());
                continue;
            };
            // Anchoring policy: a compiler-generated construct with no user span is suppressed
            // (never fabricated), regardless of its message.
            if raw.file == "<unknown>" || raw.line == 0 {
                internal.push(raw.raw);
                continue;
            }
            match classify(&raw) {
                Class::Record(rec) => records.push(rec),
                Class::Summary(SummaryHit::Inlined) => inlined += 1,
                Class::Summary(SummaryHit::SlpStores) => slp_stores += 1,
                Class::Bucketed(Bucket::LibraryRuntime) => library_runtime.push(raw.raw),
                Class::Bucketed(Bucket::Other) => other.push(raw.raw),
            }
        }
        Report { records, inlined, slp_stores, internal, library_runtime, other }
    }

    fn vectorized(&self) -> usize {
        self.records.iter().filter(|r| r.kind == Kind::Vectorized && r.verdict == Verdict::Passed).count()
    }

    fn not_vectorized(&self) -> usize {
        self.records.iter().filter(|r| r.kind == Kind::NotVectorized && r.verdict == Verdict::Missed).count()
    }

    /// Total non-record remarks folded into the buckets.
    fn bucket_total(&self) -> usize {
        self.internal.len() + self.library_runtime.len() + self.other.len()
    }

    /// Render the human report. `verbose` adds the passed records, raw untranslated passthrough, and
    /// the suppressed internal remarks.
    pub fn render(&self, verbose: bool) -> String {
        let mut out = String::new();

        // 1. Missed / actionable records — the default focus, one line each, in the diagnostic voice.
        for rec in self.records.iter().filter(|r| r.verdict == Verdict::Missed) {
            let _ = writeln!(out, "{}:{}:{}: {}", rec.file, rec.line, rec.col, rec.message);
        }

        // 2. Passed records — itemized only under --verbose.
        if verbose {
            for rec in self.records.iter().filter(|r| r.verdict == Verdict::Passed) {
                let _ = writeln!(out, "{}:{}:{}: {}", rec.file, rec.line, rec.col, rec.message);
            }
        }

        // 3. One-line success summary.
        let _ = writeln!(out, "{}", self.summary_line());

        // 4. Bucket count (default) / raw passthrough (verbose).
        if verbose {
            if !self.library_runtime.is_empty() {
                let _ = writeln!(out, "\n{} remark(s) in library/runtime code:", self.library_runtime.len());
                for r in &self.library_runtime {
                    let _ = writeln!(out, "  [llvm] {r}");
                }
            }
            if !self.other.is_empty() {
                let _ = writeln!(out, "\n{} other LLVM remark(s):", self.other.len());
                for r in &self.other {
                    let _ = writeln!(out, "  [llvm] {r}");
                }
            }
            if !self.internal.is_empty() {
                let _ = writeln!(out, "\n{} remark(s) in compiler-internal code (no user source):", self.internal.len());
                for r in &self.internal {
                    let _ = writeln!(out, "  [llvm] {r}");
                }
            }
        } else {
            let total = self.bucket_total();
            if total > 0 {
                let lib = self.library_runtime.len();
                if lib > 0 {
                    let _ = writeln!(out, "+ {total} other LLVM remarks ({lib} in library/runtime code) (see --verbose)");
                } else {
                    let _ = writeln!(out, "+ {total} other LLVM remarks (see --verbose)");
                }
            }
        }
        out
    }

    /// A single honest success line assembled from the counts we actually have.
    fn summary_line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let vec_pass = self.vectorized();
        let vec_miss = self.not_vectorized();
        if vec_pass + vec_miss > 0 {
            if vec_miss > 0 {
                parts.push(format!("{vec_pass} loop(s) vectorized ({vec_miss} not)"));
            } else {
                parts.push(format!("{vec_pass} loop(s) vectorized"));
            }
        }
        if self.inlined > 0 {
            parts.push(format!("{} call(s) inlined", self.inlined));
        }
        if self.slp_stores > 0 {
            parts.push(format!("{} store group(s) SLP-vectorized", self.slp_stores));
        }
        if parts.is_empty() {
            "no vectorization or inlining opportunities were reported".to_string()
        } else {
            parts.join("; ")
        }
    }
}

/// Translate one located raw remark into a record, a summary hit, or a bucket. Pattern-keyed against
/// real LLVM 19 strings; the honesty rule is enforced here (a cost-model decline never becomes an
/// aliasing story). Runtime callees (`align_rt_*`) route to the library/runtime bucket.
fn classify(raw: &RawRemark) -> Class {
    let m = raw.message.as_str();

    // loop-vectorize, PASSED.
    if m.starts_with("vectorized loop") {
        return Class::Record(OptRecord {
            kind: Kind::Vectorized,
            verdict: Verdict::Passed,
            pass: "loop-vectorize".to_string(),
            reason: ReasonCode::None,
            file: raw.file.clone(),
            line: raw.line,
            col: raw.col,
            message: "vectorized — this pipeline runs several elements per instruction".to_string(),
            llvm_detail: raw.raw.clone(),
        });
    }

    // loop-vectorize, MISSED. The specific analysis remark (`loop not vectorized: <reason>`) carries
    // the actionable cause; the bare `loop not vectorized` decline is a redundant duplicate → bucket.
    // LLVM 22 emits its profitability refusal without the usual reason prefix.
    // Match that complete message: interleaving and SLP profitability remarks
    // do not establish that loop vectorization was declined.
    let miss_reason = m.strip_prefix("loop not vectorized: ").or_else(|| {
        (m == "the cost-model indicates that vectorization is not beneficial").then_some(m)
    });
    if let Some(reason_text) = miss_reason {
        let (reason, message) = vectorize_miss_reason(reason_text);
        return Class::Record(OptRecord {
            kind: Kind::NotVectorized,
            verdict: Verdict::Missed,
            pass: "loop-vectorize".to_string(),
            reason,
            file: raw.file.clone(),
            line: raw.line,
            col: raw.col,
            message,
            llvm_detail: raw.raw.clone(),
        });
    }
    if m == "loop not vectorized" {
        // Redundant with the specific-reason remark LLVM also emits; do not double-report.
        return Class::Bucketed(Bucket::Other);
    }

    // inline. Success feeds the summary; a miss on a runtime callee is library/runtime noise. (A
    // pipeline-lambda inline-miss → actionable record is deferred: not observed in practice — every
    // Align pipeline lambda inlines — so v1 buckets inline misses rather than key on an unverified
    // pattern, `docs/impl/09-explain-opt.md`.)
    // Order matters: "will not be inlined into …" contains the substring "inlined into", so the
    // decline must be checked before the success.
    if m.contains("will not be inlined") {
        return Class::Bucketed(if is_runtime(m) { Bucket::LibraryRuntime } else { Bucket::Other });
    }
    if m.contains("inlined into") {
        return Class::Summary(SummaryHit::Inlined);
    }

    // slp-vectorize successes feed the summary; the analysis ("not beneficial") is deferred → bucket.
    if m.starts_with("Stores SLP vectorized") {
        return Class::Summary(SummaryHit::SlpStores);
    }

    Class::Bucketed(if is_runtime(m) { Bucket::LibraryRuntime } else { Bucket::Other })
}

/// Whether a remark message is about Align's runtime/std layer (an `align_rt_*` symbol).
fn is_runtime(message: &str) -> bool {
    message.contains("align_rt_")
}

/// Map a loop-vectorize miss reason (the text after `loop not vectorized: `) to a stable reason code
/// and the Align-voice sentence. Honesty rule: only assert what the remark justifies; a vague
/// cost-model decline says only that. Unknown reasons stay `Unspecified` with a neutral message
/// (no fabricated cause).
fn vectorize_miss_reason(reason: &str) -> (ReasonCode, String) {
    // FP reassociation (an ordered floating-point reduction). Empirically observed.
    if reason == "cannot prove it is safe to reorder floating-point operations" {
        return (
            ReasonCode::FpReorder,
            "not vectorized — reordering floating-point operations could change the result, so the \
             compiler preserves their ordering."
                .to_string(),
        );
    }
    // A loop-carried value that is not a recognized reduction (e.g. a running `scan`). Observed.
    if reason == "value that could not be identified as reduction is used outside the loop" {
        return (
            ReasonCode::ReductionNotRecognized,
            "not vectorized — a value used outside the loop wasn't recognized as a reduction."
                .to_string(),
        );
    }
    // Access-bound discovery and memory dependence are different failures.
    // Neither justifies an aliasing diagnosis or a semantics-changing rewrite
    // into an independent output array (an in-place recurrence needs its writes).
    if reason == "cannot identify array bounds" {
        return (
            ReasonCode::UnknownArrayBounds,
            "not vectorized — the compiler couldn't identify the bounds of the loop's memory accesses."
                .to_string(),
        );
    }
    // Dependency remarks may append a newline and the exact conflicting
    // access. Classify their complete first line and retain all detail in
    // OptRecord; words in that appended evidence must not select another cause.
    let first_line = reason.split_once('\n').map_or(reason, |(line, _)| line);
    if matches!(first_line,
        "cannot prove it is safe to reorder memory operations"
        | "unsafe dependent memory operations in loop."
        | "unsafe dependent memory operations in loop. Use #pragma clang loop distribute(enable) to allow loop distribution to attempt to isolate the offending operations into a separate loop"
        | "Unknown data dependence."
    ) {
        return (
            ReasonCode::MemoryDependence,
            "not vectorized — the compiler couldn't establish safe ordering for the loop's memory operations."
                .to_string(),
        );
    }
    // LLVM establishes that this call was not vectorizable, not that no
    // vector implementation exists. Clang flags are not Align remedies.
    if matches!(reason,
        "call instruction cannot be vectorized"
        | "library call cannot be vectorized. Try compiling with -fno-math-errno, -ffast-math, or similar flags"
    ) {
        return (
            ReasonCode::CallNotVectorizable,
            "not vectorized — a function call in the loop could not be vectorized."
                .to_string(),
        );
    }
    // Unknown trip count.
    if matches!(reason,
        "could not determine number of loop iterations"
        | "unable to calculate the loop count due to complex control flow"
        | "could not safely create a loop count expression"
    ) {
        return (
            ReasonCode::UnknownTripCount,
            "not vectorized — the compiler couldn't determine the iteration count, so it couldn't \
             widen the loop."
                .to_string(),
        );
    }
    // Cost model — vague by nature; say only that (never upgrade it into a concrete cause).
    if reason == "the cost-model indicates that vectorization is not beneficial" {
        return (
            ReasonCode::CostModel,
            "not vectorized — the compiler's cost model found no benefit from vectorizing this loop."
                .to_string(),
        );
    }
    // Anything else: report the decline honestly without inventing a cause.
    (
        ReasonCode::Unspecified,
        format!("not vectorized — the compiler declined to widen this loop ({reason})."),
    )
}

/// The `DebugInfo` naming a unit's source file: its basename is what the remark strings — and thus
/// the report — attribute to; the directory is its parent (or `.`).
fn unit_debug(file_path: &str) -> DebugInfo {
    let p = PathBuf::from(file_path);
    let file = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| file_path.to_string());
    let directory = p.parent().map(|d| d.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| ".".to_string());
    DebugInfo { file, directory }
}

fn plan_kind(kind: PlanKind) -> &'static str {
    match kind {
        PlanKind::Chunks => "chunks",
        PlanKind::BufferDonation => "buffer-donation",
        PlanKind::ParMap => "par-map",
    }
}

fn plan_state(state: PlanState) -> &'static str {
    match state {
        PlanState::Selected => "selected",
        PlanState::Rejected => "rejected",
        PlanState::RuntimeSelected => "runtime-selected",
        PlanState::NotApplicable => "not-applicable",
        PlanState::Unavailable => "unavailable",
    }
}

fn plan_strategy(strategy: PlanStrategy) -> &'static str {
    match strategy {
        PlanStrategy::VirtualCount => "virtual-count",
        PlanStrategy::VirtualIndex => "virtual-index",
        PlanStrategy::VirtualRangeViews => "virtual-range-views",
        PlanStrategy::MaterializedHeaders => "materialized-headers",
        PlanStrategy::ArenaOutput => "arena-output",
        PlanStrategy::FreshOutput => "fresh-output",
        PlanStrategy::ReuseSourceBuffer => "reuse-source-buffer",
        PlanStrategy::RangeReduce => "range-reduce",
        PlanStrategy::RangeMaterialize => "range-materialize",
        PlanStrategy::SequentialCollect => "sequential-collect",
    }
}

fn plan_explanation(strategy: PlanStrategy, reason: PlanReason) -> &'static str {
    match (strategy, reason) {
        (PlanStrategy::VirtualRangeViews, PlanReason::ParallelConsumer) => {
            "the direct explicit-parallel consumer derives borrowed chunk views in its range kernel"
        }
        (_, PlanReason::DirectLen) => "the direct `len` consumer needs only the chunk count",
        (_, PlanReason::DirectIndex) => "the direct index consumer needs only one borrowed subview",
        (_, PlanReason::ParallelConsumer) => {
            "the current explicit-parallel consumer reads an owned header array"
        }
        (_, PlanReason::PipelineConsumer) => {
            "the direct synchronous pipeline consumes the input without allocating chunk headers"
        }
        (_, PlanReason::StoredOrBoundary) => {
            "the chunks value crosses a stored, returned, call, or control-flow boundary"
        }
        (_, PlanReason::ArenaOwnedOutput) => {
            "the output is arena-owned, so source-buffer reuse does not apply"
        }
        (_, PlanReason::UnsupportedSourceOrStageShape) => {
            "this source or stage shape cannot reuse the source buffer"
        }
        (_, PlanReason::SourceNotUniqueDead) => "the source is not a unique dead heap temporary",
        (_, PlanReason::LayoutMismatch) => "source and result element layouts are not identical",
        (_, PlanReason::MeasurementDisabled) => {
            "the measurement override disabled an otherwise eligible reuse; this is not the default plan"
        }
        (_, PlanReason::EligibleUniqueSource) => {
            "a unique dead heap source with an identical layout is reused as the result buffer"
        }
        (_, PlanReason::DirectIntegerSum) => {
            "the runtime chooses caller-only or shared-pool range reduction from the input length, element layouts, conservative work hint, and process-lifetime worker availability"
        }
        (_, PlanReason::SupportedRangeKernel) => {
            "the runtime chooses caller-only or shared-pool range materialization from the input length, element layouts, conservative work hint, and process-lifetime worker availability"
        }
        (_, PlanReason::UnsupportedSourceRepresentation) => {
            "the source representation has no current range-kernel form, so the explicit operation uses the sequential collector"
        }
        (_, PlanReason::UnsupportedStageOrValueShape) => {
            "a stage or value shape has no current range-kernel form, so the explicit operation uses the sequential collector"
        }
    }
}

fn escaped_plan_filename(file: &str) -> String {
    let mut escaped = String::with_capacity(file.len());
    for character in file.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn write_source_less_plan(out: &mut String, record: &PlanRecord) {
    let _ = writeln!(
        out,
        "  [current plan `{}` #{} {}] {} `{}` — {}; source location is unavailable",
        record.function,
        record.construct_ordinal,
        plan_kind(record.kind),
        plan_state(record.state),
        plan_strategy(record.strategy),
        plan_explanation(record.strategy, record.reason),
    );
}

fn render_current_plan(records: &[PlanRecord], verbose: bool, file: &str) -> String {
    let mut out = String::new();
    let file = escaped_plan_filename(file);
    let mut index = 0usize;
    while index < records.len() {
        let record = &records[index];
        if let Some(source) = record.source {
            let _ = writeln!(
                out,
                "{}:{}:{}: current plan `{}` #{} {}: {} `{}` — {}",
                file,
                source.line,
                source.column,
                record.function,
                record.construct_ordinal,
                plan_kind(record.kind),
                plan_state(record.state),
                plan_strategy(record.strategy),
                plan_explanation(record.strategy, record.reason),
            );
            index += 1;
            continue;
        }
        let start = index;
        while index < records.len() && records[index].source.is_none() {
            index += 1;
        }
        if verbose {
            for record in &records[start..index] {
                write_source_less_plan(&mut out, record);
            }
        } else {
            let _ = writeln!(
                out,
                "+ {} current-plan record(s) without user source (see --verbose)",
                index - start,
            );
        }
    }
    out
}

fn math_state(state: MathVisibilityState) -> &'static str {
    match state {
        MathVisibilityState::EliminatedOrMerged => "eliminated-or-merged",
        MathVisibilityState::RetainedVectorIr => "retained-vector-ir",
        MathVisibilityState::Scalarized => "scalarized",
    }
}

fn math_type(ty: align_sema::Ty) -> Option<String> {
    let align_sema::Ty::Vec(align_sema::Scalar::Float(float), lanes @ (2 | 4 | 8 | 16)) = ty else {
        return None;
    };
    Some(format!("vec{lanes}<f{}>", float.bits))
}

fn math_explanation(record: &MathVisibilityRecord) -> String {
    let operation = record.operation.source_name();
    let llvm_reason = escaped_plan_filename(
        record
            .llvm_reason
            .as_deref()
            .unwrap_or("LLVM supplied no reason"),
    );
    match (&record.state, &record.provider) {
        (MathVisibilityState::EliminatedOrMerged, _) => format!(
            "vector math `{operation}` has no independent optimized operation; it was eliminated or merged"
        ),
        (MathVisibilityState::RetainedVectorIr, MathProvider::None) => format!(
            "vector math `{operation}` remains vector IR, but no vector math provider is configured; final instruction selection may scalarize it"
        ),
        (MathVisibilityState::RetainedVectorIr, MathProvider::Configured(provider)) => format!(
            "vector math `{operation}` remains vector IR with provider `{}`; final machine shape is owned by that provider's object-disassembly contract",
            escaped_plan_filename(provider),
        ),
        (MathVisibilityState::Scalarized, MathProvider::None) => format!(
            "vector math `{operation}` was scalarized before instruction selection — {}; no vector math provider is configured",
            llvm_reason,
        ),
        (MathVisibilityState::Scalarized, MathProvider::Configured(provider)) => format!(
            "vector math `{operation}` was scalarized before instruction selection with provider `{}` — {}",
            escaped_plan_filename(provider),
            llvm_reason,
        ),
    }
}

fn math_default_visible(record: &MathVisibilityRecord) -> bool {
    match (&record.state, &record.provider) {
        (MathVisibilityState::EliminatedOrMerged, _) => false,
        (MathVisibilityState::RetainedVectorIr, MathProvider::Configured(_)) => false,
        (MathVisibilityState::RetainedVectorIr | MathVisibilityState::Scalarized, _) => true,
    }
}

fn render_math_visibility(records: &[MathVisibilityRecord], verbose: bool, file: &str) -> Result<String, ()> {
    let mut out = String::new();
    let file = escaped_plan_filename(file);
    if verbose {
        for record in records {
            let explanation = math_explanation(record);
            if let Some((line, column)) = record.source {
                let _ = writeln!(out, "{file}:{line}:{column}: {explanation}");
            } else {
                let ty = math_type(record.ty).ok_or(())?;
                let function = escaped_plan_filename(&record.function.to_string());
                let _ = writeln!(
                    out,
                    "  [vector math `{function}` #{} `{}` `{ty}`] {} — {explanation}; source location is unavailable",
                    record.operation_ordinal,
                    record.operation.source_name(),
                    math_state(record.state),
                );
            }
        }
        return Ok(out);
    }

    for record in records.iter().filter(|record| record.source.is_some() && math_default_visible(record)) {
        let (line, column) = record.source.ok_or(())?;
        let _ = writeln!(out, "{file}:{line}:{column}: {}", math_explanation(record));
    }
    let unavailable = records
        .iter()
        .filter(|record| record.source.is_none() && math_default_visible(record))
        .count();
    if unavailable != 0 {
        let _ = writeln!(
            out,
            "+ {unavailable} vector-math visibility record(s) without user source (see --verbose)",
        );
    }
    Ok(out)
}

/// `alignc explain-opt <file> [--verbose]` — compile, capture remarks, and print the report. Exit
/// code: `0` = compiled + report produced (missed optimizations are not errors); `1` = compile
/// error / bad args (`docs/impl/09-explain-opt.md`).
///
/// M15 S2b: the program is compiled **per unit** (each unit in isolation, so a cross-unit `pub` call
/// is an opaque boundary — exactly what the linked build produces). Units run **serially** bottom-up:
/// LLVM's remark capture uses process-global `cl::opt`s, so two units must never capture at once. The
/// output is one aggregated report; when the program is more than one unit each section is preceded by
/// a per-unit header naming the unit and its file. A single-unit program has no header — byte-identical
/// to the pre-flip whole-program report.
fn after_current_plan_validation<'a, T>(
    programs: impl IntoIterator<Item = &'a align_mir::Program>,
    source_map: &SourceMap,
    on_valid: impl FnOnce() -> T,
) -> Result<T, ()> {
    if programs
        .into_iter()
        .any(|program| !align_mir::current_plan_records_are_valid(program, source_map))
    {
        Err(())
    } else {
        Ok(on_valid())
    }
}

/// Plan 69 §3.2.3: one line per source loop, naming the function, the loop's ordinal in
/// innermost-first order, and either the budget the versioning spent or the stable reason code for
/// keeping the checks. One source loop becoming two IR loops must be visible, and a budget refusal
/// must be something an owner test can assert on. This is unconditional, not `--verbose`: it
/// describes what the compiler itself did, not what LLVM reported about it.
fn render_loop_facts(mir: &align_mir::Program) -> String {
    mir.loop_facts
        .iter()
        .map(align_mir::loop_facts::FunctionDecisions::render)
        .collect()
}

pub fn run_explain_opt(path: &str, verbose: bool, target: BuildTarget, profile: crate::Profile,
    exports: &[String],
) -> ExitCode {
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("alignc: cannot read '{path}': {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut sm = SourceMap::new();
    let mut walk = build_per_unit_located(&mut sm, path, &src);
    if walk.diags.has_errors() {
        eprint!("{}", format_diagnostics(&sm, &walk.diags));
        return ExitCode::FAILURE;
    }
    if walk.units.is_empty() {
        if !walk.diags.is_empty() {
            eprint!("{}", format_diagnostics(&sm, &walk.diags));
        }
        eprintln!("alignc: no units to analyze");
        return ExitCode::FAILURE;
    }
    // `--export` is entry-unit-only and fail-closed, exactly as for `emit-obj`/`emit-llvm`.
    if crate::entry_exports_rejected(&walk, exports, path) {
        return ExitCode::FAILURE;
    }
    // Inspection roots, not link roots (issue 1086): a `main`-less unit is reported through its own
    // `pub` surface, so the remarks describe the unit that was asked about instead of an empty
    // module. This marks `exportable` rather than adding `--export` names, so the roots keep their
    // encoded symbols and the lens can never fail on a program a build accepts. An explicit
    // `--export` narrows the set instead; a non-entry unit's `pub` functions are already external
    // under per-unit lowering and need no seeding.
    if exports.is_empty()
        && let Some(entry) = walk.units.iter_mut().find(|unit| unit.is_entry)
    {
        crate::mark_inspection_roots_with_note(entry, "explain-opt");
    }
    match after_current_plan_validation(walk.units.iter().map(|unit| &unit.mir), &sm, || {
        if !walk.diags.is_empty() {
            eprint!("{}", format_diagnostics(&sm, &walk.diags));
        }

        let multi = walk.units.len() > 1;
        let mut out = String::new();
        if std::env::var("ALIGN_BUFFER_DONATE").ok().as_deref() == Some("off") {
            out.push_str(
                "current-plan measurement override: buffer donation is disabled; donation rows are not the default plan\n",
            );
        }
        let _ = writeln!(
            out,
            "LLVM observation: per-unit; profile={}; runtime-lto=off",
            profile.name()
        );
        for unit in &walk.units {
            let debug = unit_debug(&unit.file);
            let roots: &[String] = if unit.is_entry { exports } else { &[] };
            let inspection = match collect_opt_inspection(&unit.mir, target.clone(), profile, &debug, roots) {
                Ok(inspection) => inspection,
                Err(e) => {
                    eprintln!("alignc: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let report = Report::build(&inspection.remarks);
            if multi {
                let _ = writeln!(out, "==== unit: {} ({}) ====", unit.unit, debug.file);
            }
            out.push_str(&render_current_plan(&unit.mir.plan_records, verbose, &debug.file));
            let math = match render_math_visibility(&inspection.math, verbose, &debug.file) {
                Ok(math) => math,
                Err(()) => {
                    eprintln!("alignc: cannot explain vector math: malformed record");
                    return ExitCode::FAILURE;
                }
            };
            out.push_str(&math);
            out.push_str(&render_loop_facts(&unit.mir));
            out.push_str(&report.render(verbose));
        }
        print!("{out}");
        ExitCode::SUCCESS
    }) {
        Ok(exit) => exit,
        Err(()) => {
            eprintln!("alignc: cannot explain current plan: malformed record");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_record(
        ordinal: u32,
        kind: PlanKind,
        state: PlanState,
        strategy: PlanStrategy,
        reason: PlanReason,
        source: Option<align_mir::PlanSource>,
    ) -> PlanRecord {
        PlanRecord {
            function: align_mir::ProgramCall::try_from_logical("main$f").unwrap(),
            construct_ordinal: ordinal,
            kind,
            state,
            strategy,
            reason,
            source,
        }
    }

    #[test]
    fn current_plan_renderer_pins_anchored_and_source_less_grammar() {
        let anchored = plan_record(
            1,
            PlanKind::Chunks,
            PlanState::Selected,
            PlanStrategy::VirtualCount,
            PlanReason::DirectLen,
            Some(align_mir::PlanSource {
                file_id: 0,
                span_lo: 0,
                span_hi: 1,
                line: 2,
                column: 3,
            }),
        );
        assert_eq!(
            render_current_plan(&[anchored], false, "a\\b\nc\r.align"),
            "a\\\\b\\nc\\r.align:2:3: current plan `main$f` #1 chunks: selected `virtual-count` — the direct `len` consumer needs only the chunk count\n"
        );

        let source_less = [
            plan_record(
                1,
                PlanKind::BufferDonation,
                PlanState::Rejected,
                PlanStrategy::FreshOutput,
                PlanReason::LayoutMismatch,
                None,
            ),
            plan_record(
                2,
                PlanKind::ParMap,
                PlanState::Rejected,
                PlanStrategy::SequentialCollect,
                PlanReason::UnsupportedStageOrValueShape,
                None,
            ),
        ];
        assert_eq!(
            render_current_plan(&source_less, false, "ignored.align"),
            "+ 2 current-plan record(s) without user source (see --verbose)\n"
        );
        assert_eq!(
            render_current_plan(&source_less, true, "ignored.align"),
            "  [current plan `main$f` #1 buffer-donation] rejected `fresh-output` — source and result element layouts are not identical; source location is unavailable\n  [current plan `main$f` #2 par-map] rejected `sequential-collect` — a stage or value shape has no current range-kernel form, so the explicit operation uses the sequential collector; source location is unavailable\n"
        );
    }

    fn math_record(
        ordinal: u32,
        operation: align_sema::MathFn,
        state: MathVisibilityState,
        source: Option<(u32, u32)>,
    ) -> MathVisibilityRecord {
        MathVisibilityRecord {
            function: align_mir::ProgramCall::try_from_logical("main$f").unwrap(),
            operation_ordinal: ordinal,
            operation,
            ty: align_sema::Ty::Vec(
                align_sema::Scalar::Float(align_sema::FloatTy { bits: 32 }),
                4,
            ),
            state,
            provider: MathProvider::None,
            source,
            llvm_reason: None,
        }
    }

    #[test]
    fn math_visibility_renderer_pins_state_and_source_matrix() {
        let rows = [
            math_record(
                1,
                align_sema::MathFn::Exp,
                MathVisibilityState::RetainedVectorIr,
                Some((2, 3)),
            ),
            math_record(
                2,
                align_sema::MathFn::Log,
                MathVisibilityState::EliminatedOrMerged,
                Some((4, 5)),
            ),
            math_record(
                3,
                align_sema::MathFn::Log2,
                MathVisibilityState::Scalarized,
                None,
            ),
        ];
        assert_eq!(
            render_math_visibility(&rows, false, "a\\b\nc\r.align").unwrap(),
            "a\\\\b\\nc\\r.align:2:3: vector math `exp` remains vector IR, but no vector math provider is configured; final instruction selection may scalarize it\n+ 1 vector-math visibility record(s) without user source (see --verbose)\n",
        );
        assert_eq!(
            render_math_visibility(&rows, true, "file.align").unwrap(),
            "file.align:2:3: vector math `exp` remains vector IR, but no vector math provider is configured; final instruction selection may scalarize it\nfile.align:4:5: vector math `log` has no independent optimized operation; it was eliminated or merged\n  [vector math `main$f` #3 `log2` `vec4<f32>`] scalarized — vector math `log2` was scalarized before instruction selection — LLVM supplied no reason; no vector math provider is configured; source location is unavailable\n",
        );

        let mut configured_retained = math_record(
            4,
            align_sema::MathFn::Log10,
            MathVisibilityState::RetainedVectorIr,
            Some((6, 7)),
        );
        configured_retained.provider = MathProvider::Configured("sleef\\avx\n2".to_owned());
        assert_eq!(render_math_visibility(&[configured_retained.clone()], false, "file.align").unwrap(), "");
        assert_eq!(
            render_math_visibility(&[configured_retained], true, "file.align").unwrap(),
            "file.align:6:7: vector math `log10` remains vector IR with provider `sleef\\\\avx\\n2`; final machine shape is owned by that provider's object-disassembly contract\n",
        );

        let mut configured_scalar = math_record(
            5,
            align_sema::MathFn::Exp2,
            MathVisibilityState::Scalarized,
            Some((8, 9)),
        );
        configured_scalar.provider = MathProvider::Configured("svml".to_owned());
        configured_scalar.llvm_reason = Some("cost\nmodel\\detail".to_owned());
        assert_eq!(
            render_math_visibility(&[configured_scalar], false, "file.align").unwrap(),
            "file.align:8:9: vector math `exp2` was scalarized before instruction selection with provider `svml` — cost\\nmodel\\\\detail\n",
        );
    }

    #[test]
    fn current_plan_renderer_table_is_exhaustive_and_exact() {
        let rows = [
            (PlanKind::Chunks, PlanState::Selected, PlanStrategy::VirtualCount, PlanReason::DirectLen, "chunks", "selected", "virtual-count", "the direct `len` consumer needs only the chunk count"),
            (PlanKind::Chunks, PlanState::Selected, PlanStrategy::VirtualIndex, PlanReason::DirectIndex, "chunks", "selected", "virtual-index", "the direct index consumer needs only one borrowed subview"),
            (PlanKind::Chunks, PlanState::Selected, PlanStrategy::VirtualRangeViews, PlanReason::ParallelConsumer, "chunks", "selected", "virtual-range-views", "the direct explicit-parallel consumer derives borrowed chunk views in its range kernel"),
            (PlanKind::Chunks, PlanState::Selected, PlanStrategy::MaterializedHeaders, PlanReason::ParallelConsumer, "chunks", "selected", "materialized-headers", "the current explicit-parallel consumer reads an owned header array"),
            (PlanKind::Chunks, PlanState::Selected, PlanStrategy::VirtualRangeViews, PlanReason::PipelineConsumer, "chunks", "selected", "virtual-range-views", "the direct synchronous pipeline consumes the input without allocating chunk headers"),
            (PlanKind::Chunks, PlanState::Selected, PlanStrategy::MaterializedHeaders, PlanReason::StoredOrBoundary, "chunks", "selected", "materialized-headers", "the chunks value crosses a stored, returned, call, or control-flow boundary"),
            (PlanKind::BufferDonation, PlanState::NotApplicable, PlanStrategy::ArenaOutput, PlanReason::ArenaOwnedOutput, "buffer-donation", "not-applicable", "arena-output", "the output is arena-owned, so source-buffer reuse does not apply"),
            (PlanKind::BufferDonation, PlanState::NotApplicable, PlanStrategy::FreshOutput, PlanReason::UnsupportedSourceOrStageShape, "buffer-donation", "not-applicable", "fresh-output", "this source or stage shape cannot reuse the source buffer"),
            (PlanKind::BufferDonation, PlanState::Rejected, PlanStrategy::FreshOutput, PlanReason::SourceNotUniqueDead, "buffer-donation", "rejected", "fresh-output", "the source is not a unique dead heap temporary"),
            (PlanKind::BufferDonation, PlanState::Rejected, PlanStrategy::FreshOutput, PlanReason::LayoutMismatch, "buffer-donation", "rejected", "fresh-output", "source and result element layouts are not identical"),
            (PlanKind::BufferDonation, PlanState::Unavailable, PlanStrategy::FreshOutput, PlanReason::MeasurementDisabled, "buffer-donation", "unavailable", "fresh-output", "the measurement override disabled an otherwise eligible reuse; this is not the default plan"),
            (PlanKind::BufferDonation, PlanState::Selected, PlanStrategy::ReuseSourceBuffer, PlanReason::EligibleUniqueSource, "buffer-donation", "selected", "reuse-source-buffer", "a unique dead heap source with an identical layout is reused as the result buffer"),
            (PlanKind::ParMap, PlanState::RuntimeSelected, PlanStrategy::RangeReduce, PlanReason::DirectIntegerSum, "par-map", "runtime-selected", "range-reduce", "the runtime chooses caller-only or shared-pool range reduction from the input length, element layouts, conservative work hint, and process-lifetime worker availability"),
            (PlanKind::ParMap, PlanState::RuntimeSelected, PlanStrategy::RangeMaterialize, PlanReason::SupportedRangeKernel, "par-map", "runtime-selected", "range-materialize", "the runtime chooses caller-only or shared-pool range materialization from the input length, element layouts, conservative work hint, and process-lifetime worker availability"),
            (PlanKind::ParMap, PlanState::Rejected, PlanStrategy::SequentialCollect, PlanReason::UnsupportedSourceRepresentation, "par-map", "rejected", "sequential-collect", "the source representation has no current range-kernel form, so the explicit operation uses the sequential collector"),
            (PlanKind::ParMap, PlanState::Rejected, PlanStrategy::SequentialCollect, PlanReason::UnsupportedStageOrValueShape, "par-map", "rejected", "sequential-collect", "a stage or value shape has no current range-kernel form, so the explicit operation uses the sequential collector"),
        ];
        for (kind, state, strategy, reason, kind_text, state_text, strategy_text, explanation) in rows {
            assert_eq!(plan_kind(kind), kind_text);
            assert_eq!(plan_state(state), state_text);
            assert_eq!(plan_strategy(strategy), strategy_text);
            assert_eq!(plan_explanation(strategy, reason), explanation);
        }
    }

    #[test]
    fn malformed_current_plan_precedes_warnings_codegen_and_stdout() {
        let mut program = align_mir::Program::default();
        program.plan_records.push(plan_record(
            1,
            PlanKind::Chunks,
            PlanState::Selected,
            PlanStrategy::VirtualCount,
            PlanReason::DirectLen,
            None,
        ));
        let source_map = SourceMap::new();
        let mut later_phase_reached = false;
        let result = after_current_plan_validation([&program], &source_map, || {
            later_phase_reached = true;
        });
        assert!(result.is_err());
        assert!(
            !later_phase_reached,
            "warning emission, LLVM collection, and stdout assembly share this guarded continuation"
        );
    }

    // Real LLVM remark strings captured from the probe kernels (`docs/impl/09-explain-opt.md`).
    // The translation table is keyed on these; breaking a pattern must drop the actionable line
    // (the mutation-check below). Re-verified at the LLVM 19 → 22 upgrade (2026-07-12): the
    // vectorize/reduction/inline/SLP message patterns are unchanged, and the `explain_opt.rs`
    // integration tests (which drive the REAL LLVM 22 remark stream) pass.

    #[test]
    fn parses_location_and_message() {
        let r = RawRemark::parse("probe.align:2:33: vectorized loop (vectorization width: 4, interleaved count: 1)").unwrap();
        assert_eq!(r.file, "probe.align");
        assert_eq!((r.line, r.col), (2, 33));
        assert!(r.message.starts_with("vectorized loop"));
        // A message that itself contains ": " still splits only at the first colon-space.
        let r2 = RawRemark::parse("f.align:1:1: loop not vectorized: cannot prove it is safe to reorder floating-point operations").unwrap();
        assert_eq!(r2.message, "loop not vectorized: cannot prove it is safe to reorder floating-point operations");
    }

    #[test]
    fn unknown_location_is_suppressed_as_internal() {
        let rep = Report::build(&["<unknown>:0:0: 'align_main' inlined into 'main' with (cost=-14825, threshold=225)".to_string()]);
        assert!(rep.records.is_empty());
        assert_eq!(rep.internal.len(), 1);
    }

    #[test]
    fn vectorized_loop_is_a_passed_record() {
        let rep = Report::build(&["probe.align:2:33: vectorized loop (vectorization width: 4, interleaved count: 1)".to_string()]);
        assert_eq!(rep.vectorized(), 1);
        let rec = &rep.records[0];
        assert_eq!(rec.kind, Kind::Vectorized);
        assert_eq!(rec.verdict, Verdict::Passed);
        assert_eq!(rec.pass, "loop-vectorize");
    }

    #[test]
    fn fp_reorder_miss_is_actionable_with_its_own_reason() {
        let rep = Report::build(&[
            "probe.align:1:33: loop not vectorized: cannot prove it is safe to reorder floating-point operations".to_string(),
        ]);
        assert_eq!(rep.not_vectorized(), 1);
        let rec = &rep.records[0];
        assert_eq!(rec.reason, ReasonCode::FpReorder);
        // Honesty: the FP message must not fabricate an aliasing story.
        assert!(!rec.message.contains("overlap"));
        assert!(rec.message.contains("floating-point"));
        // The default view surfaces it as a `file:line:col:` line.
        let out = rep.render(false);
        assert!(out.contains("probe.align:1:33:"), "actionable line missing:\n{out}");
    }

    #[test]
    fn vectorization_cost_refusals_are_actionable_without_invented_causes() {
        for reason in [
            "the cost-model indicates that vectorization is not beneficial",
            "loop not vectorized: the cost-model indicates that vectorization is not beneficial",
        ] {
            let raw = format!("cost.align:5:7: {reason}");
            let report = Report::build(&[raw.clone()]);
            assert_eq!(report.not_vectorized(), 1, "{raw}");
            assert_eq!(report.bucket_total(), 0, "{raw}");
            let record = &report.records[0];
            assert_eq!(record.reason, ReasonCode::CostModel);
            assert_eq!(record.pass, "loop-vectorize");
            assert_eq!(record.llvm_detail, raw);
            let diagnostic = "cost.align:5:7: not vectorized — the compiler's cost model found no benefit from vectorizing this loop.";
            for verbose in [false, true] {
                let output = report.render(verbose);
                assert_eq!(output.lines().filter(|line| *line == diagnostic).count(), 1, "{output}");
                assert!(!output.contains("short pipeline") && !output.contains("nothing to change"));
                assert!(!output.contains("overlap") && !output.contains("floating-point"));
            }
        }

        for reason in [
            "the cost-model indicates that interleaving is not beneficial",
            "SLP vectorization was possible but not beneficial with cost 1 >= 0",
            "the cost-model indicates that vectorization is not beneficial: unknown extension",
        ] {
            let raw = format!("cost.align:5:7: {reason}");
            let report = Report::build(&[raw.clone()]);
            assert!(report.records.is_empty(), "{raw}");
            assert!(!report.render(false).contains("not vectorized"));
            assert!(report.render(true).contains(&raw));
        }

        for location in ["<unknown>:0:0", "cost.align:0:7"] {
            let report = Report::build(&[format!(
                "{location}: the cost-model indicates that vectorization is not beneficial",
            )]);
            assert!(report.records.is_empty());
            assert_eq!(report.internal.len(), 1);
        }
    }

    #[test]
    fn reduction_miss_maps_to_reduction_reason() {
        let rep = Report::build(&[
            "probe.align:2:40: loop not vectorized: value that could not be identified as reduction is used outside the loop".to_string(),
        ]);
        let rec = &rep.records[0];
        assert_eq!(rec.reason, ReasonCode::ReductionNotRecognized);
        assert!(rec.message.contains("reduction"));
    }

    #[test]
    fn vectorization_blockers_do_not_invent_causes_or_remedies() {
        use ReasonCode::{CallNotVectorizable, MemoryDependence, UnknownArrayBounds, UnknownTripCount};
        let memory = "the compiler couldn't establish safe ordering for the loop's memory operations";
        let call = "a function call in the loop could not be vectorized";
        let trip = "the compiler couldn't determine the iteration count, so it couldn't widen the loop";
        let cases = [
            ("cannot identify array bounds", UnknownArrayBounds, "the compiler couldn't identify the bounds of the loop's memory accesses"),
            ("cannot prove it is safe to reorder memory operations", MemoryDependence, memory),
            ("unsafe dependent memory operations in loop.", MemoryDependence, memory),
            ("unsafe dependent memory operations in loop. Use #pragma clang loop distribute(enable) to allow loop distribution to attempt to isolate the offending operations into a separate loop", MemoryDependence, memory),
            ("unsafe dependent memory operations in loop. Use #pragma clang loop distribute(enable) to allow loop distribution to attempt to isolate the offending operations into a separate loop\nBackward loop carried data dependence. Memory location is the same as accessed at memory.align:6:17", MemoryDependence, memory),
            ("unsafe dependent memory operations in loop.\nConflicting call or reduction", MemoryDependence, memory),
            ("Unknown data dependence.", MemoryDependence, memory),
            ("call instruction cannot be vectorized", CallNotVectorizable, call),
            ("library call cannot be vectorized. Try compiling with -fno-math-errno, -ffast-math, or similar flags", CallNotVectorizable, call),
            ("could not determine number of loop iterations", UnknownTripCount, trip),
            ("unable to calculate the loop count due to complex control flow", UnknownTripCount, trip),
            ("could not safely create a loop count expression", UnknownTripCount, trip),
        ];
        for (reason, code, explanation) in cases {
            let raw = format!("memory.align:6:17: loop not vectorized: {reason}");
            let report = Report::build(&[raw.clone()]);
            assert_eq!(report.records.len(), 1, "{raw}");
            let record = &report.records[0];
            assert_eq!(record.reason, code, "{raw}");
            assert_eq!((&*record.file, record.line, record.col), ("memory.align", 6, 17));
            assert_eq!(record.llvm_detail, raw);
            let expected = format!("memory.align:6:17: not vectorized — {explanation}.");
            for verbose in [false, true] {
                let output = report.render(verbose);
                assert_eq!(output.lines().filter(|line| *line == expected).count(), 1, "{output}");
                assert!(!output.contains("distinct `out`") && !output.contains("no vector form"), "{output}");
            }
        }

        for reason in [
            "Cannot vectorize early exit loop with reductions or recurrences",
            "Scalable vectorization not supported for the reduction operations found in this loop.",
            "unsupported instruction near a call",
            "unknown memory operations restriction",
            "unknown cost restriction",
            "unknown loop count restriction",
            "unknown reason mentioning reorder floating-point",
            "unknown reason mentioning pointers do not alias",
            "cannot identify array bounds: unknown extension",
        ] {
            let raw = format!("unknown.align:2:3: loop not vectorized: {reason}");
            let report = Report::build(&[raw.clone()]);
            assert_eq!(report.records.len(), 1, "{raw}");
            let record = &report.records[0];
            assert_eq!(record.reason, ReasonCode::Unspecified, "{raw}");
            assert_eq!(record.llvm_detail, raw);
            assert_eq!(record.message, format!("not vectorized — the compiler declined to widen this loop ({reason})."));
        }
    }

    #[test]
    fn bare_loop_not_vectorized_is_deduped_to_bucket() {
        let rep = Report::build(&["probe.align:2:33: loop not vectorized".to_string()]);
        assert!(rep.records.is_empty(), "bare decline must not add a second actionable line");
        assert_eq!(rep.other.len(), 1);
    }

    #[test]
    fn runtime_inline_miss_goes_to_library_bucket() {
        let rep = Report::build(&[
            "probe.align:6:3: align_rt_print_i64 will not be inlined into align_main because its definition is unavailable".to_string(),
        ]);
        assert!(rep.records.is_empty());
        assert_eq!(rep.library_runtime.len(), 1);
    }

    #[test]
    fn inline_success_and_slp_feed_the_summary_only() {
        let rep = Report::build(&[
            "probe.align:2:33: 'dbl' inlined into 'run' with (cost=-15030, threshold=337) at callsite run:0:33;".to_string(),
            "probe.align:4:8: Stores SLP vectorized with cost -2 and with tree size 2".to_string(),
        ]);
        assert!(rep.records.is_empty());
        assert_eq!(rep.inlined, 1);
        assert_eq!(rep.slp_stores, 1);
        let s = rep.summary_line();
        assert!(s.contains("inlined") && s.contains("SLP"), "summary: {s}");
    }

    /// The full map+sum kernel's real remark set: a vectorized loop + inlines + SLP + unroll noise.
    /// The default report shows the success summary and buckets the rest; no spurious miss line.
    #[test]
    fn map_sum_full_remark_set_renders_a_clean_success() {
        let remarks: Vec<String> = [
            "probe.align:2:33: 'dbl' inlined into 'run' with (cost=-15030, threshold=337) at callsite run:0:33;",
            "probe.align:5:21: align_rt_range_fail will not be inlined into align_main because its definition is unavailable",
            "probe.align:6:9: 'run' inlined into 'align_main' with (cost=-14995, threshold=225) at callsite align_main:2:9;",
            "<unknown>:0:0: 'align_main' inlined into 'main' with (cost=-14825, threshold=225)",
            "probe.align:2:33: the cost-model indicates that interleaving is not beneficial",
            "probe.align:2:33: vectorized loop (vectorization width: 4, interleaved count: 1)",
            "probe.align:4:8: Stores SLP vectorized with cost -2 and with tree size 2",
            "probe.align:2:33: completely unrolled loop with 2 iterations",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let rep = Report::build(&remarks);
        assert_eq!(rep.vectorized(), 1);
        assert_eq!(rep.not_vectorized(), 0);
        let out = rep.render(false);
        // A success line, no "not vectorized" actionable line.
        assert!(out.contains("vectorized"), "{out}");
        assert!(!out.contains("not vectorized"), "no miss expected:\n{out}");
        // The interleave/unroll/GVN noise is bucketed, not dressed as diagnostics.
        assert!(out.contains("other LLVM remarks"), "{out}");
    }
}
