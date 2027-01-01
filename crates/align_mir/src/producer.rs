//! Backend-independent validation of MIR producer contracts.
//!
//! Publication and native emission share the same typed producer and founded
//! initialization proof. Native lowering retains its separate target/ABI checks.

#[path = "packed_backing.rs"]
mod packed_backing;
#[path = "shm_ownership.rs"]
mod shm_ownership;

use align_ast::{BinOp, UnOp};
use align_hash::{HashMap, HashSet};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use crate::{Block, BlockId, QueryMetaTypes, CanonicalTy, Const, ConstElem, DirectCall, Function,
    Operand, Program, ProgramCall, RuntimeKey, Rvalue, Slot, Stmt, Term, ValueId};
use align_sema::{ArrayBuilderElem, ERROR_VARIANT_CODE, FloatTy,
    IntTy, Layout, Scalar, StructDef, Ty, hir, scalar_to_ty};

/// A malformed MIR producer, reported before publication or native lowering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProducerError {
    Lowering(String),
}

impl std::fmt::Display for ProducerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lowering(message) => write!(formatter, "lowering failed: {message}"),
        }
    }
}
impl std::error::Error for ProducerError {}

pub fn lowercase_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        write!(&mut out, "{byte:02x}").expect("writing to String cannot fail");
    }
    out
}

pub fn builtin_error_enum_is_exact(program: &Program, id: u32) -> bool {
    let Some(definition) = program.enums.get(id as usize) else {
        return false;
    };
    if definition.name != "Error"
        || definition.source_name != "Error"
        || definition.variants.len() != 5
    {
        return false;
    }
    let tag_only = |index: usize, name: &str| {
        let variant = &definition.variants[index];
        variant.name == name && variant.payload.is_empty() && variant.field_base == 1
    };
    let code = &definition.variants[ERROR_VARIANT_CODE as usize];
    tag_only(0, "NotFound")
        && tag_only(1, "Invalid")
        && tag_only(2, "Denied")
        && tag_only(3, "Timeout")
        && code.name == "Code"
        && code.payload.as_slice()
            == [Scalar::Int(IntTy {
                bits: 32,
                signed: true,
            })]
        && code.field_base == 1
}

/// Recheck package-resource operations at the cached/hand-built MIR boundary. HIR validation
/// proves these facts for normal lowering, but resource ids and safety discriminators live directly
/// on MIR nodes and must fail closed before LLVM construction if an external producer corrupts them.
pub fn db_resource_matches_row(
    program: &Program,
    resource: u32,
    struct_id: u32,
    kind: &str,
) -> bool {
    let Some(row) = program.structs.get(struct_id as usize) else {
        return false;
    };
    let direct = format!("pkg.db${kind}$S{}_{}", row.name.len(), row.name);
    let reconstructed_row = row
        .name
        .chars()
        .map(|character| match character {
            '.' | '$' => '_',
            other => other,
        })
        .collect::<String>();
    let reconstructed = format!(
        "pkg.db${kind}$S{}_{}",
        reconstructed_row.len(),
        reconstructed_row
    );
    program.resources.get(resource as usize).is_some_and(|definition| {
        definition.declaring_module == "pkg.db"
            && definition.generic_arity == 1
            && matches!(
                definition.name.as_str(),
                name if name == direct || name == reconstructed
            )
            && definition.source_name == definition.name
    })
}

fn template_html_resource_matches(program: &Program, resource: u32) -> bool {
    program
        .resources
        .get(resource as usize)
        .is_some_and(|definition| {
            definition.source_name == "pkg.template$html_builder"
                && definition.name == "pkg.template$html_builder"
                && definition.declaring_module == "pkg.template"
                && definition.generic_arity == 0
                && definition.drop_hook == "pkg.template.internal.resource$drop_html_builder"
                && definition.drop_thunk == "__align_resource_drop$pkg.template$html_builder"
                && definition.representation_version == 1
                && definition.drop_abi_fingerprint == *b"align-res-drop-1"
        })
}

fn template_html_callable_resource_matches(program: &Program, resource: u32) -> bool {
    program
        .resources
        .get(resource as usize)
        .is_some_and(|definition| {
            definition.source_name == "pkg.template$html_builder"
                && definition.name == "pkg.template$html_builder"
                && definition.declaring_module == "pkg.template"
                && definition.generic_arity == 0
                && matches!(
                    definition.drop_hook.as_str(),
                    "pkg.template.internal.resource$drop_html_builder"
                        | "pkg.template.internal.resource.__align_interface_drop_html_builder"
                )
                && definition.drop_thunk == "__align_resource_drop$pkg.template$html_builder"
                && definition.representation_version == 1
                && definition.drop_abi_fingerprint == *b"align-res-drop-1"
        })
}

fn template_html_mir_signature(
    name: &str,
    resource: u32,
) -> Option<(Vec<Ty>, Vec<align_ast::ParamMode>, Ty, hir::ReturnCleanupAbi)> {
    use align_ast::ParamMode::{BorrowMut, ByValue};
    Some(match name {
        "pkg.template$html" => (
            Vec::new(),
            Vec::new(),
            Ty::Resource(resource),
            hir::ReturnCleanupAbi::DynamicBit,
        ),
        "pkg.template$write" | "pkg.template$raw" => (
            vec![Ty::Resource(resource), Ty::Str],
            vec![BorrowMut, ByValue],
            Ty::Unit,
            hir::ReturnCleanupAbi::None,
        ),
        "pkg.template$to_string" => (
            vec![Ty::Resource(resource)],
            vec![ByValue],
            Ty::String,
            hir::ReturnCleanupAbi::DynamicBit,
        ),
        _ => return None,
    })
}

fn template_html_mir_operation_name(rvalue: &Rvalue) -> Option<&'static str> {
    match rvalue {
        Rvalue::TemplateHtmlNew { .. } => Some("pkg.template$html"),
        Rvalue::TemplateHtmlWrite { .. } => Some("pkg.template$write"),
        Rvalue::TemplateHtmlRaw { .. } => Some("pkg.template$raw"),
        Rvalue::TemplateHtmlToString { .. } => Some("pkg.template$to_string"),
        _ => None,
    }
}

fn validate_template_html_mir_signatures(program: &Program) -> Result<(), ProducerError> {
    let has_surface = program
        .fns
        .iter()
        .any(|function| template_html_mir_signature(function.name.as_str(), 0).is_some())
        || program
            .imported_fns
            .iter()
            .any(|function| template_html_mir_signature(function.name.as_str(), 0).is_some());
    if !has_surface {
        return Ok(());
    }
    let Some(resource) = program
        .resources
        .iter()
        .enumerate()
        .find_map(|(resource, _)| {
            let resource = u32::try_from(resource).ok()?;
            template_html_callable_resource_matches(program, resource).then_some(resource)
        })
    else {
        return Err(ProducerError::Lowering(
            "pkg.template callable surface has no canonical resource".into(),
        ));
    };
    for function in &program.fns {
        let Some((params, modes, ret, cleanup)) =
            template_html_mir_signature(function.name.as_str(), resource)
        else {
            continue;
        };
        let actual = function
            .params
            .iter()
            .map(|slot| function.slots.get(*slot as usize).copied())
            .collect::<Option<Vec<_>>>();
        if actual.as_deref() != Some(params.as_slice())
            || function.param_modes != modes
            || function.ret != ret
            || function.return_borrow != hir::ReturnBorrowSummary::None
            || function.return_region != hir::ReturnRegionSummary::None
            || function.return_cleanup != cleanup
        {
            return Err(ProducerError::Lowering(format!(
                "pkg.template function '{}' has a malformed canonical signature",
                function.name
            )));
        }
        let operations = function
            .blocks
            .iter()
            .flat_map(|block| &block.stmts)
            .filter_map(|statement| match statement {
                Stmt::Let(_, rvalue) => template_html_mir_operation_name(rvalue),
                _ => None,
            })
            .collect::<Vec<_>>();
        if operations.as_slice() != [function.name.as_str()] {
            return Err(ProducerError::Lowering(format!(
                "pkg.template function '{}' does not contain exactly one matching operation",
                function.name
            )));
        }
    }
    for function in &program.imported_fns {
        let Some((params, modes, ret, cleanup)) =
            template_html_mir_signature(function.name.as_str(), resource)
        else {
            continue;
        };
        if function.params != params
            || function.param_modes != modes
            || function.ret != ret
            || function.return_borrow != hir::ReturnBorrowSummary::None
            || function.return_region != hir::ReturnRegionSummary::None
            || function.return_cleanup != cleanup
        {
            return Err(ProducerError::Lowering(format!(
                "imported pkg.template function '{}' has a malformed canonical signature",
                function.name
            )));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum XmlAccessProvenance {
    Owned,
    Shared,
    Exclusive,
    Unreadable,
    Mixed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum XmlProducerState {
    Present(XmlAccessProvenance),
    MaybeAbsent(XmlAccessProvenance),
    Absent,
    Invalid,
}

impl XmlProducerState {
    fn owned_if_present(self) -> bool {
        matches!(
            self,
            Self::Present(XmlAccessProvenance::Owned)
                | Self::MaybeAbsent(XmlAccessProvenance::Owned)
                | Self::Absent
        )
    }
}

struct XmlSlotStores<'a> {
    roots: Vec<Vec<&'a Operand>>,
    fields: Vec<Vec<(&'a [u32], &'a Operand)>>,
    elements: Vec<Vec<(&'a Operand, &'a Operand)>>,
    element_fields: Vec<Vec<(&'a Operand, &'a [u32], &'a Operand)>>,
    constant_elements: Vec<Vec<(&'a [ConstElem], Ty)>>,
    producers: Vec<Vec<(ValueId, &'a Rvalue)>>,
}

type XmlLeafPaths = Rc<[(Ty, Vec<XmlAccessPathSegment>)]>;

struct ValidatedProducerGraph<'a> {
    access_cache: std::cell::RefCell<XmlAccessCache>,
    leaf_paths: std::cell::RefCell<HashMap<Ty, Option<XmlLeafPaths>>>,
    function: &'a crate::Function,
    program: &'a Program,
    local_contracts: &'a HashSet<ProgramCall>,
    value_definitions: &'a [Option<&'a Rvalue>],
    auxiliary_value_definitions: &'a [Option<&'a Rvalue>],
    duplicate_values: &'a [bool],
    slot_stores: &'a XmlSlotStores<'a>,
    primary_definitions: &'a [u32],
    auxiliary_definitions: &'a [u32],
}

impl ValidatedProducerGraph<'_> {
    /// Each of the many analyses of a function asks this.
    fn has_bitset(&self) -> bool {
        let function = self.function;
        *self.access_cache.borrow_mut().has_bitset.get_or_insert_with(||
            function.value_tys.contains(&Ty::Bitset) || function.slots.contains(&Ty::Bitset))
    }

    /// The owned leaves of a type depend only on the immutable program.
    fn owned_leaf_paths(&self, ty: Ty) -> Option<XmlLeafPaths> {
        self.leaf_paths.borrow_mut().entry(ty)
            .or_insert_with(|| xml_owned_leaf_paths(self.program, ty).map(Rc::from))
            .clone()
    }
}

fn merge_xml_access(
    current: Option<XmlAccessProvenance>,
    next: XmlAccessProvenance,
) -> Option<XmlAccessProvenance> {
    Some(match (current, next) {
        (None, next) => next,
        (Some(XmlAccessProvenance::Owned), XmlAccessProvenance::Owned) => {
            XmlAccessProvenance::Owned
        }
        (Some(XmlAccessProvenance::Shared), XmlAccessProvenance::Shared) => {
            XmlAccessProvenance::Shared
        }
        (Some(XmlAccessProvenance::Exclusive), XmlAccessProvenance::Exclusive) => {
            XmlAccessProvenance::Exclusive
        }
        (Some(XmlAccessProvenance::Unreadable), XmlAccessProvenance::Unreadable) => {
            XmlAccessProvenance::Unreadable
        }
        (Some(XmlAccessProvenance::Mixed), XmlAccessProvenance::Mixed) => {
            XmlAccessProvenance::Mixed
        }
        (Some(XmlAccessProvenance::Mixed), _) | (_, XmlAccessProvenance::Mixed) => {
            XmlAccessProvenance::Mixed
        }
        (Some(XmlAccessProvenance::Owned), next)
        | (Some(next), XmlAccessProvenance::Owned) => next,
        (Some(XmlAccessProvenance::Shared), XmlAccessProvenance::Exclusive)
        | (Some(XmlAccessProvenance::Exclusive), XmlAccessProvenance::Shared) => {
            XmlAccessProvenance::Shared
        }
        (Some(XmlAccessProvenance::Shared), XmlAccessProvenance::Unreadable)
        | (Some(XmlAccessProvenance::Unreadable), XmlAccessProvenance::Shared) => {
            XmlAccessProvenance::Mixed
        }
        (Some(XmlAccessProvenance::Exclusive), XmlAccessProvenance::Unreadable)
        | (Some(XmlAccessProvenance::Unreadable), XmlAccessProvenance::Exclusive) => {
            XmlAccessProvenance::Unreadable
        }
    })
}

fn xml_event_definition_valid(program: &Program, event_enum: u32) -> bool {
    let Some(definition) = program.enums.get(event_enum as usize) else {
        return false;
    };
    const NAMES: [&str; 3] = ["Start", "End", "Text"];
    program
        .enums
        .iter()
        .filter(|candidate| {
            candidate.name == "xml.event" || candidate.source_name == "xml.event"
        })
        .count()
        == 1
        && definition.name == "xml.event"
        && definition.source_name == "xml.event"
        && definition.variants.len() == NAMES.len()
        && definition
            .variants
            .iter()
            .zip(NAMES)
            .all(|(variant, expected)| {
                variant.name == expected
                    && variant.payload.is_empty()
                    && variant.field_base == 1
            })
}

fn xml_parameter_access(ty: Ty, mode: align_ast::ParamMode) -> XmlAccessProvenance {
    match mode {
        align_ast::ParamMode::ByValue => XmlAccessProvenance::Owned,
        align_ast::ParamMode::Borrow => XmlAccessProvenance::Shared,
        align_ast::ParamMode::BorrowMut => XmlAccessProvenance::Exclusive,
        // Out lends initialized slice backing exclusively. It does not introduce a
        // write-only or uninitialized element type. Other Out shapes are malformed.
        align_ast::ParamMode::Out if matches!(ty, Ty::Slice(_)) => XmlAccessProvenance::Exclusive,
        align_ast::ParamMode::Out => XmlAccessProvenance::Unreadable,
    }
}

fn xml_argument_access(function: &crate::Function, index: u32) -> XmlAccessProvenance {
    let Some((mode, ty)) = function.param_modes.get(index as usize).zip(
        function.params.get(index as usize).and_then(|slot| function.slots.get(*slot as usize)),
    ) else { return XmlAccessProvenance::Mixed; };
    xml_parameter_access(*ty, *mode)
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum XmlAccessPathSegment {
    StructField(u32),
    TupleElement(u32),
    Element,
    EnumPayload { enum_id: u32, variant: u32, slot: u32 },
    OptionSome,
    ResultOk,
    ResultErr,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum XmlAccessNode {
    Value(ValueId, Vec<XmlAccessPathSegment>),
    Slot(Slot, Vec<XmlAccessPathSegment>),
    CaptureValue(ValueId, Vec<XmlAccessPathSegment>),
    CaptureSlot(Slot, Vec<XmlAccessPathSegment>),
    BufferValue(ValueId, Vec<XmlAccessPathSegment>),
    BufferSlot(Slot, Vec<XmlAccessPathSegment>),
    PackedSlotAt(Slot, Vec<XmlAccessPathSegment>, ValueId, bool),
}

#[derive(Clone, Debug)]
enum XmlAccessSource {
    Seed(XmlAccessProvenance),
    Node(XmlAccessNode),
    /// A borrowed place may be materialized only with shared authority.  Keep this distinct
    /// from an ordinary dependency so a later Store/Load cannot regain the owner's Move proof.
    ReadNode(XmlAccessNode),
    Invalid,
}

#[derive(Debug, Default)]
struct XmlAccessEquation {
    // Operation inputs must be initialized before the operation can found a result.
    requires_inputs: bool,
    // Storage joins can have several action-derived seeds. None also permits an
    // independent entry/ordinary-store seed; Some retains each action's own inputs.
    // Each input is also a check. Inputs of a whole check appear all together: the solver
    // looks at this equation again when the check completes, not at each of its inputs.
    seed_inputs: Option<Vec<Vec<XmlAccessNode>>>,
    copied_bits: bool,
    seed: Option<XmlAccessProvenance>,
    dependencies: Vec<XmlAccessNode>,
    read_dependencies: Vec<XmlAccessNode>,
    checks: Vec<(XmlAccessNode, OperandRequirement)>,
    // READ checks of every owned leaf of one value, shared by all equations that need them.
    whole_checks: Vec<Rc<[XmlAccessNode]>>,
    invalid: bool,
    absent: bool,
    require_present: bool,
    guarded_absence: bool,
}

impl XmlAccessEquation {
    /// Checked inputs added after the first `checks` and `whole_checks` entries.
    fn checked_inputs(&self, checks: usize, whole_checks: usize) -> Vec<XmlAccessNode> {
        self.checks.iter().skip(checks).map(|(input, _)| input)
            .chain(self.whole_checks.iter().skip(whole_checks).flat_map(|group| group.iter()))
            .cloned()
            .collect()
    }

    fn extend_checks(&mut self, inputs: XmlAccessEquation) {
        self.checks.extend(inputs.checks);
        self.whole_checks.extend(inputs.whole_checks);
        self.checks.extend(inputs.dependencies.into_iter().map(|source| (source, OperandRequirement::READ)));
    }

    fn produced_access(&self, access: XmlAccessProvenance) -> XmlAccessProvenance {
        if self.copied_bits && matches!(access,
            XmlAccessProvenance::Owned | XmlAccessProvenance::Shared | XmlAccessProvenance::Exclusive)
        {
            XmlAccessProvenance::Owned
        } else {
            access
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OperandRequirement {
    read: bool,
    write: bool,
    exclusive: bool,
    move_value: bool,
    callable: bool,
}

impl OperandRequirement {
    const READ: Self = Self {
        read: true,
        write: false,
        exclusive: false,
        move_value: false,
        callable: false,
    };

    fn is_satisfied_by(self, state: XmlProducerState) -> bool {
        let access = match state {
            XmlProducerState::Present(access) | XmlProducerState::MaybeAbsent(access) => access,
            // A statically inactive option/result/enum leaf has no value on which any capability
            // could be exercised. Its requirement is therefore vacuous; active alternatives still
            // carry and must satisfy the full product.
            XmlProducerState::Absent => return true,
            XmlProducerState::Invalid => return false,
        };
        let (read, write, exclusive, move_value) = match access {
            XmlAccessProvenance::Owned => (true, true, true, true),
            XmlAccessProvenance::Shared => (true, false, false, false),
            XmlAccessProvenance::Exclusive => (true, true, true, false),
            XmlAccessProvenance::Unreadable => (false, true, true, false),
            XmlAccessProvenance::Mixed => {
                (false, false, false, false)
            }
        };
        (!self.read || read)
            && (!self.write || write)
            && (!self.exclusive || exclusive)
            && (!self.move_value || move_value)
            // Callable identity is certified by the node's semantic equation. It remains an
            // orthogonal requirement here so mode capabilities cannot replace that proof.
            && (!self.callable
                || !matches!(
                    access,
                    XmlAccessProvenance::Mixed
                ))
    }
}

/// Compressed adjacency from one node number to a list of numbers.
struct XmlAccessEdges {
    starts: Vec<usize>,
    targets: Vec<usize>,
}

impl XmlAccessEdges {
    fn of(&self, node: usize) -> &[usize] {
        &self.targets[self.starts[node]..self.starts[node + 1]]
    }

    /// Group `(node, target)` pairs by node. Targets keep the order of the pairs.
    fn new(nodes: usize, pairs: &[(usize, usize)]) -> Self {
        let mut starts = vec![0; nodes + 1];
        for (node, _) in pairs {
            starts[node + 1] += 1;
        }
        for node in 0..nodes {
            starts[node + 1] += starts[node];
        }
        let mut next = starts.clone();
        let mut targets = vec![0; pairs.len()];
        for (node, target) in pairs {
            targets[next[*node]] = *target;
            next[*node] += 1;
        }
        Self { starts, targets }
    }
}

/// The state of each equation. An invalid or undetermined node is `Invalid`.
fn solve_xml_access_equations(
    equations: &HashMap<XmlAccessNode, XmlAccessEquation>,
) -> Vec<(&XmlAccessNode, XmlProducerState)> {
    solve_xml_access_states(equations).into_iter()
        .map(|(node, state, invalid)| (node, if invalid { XmlProducerState::Invalid }
            else { state.unwrap_or(XmlProducerState::Invalid) }))
        .collect()
}

fn solve_xml_access_states(
    equations: &HashMap<XmlAccessNode, XmlAccessEquation>,
) -> Vec<(&XmlAccessNode, Option<XmlProducerState>, bool)> {
    fn read_only_access(access: XmlAccessProvenance) -> XmlAccessProvenance {
        match access {
            XmlAccessProvenance::Owned
            | XmlAccessProvenance::Shared
            | XmlAccessProvenance::Exclusive => XmlAccessProvenance::Shared,
            XmlAccessProvenance::Unreadable => XmlAccessProvenance::Unreadable,
            XmlAccessProvenance::Mixed => XmlAccessProvenance::Mixed,
        }
    }

    // A whole check has many inputs and many users. It becomes ready or invalid once.
    struct WholeCheck {
        inputs: Vec<usize>,
        missing: usize,
        invalid: bool,
        parents: Vec<usize>,
    }

    // Paths are hashed only here. Every later phase uses the position of a node in `nodes`.
    // An input without an equation gets the last number. It never becomes ready.
    let nodes = equations.iter().collect::<Vec<_>>();
    let count = nodes.len();
    let ids = nodes.iter().enumerate().map(|(id, (node, _))| (*node, id)).collect::<HashMap<_, _>>();
    let id_of = |node: &XmlAccessNode| ids.get(node).copied().unwrap_or(count);

    // Accesses flow from inputs to parents. `true` marks a read-only edge.
    let mut inputs = Vec::new();
    let mut input_starts = Vec::with_capacity(count + 1);
    let mut check_inputs = Vec::new();
    let mut check_starts = Vec::with_capacity(count + 1);
    let mut whole_checks = Vec::<WholeCheck>::new();
    let mut whole_ids = HashMap::<*const XmlAccessNode, usize>::default();
    let mut equation_wholes = Vec::with_capacity(count);
    for (id, (_, equation)) in nodes.iter().enumerate() {
        input_starts.push(inputs.len());
        inputs.extend(equation.dependencies.iter().map(|input| (id_of(input), false)));
        inputs.extend(equation.read_dependencies.iter().map(|input| (id_of(input), true)));
        check_starts.push(check_inputs.len());
        check_inputs.extend(equation.checks.iter().map(|(input, _)| id_of(input)));
        equation_wholes.push(equation.whole_checks.iter().map(|group| {
            // Groups live in `equations`, so the address is their identity. All empty groups
            // hold alike and may share one.
            let whole = *whole_ids.entry(group.as_ptr()).or_insert_with(|| {
                whole_checks.push(WholeCheck {
                    inputs: group.iter().map(id_of).collect(),
                    missing: group.len(), invalid: false, parents: Vec::new(),
                });
                whole_checks.len() - 1
            });
            whole_checks[whole].parents.push(id);
            whole
        }).collect::<Vec<_>>());
    }
    input_starts.push(inputs.len());
    check_starts.push(check_inputs.len());
    let inputs_of = |id: usize| &inputs[input_starts[id]..input_starts[id + 1]];
    let checks_of = |id: usize| &check_inputs[check_starts[id]..check_starts[id + 1]];
    let reverse = XmlAccessEdges::new(count + 1, &(0..count)
        .flat_map(|id| inputs_of(id).iter().map(move |(input, _)| (*input, id))).collect::<Vec<_>>());
    let check_reverse = XmlAccessEdges::new(count + 1, &(0..count)
        .flat_map(|id| checks_of(id).iter().map(move |input| (*input, id))).collect::<Vec<_>>());
    let whole_reverse = XmlAccessEdges::new(count + 1, &whole_checks.iter().enumerate()
        .flat_map(|(whole, check)| check.inputs.iter().map(move |input| (*input, whole))).collect::<Vec<_>>());

    // Initialization is independent of access. In particular, a Shared call result
    // cannot provide the evidence for its own input or a closure's captured input.
    // Each node becomes ready once: operations require all checked inputs, while
    // storage joins keep independently founded entry/store alternatives available.
    let can_initialize = |id: usize, ready: &[bool], wholes: &[WholeCheck]| {
        let equation = nodes[id].1;
        !equation.invalid
            && (!equation.requires_inputs
                || (checks_of(id).iter().all(|input| ready[*input])
                    && equation_wholes[id].iter().all(|whole| wholes[*whole].missing == 0)))
            && (equation.absent
                || (equation.seed.is_some()
                    && equation.seed_inputs.as_ref().is_none_or(|alternatives| {
                        alternatives
                            .iter()
                            .any(|inputs| inputs.iter().all(|input| ready[id_of(input)]))
                    }))
                || inputs_of(id).iter().any(|(input, _)| ready[*input]))
    };
    let mut initialized = vec![false; count + 1];
    let mut initialization_ready = VecDeque::new();
    for id in 0..count {
        if can_initialize(id, &initialized, &whole_checks) {
            initialized[id] = true;
            initialization_ready.push_back(id);
        }
    }
    while let Some(changed) = initialization_ready.pop_front() {
        let mut completed = Vec::new();
        for whole in whole_reverse.of(changed) {
            whole_checks[*whole].missing -= 1;
            if whole_checks[*whole].missing == 0 { completed.push(*whole); }
        }
        let candidates = reverse.of(changed).iter().chain(check_reverse.of(changed))
            .chain(completed.iter().flat_map(|whole| &whole_checks[*whole].parents));
        for parent in candidates {
            if !initialized[*parent] && can_initialize(*parent, &initialized, &whole_checks) {
                initialized[*parent] = true;
                initialization_ready.push_back(*parent);
            }
        }
    }

    // Presence and access form one monotone finite-height lattice. Do not mix absence into this
    // worklist: an authenticated discriminator projects MaybeAbsent to Present, so feeding a
    // provisional absence through that projection made the former single-state solver oscillate.
    let mut present = vec![None::<XmlAccessProvenance>; count + 1];
    let mut present_ready = VecDeque::new();
    for (id, (_, equation)) in nodes.iter().enumerate() {
        if !equation.invalid && initialized[id]
            && let Some(seed) = equation.seed
        {
            present[id] = Some(equation.produced_access(seed));
            present_ready.push_back(id);
        }
    }
    while let Some(changed) = present_ready.pop_front() {
        for parent in reverse.of(changed) {
            let equation = nodes[*parent].1;
            if equation.invalid {
                continue;
            }
            let next = inputs_of(*parent).iter().fold(equation.seed, |current, (input, read_only)| {
                present[*input].map_or(current, |access| {
                    merge_xml_access(current, if *read_only { read_only_access(access) } else { access })
                })
            });
            if let Some(next) = next.map(|access| equation.produced_access(access))
                && present[*parent] != Some(next)
            {
                present[*parent] = Some(next);
                present_ready.push_back(*parent);
            }
        }
    }

    // With present reachability fixed, absence is a separate monotone boolean fact. An exact
    // guard suppresses absence only when the selected present alternative is known to exist.
    let guarded_present = |id: usize| {
        let equation = nodes[id].1;
        equation.require_present && equation.guarded_absence && present[id].is_some()
    };
    let mut absent = vec![false; count + 1];
    let mut absent_ready = VecDeque::new();
    for (id, (_, equation)) in nodes.iter().enumerate() {
        if !equation.invalid && equation.absent && !guarded_present(id) {
            absent[id] = true;
            absent_ready.push_back(id);
        }
    }
    while let Some(changed) = absent_ready.pop_front() {
        for parent in reverse.of(changed) {
            if !nodes[*parent].1.invalid && !guarded_present(*parent) && !absent[*parent] {
                absent[*parent] = true;
                absent_ready.push_back(*parent);
            }
        }
    }

    let mut values = nodes.iter().enumerate().map(|(id, (_, equation))| {
        if equation.invalid || (equation.require_present && !equation.guarded_absence && absent[id]) {
            return Some(XmlProducerState::Invalid);
        }
        match (present[id], absent[id]) {
            (Some(access), true) => Some(XmlProducerState::MaybeAbsent(access)),
            (Some(access), false) => Some(XmlProducerState::Present(access)),
            (None, true) => Some(XmlProducerState::Absent),
            (None, false) => None,
        }
    }).collect::<Vec<_>>();
    values.push(None);

    // Access propagation intentionally excludes validation-only dependencies. Once both raw
    // reachability phases converge, every such dependency must have produced a total typed state.
    // An unresolved check-only cycle is invalid, and invalidity flows through both edge classes.
    let fails = |id: usize, requirement: OperandRequirement| {
        values[id].is_none_or(|state| !requirement.is_satisfied_by(state))
    };
    for check in &mut whole_checks {
        check.invalid = check.inputs.iter().any(|input| fails(*input, OperandRequirement::READ));
    }
    let mut invalid = (0..count).map(|id| {
        let equation = nodes[id].1;
        equation.invalid
            || !initialized[id]
            || matches!(values[id], None | Some(XmlProducerState::Invalid))
            || (equation.copied_bits && fails(id, OperandRequirement::READ))
            || checks_of(id).iter().zip(&equation.checks)
                .any(|(input, (_, requirement))| fails(*input, *requirement))
            || equation_wholes[id].iter().any(|whole| whole_checks[*whole].invalid)
    }).collect::<Vec<_>>();
    let mut invalid_ready = (0..count).filter(|id| invalid[*id]).collect::<Vec<_>>();
    while let Some(changed) = invalid_ready.pop() {
        let mut failed = Vec::new();
        for whole in whole_reverse.of(changed) {
            if !std::mem::replace(&mut whole_checks[*whole].invalid, true) { failed.push(*whole); }
        }
        let parents = reverse.of(changed).iter().chain(check_reverse.of(changed))
            .chain(failed.iter().flat_map(|whole| &whole_checks[*whole].parents));
        for parent in parents {
            if !std::mem::replace(&mut invalid[*parent], true) {
                invalid_ready.push(*parent);
            }
        }
    }
    nodes.iter().zip(values).zip(invalid).map(|(((node, _), state), invalid)| (*node, state, invalid)).collect()
}

fn xml_mode_requirement(
    program: &Program,
    selected: Ty,
    mode: align_ast::ParamMode,
) -> OperandRequirement {
    let move_value = align_sema::ty_is_move(
        selected,
        &program.structs,
        &program.tuples,
        &program.enums,
        &program.tagged_types,
    );
    let mut requirement = match mode {
        align_ast::ParamMode::ByValue => OperandRequirement {
            read: true,
            move_value,
            ..OperandRequirement::default()
        },
        align_ast::ParamMode::Borrow => OperandRequirement::READ,
        align_ast::ParamMode::BorrowMut => OperandRequirement {
            read: true,
            write: true,
            exclusive: true,
            ..OperandRequirement::default()
        },
        align_ast::ParamMode::Out => OperandRequirement {
            write: true,
            exclusive: true,
            ..OperandRequirement::default()
        },
    };
    requirement.callable = matches!(selected, Ty::Fn(_));
    requirement
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlCallFacts {
    pub params: Vec<Ty>,
    pub modes: Vec<align_ast::ParamMode>,
    pub ret: Ty,
    pub borrow: hir::ReturnBorrowSummary,
    pub region: hir::ReturnRegionSummary,
    pub cleanup: hir::ReturnCleanupAbi,
}

pub fn xml_fn_type_facts(program: &Program, id: u32) -> Option<XmlCallFacts> {
    let definition = program.fn_types.get(id as usize)?;
    Some(XmlCallFacts {
        params: definition
            .params
            .iter()
            .map(|(_, scalar)| scalar_to_ty(*scalar))
            .collect(),
        modes: definition.params.iter().map(|(mode, _)| *mode).collect(),
        ret: definition.ret,
        borrow: definition.return_borrow.clone(),
        region: definition.return_region.clone(),
        cleanup: definition.return_cleanup,
    })
}

/// Compare a callee's declared facts with the facts an indirect call site states.
///
/// Every field but the parameter and result types is an exact ABI fact and stays compared by
/// equality. The types are compared up to source identity for the reason `xml_source_ty_matches`
/// documents: one source type can reach MIR under several nominal ids, so a call site that
/// spells `Holder<fn(i64) -> i64>` with one monomorph and a callee that spells it with another
/// still agree on the type.
fn xml_call_facts_match(program: &Program, actual: &XmlCallFacts, expected: &XmlCallFacts) -> bool {
    // Destructured, not field-accessed: a new `XmlCallFacts` field must be named here or the
    // build fails, so it cannot be silently dropped from this ABI-agreement check.
    let XmlCallFacts { params, modes, ret, borrow, region, cleanup } = actual;
    let XmlCallFacts {
        params: expected_params,
        modes: expected_modes,
        ret: expected_ret,
        borrow: expected_borrow,
        region: expected_region,
        cleanup: expected_cleanup,
    } = expected;
    modes == expected_modes
        && borrow == expected_borrow
        && region == expected_region
        && cleanup == expected_cleanup
        && params.len() == expected_params.len()
        && params
            .iter()
            .zip(expected_params)
            .all(|(&actual, &expected)| xml_source_ty_matches(program, actual, expected))
        && xml_source_ty_matches(program, *ret, *expected_ret)
}

fn xml_signature_matches_facts(
    signature: &crate::FnSignatureFacts,
    facts: &XmlCallFacts,
) -> bool {
    signature.param_modes == facts.modes
        && signature.return_borrow == facts.borrow
        && signature.return_region == facts.region
        && signature.return_cleanup == facts.cleanup
}

/// A closed by-value result domain whose protected leaves need only shared reads.
/// Do not use an empty ownership-leaf inventory as a proof: it also omits raw pointers
/// and mutable numeric slices. Nominal identity and nested callable ABI stay exact.
pub fn xml_shared_string_result(program: &Program, root: Ty) -> bool {
    let mut pending = vec![(root, false)];
    let mut active = HashSet::default();
    let mut complete = HashSet::default();
    let mut has_string = false;
    while let Some((ty, exit)) = pending.pop() {
        if exit {
            active.remove(&ty);
            complete.insert(ty);
            continue;
        }
        if complete.contains(&ty) {
            continue;
        }
        if !active.insert(ty) {
            return false;
        }
        pending.push((ty, true));
        match ty {
            Ty::Str => has_string = true,
            Ty::Unit | Ty::Bool | Ty::Char => {}
            Ty::Int(IntTy {
                bits: 8 | 16 | 32 | 64,
                ..
            })
            | Ty::Float(FloatTy { bits: 32 | 64 }) => {}
            Ty::Struct(id) => {
                let Some(definition) = program.structs.get(id as usize) else {
                    return false;
                };
                pending.extend(definition.fields.iter().map(|field| (field.ty, false)));
            }
            Ty::Tuple(id) => {
                let Some(definition) = program.tuples.get(id as usize) else {
                    return false;
                };
                pending.extend(definition.elems.iter().map(|ty| (scalar_to_ty(*ty), false)));
            }
            Ty::Enum(id) => {
                let Some(definition) = program.enums.get(id as usize) else {
                    return false;
                };
                pending.extend(definition.variants.iter().flat_map(|variant| {
                    variant.payload.iter().map(|ty| (scalar_to_ty(*ty), false))
                }));
            }
            Ty::Option(payload) => pending.push((scalar_to_ty(payload), false)),
            Ty::Result(ok, error) => {
                pending.push((scalar_to_ty(ok), false));
                pending.push((scalar_to_ty(error), false));
            }
            Ty::Tagged(id) => {
                let Some(definition) = program.tagged_types.get(id as usize) else {
                    return false;
                };
                match definition {
                    hir::TaggedType::Option(payload) => {
                        pending.push((scalar_to_ty(*payload), false))
                    }
                    hir::TaggedType::Result(ok, error) => {
                        pending.push((scalar_to_ty(*ok), false));
                        pending.push((scalar_to_ty(*error), false));
                    }
                }
            }
            _ => return false,
        }
    }
    has_string
}

/// Callable storage may join origins. Only shared string results may forget a root.
/// Concrete callable construction and canonical ABI identity remain exact.
pub fn xml_callable_flow_matches(program: &Program, actual: Ty, expected: Ty) -> bool {
    if actual == expected {
        return true;
    }
    let (Ty::Fn(actual), Ty::Fn(expected)) = (actual, expected) else {
        return false;
    };
    if canonical_ty(Ty::Fn(actual), program).is_err()
        || canonical_ty(Ty::Fn(expected), program).is_err()
    {
        return false;
    }
    let (Some(actual), Some(expected)) = (
        xml_fn_type_facts(program, actual),
        xml_fn_type_facts(program, expected),
    ) else {
        return false;
    };
    let roots_fit = |ap: &[u32], ac: &[u32], ep: &[u32], ec: &[u32]| {
        ap.iter().all(|root| ep.binary_search(root).is_ok())
            && ac.iter().all(|root| ec.binary_search(root).is_ok())
    };
    let shared_result = xml_shared_string_result(program, expected.ret);
    let borrow_fits = (shared_result && expected.borrow == hir::ReturnBorrowSummary::None)
        || match (&actual.borrow, &expected.borrow) {
            (hir::ReturnBorrowSummary::None, _) => true,
            (
                hir::ReturnBorrowSummary::Roots {
                    params: ap,
                    captures: ac,
                },
                hir::ReturnBorrowSummary::Roots {
                    params: ep,
                    captures: ec,
                },
            ) => roots_fit(ap, ac, ep, ec),
            _ => false,
        };
    let region_fits = (shared_result && expected.region == hir::ReturnRegionSummary::None)
        || match (&actual.region, &expected.region) {
            (hir::ReturnRegionSummary::None, _) => true,
            (
                hir::ReturnRegionSummary::Roots {
                    params: ap,
                    captures: ac,
                },
                hir::ReturnRegionSummary::Roots {
                    params: ep,
                    captures: ec,
                },
            ) => roots_fit(ap, ac, ep, ec),
            _ => false,
        };
    actual.modes == expected.modes
        && actual.cleanup == expected.cleanup
        && source_tys_match(&actual.params, &expected.params, program).unwrap_or(false)
        && source_ty_matches(actual.ret, expected.ret, program).unwrap_or(false)
        && borrow_fits
        && region_fits
}

pub fn xml_closure_borrow_summary(
    summary: &hir::ReturnBorrowSummary,
    explicit: u32,
    capture_count: u32,
) -> Option<hir::ReturnBorrowSummary> {
    match summary {
        hir::ReturnBorrowSummary::None => Some(hir::ReturnBorrowSummary::None),
        hir::ReturnBorrowSummary::Roots { params, captures } if captures.is_empty() => {
            let mut direct = Vec::new();
            let mut captured = Vec::new();
            for root in params {
                if *root < explicit {
                    direct.push(*root);
                } else {
                    let capture = root.checked_sub(explicit)?;
                    if capture >= capture_count {
                        return None;
                    }
                    captured.push(capture);
                }
            }
            Some(hir::ReturnBorrowSummary::Roots {
                params: direct,
                captures: captured,
            })
        }
        hir::ReturnBorrowSummary::Roots { .. } => None,
    }
}

pub fn xml_closure_region_summary(
    summary: &hir::ReturnRegionSummary,
    explicit: u32,
    capture_count: u32,
) -> Option<hir::ReturnRegionSummary> {
    match summary {
        hir::ReturnRegionSummary::None => Some(hir::ReturnRegionSummary::None),
        hir::ReturnRegionSummary::Roots { params, captures } if captures.is_empty() => {
            let mut direct = Vec::new();
            let mut captured = Vec::new();
            for root in params {
                if *root < explicit {
                    direct.push(*root);
                } else {
                    let capture = root.checked_sub(explicit)?;
                    if capture >= capture_count {
                        return None;
                    }
                    captured.push(capture);
                }
            }
            Some(hir::ReturnRegionSummary::Roots {
                params: direct,
                captures: captured,
            })
        }
        hir::ReturnRegionSummary::Roots { .. } => None,
    }
}

struct XmlCallResult<'a> {
    result: ValueId,
    result_ty: Ty,
    selected_ty: Ty,
    args: &'a [Operand],
    callee: Option<&'a Operand>,
    facts: &'a XmlCallFacts,
    cleanup: Option<ValueId>,
    modes_match: bool,
}

pub fn xml_operand_base_ty(function: &crate::Function, operand: &Operand) -> Option<Ty> {
    Some(match operand {
        Operand::Const(Const::Int(_, ty @ Ty::Int(_)) | Const::Float(_, ty @ Ty::Float(_)))
            if xml_numeric_scalar_ty(*ty) => *ty,
        Operand::Const(Const::Int(..) | Const::Float(..)) => return None,
        Operand::Const(Const::Char(_)) => Ty::Char,
        Operand::Const(Const::Bool(_)) => Ty::Bool,
        Operand::Const(Const::Unit) => Ty::Unit,
        Operand::Value(value) => *function.value_tys.get(*value as usize)?,
        Operand::Arg(index) => {
            let slot = *function.params.get(*index as usize)?;
            *function.slots.get(slot as usize)?
        }
        Operand::BorrowedPlace(place) => place.ty,
        Operand::BorrowedElementPlace(place) => place.element_ty,
        Operand::BorrowedFixedElementPlace(place) => place.ty,
        Operand::BorrowedCleanupArg(_) => Ty::Bool,
    })
}

fn xml_numeric_scalar_ty(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int(IntTy { bits: 8 | 16 | 32 | 64, .. })
            | Ty::Float(FloatTy { bits: 32 | 64 })
    )
}

// A raw borrow-mode argument is a native address. Its entry store binds a slot, and a
// BorrowedPlace reads the value from that slot. It cannot itself be used as a scalar or byte-view value.
fn direct_value_form(function: &Function, operand: &Operand) -> bool {
    match operand {
        Operand::Arg(index) => function.param_modes.get(*index as usize)
            == Some(&align_ast::ParamMode::ByValue),
        Operand::Const(_) | Operand::Value(_) | Operand::BorrowedPlace(_) => true,
        _ => false,
    }
}

fn xml_numeric_vector_shape(ty: Ty) -> Option<(Scalar, u32)> {
    let Ty::Vec(element, lanes @ (2 | 4 | 8 | 16)) = ty else {
        return None;
    };
    xml_numeric_scalar_ty(scalar_to_ty(element)).then_some((element, lanes))
}

/// The source and producer use one closed independent-data graph (Plan182/205).
fn xml_plain_copy_type(program: &Program, root: Ty) -> bool {
    align_sema::independent_copy_type(root, &program.structs, &program.tuples,
        &program.enums, &program.tagged_types)
}

fn xml_option_payload(program: &Program, ty: Ty) -> Option<Ty> {
    match ty {
        Ty::Option(payload) => Some(scalar_to_ty(payload)),
        Ty::Tagged(id) => match program.tagged_types.get(id as usize)? {
            hir::TaggedType::Option(payload) => Some(scalar_to_ty(*payload)),
            hir::TaggedType::Result(..) => None,
        },
        _ => None,
    }
}

fn xml_result_payload(program: &Program, ty: Ty, ok: bool) -> Option<Ty> {
    let (success, failure) = match ty {
        Ty::Result(success, failure) => (success, failure),
        Ty::Tagged(id) => match program.tagged_types.get(id as usize)? {
            hir::TaggedType::Result(success, failure) => (*success, *failure),
            hir::TaggedType::Option(..) => return None,
        },
        _ => return None,
    };
    Some(scalar_to_ty(if ok { success } else { failure }))
}

fn xml_ty_matches_tagged_body(program: &Program, actual: Ty, expected: Ty) -> bool {
    fn tagged_matches(program: &Program, id: u32, body: Ty) -> bool {
        match (program.tagged_types.get(id as usize), body) {
            (Some(hir::TaggedType::Option(payload)), Ty::Option(actual)) => *payload == actual,
            (Some(hir::TaggedType::Result(ok, error)), Ty::Result(actual_ok, actual_error)) => {
                *ok == actual_ok && *error == actual_error
            }
            _ => false,
        }
    }

    actual == expected
        || matches!(expected, Ty::Tagged(id) if tagged_matches(program, id, actual))
        || matches!(actual, Ty::Tagged(id) if tagged_matches(program, id, expected))
}

/// Compare a flowed type with its expected type up to source identity.
///
/// A nominal id does not name a source type on its own. Sema allocates a distinct function type
/// per callable origin so effect inference can separate two `fn(i64) -> i64` values, so a generic
/// record instantiated at them monomorphizes once per origin — `Holder$F0_vi64_i64_bn_rn` and
/// `Holder$F1_vi64_i64_bn_rn` — although every monomorph carries one `source_name` and one
/// id-free definition. MIR then canonicalizes exactly the function types those records differed
/// by, leaving several identical records under distinct ids. Nominal equality therefore rejects
/// an ordinary value flow between two spellings of one source type. The canonical type graph is
/// the compiler's own proof that they are the same type, and `nominal_link_metadata_is_valid`
/// already refused a program whose equal-`source_name` records disagree.
///
/// This widens only the identity predicate a provenance proof is stated over; the producer walk,
/// its founded-initialization proof, and every access requirement stay exactly as they were. A
/// malformed graph fails closed.
fn xml_source_ty_matches(program: &Program, actual: Ty, expected: Ty) -> bool {
    source_ty_matches(actual, expected, program).unwrap_or(false)
}

/// Does a value of type `actual` flow into a place declared `expected`?
///
/// This is the validator's one type-compatibility predicate for an ordinary value flow: a store
/// into a slot, an element or field of one, a call argument, or a produced result. It accepts a
/// nominal monomorph split (`xml_source_ty_matches`) and the callable borrow/region widening
/// (`xml_callable_flow_matches`), and nothing else.
pub fn xml_flow_matches(program: &Program, actual: Ty, expected: Ty) -> bool {
    xml_source_ty_matches(program, actual, expected)
        || xml_callable_flow_matches(program, actual, expected)
}

fn xml_value_flow_matches(program: &Program, actual: Ty, expected: Ty) -> bool {
    xml_ty_matches_tagged_body(program, actual, expected)
        || xml_flow_matches(program, actual, expected)
}

pub fn xml_ty_is_view_retype(actual: Ty, expected: Ty) -> bool {
    let bytes = Scalar::Int(IntTy {
        bits: 8,
        signed: false,
    });
    match (actual, expected) {
        (Ty::Option(actual), Ty::Option(expected)) => {
            xml_ty_is_view_retype(scalar_to_ty(actual), scalar_to_ty(expected))
        }
        (Ty::String, Ty::Str) => true,
        (Ty::String | Ty::Str, Ty::Slice(element)) => element == bytes,
        (Ty::DynArray(actual), Ty::Slice(expected)) => actual == expected,
        // `ctx.headers()` is the request-context pointer retyped as a detached,
        // non-owning header-table view. MIR deliberately represents that zero-cost
        // conversion as `Use`, just like the owned collection-to-view cases above.
        (Ty::HttpRequestCtx, Ty::HttpHeaders | Ty::HttpRequestView)
        | (Ty::HttpRequestView, Ty::HttpHeaders) => true,
        (
            Ty::DynStructArray(actual, Layout::Aos),
            Ty::Slice(Scalar::Struct(expected)),
        ) => actual == expected,
        _ => false,
    }
}

pub fn xml_borrowed_place_ty_is_view_retype(actual: Ty, expected: Ty) -> bool {
    xml_ty_is_view_retype(actual, expected)
        || matches!(
            (actual, expected),
            (Ty::Array(element, _), Ty::Slice(view)) if element == view
        )
}

fn xml_dict_field_ty(program: &Program, id: u32, key: u32, index: u32) -> Option<Ty> {
    if program.structs.get(id as usize)?.fields.get(key as usize)?.ty != Ty::Str {
        return None;
    }
    match index {
        0 => Some(Ty::DynStructArray(id, Layout::Aos)),
        1 => Some(Ty::DynArray(Scalar::Int(IntTy { bits: 64, signed: true }))),
        2 => Some(Ty::DynArray(Scalar::Str)),
        _ => None,
    }
}

/// Physical inline field GEPs traverse ordinary records only; SoA fields are column views.
fn inline_struct_path_ty(program: &Program, id: u32, path: &[u32]) -> Option<Ty> {
    if path.is_empty() { return None; }
    let mut ty = Ty::Struct(id);
    for field in path {
        let Ty::Struct(id) = ty else { return None; };
        ty = program.structs.get(id as usize)?.fields.get(*field as usize)?.ty;
    }
    Some(ty)
}

fn xml_selected_ty(
    program: &Program,
    mut ty: Ty,
    path: &[XmlAccessPathSegment],
) -> Option<Ty> {
    for segment in path {
        ty = match *segment {
            XmlAccessPathSegment::StructField(field) => {
                let id = match ty {
                    Ty::Struct(id) | Ty::Soa(id) => id,
                    _ => return None,
                };
                program
                    .structs
                    .get(id as usize)?
                    .fields
                    .get(field as usize)?
                    .ty
            }
            XmlAccessPathSegment::TupleElement(index) => {
                if let Ty::DictEncoded(id, key) = ty {
                    ty = xml_dict_field_ty(program, id, key, index)?;
                    continue;
                }
                let Ty::Tuple(id) = ty else { return None };
                scalar_to_ty(*program.tuples.get(id as usize)?.elems.get(index as usize)?)
            }
            XmlAccessPathSegment::Element => match ty {
                Ty::DynResponseArray => Ty::HttpResponse,
                Ty::Box(payload)
                | Ty::Array(payload, _)
                | Ty::Slice(payload)
                | Ty::DynArray(payload)
                | Ty::Task(payload)
                | Ty::ArrayBuilder(payload) => scalar_to_ty(payload),
                // One Element step selects one whole vector, mask, fixed array or slice header.
                // Its lanes or items need a further step, exactly as for the builder below.
                Ty::DynSliceArray(payload) => Ty::Slice(align_sema::prim_to_scalar(payload)),
                Ty::DynVecArray(..) | Ty::DynMaskArray(..) | Ty::DynFixedArray(..)
                | Ty::DynFixedStructArray(..) => ty.dyn_aggregate_array_element()?.ty(),
                Ty::VecArrayBuilder(payload, lanes) => Ty::Vec(payload, lanes),
                Ty::MaskArrayBuilder(payload, lanes) => Ty::Mask(payload, lanes),
                Ty::FixedArrayBuilder(payload, length) => Ty::Array(payload, length),
                Ty::FixedStructArrayBuilder(id, length) => Ty::StructArray(id, length),
                Ty::StructArray(id, _) | Ty::DynStructArray(id, _) => Ty::Struct(id),
                _ => return None,
            },
            XmlAccessPathSegment::EnumPayload {
                enum_id,
                variant,
                slot,
            } => {
                if ty != Ty::Enum(enum_id) {
                    return None;
                }
                let payload = program
                    .enums
                    .get(enum_id as usize)?
                    .variants
                    .get(variant as usize)?
                    .payload
                    .get(slot as usize)?;
                scalar_to_ty(*payload)
            }
            XmlAccessPathSegment::OptionSome => xml_option_payload(program, ty)?,
            XmlAccessPathSegment::ResultOk => xml_result_payload(program, ty, true)?,
            XmlAccessPathSegment::ResultErr => xml_result_payload(program, ty, false)?,
        };
    }
    Some(ty)
}

/// Restate a path in the enum ids of the value or slot it selects from. Every construction site
/// of a function value has its own callable type, so one source `Choice<Holder>` can reach a
/// join as several nominal monomorphs. Only an enum that may already flow into the selected
/// one is renamed; variant and payload positions are unchanged.
fn xml_rebase_path(
    program: &Program,
    root: Ty,
    mut path: Vec<XmlAccessPathSegment>,
) -> Vec<XmlAccessPathSegment> {
    if !path.iter().any(|segment| matches!(segment, XmlAccessPathSegment::EnumPayload { .. })) {
        return path;
    }
    let mut ty = root;
    for index in 0..path.len() {
        if let (Ty::Enum(actual), XmlAccessPathSegment::EnumPayload { enum_id, .. }) = (ty, &mut path[index])
            && actual != *enum_id
            && xml_flow_matches(program, ty, Ty::Enum(*enum_id))
        {
            *enum_id = actual;
        }
        let Some(selected) = xml_selected_ty(program, ty, &path[index..=index]) else { break };
        ty = selected;
    }
    path
}

fn xml_inline_array_element(program: &Program, ty: Ty) -> Option<Ty> {
    match ty {
        Ty::Array(element, _) => Some(scalar_to_ty(element)),
        Ty::StructArray(id, _) if program.structs.get(id as usize).is_some() => {
            Some(Ty::Struct(id))
        }
        _ => None,
    }
}

fn http_client_owner_leaf(ty: Ty) -> bool {
    matches!(ty, Ty::HttpClient | Ty::HttpRequest | Ty::Http2Streams | Ty::HttpResponse | Ty::DynResponseArray)
}

fn xml_owned_leaf_paths(
    program: &Program,
    root: Ty,
) -> Option<Vec<(Ty, Vec<XmlAccessPathSegment>)>> {
    xml_access_paths(program, root, false)
}

/// DropPlan identifies owner leaves but deliberately stops at allocating containers.
/// Continue through their payloads: a fresh outer array cannot authorize an inner owner.
fn xml_access_paths(
    program: &Program,
    root: Ty,
    owners: bool,
) -> Option<Vec<(Ty, Vec<XmlAccessPathSegment>)>> {
    let mut leaves = Vec::new();
    let mut owner_types = HashMap::default();
    let mut pending = vec![(root, Vec::new(), Vec::<Ty>::new())];
    while let Some((ty, path, mut ancestors)) = pending.pop() {
        // Zero inline length has no owned element to certify. The whole value still carries
        // its type's Move authority, authenticated through the ordinary root producer below.
        if matches!(ty, Ty::Array(_, 0) | Ty::StructArray(_, 0)) {
            continue;
        }
        if owners {
            let is_owner = if let Some(owner) = owner_types.get(&ty) { *owner } else {
                let plan = align_sema::drop_plan(ty, &program.structs, &program.tuples,
                    &program.enums, &program.tagged_types);
                if !plan.is_valid() { return None; }
                let owner = matches!(plan, align_sema::DropPlan::Leaf(_));
                owner_types.insert(ty, owner);
                owner
            };
            if is_owner { leaves.push((ty, path.clone())); }
            // A Copy view never owns its pointees, even inside an owning record.
            if matches!(ty, Ty::Bitset | Ty::Slice(_) | Ty::Soa(_)) { continue; }
        } else if matches!(ty, Ty::Bitset | Ty::Str | Ty::String | Ty::XmlReader | Ty::Fn(_)
            | Ty::HttpHeaders | Ty::HttpRequestView) || http_client_owner_leaf(ty) {
            leaves.push((ty, path));
            continue;
        }
        let aggregate = matches!(
            ty,
            Ty::Struct(_)
                | Ty::Tuple(_)
                | Ty::DictEncoded(..)
                | Ty::Enum(_)
                | Ty::Option(_)
                | Ty::Result(..)
                | Ty::Tagged(_)
                | Ty::Box(_)
                | Ty::Array(..)
                | Ty::StructArray(..)
                | Ty::DynStructArray(..)
                | Ty::Slice(_)
                | Ty::DynSliceArray(_)
                | Ty::DynArray(_)
                | Ty::DynVecArray(..)
                | Ty::DynMaskArray(..)
                | Ty::DynFixedArray(..)
                | Ty::DynFixedStructArray(..)
                | Ty::Soa(_)
                | Ty::Task(_)
                | Ty::ArrayBuilder(_)
                | Ty::VecArrayBuilder(..)
                | Ty::MaskArrayBuilder(..)
                | Ty::FixedArrayBuilder(..)
                | Ty::FixedStructArrayBuilder(..)
        );
        if aggregate {
            if ancestors.contains(&ty) {
                return None;
            }
            ancestors.push(ty);
        }
        match ty {
            Ty::Struct(id) => {
                let definition = program.structs.get(id as usize)?;
                for (field, definition) in definition.fields.iter().enumerate() {
                    let mut selected = path.clone();
                    selected.push(XmlAccessPathSegment::StructField(u32::try_from(field).ok()?));
                    pending.push((definition.ty, selected, ancestors.clone()));
                }
            }
            Ty::Tuple(id) => {
                let definition = program.tuples.get(id as usize)?;
                for (index, element) in definition.elems.iter().enumerate() {
                    let mut selected = path.clone();
                    selected.push(XmlAccessPathSegment::TupleElement(u32::try_from(index).ok()?));
                    pending.push((scalar_to_ty(*element), selected, ancestors.clone()));
                }
            }
            Ty::DictEncoded(id, key) => {
                for index in 0..3 {
                    let mut selected = path.clone();
                    selected.push(XmlAccessPathSegment::TupleElement(index));
                    pending.push((xml_dict_field_ty(program, id, key, index)?, selected, ancestors.clone()));
                }
            }
            Ty::Enum(enum_id) => {
                let definition = program.enums.get(enum_id as usize)?;
                for (variant, definition) in definition.variants.iter().enumerate() {
                    for (slot, payload) in definition.payload.iter().enumerate() {
                        let mut selected = path.clone();
                        selected.push(XmlAccessPathSegment::EnumPayload {
                            enum_id,
                            variant: u32::try_from(variant).ok()?,
                            slot: u32::try_from(slot).ok()?,
                        });
                        pending.push((scalar_to_ty(*payload), selected, ancestors.clone()));
                    }
                }
            }
            Ty::Option(payload) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::OptionSome);
                pending.push((scalar_to_ty(payload), selected, ancestors));
            }
            Ty::Result(success, failure) => {
                let mut ok = path.clone();
                ok.push(XmlAccessPathSegment::ResultOk);
                pending.push((scalar_to_ty(success), ok, ancestors.clone()));
                let mut error = path;
                error.push(XmlAccessPathSegment::ResultErr);
                pending.push((scalar_to_ty(failure), error, ancestors));
            }
            Ty::Tagged(id) => match program.tagged_types.get(id as usize)? {
                hir::TaggedType::Option(payload) => {
                    let mut selected = path;
                    selected.push(XmlAccessPathSegment::OptionSome);
                    pending.push((scalar_to_ty(*payload), selected, ancestors));
                }
                hir::TaggedType::Result(success, failure) => {
                    let mut ok = path.clone();
                    ok.push(XmlAccessPathSegment::ResultOk);
                    pending.push((scalar_to_ty(*success), ok, ancestors.clone()));
                    let mut error = path;
                    error.push(XmlAccessPathSegment::ResultErr);
                    pending.push((scalar_to_ty(*failure), error, ancestors));
                }
            },
            Ty::Box(payload)
            | Ty::Array(payload, _)
            | Ty::Slice(payload)
            | Ty::DynArray(payload)
            | Ty::Task(payload) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((scalar_to_ty(payload), selected, ancestors));
            }
            Ty::DynSliceArray(_)
            | Ty::DynVecArray(..)
            | Ty::DynMaskArray(..)
            | Ty::DynFixedArray(..)
            | Ty::DynFixedStructArray(..) => {
                let element = [XmlAccessPathSegment::Element];
                let element_ty = xml_selected_ty(program, ty, &element)?;
                let mut selected = path;
                selected.extend(element);
                pending.push((element_ty, selected, ancestors));
            }
            Ty::ArrayBuilder(payload) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((scalar_to_ty(payload), selected, ancestors));
            }
            Ty::VecArrayBuilder(payload, lanes) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((Ty::Vec(payload, lanes), selected, ancestors));
            }
            Ty::MaskArrayBuilder(payload, lanes) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((Ty::Mask(payload, lanes), selected, ancestors));
            }
            Ty::FixedArrayBuilder(payload, length) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((Ty::Array(payload, length), selected, ancestors));
            }
            Ty::FixedStructArrayBuilder(id, length) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((Ty::StructArray(id, length), selected, ancestors));
            }
            Ty::StructArray(id, _) | Ty::DynStructArray(id, _) => {
                let mut selected = path;
                selected.push(XmlAccessPathSegment::Element);
                pending.push((Ty::Struct(id), selected, ancestors));
            }
            Ty::Soa(id) => {
                let definition = program.structs.get(id as usize)?;
                for (field, definition) in definition.fields.iter().enumerate() {
                    let mut selected = path.clone();
                    selected.push(XmlAccessPathSegment::StructField(
                        u32::try_from(field).ok()?,
                    ));
                    pending.push((definition.ty, selected, ancestors.clone()));
                }
            }
            _ => {}
        }
    }
    Some(leaves)
}

fn xml_direct_call_facts(
    program: &Program,
    target: &ProgramCall,
    local_contracts: &HashSet<ProgramCall>,
) -> Option<XmlCallFacts> {
    let mut found = None;
    for function in &program.fns {
        if &function.name != target {
            continue;
        }
        if !local_contracts.contains(target) {
            return None;
        }
        let params = function
            .params
            .iter()
            .map(|slot| function.slots.get(*slot as usize).copied())
            .collect::<Option<Vec<_>>>()?;
        let facts = XmlCallFacts {
            params,
            modes: function.param_modes.clone(),
            ret: function.ret,
            borrow: function.return_borrow.clone(),
            region: function.return_region.clone(),
            cleanup: function.return_cleanup,
        };
        if found.replace(facts).is_some() {
            return None;
        }
    }
    for function in &program.imported_fns {
        if &function.name != target {
            continue;
        }
        if !function.producer_certified {
            return None;
        }
        let facts = XmlCallFacts {
            params: function.params.clone(),
            modes: function.param_modes.clone(),
            ret: function.ret,
            borrow: function.return_borrow.clone(),
            region: function.return_region.clone(),
            cleanup: function.return_cleanup,
        };
        if found.replace(facts).is_some() {
            return None;
        }
    }
    found
}


fn xml_const_element_matches_ty(element: &ConstElem, ty: Ty) -> bool {
    matches!(
        (element, ty),
        (ConstElem::Int(_), Ty::Int(_))
            | (ConstElem::Float(_), Ty::Float(_))
            | (ConstElem::Char(_), Ty::Char)
            | (ConstElem::Bool(_), Ty::Bool)
            | (ConstElem::Str(_), Ty::Str)
    )
}

pub(crate) fn xml_plain_fixed_array_element(element: Scalar) -> bool {
    matches!(
        element,
        Scalar::Int(_) | Scalar::Float(_) | Scalar::Bool | Scalar::Char
    )
}

pub(crate) fn xml_copy_fixed_array_element(element: Scalar) -> bool {
    xml_plain_fixed_array_element(element) || element == Scalar::Str
}

fn xml_fixed_array_load_needs_construction_proof(element: Scalar) -> bool {
    xml_copy_fixed_array_element(element)
        || align_sema::fixed_owned_header_scalar(scalar_to_ty(element)).is_some()
}

/// The existing scalar/header proof also closes complete independent Copy record loads.
fn xml_fixed_construction_shape(program: &Program, ty: Ty) -> Option<(Ty, u32, bool)> {
    match ty {
        Ty::Array(element, length) if xml_fixed_array_load_needs_construction_proof(element) =>
            Some((scalar_to_ty(element), length, xml_copy_fixed_array_element(element))),
        Ty::StructArray(id, length) if align_sema::independent_copy_type(ty,
            &program.structs, &program.tuples, &program.enums, &program.tagged_types) =>
            Some((Ty::Struct(id), length, true)),
        _ => None,
    }
}

/// Struct literals may write a complete nested field or its leaves. Empty records have no
/// initialized bytes. The independent graph check above rejects cycles before this traversal.
fn xml_inline_initialization_paths(program: &Program, element: Ty) -> Option<Vec<Vec<u32>>> {
    let mut leaves = Vec::new();
    let mut pending = vec![(element, Vec::new())];
    while let Some((ty, path)) = pending.pop() {
        if let Ty::Struct(id) = ty {
            for (index, field) in program.structs.get(id as usize)?.fields.iter().enumerate() {
                let mut child = path.clone();
                child.push(u32::try_from(index).ok()?);
                pending.push((field.ty, child));
            }
        } else {
            leaves.push(path);
        }
    }
    Some(leaves)
}

/// Exact native-owner contracts, shared by value and out-slot producer checks.
pub struct NativeOwnerMirContract<'a> {
    pub result: Ty,
    pub outputs: Vec<(Slot, Ty)>,
    operands: Vec<(&'a Operand, Ty, OperandRequirement)>,
    writable_buffers: Vec<&'a Operand>,
    access: XmlAccessProvenance,
}

pub fn fs_tree_output_slots(output: crate::FsTreeOutput) -> Vec<Slot> {
    use crate::FsTreeOutput::*;
    match output {
        None => Vec::new(),
        Owner(slot) | Metadata(slot) | Bytes(slot) | Bool(slot) | I64(slot) => vec![slot],
        CursorNext { entry, present } => vec![entry, present],
    }
}

pub fn native_owner_mir_contract<'a>(
    program: &Program,
    function: &Function,
    value: &'a Rvalue,
) -> Option<NativeOwnerMirContract<'a>> {
    let read = OperandRequirement::READ;
    let write = OperandRequirement {
        write: true,
        exclusive: true,
        ..read
    };
    let consume = OperandRequirement {
        move_value: true,
        ..read
    };
    let i32_ty = Ty::Int(IntTy {
        bits: 32,
        signed: true,
    });
    let i64_ty = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    let bytes = Ty::Slice(Scalar::Int(IntTy {
        bits: 8,
        signed: false,
    }));
    let byte_view = |operand| match xml_operand_base_ty(function, operand) {
        Some(ty @ (Ty::Str | Ty::String)) => ty,
        Some(ty) if ty == bytes => ty,
        _ => Ty::Error,
    };
    let stream_observer = |operand, http2| {
        if http2 {
            return Ty::Http2Streams;
        }
        match xml_operand_base_ty(function, operand) {
            Some(ty @ (Ty::HttpReadStream | Ty::HttpSseStream)) => ty,
            _ => Ty::Error,
        }
    };
    let request_read = |operand| match xml_operand_base_ty(function, operand) {
        Some(ty @ (Ty::HttpRequestCtx | Ty::HttpRequestView)) => ty,
        _ => Ty::Error,
    };
    let mut contract = NativeOwnerMirContract {
        result: Ty::Unit,
        outputs: Vec::new(),
        operands: Vec::new(),
        writable_buffers: Vec::new(),
        access: XmlAccessProvenance::Owned,
    };
    match value {
        Rvalue::CompressStream { kind, reader, writer, numeric, dictionary, .. } => {
            contract.result = i64_ty;
            contract.operands = vec![(reader, Ty::Reader, read), (writer, Ty::Writer, read), (numeric, i64_ty, read)];
            if let Some(dict) = dictionary {
                let expected = if *kind == align_sema::hir::CompressKind::Gzip { Ty::Error } else { byte_view(dict) };
                contract.operands.push((dict, expected, read));
            }
        }
        Rvalue::CompressCompress { kind, data, level, dictionary, out }
        | Rvalue::CompressDecompress { kind, data, max_bytes: level, dictionary, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::Buffer)];
            contract.operands = vec![(data, byte_view(data), read), (level, i64_ty, read)];
            if let Some(dict) = dictionary {
                let expected = if *kind == align_sema::hir::CompressKind::Gzip { Ty::Error } else { byte_view(dict) };
                contract.operands.push((dict, expected, read));
            }
        }
        Rvalue::JsonDocCollect { kind, doc, arena, out } => {
            contract.outputs = vec![(*out, Ty::Slice(kind.element()))];
            contract.operands = vec![(doc, Ty::JsonDoc, read), (arena, Ty::ArenaHandle, read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::BufferTryNew { capacity, fill, alignment, pages, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::Buffer)];
            contract.operands.push((capacity, i64_ty, read));
            if let Some(fill) = fill {
                contract.operands.push((fill, Ty::Int(IntTy { bits: 8, signed: false }), read));
            }
            contract.operands.push((alignment, i64_ty, read));
            contract.operands.push((pages, i32_ty, read));
        }
        Rvalue::BuilderWriteStr(builder, text) => {
            contract.operands = vec![(builder, Ty::Builder, write), (text, Ty::Str, read)];
        }
        Rvalue::BuilderBytes(builder) => {
            contract.result = Ty::Slice(align_sema::Scalar::Int(IntTy { bits: 8, signed: false }));
            contract.operands = vec![(builder, Ty::Builder, read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::BuilderLen(builder) | Rvalue::ArrayBuilderLen(builder) => {
            let owner = if matches!(value, Rvalue::BuilderLen(_)) {
                Ty::Builder
            } else {
                match xml_operand_base_ty(function, builder) {
                    Some(ty) if ty.is_array_builder() => ty,
                    _ => Ty::Error,
                }
            };
            contract.result = i64_ty;
            contract.operands = vec![(builder, owner, read)];
        }
        Rvalue::ArrayBuilderRead { builder, index, elem } => {
            let owner = xml_operand_base_ty(function, builder).filter(|ty|
                align_sema::array_builder_copy_element(*ty, &program.structs, &program.tuples,
                    &program.enums, &program.tagged_types).is_some_and(|element|
                        align_sema::expand_tagged_ty(element, &program.tagged_types)
                            == align_sema::expand_tagged_ty(*elem, &program.tagged_types)))
                .unwrap_or(Ty::Error);
            contract.result = *elem;
            contract.operands = vec![(builder, owner, read), (index, i64_ty, read)];
        }
        Rvalue::BufferCapacity(buffer) => {
            contract.result = i64_ty;
            contract.operands = vec![(buffer, Ty::Buffer, read)];
        }
        Rvalue::BufferPut { buffer, value, scalar, .. } => {
            contract.operands = vec![(buffer, Ty::Buffer, write), (value, *scalar, read)];
        }
        Rvalue::BufferAppend { buffer, data } => {
            contract.operands = vec![(buffer, Ty::Buffer, write), (data, byte_view(data), read)];
        }
        Rvalue::BufferAppendFilled { buffer, length, value } => {
            contract.operands = vec![(buffer, Ty::Buffer, write), (length, i64_ty, read),
                (value, Ty::Int(IntTy { bits: 8, signed: false }), read)];
        }
        Rvalue::FileCreateRw { path, out } | Rvalue::FileOpenRw { path, out }
        | Rvalue::FileOpenRo { path, out, .. } | Rvalue::FileCreateRwExclusive { path, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::File)];
            contract.operands = vec![(path, Ty::Str, read)];
        }
        Rvalue::FileReadAt { file, offset, destination } => {
            contract.result = i64_ty;
            contract.operands = vec![(file, Ty::File, read), (offset, i64_ty, read), (destination, bytes, write)];
        }
        Rvalue::FilePreadInto { file, buffer, destination_offset, length, offset } => {
            contract.result = i64_ty;
            contract.operands = vec![(file, Ty::File, read), (buffer, Ty::Buffer, write),
                (destination_offset, i64_ty, read), (length, i64_ty, read), (offset, i64_ty, read)];
        }
        Rvalue::FileSync(file) => {
            contract.result = i32_ty;
            contract.operands = vec![(file, Ty::File, read)];
        }
        Rvalue::WriterSync(writer) => {
            contract.result = i32_ty;
            contract.operands = vec![(writer, Ty::Writer, read)];
        }
        Rvalue::HttpCtxMethod { ctx } | Rvalue::HttpCtxPath { ctx } => {
            contract.result = Ty::Str;
            contract.operands = vec![(ctx, request_read(ctx), read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::HttpCtxBody { ctx } => {
            contract.result = bytes;
            contract.operands = vec![(ctx, request_read(ctx), read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::HttpCtxUpgradeReady { ctx } => {
            contract.result = i32_ty;
            contract.operands = vec![(ctx, request_read(ctx), read)];
        }
        Rvalue::HttpCtxPeerEof { ctx, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::Bool)];
            contract.operands = vec![(ctx, request_read(ctx), read)];
        }
        Rvalue::StrParseI64 { input, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, i64_ty)];
            contract.operands = vec![(input, Ty::Str, read)];
        }
        Rvalue::ProcessLive { kind, args, out } => {
            contract.result = if kind.shm_constructor() {
                align_sema::process_live::result_type(*kind, &program.structs, &program.enums, &program.tagged_types)
                    .unwrap_or(Ty::Error)
            } else if kind.fallible() { i32_ty } else if out.is_some() { Ty::Unit }
                else if matches!(kind,align_sema::process_live::ProcessLiveKind::ScopeId | align_sema::process_live::ProcessLiveKind::ScopeOwnerId | align_sema::process_live::ProcessLiveKind::ChildId | align_sema::process_live::ProcessLiveKind::SignalNumber | align_sema::process_live::ProcessLiveKind::SealedLen | align_sema::process_live::ProcessLiveKind::ImageLen | align_sema::process_live::ProcessLiveKind::ShmLen) { i64_ty } else { Ty::Unit };
            for (index,(input,operand)) in kind.inputs().iter().zip(args).enumerate() {
                use align_sema::process_live::Input;
                if *input==Input::OutBytes {
                    // An Out buffer proves its writable backing without reading its elements.
                    // The separate shape gate still fixes the exact slice type.
                    contract.writable_buffers.push(operand);
                    continue;
                }
                let actual = xml_operand_base_ty(function,operand).unwrap_or(Ty::Error);
                let expected = match input { Input::Owner(ty) => *ty, Input::Integer => i64_ty,
                    Input::Bool => Ty::Bool, Input::OutBytes => bytes, Input::Readiness | Input::Signal | Input::SignalSet | Input::MemoryKind | Input::Bytes | Input::Argv | Input::Window(_) => actual, Input::Text => Ty::Str };
                let requirement = if let Input::Window(_) = input {
                    xml_mode_requirement(program, expected, align_ast::ParamMode::ByValue)
                } else if kind.consumes(index) { consume } else if index==0 && kind.exclusive() && matches!(input,Input::Owner(_)) { write } else { read };
                contract.operands.push((operand,expected,requirement));
            }
            if let Some(out) = out { contract.outputs.push((*out,function.slots.get(*out as usize).copied().unwrap_or(Ty::Error))); }
        }
        Rvalue::CommandCwd { command, dir } => {
            contract.operands=vec![(command,Ty::Command,write),(dir,Ty::Str,read)];
        }
        Rvalue::CommandTimeout { command, ns } | Rvalue::CommandMaxCapture { command, limit: ns } => {
            contract.operands=vec![(command,Ty::Command,write),(ns,i64_ty,read)];
        }
        Rvalue::CommandEnv { command, name, value } => {
            contract.operands=vec![(command,Ty::Command,write),(name,Ty::Str,read),(value,Ty::Str,read)];
        }
        Rvalue::CommandEnvClear { command } => contract.operands=vec![(command,Ty::Command,write)],
        Rvalue::CommandRun { command, out } | Rvalue::CommandRunBytes { command, out } => {
            contract.result=i32_ty;
            contract.operands=vec![(command,Ty::Command,read)];
            contract.outputs=vec![(*out,if matches!(value,Rvalue::CommandRun { .. }) { Ty::RunOutput } else { Ty::RunBytes })];
        }
        Rvalue::ChildWait { child, out } => {
            contract.result = i32_ty;
            contract.operands.push((child, Ty::Child, write));
            contract.outputs.push((*out, function.slots.get(*out as usize).copied().unwrap_or(Ty::Error)));
        }
        Rvalue::UnixSocket { op, input, out } => {
            contract.result = i32_ty;
            contract.operands.push((input, op.input(), read));
            contract.outputs.push((*out, op.output()));
        }
        Rvalue::SocketObserve { socket, buffer, out } => {
            contract.result = i32_ty;
            let handle = xml_operand_base_ty(function, socket)
                .filter(|ty| align_sema::net::socket_handle(*ty) && (buffer.is_none() || *ty == Ty::UdpSocket))
                .unwrap_or(Ty::Error);
            contract.operands.push((socket, handle, read));
            let name = if let Some(buf) = buffer {
                contract.operands.push((buf, Ty::Buffer, write));
                align_sema::net::DATAGRAM
            } else { align_sema::net::ENDPOINT };
            let record = align_sema::net::record_id(&program.structs, name).map(Ty::Struct).unwrap_or(Ty::Error);
            contract.outputs.push((*out, record));
        }
        Rvalue::FsTree { kind, args, output } => {
            contract.result = i32_ty;
            for (input, operand) in kind.inputs().iter().zip(args) {
                let actual = xml_operand_base_ty(function, operand).unwrap_or(Ty::Error);
                let expected = if align_sema::fs_tree::input_matches(*input, actual, &program.structs) { actual } else { Ty::Error };
                let requirement = if kind.exclusive() && matches!(input, align_sema::fs_tree::Input::Owner(_)) { write } else { read };
                contract.operands.push((operand, expected, requirement));
            }
            contract.outputs = fs_tree_output_slots(*output).into_iter().map(|slot|
                (slot, function.slots.get(slot as usize).copied().unwrap_or(Ty::Error))).collect();
        }
        Rvalue::OsMemory { out, .. } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, i64_ty)];
        }
        Rvalue::OsHost { out } | Rvalue::OsIdentity { out } => {
            // Exact nominal schema is independently certified by validate_host_mir.
            contract.result = i32_ty;
            contract.outputs = vec![(*out, function.slots.get(*out as usize).copied().unwrap_or(Ty::Error))];
        }
        Rvalue::FsCreateDir { path } => {
            contract.result = i32_ty;
            contract.operands = vec![(path, Ty::Str, read)];
        }
        Rvalue::FsIsDir { path, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out,Ty::Bool)];
            contract.operands = vec![(path, Ty::Str, read)];
        }
        Rvalue::CryptoDigestNew => contract.result = Ty::CryptoDigest,
        Rvalue::CryptoDigestUpdate { digest, data } => {
            let data_ty = match xml_operand_base_ty(function, data) {
                Some(Ty::Str) => Ty::Str,
                Some(ty) if ty == bytes => bytes,
                _ => Ty::Error,
            };
            contract.operands = vec![(digest, Ty::CryptoDigest, write), (data, data_ty, read)];
        }
        Rvalue::CryptoDigestFinish(digest) => {
            contract.result = Ty::DynArray(Scalar::Int(IntTy { bits: 8, signed: false }));
            contract.operands = vec![(digest, Ty::CryptoDigest, consume)];
        }
        Rvalue::HttpClient => contract.result = Ty::HttpClient,
        Rvalue::HttpRequest { method, url } => {
            contract.result = Ty::HttpRequest;
            contract.operands = vec![(method, Ty::Str, read), (url, Ty::Str, read)];
        }
        Rvalue::HttpHeader { req, name, value } => {
            contract.operands = vec![
                (req, Ty::HttpRequest, write),
                (name, Ty::Str, read),
                (value, Ty::Str, read),
            ];
        }
        Rvalue::HttpBody { req, data } => {
            contract.operands = vec![(req, Ty::HttpRequest, write), (data, byte_view(data), read)];
        }
        Rvalue::HttpRequestTimeout { req, ns: limit }
        | Rvalue::HttpRequestMaxResponseBodyBytes { req, limit } => {
            contract.operands = vec![(req, Ty::HttpRequest, write), (limit, i64_ty, read)];
        }
        Rvalue::HttpClientTimeout { client, ns: limit }
        | Rvalue::HttpClientMaxResponseBodyBytes { client, limit } => {
            contract.operands = vec![(client, Ty::HttpClient, write), (limit, i64_ty, read)];
        }
        Rvalue::HttpServerMaxRequestBodyBytes { server, limit } => {
            contract.operands = vec![(server, Ty::HttpServer, write), (limit, i64_ty, read)];
        }
        Rvalue::HttpParse { data, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::HttpResponse)];
            contract.operands = vec![(data, byte_view(data), read)];
        }
        Rvalue::HttpRespStatus { resp } => {
            contract.result = i64_ty;
            contract.operands = vec![(resp, Ty::HttpResponse, read)];
        }
        Rvalue::HttpRespBody { resp } => {
            contract.result = bytes;
            contract.operands = vec![(resp, Ty::HttpResponse, read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::HttpRespHeader { resp, name, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::Str)];
            contract.operands = vec![(resp, Ty::HttpResponse, read), (name, Ty::Str, read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::HttpClientGet { client, url, out } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::HttpResponse)];
            contract.operands = vec![(client, Ty::HttpClient, read), (url, Ty::Str, read)];
        }
        Rvalue::HttpClientPost {
            client,
            url,
            body,
            out,
        } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::HttpResponse)];
            contract.operands = vec![
                (client, Ty::HttpClient, read),
                (url, Ty::Str, read),
                (body, byte_view(body), read),
            ];
        }
        Rvalue::HttpClientRequest { client, req, out, .. }
        | Rvalue::HttpClientRequestStream { client, req, out } => {
            use hir::HttpRequestOp;
            let (receiver, access, output) = match value {
                Rvalue::HttpClientRequestStream { .. } => (Ty::HttpClient, read, Ty::HttpReadStream),
                Rvalue::HttpClientRequest { op: HttpRequestOp::OpenHttp2, .. } => (Ty::HttpClient, read, Ty::Http2Streams),
                Rvalue::HttpClientRequest { op: HttpRequestOp::SubmitHttp2, .. } => (Ty::Http2Streams, write, i64_ty),
                _ => (Ty::HttpClient, read, Ty::HttpResponse),
            };
            contract.result = i32_ty;
            contract.outputs = vec![(*out, output)];
            contract.operands = vec![(client, receiver, access), (req, Ty::HttpRequest, consume)];
        }
        Rvalue::HttpReadStreamStatus { stream, info } => {
            let ty = stream_observer(stream, *info != hir::HttpStreamInfo::Status);
            contract.result = if *info == hir::HttpStreamInfo::Http2Ended { Ty::Bool } else { i64_ty };
            contract.operands = vec![(stream, ty, read)];
        }
        Rvalue::HttpReadStreamHeader { stream, name, out, http2 } => {
            let ty = stream_observer(stream, *http2);
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::Str)];
            contract.operands = vec![(stream, ty, read), (name, Ty::Str, read)];
            contract.access = XmlAccessProvenance::Shared;
        }
        Rvalue::HttpReadStreamRead { stream, buffer, out, http2 } => {
            let ty = if *http2 { Ty::Http2Streams } else { Ty::HttpReadStream };
            contract.result = i32_ty;
            contract.outputs = vec![(*out, i64_ty)];
            contract.operands = vec![(stream, ty, write), (buffer, Ty::Buffer, write)];
        }
        Rvalue::HttpTlsClient { views, resume, out } => {
            let valid = views.len() == 5 && views.iter().all(|v| match v {
                Operand::Arg(i) => function.param_modes.get(*i as usize) == Some(&align_ast::ParamMode::ByValue),
                Operand::Value(_) | Operand::BorrowedPlace(_) => true,
                _ => false,
            });
            let flag_valid = match resume {
                Operand::Const(Const::Bool(_)) | Operand::Value(_) | Operand::BorrowedPlace(_) => true,
                Operand::Arg(i) => function.param_modes.get(*i as usize) == Some(&align_ast::ParamMode::ByValue),
                _ => false,
            };
            contract.result = if valid && flag_valid { i32_ty } else { Ty::Error };
            contract.operands.push((resume, Ty::Bool, read));
            contract.outputs.push((*out, Ty::HttpClient));
            for (index, view) in views.iter().enumerate() {
                contract.operands.push((view, if index == 0 { Ty::Str } else { byte_view(view) }, read));
            }
        }
        Rvalue::HttpGetMany {
            client,
            urls,
            max_concurrency,
            out,
        } => {
            contract.result = i32_ty;
            contract.outputs = vec![(*out, Ty::DynResponseArray)];
            contract.operands = vec![
                (client, Ty::HttpClient, read),
                (urls, match xml_operand_base_ty(function, urls) {
                    Some(ty @ (Ty::Array(Scalar::Str, _) | Ty::Slice(Scalar::Str) | Ty::DynArray(Scalar::Str))) => ty,
                    _ => Ty::Error,
                }, read),
                (max_concurrency, i64_ty, read),
            ];
        }
        _ => return None,
    }
    Some(contract)
}

pub(super) fn overlaps_native_scratch(rv: &Rvalue, outputs: &HashSet<Slot>) -> bool {
    // In-place native state and structural base addresses are not out parameters.
    match rv {
        Rvalue::RandNext { rng } | Rvalue::RandRange { rng, .. }
        | Rvalue::RandShuffle { rng, .. } | Rvalue::RandSample { rng, .. } => outputs.contains(rng),
        Rvalue::SoaColumn { base, .. } | Rvalue::GroupAggStr { base, .. }
        | Rvalue::GroupAggMultiStr { base, .. } | Rvalue::GroupAggMultiCols { base, .. }
        | Rvalue::DictEncode { base, .. } | Rvalue::DictField { base, .. } => outputs.contains(base),
        _ => xml_written_slots(rv).iter().any(|(slot, _)| outputs.contains(slot)),
    }
}

fn xml_written_slots(rvalue: &Rvalue) -> Vec<(Slot, XmlAccessProvenance)> {
    use XmlAccessProvenance::{Owned, Shared};

    let owned = |slot| vec![(slot, Owned)];
    match rvalue {
        Rvalue::ProcessLive { out, .. } => out.iter().map(|slot|(*slot,Owned)).collect(),
        Rvalue::SocketObserve { out, .. } | Rvalue::ChildWait { out, .. } | Rvalue::HttpCtxPeerEof { out, .. } => vec![(*out, Owned)],
        Rvalue::FsTree { output, .. } => fs_tree_output_slots(*output).into_iter().map(|slot| (slot, Owned)).collect(),
        Rvalue::JsonDecode { out, .. }
        | Rvalue::JsonDecodeStructArray { out, .. }
        | Rvalue::JsonDecodeUnion { out, .. } => owned(*out),
        Rvalue::JsonDecodeSoa { out, .. } | Rvalue::CsvDecode { out, .. } => {
            vec![(*out, Shared)]
        }
        Rvalue::JsonDoc { out, .. }
        | Rvalue::JsonDocGet { out, .. }
        | Rvalue::JsonDocAt { out, .. }
        | Rvalue::JsonDocAsStr { out, .. }
        | Rvalue::JsonDocKey { out, .. }
        | Rvalue::JsonDocCollect { out, .. }
        | Rvalue::BytesAsStr { out, .. }
        | Rvalue::FsReadFileView { out, .. }
        | Rvalue::FsReadBytesView { out, .. }
        | Rvalue::HttpRespHeader { out, .. }
        | Rvalue::HttpReadStreamHeader { out, .. }
        | Rvalue::HttpCtxHeader { out, .. } => vec![(*out, Shared)],
        Rvalue::JsonScanNext { cursor, row, .. } => {
            vec![(*cursor, Owned), (*row, Shared)]
        }
        Rvalue::HttpSseStreamNext {
            present,
            retry_present,
            retry_ms,
            event,
            data,
            last_event_id,
            ..
        } => vec![
            (*present, Owned),
            (*retry_present, Owned),
            (*retry_ms, Owned),
            (*event, Shared),
            (*data, Shared),
            (*last_event_id, Shared),
        ],
        Rvalue::CryptoArgon2(args) => owned(args.out),
        Rvalue::CryptoPublicKeyFromJwk(args) => owned(args.out),
        Rvalue::CryptoVerify(args) => owned(args.out),
        Rvalue::JsonEncode { out, .. }
        | Rvalue::JsonOwnedDecode { out, .. }
        | Rvalue::JsonDecodeArray { out, .. }
        | Rvalue::StrParseI64 { out, .. }
        | Rvalue::JsonDecodeScalar { out, .. }
        | Rvalue::JsonDocAsScalar { out, .. }
        | Rvalue::FsReadFile { out, .. }
        | Rvalue::FsCreatePrivateTempDir { out, .. }
        | Rvalue::ReaderOpen { out, .. }
        | Rvalue::ReaderOpenBeneath { out, .. }
        | Rvalue::ReaderOpenBeneathSingleLink { out, .. }
        | Rvalue::WriterCreate { out, .. }
        | Rvalue::WriterCreateExclusive { out, .. }
        | Rvalue::WriterCreateExclusiveBeneath { out, .. }
        | Rvalue::CodecEncoderNew { out, .. }
        | Rvalue::FsIsDir { out, .. }
        | Rvalue::OsHost { out }
        | Rvalue::OsIdentity { out }
        | Rvalue::OsMemory { out, .. }
        | Rvalue::FrameInnerJoin { out, .. }
        | Rvalue::FileCreateRw { out, .. }
        | Rvalue::FileOpenRw { out, .. }
        | Rvalue::FileOpenRo { out, .. } | Rvalue::FileCreateRwExclusive { out, .. }
        | Rvalue::FsReadDir { out, .. }
        | Rvalue::DnsResolve { out, .. }
        | Rvalue::TcpConnect { out, .. }
        | Rvalue::TcpListen { out, .. }
        | Rvalue::TcpAccept { out, .. }
        | Rvalue::UnixSocket { out, .. }
        | Rvalue::UdpBind { out, .. }
        | Rvalue::ProcessSpawn { out, .. }
        | Rvalue::EnvGet { out, .. }
        | Rvalue::RegexCompile { out, .. }
        | Rvalue::RegexFind { out, .. }
        | Rvalue::RegexFindAll { out, .. }
        | Rvalue::RegexSplit { out, .. }
        | Rvalue::RegexCaptures { out, .. }
        | Rvalue::CapturesGroup { out, .. }
        | Rvalue::TimeFormat { out, .. }
        | Rvalue::TimeParse { out, .. }
        | Rvalue::BufferTryNew { out, .. }
        | Rvalue::UnicodeNfc { out, .. }
        | Rvalue::EncodingDecode { out, .. }
        | Rvalue::CompressCompress { out, .. }
        | Rvalue::CompressDecompress { out, .. }
        | Rvalue::CryptoHkdf { out, .. }
        | Rvalue::CryptoAead { out, .. }
        | Rvalue::CryptoPrivateKeyFromPem { out, .. }
        | Rvalue::CryptoPublicKeyFromPem { out, .. }
        | Rvalue::CryptoSign { out, .. }
        | Rvalue::RandSeed { out, .. }
        | Rvalue::CliParse { out, .. }
        | Rvalue::CommandRun { out, .. }
        | Rvalue::CommandRunBytes { out, .. }
        | Rvalue::HttpParse { out, .. }
        | Rvalue::HttpClientGet { out, .. }
        | Rvalue::HttpClientPost { out, .. }
        | Rvalue::HttpClientRequest { out, .. }
        | Rvalue::HttpClientRequestStream { out, .. }
        | Rvalue::HttpReadStreamRead { out, .. }
        | Rvalue::HttpTlsClient { out, .. } | Rvalue::HttpGetMany { out, .. }
        | Rvalue::HttpServe { out, .. }
        | Rvalue::HttpAccept { out, .. }
        | Rvalue::HttpRespondStream { out, .. }
        | Rvalue::HttpRespondUpgrade { out, .. } => owned(*out),
        _ => Vec::new(),
    }
}

fn xml_out_producer_result_ty(rvalue: &Rvalue) -> Option<Ty> {
    if xml_written_slots(rvalue).is_empty() {
        return None;
    }
    Some(match rvalue {
        Rvalue::JsonDocGet { .. }
        | Rvalue::JsonDocAt { .. }
        | Rvalue::JsonDocCollect { .. }
        | Rvalue::RandSeed { .. } => Ty::Unit,
        _ => Ty::Int(IntTy {
            bits: 32,
            signed: true,
        }),
    })
}

fn xml_out_producer_operands(rvalue: &Rvalue) -> Vec<&Operand> {
    match rvalue {
        Rvalue::JsonEncode { max_bytes, options, .. } => max_bytes.iter().chain(options.iter()).collect(),
        Rvalue::JsonDecode { input, arena, .. }
        | Rvalue::JsonOwnedDecode { input, arena, .. }
        | Rvalue::JsonDecodeArray { input, arena, .. }
        | Rvalue::JsonDecodeStructArray { input, arena, .. }
        | Rvalue::JsonDecodeUnion { input, arena, .. } => {
            let mut operands = vec![input];
            operands.extend(arena.iter());
            operands
        }
        Rvalue::StrParseI64 { input, .. }
        | Rvalue::JsonDecodeScalar { input, .. }
        | Rvalue::FsReadFile { path: input, .. }
        | Rvalue::FsCreatePrivateTempDir { prefix: input, .. }
        | Rvalue::ReaderOpen { path: input, .. }
        | Rvalue::WriterCreate { path: input, .. }
        | Rvalue::WriterCreateExclusive { path: input, .. }
        | Rvalue::FileCreateRw { path: input, .. }
        | Rvalue::FileOpenRw { path: input, .. }
        | Rvalue::FileOpenRo { path: input, .. } | Rvalue::FileCreateRwExclusive { path: input, .. }
        | Rvalue::FsReadDir { path: input, .. }
        | Rvalue::DnsResolve { host: input, .. }
        | Rvalue::BytesAsStr { bytes: input, .. }
        | Rvalue::EnvGet { name: input, .. }
        | Rvalue::RegexCompile { pattern: input, .. }
        | Rvalue::TimeFormat { ns: input, .. }
        | Rvalue::TimeParse { input, .. }
        | Rvalue::UnicodeNfc { input, .. }
        | Rvalue::EncodingDecode { input, .. }
        | Rvalue::CryptoPrivateKeyFromPem { pem: input, .. }
        | Rvalue::CryptoPublicKeyFromPem { pem: input, .. }
        | Rvalue::CommandRun { command: input, .. }
        | Rvalue::CommandRunBytes { command: input, .. }
        | Rvalue::HttpParse { data: input, .. }
        | Rvalue::HttpAccept { server: input, .. } => vec![input],
        Rvalue::JsonDecodeSoa { input, arena, .. }
        | Rvalue::JsonDoc { input, arena, .. }
        | Rvalue::FsReadFileView {
            path: input, arena, ..
        }
        | Rvalue::FsReadBytesView {
            path: input, arena, ..
        } => vec![input, arena],
        Rvalue::CsvDecode {
            input,
            arena,
            options,
            ..
        } => vec![input, arena, options],
        Rvalue::JsonDocGet { doc, key, .. } => vec![doc, key],
        Rvalue::JsonDocAt { doc, index, .. } | Rvalue::JsonDocKey { doc, index, .. } => {
            vec![doc, index]
        }
        Rvalue::JsonDocAsStr { doc, .. } | Rvalue::JsonDocAsScalar { doc, .. } => vec![doc],
        Rvalue::JsonDocCollect { doc, arena, .. } => vec![doc, arena],
        Rvalue::JsonScanNext { scanner, .. } => vec![scanner],
        Rvalue::ReaderOpenBeneath { root, relative, .. }
        | Rvalue::ReaderOpenBeneathSingleLink { root, relative, .. }
        | Rvalue::WriterCreateExclusiveBeneath { root, relative, .. } => vec![root, relative],
        Rvalue::CodecEncoderNew { rows, .. } => vec![rows],
        Rvalue::FrameInnerJoin {
            left,
            right,
            max_pairs,
            ..
        } => vec![left, right, max_pairs],
        Rvalue::TcpConnect {
            host,
            port,
            timeout_ns,
            ..
        } => vec![host, port, timeout_ns],
        Rvalue::TcpListen { host, port, .. }
        | Rvalue::UdpBind { host, port, .. } => vec![host, port],
        Rvalue::TcpAccept { listener, .. } => vec![listener],
        Rvalue::UnixSocket { input, .. } => vec![input],
        Rvalue::ProcessSpawn { cmd, args, .. } | Rvalue::CliParse { cmd, args, .. } => {
            vec![cmd, args]
        }
        Rvalue::RegexFind {
            regex,
            text,
            start,
            ..
        } => vec![regex, text, start],
        Rvalue::RegexFindAll { regex, text, .. }
        | Rvalue::RegexSplit { regex, text, .. }
        | Rvalue::RegexCaptures { regex, text, .. } => vec![regex, text],
        Rvalue::CapturesGroup { caps, index, .. } => vec![caps, index],
        Rvalue::CompressStream { reader, writer, numeric, dictionary, .. } => {
            let mut inputs = vec![reader, writer, numeric];
            inputs.extend(dictionary.as_ref());
            inputs
        }
        Rvalue::CompressCompress { data, level, dictionary, .. }
        | Rvalue::CompressDecompress { data, max_bytes: level, dictionary, .. } => {
            let mut operands = vec![data, level];
            operands.extend(dictionary.as_ref());
            operands
        }
        Rvalue::CryptoHkdf {
            salt,
            ikm,
            info,
            len,
            ..
        } => vec![salt, ikm, info, len],
        Rvalue::CryptoAead {
            key,
            nonce,
            input,
            aad,
            ..
        } => vec![key, nonce, input, aad],
        Rvalue::CryptoArgon2(args) => vec![
            &args.password,
            &args.salt,
            &args.m_cost,
            &args.t_cost,
            &args.parallelism,
            &args.len,
        ],
        Rvalue::CryptoPublicKeyFromJwk(args) => {
            let mut operands = vec![&args.first];
            operands.extend(args.second.iter());
            operands
        }
        Rvalue::CryptoVerify(args) => vec![&args.key, &args.message, &args.signature],
        Rvalue::CryptoSign { key, message, .. } => vec![key, message],
        Rvalue::RandSeed { seed, .. } => seed.iter().collect(),
        Rvalue::HttpRespHeader { resp, name, .. } => vec![resp, name],
        Rvalue::HttpClientGet { client, url, .. } => vec![client, url],
        Rvalue::HttpClientPost {
            client,
            url,
            body,
            ..
        } => vec![client, url, body],
        Rvalue::HttpClientRequest { client, req, .. }
        | Rvalue::HttpClientRequestStream { client, req, .. } => vec![client, req],
        Rvalue::HttpReadStreamHeader { stream, name, .. } => vec![stream, name],
        Rvalue::HttpReadStreamRead { stream, buffer, .. }
        | Rvalue::HttpSseStreamNext { stream, buffer, .. } => vec![stream, buffer],
        Rvalue::HttpTlsClient { views, resume, .. } => views.iter().chain(std::iter::once(resume)).collect(),
        Rvalue::HttpGetMany {
            client,
            urls,
            max_concurrency,
            ..
        } => vec![client, urls, max_concurrency],
        Rvalue::HttpServe { host, port, .. } => vec![host, port],
        Rvalue::HttpServerMaxRequestBodyBytes { server, limit } => vec![server, limit],
        Rvalue::HttpCtxHeader { ctx, name, .. } => vec![ctx, name],
        Rvalue::HttpRespondStream { ctx, rb, .. }
        | Rvalue::HttpRespondUpgrade { ctx, rb, .. } => vec![ctx, rb],
        _ => Vec::new(),
    }
}

fn xml_array_builder_output(builder: Ty) -> Option<Ty> {
    Some(match builder {
        Ty::ArrayBuilder(Scalar::Struct(id)) => Ty::DynStructArray(id, Layout::Aos),
        Ty::ArrayBuilder(element) => Ty::DynArray(element),
        Ty::VecArrayBuilder(element, lanes) => Ty::DynVecArray(element, lanes),
        Ty::MaskArrayBuilder(element, lanes) => Ty::DynMaskArray(element, lanes),
        Ty::FixedArrayBuilder(element, length) => Ty::DynFixedArray(element, length),
        Ty::FixedStructArrayBuilder(id, length) => Ty::DynFixedStructArray(id, length),
        _ => return None,
    })
}

fn assert_xml_stmt_variant_classified(statement: &Stmt) {
    match statement {
        Stmt::Let(..)
        | Stmt::Store(..)
        | Stmt::StoreField(..)
        | Stmt::StoreIndex(..)
        | Stmt::StoreConstArray { .. }
        | Stmt::PtrStore(..)
        | Stmt::PtrStoreNoalias { .. }
        | Stmt::VecStore { .. }
        | Stmt::StoreElemField(..)
        | Stmt::StoreElemFieldPtr { .. }
        | Stmt::StoreColumn { .. }
        | Stmt::ArenaEnd(..)
        | Stmt::RawFree(..)
        | Stmt::ColumnBatchFinish { .. }
        | Stmt::ColumnBatchDrop { .. }
        | Stmt::RawStore { .. }
        | Stmt::TgWait(..)
        | Stmt::TgEnd(..)
        | Stmt::DropFlagInit(..)
        | Stmt::DropFlagMoveOut { .. }
        | Stmt::NullTupleField(..)
        | Stmt::NullStructField(..)
        | Stmt::NullElemField(..)
        | Stmt::Drop(..)
        | Stmt::DropField(..)
        | Stmt::DropElem(..)
        | Stmt::DropElemField(..)
        | Stmt::BorrowedElementReservation { .. }
        | Stmt::DropValue(..)
        | Stmt::ArrayTruncate { .. } => {}
    }
}

fn xml_owning_buffer_ty(ty: Ty) -> bool {
    matches!(ty, Ty::Box(_) | Ty::DynArray(_) | Ty::DynStructArray(_, Layout::Aos) | Ty::Soa(_)
        | Ty::DynSliceArray(_) | Ty::DynVecArray(..) | Ty::DynMaskArray(..)
        | Ty::DynFixedArray(..) | Ty::DynFixedStructArray(..)
        | Ty::ArrayBuilder(_) | Ty::VecArrayBuilder(..) | Ty::MaskArrayBuilder(..)
        | Ty::FixedArrayBuilder(..) | Ty::FixedStructArrayBuilder(..))
}

/// Final results belong to one immutable function graph and local-contract component.
/// Conditional/invalid results answer exact roots only; they are never internal seeds.
#[derive(Default)]
struct XmlAccessCache {
    /// Whether the function has a value or a slot which is a bitset.
    has_bitset: Option<bool>,
    states: HashMap<XmlAccessNode, XmlProducerState>,
    /// Operands whose owned leaves are all final, present and readable. Their whole check
    /// holds in every later equation.
    readable_operands: HashSet<XmlWholeOperand>,
    #[cfg(test)]
    solved_nodes: usize,
    #[cfg(test)]
    whole_builds: usize,
    /// The distinct whole checks of the last analysis.
    #[cfg(test)]
    distinct_whole_checks: usize,
}

/// An operand whose whole check depends only on the graph, with its expected type.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum XmlWholeOperand {
    Value(ValueId, Ty),
    Arg(u32, Ty),
}

struct XmlAccessAnalyzer<'a> {
    packed_backing: bool,
    checks_packed_headers: bool,
    reuses_results: bool,
    /// Repeat every whole check input by input, as the reference for the shared form.
    #[cfg(test)]
    expands_whole_checks: bool,
    graph: &'a ValidatedProducerGraph<'a>,
    equations: HashMap<XmlAccessNode, XmlAccessEquation>,
    // None records an operand that fails its whole check.
    whole_checks: HashMap<XmlWholeOperand, Option<Rc<[XmlAccessNode]>>>,
    scheduled: HashSet<XmlAccessNode>,
    pending: VecDeque<XmlAccessNode>,
}

impl<'a> XmlAccessAnalyzer<'a> {
    fn new(graph: &'a ValidatedProducerGraph<'a>) -> Self {
        Self {
            graph,
            packed_backing: false,
            reuses_results: false,
            #[cfg(test)]
            expands_whole_checks: false,
            checks_packed_headers: graph.has_bitset(),
            equations: HashMap::default(),
            whole_checks: HashMap::default(),
            scheduled: HashSet::default(),
            pending: VecDeque::new(),
        }
    }

    fn queue(&mut self, mut node: XmlAccessNode) -> XmlAccessSource {
        let function = self.graph.function;
        let (root, path) = match &mut node {
            XmlAccessNode::Value(value, path) | XmlAccessNode::CaptureValue(value, path)
            | XmlAccessNode::BufferValue(value, path) => (function.value_tys.get(*value as usize), path),
            XmlAccessNode::Slot(slot, path) | XmlAccessNode::CaptureSlot(slot, path)
            | XmlAccessNode::BufferSlot(slot, path) | XmlAccessNode::PackedSlotAt(slot, path, ..) => {
                (function.slots.get(*slot as usize), path)
            }
        };
        if let Some(root) = root {
            *path = xml_rebase_path(self.graph.program, *root, std::mem::take(path));
        }
        if self.scheduled.insert(node.clone()) {
            self.pending.push_back(node.clone());
        }
        XmlAccessSource::Node(node)
    }

    fn source(
        &mut self,
        operand: &Operand,
        expected: Ty,
        path: Vec<XmlAccessPathSegment>,
    ) -> XmlAccessSource {
        let Some(base) = xml_operand_base_ty(self.graph.function, operand) else {
            return XmlAccessSource::Invalid;
        };
        let path = xml_rebase_path(self.graph.program, base, path);
        if !xml_selected_ty(self.graph.program, base, &path)
            .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, expected))
        {
            return XmlAccessSource::Invalid;
        }
        match operand {
            Operand::Arg(index) => {
                XmlAccessSource::Seed(xml_argument_access(self.graph.function, *index))
            }
            Operand::Const(_) if path.is_empty() => {
                XmlAccessSource::Seed(XmlAccessProvenance::Owned)
            }
            Operand::Value(value) => self.queue(XmlAccessNode::Value(*value, path)),
            Operand::BorrowedCleanupArg(index)
                if path.is_empty()
                    && self
                        .graph
                        .function
                        .borrow_mut_cleanup_slots
                        .get(*index as usize)
                        .is_some_and(Option::is_some) =>
            {
                XmlAccessSource::Seed(XmlAccessProvenance::Shared)
            }
            Operand::BorrowedPlace(_)
            | Operand::BorrowedElementPlace(_)
            | Operand::BorrowedFixedElementPlace(_)
            | Operand::BorrowedCleanupArg(_)
            | Operand::Const(_) => XmlAccessSource::Invalid,
        }
    }

    /// Pointed-to buffer authority is distinct from both element access and header mutability.
    /// An owning array proves its buffer; a Copy view needs a separate grounded projection.
    fn buffer_node(&mut self, node: XmlAccessNode) -> XmlAccessSource {
        let (root, path) = match &node {
            XmlAccessNode::Value(value, path) => (self.graph.function.value_tys.get(*value as usize), path),
            XmlAccessNode::Slot(slot, path) => (self.graph.function.slots.get(*slot as usize), path),
            _ => return XmlAccessSource::Invalid,
        };
        match root.and_then(|root| xml_selected_ty(self.graph.program, *root, path)) {
            Some(Ty::Bitset | Ty::Slice(_)) => match node {
                XmlAccessNode::Value(value, path) => self.queue(XmlAccessNode::BufferValue(value, path)),
                XmlAccessNode::Slot(slot, path) => self.queue(XmlAccessNode::BufferSlot(slot, path)),
                _ => XmlAccessSource::Invalid,
            },
            Some(ty) if xml_owning_buffer_ty(ty) => match node {
                XmlAccessNode::Value(value, path) => self.queue(XmlAccessNode::BufferValue(value, path)),
                XmlAccessNode::Slot(slot, path) => self.queue(XmlAccessNode::BufferSlot(slot, path)),
                _ => XmlAccessSource::Invalid,
            },
            _ => XmlAccessSource::Invalid,
        }
    }

    fn buffer_parameter(&self, slot: Slot) -> Result<Option<usize>, ()> {
        let mut found = None;
        for (index, parameter) in self.graph.function.params.iter().enumerate() {
            if *parameter == slot && found.replace(index).is_some() { return Err(()); }
        }
        Ok(found)
    }

    fn buffer_source(&mut self, operand: &Operand, path: Vec<XmlAccessPathSegment>) -> XmlAccessSource {
        if let Operand::Arg(index) = operand {
            let Some(slot) = self.graph.function.params.get(*index as usize) else { return XmlAccessSource::Invalid; };
            if self.buffer_parameter(*slot) != Ok(Some(*index as usize)) { return XmlAccessSource::Invalid; }
        }
        let Some(selected) = xml_operand_base_ty(self.graph.function, operand)
            .and_then(|root| xml_selected_ty(self.graph.program, root, &path))
        else { return XmlAccessSource::Invalid; };
        match operand {
            Operand::Value(value) => self.buffer_node(XmlAccessNode::Value(*value, path)),
            Operand::Arg(index) if matches!(selected, Ty::Bitset | Ty::Slice(_)) => {
                // BorrowMut of a Copy slice authenticates its header, not its backing allocation.
                let out = path.is_empty()
                    && self.graph.function.param_modes.get(*index as usize) == Some(&align_ast::ParamMode::Out);
                let packed = self.packed_backing && path.is_empty() && (selected == Ty::Bitset || matches!(selected, Ty::Slice(Scalar::Int(_) | Scalar::Float(_))))
                    && self.graph.function.param_modes.get(*index as usize) == Some(&align_ast::ParamMode::BorrowMut);
                XmlAccessSource::Seed(if out || packed {
                    xml_argument_access(self.graph.function, *index)
                } else { XmlAccessProvenance::Shared })
            }
            Operand::Arg(index) if xml_owning_buffer_ty(selected) => {
                XmlAccessSource::Seed(xml_argument_access(self.graph.function, *index))
            }
            _ => XmlAccessSource::Invalid,
        }
    }

    fn buffer_dependencies(&mut self, equation: &mut XmlAccessEquation, owning: bool) {
        // A seed lost its operand identity in the ordinary equation. It cannot certify a buffer.
        if !owning && equation.seed.is_some() { equation.seed = Some(XmlAccessProvenance::Shared); }
        for node in std::mem::take(&mut equation.dependencies) {
            let source = self.buffer_node(node);
            Self::add_source(equation, source);
        }
        for node in std::mem::take(&mut equation.read_dependencies) {
            let source = match self.buffer_node(node) {
                XmlAccessSource::Node(node) => XmlAccessSource::ReadNode(node),
                source => source,
            };
            Self::add_source(equation, source);
        }
    }

    fn buffer_value_equation(&mut self, value: ValueId, path: Vec<XmlAccessPathSegment>) -> XmlAccessEquation {
        let mut equation = self.value_equation(value, path.clone());
        if equation.invalid || equation.absent { return equation; }
        let selected = self.graph.function.value_tys.get(value as usize)
            .and_then(|root| xml_selected_ty(self.graph.program, *root, &path));
        if let Some(ty) = selected.filter(|ty| xml_owning_buffer_ty(*ty)) {
            let Some(leaves) = (if matches!(ty, Ty::Box(_)) { Some(Vec::new()) }
                else { xml_owned_leaf_paths(self.graph.program, ty) }) else {
                equation.invalid = true;
                return equation;
            };
            for (leaf, tail) in leaves {
                let mut selected = path.clone();
                selected.extend(tail);
                let source = self.source(&Operand::Value(value), leaf, selected);
                Self::add_required_source(&mut equation, source, OperandRequirement::READ);
            }
            // The ordinary graph authenticates shape and every required input. Only this
            // separate buffer lane can turn a fresh arena allocation into writable storage.
            if path.is_empty() && matches!(self.graph.value_definitions.get(value as usize),
                Some(Some(Rvalue::ArenaAlloc { .. } | Rvalue::SoaAlloc { .. })))
            {
                equation.seed = Some(XmlAccessProvenance::Exclusive);
            }
            self.buffer_dependencies(&mut equation, true);
            return equation;
        }
        let Some(Some(definition)) = self.graph.value_definitions.get(value as usize) else {
            equation.invalid = true;
            return equation;
        };
        match (*definition).clone() {
            Rvalue::MakeSlice(slot, _) | Rvalue::MakeFieldSlice(slot, _, _)
                if path.is_empty() =>
            {
                // Keep the ordinary exact inline-layout and initialized-element checks.
                let Ok(parameter) = self.buffer_parameter(slot) else {
                    equation.invalid = true;
                    return equation;
                };
                equation.seed = Some(match parameter {
                    None => XmlAccessProvenance::Owned,
                    Some(index) => match self.graph.function.param_modes.get(index) {
                        Some(align_ast::ParamMode::ByValue) => XmlAccessProvenance::Owned,
                        Some(align_ast::ParamMode::BorrowMut) => XmlAccessProvenance::Exclusive,
                        Some(align_ast::ParamMode::Borrow) => XmlAccessProvenance::Shared,
                        _ => { equation.invalid = true; XmlAccessProvenance::Mixed }
                    },
                });
            }
            Rvalue::MakeFieldSlice(_, _, _) => {
                equation.invalid = true;
            }
            Rvalue::Bitset { op: crate::BitsetOp::View | crate::BitsetOp::Window, operands } => {
                let Some(source) = operands.first() else { equation.invalid = true; return equation; };
                equation.seed = None;
                equation.dependencies.clear();
                equation.read_dependencies.clear();
                let source = self.buffer_source(source, path);
                Self::add_source(&mut equation, source);
            }
            Rvalue::Use(operand)
            | Rvalue::SubSlice { base: operand, .. }
            | Rvalue::BytesView { bytes: operand, .. }
            | Rvalue::SliceAsBytes { slice: operand, .. } => {
                equation.seed = None;
                equation.dependencies.clear();
                equation.read_dependencies.clear();
                let source = self.buffer_source(&operand, path);
                Self::add_source(&mut equation, source);
            }
            Rvalue::Select { a, b, .. } => {
                equation.seed = None;
                equation.dependencies.clear();
                equation.read_dependencies.clear();
                for operand in [&a, &b] {
                    let source = self.buffer_source(operand, path.clone());
                    Self::add_source(&mut equation, source);
                }
            }
            Rvalue::Load(slot) | Rvalue::Field(slot, _) if self.packed_backing => {
                let mut selected = match definition {
                    Rvalue::Field(_, fields) => fields.iter().copied().map(XmlAccessPathSegment::StructField).collect(),
                    _ => Vec::new(),
                };
                selected.extend(path);
                return self.packed_slot_at(slot, selected, value, true);
            }
            Rvalue::ResourceViewFromRaw { .. } if self.packed_backing => {}
            Rvalue::BufferBytes(ref owner) | Rvalue::BuilderBytes(ref owner) if self.packed_backing => {
                if let Some(ty @ (Ty::Buffer | Ty::Builder)) = xml_operand_base_ty(self.graph.function, owner) {
                    let source = self.source(owner, ty, Vec::new());
                    equation.seed = None;
                    Self::add_source(&mut equation, source);
                } else { equation.invalid = true; }
            }
            Rvalue::Load(_) | Rvalue::Field(..) | Rvalue::TupleIndex { .. }
            | Rvalue::MakeTuple { .. } | Rvalue::MakeEnum { .. } | Rvalue::EnumPayload { .. }
            | Rvalue::OptionSome(_) | Rvalue::OptionNone | Rvalue::OptionUnwrap(_)
            | Rvalue::ResultOk(_) | Rvalue::ResultErr(_)
            | Rvalue::ResultUnwrapOk(_) | Rvalue::ResultUnwrapErr(_) => {
                self.buffer_dependencies(&mut equation, false);
            }
            // A Copy return's lifetime roots do not exclude a static-return alternative.
            // Neither a call nor an unrelated producer may mint writable backing here.
            _ => equation.invalid = true,
        }
        equation
    }

    fn buffer_slot_equation(&mut self, slot: Slot, path: Vec<XmlAccessPathSegment>) -> XmlAccessEquation {
        let selected = self.graph.function.slots.get(slot as usize)
            .and_then(|root| xml_selected_ty(self.graph.program, *root, &path));
        if selected.is_some_and(xml_owning_buffer_ty) {
            let mut equation = self.slot_equation(slot, path);
            self.buffer_dependencies(&mut equation, true);
            return equation;
        }
        if !path.is_empty() {
            let mut equation = self.slot_equation(slot, path);
            self.buffer_dependencies(&mut equation, false);
            return equation;
        }
        let mut equation = XmlAccessEquation::default();
        let Some(ty @ (Ty::Bitset | Ty::Slice(_))) = self.graph.function.slots.get(slot as usize).copied() else {
            equation.invalid = true;
            return equation;
        };
        let stores = &self.graph.slot_stores;
        let Some(roots) = stores.roots.get(slot as usize) else {
            equation.invalid = true;
            return equation;
        };
        // A slice slot stores a header. Inline element/field writers cannot initialize it.
        let plain = stores.fields.get(slot as usize).is_some_and(Vec::is_empty)
            && stores.elements.get(slot as usize).is_some_and(Vec::is_empty)
            && stores.element_fields.get(slot as usize).is_some_and(Vec::is_empty)
            && stores.constant_elements.get(slot as usize).is_some_and(Vec::is_empty)
            && stores.producers.get(slot as usize).is_some_and(Vec::is_empty);
        if !plain { equation.invalid = true; }
        let roots = roots.iter().map(|operand| (*operand).clone()).collect::<Vec<_>>();
        let Ok(parameter) = self.buffer_parameter(slot) else {
            equation.invalid = true;
            return equation;
        };
        // Only borrowed slots alias incoming storage in emit_fn. An Out header
        // lives in an alloca and must be grounded by its explicit Arg store.
        if let Some(index) = parameter
            && matches!(self.graph.function.param_modes.get(index), Some(align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut))
            && let Ok(index) = u32::try_from(index)
        {
            let source = self.buffer_source(&Operand::Arg(index), Vec::new());
            Self::add_source(&mut equation, source);
        }
        for operand in roots {
            if xml_operand_base_ty(self.graph.function, &operand) != Some(ty) {
                equation.invalid = true;
                continue;
            }
            let source = self.buffer_source(&operand, Vec::new());
            Self::add_source(&mut equation, source);
        }
        if equation.seed.is_none()
            && equation.dependencies.is_empty()
            && equation.read_dependencies.is_empty()
        {
            equation.invalid = true;
        }
        equation
    }

    fn add_source(equation: &mut XmlAccessEquation, source: XmlAccessSource) {
        match source {
            XmlAccessSource::Seed(access) => {
                equation.seed = merge_xml_access(equation.seed, access);
            }
            XmlAccessSource::Node(node) => equation.dependencies.push(node),
            XmlAccessSource::ReadNode(node) => equation.read_dependencies.push(node),
            XmlAccessSource::Invalid => equation.invalid = true,
        }
    }

    fn add_required_source(
        equation: &mut XmlAccessEquation,
        source: XmlAccessSource,
        requirement: OperandRequirement,
    ) {
        match source {
            XmlAccessSource::Seed(access) => {
                if !requirement.is_satisfied_by(XmlProducerState::Present(access)) {
                    equation.invalid = true;
                }
            }
            XmlAccessSource::Node(node) | XmlAccessSource::ReadNode(node) => {
                equation.checks.push((node, requirement))
            }
            XmlAccessSource::Invalid => equation.invalid = true,
        }
    }

    fn check_source(&mut self, operand: &Operand, expected: Ty) -> XmlAccessSource {
        if xml_operand_base_ty(self.graph.function, operand) != Some(expected) {
            return XmlAccessSource::Invalid;
        }
        match operand {
            Operand::Value(value) => self.queue(XmlAccessNode::Value(*value, Vec::new())),
            Operand::Arg(index) => {
                XmlAccessSource::Seed(xml_argument_access(self.graph.function, *index))
            }
            Operand::Const(_) => XmlAccessSource::Seed(XmlAccessProvenance::Owned),
            Operand::BorrowedCleanupArg(index)
                if self
                    .graph
                    .function
                    .borrow_mut_cleanup_slots
                    .get(*index as usize)
                    .is_some_and(Option::is_some) =>
            {
                XmlAccessSource::Seed(XmlAccessProvenance::Shared)
            }
            Operand::BorrowedPlace(_)
            | Operand::BorrowedElementPlace(_)
            | Operand::BorrowedFixedElementPlace(_)
            | Operand::BorrowedCleanupArg(_) => XmlAccessSource::Invalid,
        }
    }

    fn add_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
        path: Vec<XmlAccessPathSegment>,
    ) {
        // A borrowed descriptor is a read-only place, not an SSA value.  Aggregate extraction
        // (enum/result/option payloads and struct fields) still needs to follow its exact storage
        // path; routing it through `source` would reject every nested Copy read as an invalid
        // transfer.  `read_source` retains the descriptor's cleanup/storage dependency while
        // keeping ownership authority out of the produced value.
        let source = if matches!(operand, Operand::BorrowedPlace(_)) {
            self.read_source(equation, operand, expected, path)
        } else {
            self.source(operand, expected, path)
        };
        Self::add_source(equation, source);
    }

    fn check_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
    ) {
        // Scalar and predicate operations read borrowed descriptors without transferring the
        // underlying owner. Keep the ordinary source path for SSA/argument values, but authenticate
        // a borrowed place through its storage projection and cleanup flag.
        let source = if matches!(operand, Operand::BorrowedPlace(_)) {
            self.read_source(equation, operand, expected, Vec::new())
        } else {
            self.check_source(operand, expected)
        };
        Self::add_required_source(equation, source, OperandRequirement::READ);
    }

    /// Authenticate a read without admitting borrowed descriptors as transferable SSA values.
    /// Selected storage remains a dependency, including later stores and its cleanup flag.
    fn read_source(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
        path: Vec<XmlAccessPathSegment>,
    ) -> XmlAccessSource {
        let Operand::BorrowedPlace(place) = operand else {
            return self.source(operand, expected, path);
        };
        let projection = self.graph.function.slots.get(place.slot as usize)
            .and_then(|root| xml_borrowed_path(self.graph.program, *root, &place.path));
        let Some((stored, mut storage_path)) = projection else {
            return XmlAccessSource::Invalid;
        };
        let selected = xml_selected_ty(self.graph.program, stored, &path);
        if (stored != place.ty && !xml_borrowed_place_ty_is_view_retype(stored, place.ty))
            || !xml_selected_ty(self.graph.program, place.ty, &path)
                .is_some_and(|declared| xml_source_ty_matches(self.graph.program, declared, expected))
            || !selected.is_some_and(|actual| {
                xml_flow_matches(self.graph.program, actual, expected)
                    || xml_ty_is_view_retype(actual, expected)
            })
            || place.cleanup.is_some_and(|cleanup| {
                self.graph.function.slots.get(cleanup as usize) != Some(&Ty::Bool)
            })
        {
            return XmlAccessSource::Invalid;
        }
        if let Some(cleanup) = place.cleanup {
            let cleanup = self.queue(XmlAccessNode::Slot(cleanup, Vec::new()));
            Self::add_required_source(equation, cleanup, OperandRequirement::READ);
        }
        storage_path.extend(path);
        let node = XmlAccessNode::Slot(place.slot, storage_path);
        self.queue(node.clone());
        XmlAccessSource::ReadNode(node)
    }

    fn add_read_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
        path: Vec<XmlAccessPathSegment>,
    ) {
        let source = self.read_source(equation, operand, expected, path);
        Self::add_source(equation, source);
    }

    fn check_read_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
    ) {
        let source = self.read_source(equation, operand, expected, Vec::new());
        Self::add_required_source(equation, source, OperandRequirement::READ);
    }

    /// Authenticate the selected owning header without publishing it as an SSA owner/view.
    fn check_indexed_array_field_read(
        &mut self,
        equation: &mut XmlAccessEquation,
        place: &crate::BorrowedElementPlace,
        view: bool,
    ) {
        let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
        let mut selected_path = vec![XmlAccessPathSegment::Element];
        selected_path.extend(place.field_path.iter().copied()
            .map(XmlAccessPathSegment::StructField));
        if place.field_path.is_empty()
            || !(if view {
                align_sema::indexed_field_view_element(place.element_ty, &self.graph.program.structs,
                    &self.graph.program.tuples, &self.graph.program.enums,
                    &self.graph.program.tagged_types).is_some()
            } else { align_sema::indexed_array_field_has_length(place.element_ty) })
            || !matches!(place.base.ty, Ty::StructArray(..)
                | Ty::DynStructArray(_, Layout::Aos)
                | Ty::Slice(Scalar::Struct(_)))
            || xml_selected_ty(self.graph.program, place.base.ty, &selected_path)
                != Some(place.element_ty)
        {
            equation.invalid = true;
        } else {
            self.check_operand(equation, &place.index, i64_ty);
            if view && matches!(place.base.ty, Ty::StructArray(_, 0)) {
                // The separately authenticated outer guard always traps; no selected storage
                // can be read. A zero-bit inline parent has no construction payload to prove.
                return;
            }
            // Inline storage records individual elements. Heap/slice storage is
            // authenticated by its complete header; an empty inline array has no
            // element producer and its independent bounds guard prevents the read.
            let (mut expected, mut selected_path) = if matches!(place.base.ty,
                Ty::StructArray(_, count) if count != 0)
            {
                (place.element_ty, selected_path)
            } else {
                (place.base.ty, Vec::new())
            };
            if view && matches!(place.base.ty, Ty::StructArray(..)) {
                match place.element_ty {
                    // Empty inline views expose an address, not an element or header load.
                    Ty::Array(_, 0) | Ty::StructArray(_, 0) => return,
                    Ty::Array(element, _) => {
                        expected = scalar_to_ty(element);
                        selected_path.push(XmlAccessPathSegment::Element);
                    }
                    Ty::StructArray(id, _) => {
                        expected = Ty::Struct(id);
                        selected_path.push(XmlAccessPathSegment::Element);
                    }
                    _ => {}
                }
            }
            let source = self.read_source(equation,
                &Operand::BorrowedPlace(Box::new(place.base.clone())),
                expected, selected_path);
            Self::add_required_source(equation, source, OperandRequirement::READ);
        }
    }

    fn check_whole_read_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
    ) {
        let Some(leaves) = xml_owned_leaf_paths(self.graph.program, expected) else {
            equation.invalid = true;
            return;
        };
        if leaves.is_empty() {
            self.check_read_operand(equation, operand, expected);
        } else {
            for (selected, path) in leaves {
                let source = self.read_source(equation, operand, selected, path);
                Self::add_required_source(equation, source, OperandRequirement::READ);
            }
        }
    }

    /// Every equation of a slot repeats the whole check of each store. Build it once per
    /// value and type, so a record with many leaves does not pay for their square.
    fn check_whole_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
    ) {
        let key = match operand {
            Operand::Value(value) => Some(XmlWholeOperand::Value(*value, expected)),
            Operand::Arg(index) => Some(XmlWholeOperand::Arg(*index, expected)),
            _ => None,
        };
        if self.reuses_results
            && key.is_some_and(|key| self.graph.access_cache.borrow().readable_operands.contains(&key))
        {
            return;
        }
        if let Some(whole) = key.and_then(|key| self.whole_checks.get(&key)) {
            equation.invalid |= whole.is_none();
            equation.whole_checks.extend(whole.clone());
            return;
        }
        let Some(leaves) = self.graph.owned_leaf_paths(expected) else {
            equation.invalid = true;
            return;
        };
        if leaves.is_empty() {
            self.check_operand(equation, operand, expected);
            return;
        }
        #[cfg(test)]
        {
            self.graph.access_cache.borrow_mut().whole_builds += 1;
            if self.expands_whole_checks {
                for (selected, path) in leaves.iter() {
                    let source = self.source(operand, *selected, path.clone());
                    Self::add_required_source(equation, source, OperandRequirement::READ);
                }
                return;
            }
        }
        let mut whole = XmlAccessEquation::default();
        for (selected, path) in leaves.iter() {
            let source = self.source(operand, *selected, path.clone());
            Self::add_required_source(&mut whole, source, OperandRequirement::READ);
        }
        let group = (!whole.invalid)
            .then(|| whole.checks.into_iter().map(|(node, _)| node).collect::<Rc<[_]>>());
        equation.invalid |= group.is_none();
        equation.whole_checks.extend(group.clone());
        if let Some(key) = key {
            self.whole_checks.insert(key, group);
        }
    }

    fn check_template_piece(
        &mut self,
        equation: &mut XmlAccessEquation,
        piece: &crate::TemplatePiece,
    ) -> bool {
        let operand_ty = |operand: &Operand| xml_operand_base_ty(self.graph.function, operand);
        if !template_piece_is_type_safe(self.graph.program, self.graph.function, piece) {
            return false;
        }
        let operand = match piece {
            crate::TemplatePiece::Static(_) | crate::TemplatePiece::PopComma => None,
            crate::TemplatePiece::IntHole(operand)
            | crate::TemplatePiece::StrHole(operand)
            | crate::TemplatePiece::JsonStrHole(operand)
            | crate::TemplatePiece::JsonDoc(operand)
            | crate::TemplatePiece::BoolHole(operand)
            | crate::TemplatePiece::CharHole(operand)
            | crate::TemplatePiece::FloatHole(operand)
            | crate::TemplatePiece::OptionField { opt: operand, .. }
            | crate::TemplatePiece::OptionStructField { opt: operand, .. }
            | crate::TemplatePiece::StructArrayField { array: operand, .. }
            | crate::TemplatePiece::ScalarArrayField { array: operand, .. }
            | crate::TemplatePiece::UnionValue { value: operand, .. }
            | crate::TemplatePiece::OwnedJsonRecords { value: operand, .. } => Some(operand),
        };
        if let Some(operand) = operand {
            let Some(expected) = operand_ty(operand) else {
                return false;
            };
            self.check_operand(equation, operand, expected);
        }
        true
    }

    fn load_slot(&self, operand: &Operand) -> Option<Slot> {
        match operand {
            Operand::Arg(index) => self.graph.function.params.get(*index as usize).copied(),
            Operand::Value(value) => match self.graph.value_definitions.get(*value as usize)? {
                Some(Rvalue::Load(slot)) => Some(*slot),
                _ => None,
            },
            _ => None,
        }
    }

    fn batch_plan_guard_matches(&self, result: ValueId, callee: ValueId, plan: &Operand) -> bool {
        let Some(plan_slot) = self.load_slot(plan) else { return false; };
        let function = self.graph.function;
        let Some(block) = function.blocks.iter().find(|block| block.stmts.iter().any(
            |statement| matches!(statement, Stmt::Let(value, _) if *value == result)
        )) else { return false; };
        let position = |block: &Block, value: ValueId| block.stmts.iter().position(
            |statement| matches!(statement, Stmt::Let(id, _) if *id == value)
        );
        let Operand::Value(plan_value) = plan else { return false; };
        let (Some(plan_position), Some(pointer_position), Some(call_position)) =
            (position(block, *plan_value), position(block, callee), position(block, result))
        else { return false; };
        if !(plan_position < pointer_position && pointer_position < call_position) { return false; }
        if block.id == function.entry || block.stmts.iter().any(|statement| {
            matches!(statement, Stmt::Store(slot, _) if *slot == plan_slot)
        }) { return false; }
        let mut predecessors = function.blocks.iter().filter(|candidate| match &candidate.term {
            Term::Goto(target) => *target == block.id,
            Term::Branch(_, yes, no) => *yes == block.id || *no == block.id,
            _ => false,
        });
        let Some(predecessor) = predecessors.next() else { return false; };
        if predecessors.next().is_some() { return false; }
        let Term::Branch(Operand::Value(condition), yes, no) = &predecessor.term else { return false; };
        if *yes != block.id || yes == no { return false; }
        let Some(Some(Rvalue::Call(DirectCall::Program(target), arguments))) =
            self.graph.value_definitions.get(*condition as usize)
        else { return false; };
        let Some(condition_position) = predecessor.stmts.iter().position(
            |statement| matches!(statement, Stmt::Let(value, _) if value == condition)
        ) else { return false; };
        let Some(Operand::Value(guard_plan)) = arguments.first() else { return false; };
        let Some(guard_plan_position) = position(predecessor, *guard_plan) else { return false; };
        target.as_str() == "pkg.db.internal.resource$batch_plan_valid"
            && arguments.len() == 1
            && self.load_slot(&arguments[0]) == Some(plan_slot)
            && guard_plan_position < condition_position
            && !predecessor.stmts[guard_plan_position..].iter().any(|statement| {
                matches!(statement, Stmt::Store(slot, _) if *slot == plan_slot)
            })
            && function.blocks.iter().find(|candidate| candidate.id == *no).is_some_and(|failure| {
                matches!(failure.term, Term::Unreachable)
                    && failure.stmts.iter().any(|statement| matches!(statement,
                        Stmt::Let(_, Rvalue::Call(DirectCall::Runtime(RuntimeKey::ProcessAbort), args)) if args.is_empty()
                    ))
            })
    }

    fn extraction_guard_matches(&self, result: ValueId, operand: &Operand, selected: &XmlAccessPathSegment) -> bool {
        let (count, selected_tag) = match selected {
            XmlAccessPathSegment::OptionSome | XmlAccessPathSegment::ResultOk => (2, 1),
            XmlAccessPathSegment::ResultErr => (2, 0),
            XmlAccessPathSegment::EnumPayload { enum_id, variant, .. } => {
                let Some(count) = self.graph.program.enums.get(*enum_id as usize)
                    .and_then(|definition| u32::try_from(definition.variants.len()).ok())
                else { return false; };
                (count, *variant)
            }
            _ => return false,
        };
        let function = self.graph.function;
        let Some((block, position)) = function.blocks.iter().find_map(|block| {
            block.stmts.iter().position(|statement| matches!(statement,
                Stmt::Let(value, _) if *value == result)).map(|position| (block, position))
        }) else { return false; };
        let same_operand = |candidate: &Operand| match (candidate, operand) {
            (Operand::Value(a), Operand::Value(b)) | (Operand::Arg(a), Operand::Arg(b)) => a == b,
            (Operand::BorrowedPlace(a), Operand::BorrowedPlace(b)) =>
                a.slot == b.slot && a.path == b.path && a.ty == b.ty && a.cleanup == b.cleanup,
            _ => false,
        };
        // A place observes memory again at extraction; unlike SSA, equal identity is not a
        // snapshot. Keep the observation live only across this closed read-only instruction set.
        let preserves_observation = |statements: &[Stmt]| {
            !matches!(operand, Operand::BorrowedPlace(_)) || statements.iter().all(|statement| {
                matches!(statement, Stmt::Let(_, Rvalue::Use(_) | Rvalue::Load(_)
                    | Rvalue::Un(..) | Rvalue::Bin(..) | Rvalue::Select { .. }
                    | Rvalue::OptionIsSome(_) | Rvalue::ResultIsOk(_) | Rvalue::EnumTagEq { .. }))
            })
        };
        if !preserves_observation(&block.stmts[..position]) { return false; }
        let mut pending = vec![(block.id, (0..count).collect::<Vec<_>>() )];
        let mut visited = HashSet::default();
        let mut proved = false;
        while let Some((block, allowed)) = pending.pop() {
            if block == function.entry { return false; }
            if !visited.insert((block, allowed.clone())) { continue; }
            let mut has_predecessor = false;
            for predecessor in &function.blocks {
                let (condition, yes, no) = match &predecessor.term {
                    Term::Branch(condition, yes, no) if *yes == block || *no == block => (Some(condition), *yes, *no),
                    other if crate::byte_ranges::successors(other).contains(&block) => (None, block, block),
                    _ => continue,
                };
                has_predecessor = true;
                let mut allowed = allowed.clone();
                let mut observed_after = 0;
                if yes != no
                    && let Some(Operand::Value(condition)) = condition
                    && function.value_tys.get(*condition as usize) == Some(&Ty::Bool)
                    && self.graph.primary_definitions.get(*condition as usize) == Some(&1)
                    && self.graph.auxiliary_definitions.get(*condition as usize) == Some(&0)
                    && self.graph.duplicate_values.get(*condition as usize) == Some(&false)
                    && let Some(Some(predicate)) = self.graph.value_definitions.get(*condition as usize)
                    && let Some(predicate_position) = predecessor.stmts.iter().position(|statement| matches!(statement,
                        Stmt::Let(value, actual) if value == condition && std::ptr::eq(actual, *predicate)))
                {
                    let tested = match (predicate, selected) {
                        (Rvalue::OptionIsSome(value), XmlAccessPathSegment::OptionSome) if same_operand(value) => Some(1),
                        (Rvalue::ResultIsOk(value), XmlAccessPathSegment::ResultOk | XmlAccessPathSegment::ResultErr) if same_operand(value) => Some(1),
                        (Rvalue::EnumTagEq { enum_id, scrutinee, variant }, XmlAccessPathSegment::EnumPayload { enum_id: expected, .. })
                            if enum_id == expected && same_operand(scrutinee) && *variant < count => Some(*variant),
                        _ => None,
                    };
                    if let Some(tested) = tested {
                        allowed.retain(|tag| (*tag == tested) == (yes == block));
                        observed_after = predicate_position + 1;
                    }
                }
                if allowed.iter().all(|tag| *tag == selected_tag) {
                    if !preserves_observation(&predecessor.stmts[observed_after..]) { return false; }
                    proved = true;
                } else {
                    // Check this complete interval before visited-state reuse. The extraction
                    // prefix and a predicate suffix must never stand in for a loop's full block.
                    if !preserves_observation(&predecessor.stmts) { return false; }
                    pending.push((predecessor.id, allowed));
                }
            }
            if !has_predecessor { return false; }
        }
        proved
    }

    fn query_descriptor_row_matches(&self, descriptor: u32, row: u32) -> bool {
        let program = self.graph.program;
        let Some(definition) = program.structs.get(descriptor as usize) else { return false; };
        let Some(arguments) = definition.name.strip_prefix("pkg.db$query$S") else { return false; };
        let Some((length_text, rest)) = arguments.split_once('_') else { return false; };
        let Ok(length) = length_text.parse::<usize>() else { return false; };
        if length.to_string() != length_text {
            return false;
        }
        let Some(params) = rest.get(..length) else { return false; };
        let Some(row_name) = rest.get(length..).and_then(|tail| tail.strip_prefix('$')) else { return false; };
        let matches_name = |definition: &StructDef, encoded: &str| {
            let direct = format!("S{}_{}", definition.name.len(), definition.name);
            let reconstructed = definition.name.replace(['.', '$'], "_");
            encoded == direct || encoded == format!("S{}_{}", reconstructed.len(), reconstructed)
        };
        program.structs.iter().any(|definition| matches_name(definition, &format!("S{length}_{params}")))
            && program.structs.get(row as usize).is_some_and(|definition| matches_name(definition, row_name))
    }

    fn same_slot_observation(&self, first: &Operand, second: &Operand) -> bool {
        let Some(slot) = self.load_slot(first) else { return false; };
        if self.load_slot(second) != Some(slot) { return false; }
        let function = self.graph.function;
        if matches!(first, Operand::Arg(_)) || matches!(second, Operand::Arg(_)) {
            return function.blocks.iter().flat_map(|block| &block.stmts).all(|statement| {
                !matches!(statement, Stmt::Store(target, source) if *target == slot
                    && !matches!(source, Operand::Arg(index) if function.params.get(*index as usize) == Some(&slot)))
            });
        }
        let (Operand::Value(first), Operand::Value(second)) = (first, second) else { return false; };
        function.blocks.iter().any(|block| {
            let position = |value: ValueId| block.stmts.iter().position(
                |statement| matches!(statement, Stmt::Let(id, _) if *id == value)
            );
            let (Some(first), Some(second)) = (position(*first), position(*second)) else { return false; };
            !block.stmts[first.min(second)..=first.max(second)].iter().any(
                |statement| matches!(statement, Stmt::Store(target, _) if *target == slot)
            )
        })
    }

    // These are the existing checked-HIR native view bridges, not bodyless Align
    // certificates. Their unsafe native preconditions remain caller-owned; they may
    // publish shared Copy views, never an owned string, XML handle, or callable.
    fn native_view_call_matches(&self, result: ValueId, rvalue: &Rvalue) -> bool {
        let Rvalue::RawCall { callee, args, param_tys, ret_ty, signature } = rvalue else { return false; };
        if args.len() != param_tys.len()
            || signature.param_modes != vec![align_ast::ParamMode::ByValue; args.len()]
            || signature.return_cleanup != hir::ReturnCleanupAbi::None
            || args.iter().zip(param_tys).any(|(argument, expected)| {
                xml_operand_base_ty(self.graph.function, argument) != Some(*expected)
            })
            || align_sema::ty_is_move(*ret_ty, &self.graph.program.structs,
                &self.graph.program.tuples, &self.graph.program.enums, &self.graph.program.tagged_types)
            || !xml_owned_leaf_paths(self.graph.program, *ret_ty)
                .is_some_and(|leaves| leaves.iter().all(|(ty, _)| *ty == Ty::Str))
        { return false; }
        let Operand::Value(callee) = callee else { return false; };
        let Some(Some(Rvalue::RawPointerLoad { ptr, offset: Operand::Const(Const::Int(offset, offset_ty)) })) =
            self.graph.value_definitions.get(*callee as usize)
        else { return false; };
        let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
        if *offset_ty != i64_ty || xml_operand_base_ty(self.graph.function, ptr) != Some(Ty::Raw) {
            return false;
        }
        let rooted = signature.return_borrow == hir::ReturnBorrowSummary::Roots { params: vec![1], captures: vec![] }
            && signature.return_region == hir::ReturnRegionSummary::Roots { params: vec![1], captures: vec![] };
        let unrooted = signature.return_borrow == hir::ReturnBorrowSummary::None
            && signature.return_region == hir::ReturnRegionSummary::None;
        if let Some(Ty::ResourceRef(resource)) = param_tys.get(1) {
            let (row, soa) = match ret_ty {
                Ty::Struct(row) => (*row, false),
                Ty::Soa(row) => (*row, true),
                _ => return false,
            };
            let row_borrows = soa || align_sema::ty_may_borrow(*ret_ty, &self.graph.program.structs,
                &self.graph.program.tuples, &self.graph.program.enums, &self.graph.program.tagged_types);
            if !(if row_borrows { rooted } else { unrooted }) { return false; }
            if db_resource_matches_row(self.graph.program, *resource, row, "batch") {
                let expected = if soa { vec![Ty::Raw, Ty::ResourceRef(*resource)] }
                    else { vec![Ty::Raw, Ty::ResourceRef(*resource), i64_ty] };
                return *param_tys == expected && *offset == if soa { 48 } else { 40 }
                    && self.batch_plan_guard_matches(result, *callee, ptr);
            }
            if !soa && *offset == 48 && param_tys == &[Ty::Raw, Ty::ResourceRef(*resource)]
                && db_resource_matches_row(self.graph.program, *resource, row, "rows")
                && let Operand::Value(pointer) = ptr
                && let Some(Some(Rvalue::ResourceRaw { reference, resource: owner })) = self.graph.value_definitions.get(*pointer as usize)
            {
                return *owner == *resource && self.same_slot_observation(reference, &args[1]);
            }
            return false;
        }
        let Operand::Value(pointer) = ptr else { return false; };
        let Some(Some(Rvalue::Field(slot, fields))) = self.graph.value_definitions.get(*pointer as usize) else { return false; };
        let Some(Ty::Struct(descriptor)) = self.graph.function.slots.get(*slot as usize) else { return false; };
        let descriptor_matches = fields.as_slice() == [0] && self.graph.program.structs.get(*descriptor as usize)
            .is_some_and(|definition| definition.name.starts_with("pkg.db$query$")
                && align_sema::static_descriptor_struct_is_valid(definition));
        descriptor_matches && unrooted && match *offset {
            88 => param_tys == &[Ty::Raw] && matches!(ret_ty, Ty::Struct(row)
                if self.query_descriptor_row_matches(*descriptor, *row)),
            96 => param_tys == &[Ty::Int(IntTy { bits: 8, signed: false }), Ty::Int(IntTy { bits: 8, signed: false }), i64_ty]
                && matches!(ret_ty, Ty::Option(Scalar::Struct(id)) if QueryMetaTypes::resolve(self.graph.program)
                    .is_ok_and(|types| types.row == *id)),
            _ => false,
        }
    }

    fn call_roots(
        borrow: &hir::ReturnBorrowSummary,
        region: &hir::ReturnRegionSummary,
    ) -> (Vec<u32>, Vec<u32>) {
        let mut roots = Vec::new();
        let mut captured = Vec::new();
        if let hir::ReturnBorrowSummary::Roots { params, captures } = borrow {
            roots.extend(params.iter().copied());
            captured.extend(captures.iter().copied());
        }
        if let hir::ReturnRegionSummary::Roots { params, captures } = region {
            roots.extend(params.iter().copied());
            captured.extend(captures.iter().copied());
        }
        roots.sort_unstable();
        roots.dedup();
        captured.sort_unstable();
        captured.dedup();
        (roots, captured)
    }

    /// Follow exactly the ordinary callable producer edges, with the same shape and sibling
    /// checks, then select returned captures from each producer's own validated environment.
    /// Keeping the projection on the worklist closes copied, stored, and control-joined callees
    /// without recursively walking cyclic callable/slot graphs.
    fn capture_equation(
        &mut self,
        node: XmlAccessNode,
    ) -> XmlAccessEquation {
        let (selected, captured, mut equation) = match &node {
            XmlAccessNode::Value(value, path) => {
                let selected = self.graph.function.value_tys.get(*value as usize)
                    .and_then(|ty| xml_selected_ty(self.graph.program, *ty, path));
                let captured = if path.is_empty() {
                    match self.graph.value_definitions.get(*value as usize) {
                        Some(Some(Rvalue::Closure { captures, capture_tys, signature, .. })) => {
                            let (_, roots) = Self::call_roots(&signature.return_borrow, &signature.return_region);
                            Some(roots.into_iter().map(|capture| {
                                captures.get(capture as usize).zip(capture_tys.get(capture as usize))
                                    .map(|(operand, ty)| (operand.clone(), *ty))
                            }).collect::<Option<Vec<_>>>())
                        }
                        Some(Some(Rvalue::FnAddr { .. })) => Some(Some(Vec::new())),
                        _ => None,
                    }
                } else { None };
                (selected, captured, self.value_equation(*value, path.clone()))
            }
            XmlAccessNode::Slot(slot, path) => {
                let selected = self.graph.function.slots.get(*slot as usize)
                    .and_then(|ty| xml_selected_ty(self.graph.program, *ty, path));
                (selected, None, self.slot_equation(*slot, path.clone()))
            }
            XmlAccessNode::CaptureValue(..) | XmlAccessNode::CaptureSlot(..)
                | XmlAccessNode::BufferValue(..) | XmlAccessNode::BufferSlot(..) | XmlAccessNode::PackedSlotAt(..) => {
                return XmlAccessEquation { invalid: true, ..XmlAccessEquation::default() };
            }
        };
        if !matches!(selected, Some(Ty::Fn(_))) {
            equation.invalid = true;
            return equation;
        }
        let callable = self.queue(node);
        Self::add_required_source(&mut equation, callable, OperandRequirement {
            read: true,
            callable: true,
            ..OperandRequirement::default()
        });
        if let Some(captured) = captured {
            equation.seed = None;
            equation.dependencies.clear();
            equation.read_dependencies.clear();
            if let Some(captured) = captured {
                if captured.is_empty() { equation.seed = Some(XmlAccessProvenance::Owned); }
                for (operand, ty) in captured {
                    self.add_operand(&mut equation, &operand, ty, Vec::new());
                }
            } else {
                equation.invalid = true;
            }
            return equation;
        }
        // An opaque parameter capability does not authenticate an environment.
        // Every reaching producer must validate its own returned captures.
        if equation.seed.is_some()
            || (equation.dependencies.is_empty()
                && equation.read_dependencies.is_empty()
                && !equation.absent)
        {
            equation.invalid = true;
        }
        equation.seed = None;
        for dependency in std::mem::take(&mut equation.dependencies) {
            let source = match dependency {
                XmlAccessNode::Value(value, path) => {
                    self.queue(XmlAccessNode::CaptureValue(value, path))
                }
                XmlAccessNode::Slot(slot, path) => {
                    self.queue(XmlAccessNode::CaptureSlot(slot, path))
                }
                XmlAccessNode::CaptureValue(..) | XmlAccessNode::CaptureSlot(..)
                | XmlAccessNode::BufferValue(..) | XmlAccessNode::BufferSlot(..) | XmlAccessNode::PackedSlotAt(..) => {
                    XmlAccessSource::Invalid
                }
            };
            Self::add_source(&mut equation, source);
        }
        for dependency in std::mem::take(&mut equation.read_dependencies) {
            let source = match dependency {
                XmlAccessNode::Value(value, path) => {
                    let node = XmlAccessNode::CaptureValue(value, path);
                    self.queue(node.clone());
                    XmlAccessSource::ReadNode(node)
                }
                XmlAccessNode::Slot(slot, path) => {
                    let node = XmlAccessNode::CaptureSlot(slot, path);
                    self.queue(node.clone());
                    XmlAccessSource::ReadNode(node)
                }
                XmlAccessNode::CaptureValue(..)
                | XmlAccessNode::CaptureSlot(..)
                | XmlAccessNode::BufferValue(..)
                | XmlAccessNode::BufferSlot(..) | XmlAccessNode::PackedSlotAt(..) => XmlAccessSource::Invalid,
            };
            Self::add_source(&mut equation, source);
        }
        equation
    }

    /// Copy projections are value arguments, but their canonical descriptor is not an SSA value.
    /// Keep their complete storage proof in this worklist, including writes after parameter entry.
    fn check_copy_place(
        &mut self,
        equation: &mut XmlAccessEquation,
        place: &crate::BorrowedPlace,
        expected: Ty,
    ) -> Vec<XmlAccessNode> {
        let projection = self.graph.function.slots.get(place.slot as usize)
            .and_then(|root| xml_borrowed_path(self.graph.program, *root, &place.path));
        let Some((stored, storage_path)) = projection else {
            equation.invalid = true;
            return Vec::new();
        };
        let view_retype = xml_borrowed_place_ty_is_view_retype(stored, expected);
        // `expected` is the callee's parameter type while `place.ty`/`stored` come from the
        // caller's slot, so this is exactly the cross-origin pair a monomorph split produces.
        // A Copy carrier splits too: `Ty::Fn` is a Copy leaf, so `Holder<fn(i64) -> i64>` with
        // no owned leaf beside it still reaches MIR under several ids.
        if place.cleanup.is_some()
            || !xml_source_ty_matches(self.graph.program, place.ty, expected)
            || (!xml_source_ty_matches(self.graph.program, stored, expected) && !view_retype)
            || align_sema::ty_is_move(
                expected,
                &self.graph.program.structs,
                &self.graph.program.tuples,
                &self.graph.program.enums,
                &self.graph.program.tagged_types,
            )
        {
            equation.invalid = true;
            return Vec::new();
        }
        let Some(leaves) = xml_owned_leaf_paths(self.graph.program, stored) else {
            equation.invalid = true;
            return Vec::new();
        };
        let paths = if leaves.is_empty() {
            vec![Vec::new()]
        } else {
            leaves.into_iter().map(|(_, path)| path).collect()
        };
        let mut sources = Vec::with_capacity(paths.len());
        for path in paths {
            let mut selected = storage_path.clone();
            selected.extend(path);
            let node = XmlAccessNode::Slot(place.slot, selected);
            let source = self.queue(node.clone());
            Self::add_required_source(equation, source, OperandRequirement::READ);
            sources.push(node);
        }
        sources
    }

    fn add_call_result(
        &mut self,
        equation: &mut XmlAccessEquation,
        call: XmlCallResult<'_>,
    ) {
        let XmlCallResult {
            result,
            result_ty,
            selected_ty,
            args,
            callee,
            facts,
            cleanup,
            modes_match,
        } = call;
        let argument_types_match = args.len() == facts.params.len()
            && facts.modes.len() == facts.params.len()
            && args
                .iter()
                .zip(&facts.params)
                .all(|(operand, expected)| {
                    xml_operand_base_ty(self.graph.function, operand)
                        .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, *expected))
                });
        let cleanup_matches = match (cleanup, facts.cleanup) {
            (None, hir::ReturnCleanupAbi::None) => true,
            (Some(cleanup), hir::ReturnCleanupAbi::DynamicBit) => {
                cleanup != result
                    && self.graph.function.value_tys.get(cleanup as usize) == Some(&Ty::Bool)
                    && self.graph.primary_definitions.get(cleanup as usize) == Some(&0)
                    && self.graph.auxiliary_definitions.get(cleanup as usize) == Some(&1)
            }
            _ => false,
        };
        let (roots, captures) = Self::call_roots(&facts.borrow, &facts.region);
        if !argument_types_match
            || !modes_match
            || !xml_source_ty_matches(self.graph.program, facts.ret, result_ty)
            || !cleanup_matches
            || roots.iter().any(|root| *root as usize >= args.len())
            || (!captures.is_empty() && callee.is_none())
        {
            equation.invalid = true;
            return;
        }
        let mut copy_place_sources = HashMap::default();
        for (index, ((argument, expected), mode)) in args.iter().zip(&facts.params).zip(&facts.modes).enumerate() {
            if *mode == align_ast::ParamMode::Out
                && xml_owned_leaf_paths(self.graph.program, *expected).is_none_or(|leaves| !leaves.is_empty())
            {
                let source = self.buffer_source(argument, Vec::new());
                Self::add_required_source(equation, source, OperandRequirement {
                    write: true, exclusive: true, ..OperandRequirement::default()
                });
                continue;
            }
            if let (Operand::BorrowedPlace(place), align_ast::ParamMode::ByValue) = (argument, mode) {
                let sources = self.check_copy_place(equation, place, *expected);
                copy_place_sources.insert(index, sources);
                continue;
            }
            let canonical_borrow = matches!(
                argument,
                Operand::BorrowedPlace(_)
                    | Operand::BorrowedElementPlace(_)
                    | Operand::BorrowedFixedElementPlace(_)
            ) && matches!(
                mode,
                align_ast::ParamMode::Borrow
                    | align_ast::ParamMode::BorrowMut
                    | align_ast::ParamMode::Out
            );
            if !canonical_borrow {
                self.check_whole_operand(equation, argument, *expected);
            }
        }
        if callee.is_some() && selected_ty == Ty::Str
            && xml_shared_string_result(self.graph.program, facts.ret)
        {
            // An empty function-value summary can mean an opaque target. Even a
            // populated summary may contain an empty alternative. Authenticate the
            // invocation above, then publish only shared access without inspecting an
            // opaque capture environment. Writable backing has its own buffer proof.
            equation.seed = merge_xml_access(equation.seed, XmlAccessProvenance::Shared);
            return;
        }
        let mut captured_sources = Vec::new();
        if !captures.is_empty() {
            let source = match callee {
                Some(Operand::Value(value)) => {
                    self.queue(XmlAccessNode::CaptureValue(*value, Vec::new()))
                }
                _ => XmlAccessSource::Invalid,
            };
            Self::add_required_source(equation, source.clone(), OperandRequirement::READ);
            captured_sources.push(source);
        }
        if matches!(selected_ty, Ty::String | Ty::XmlReader) {
            if facts.cleanup != hir::ReturnCleanupAbi::DynamicBit {
                equation.invalid = true;
            } else {
                equation.seed = merge_xml_access(equation.seed, XmlAccessProvenance::Owned);
            }
            return;
        }
        // A returned Move carrier owns its shell even when that shell retains a region
        // dependency on an argument (for example, a DB cursor borrowing its connection).
        // Selected Copy views still follow their input roots below; lifetime dependence
        // must not downgrade the new owner's transfer or exclusive-borrow authority.
        if (roots.is_empty() && captured_sources.is_empty()) || align_sema::ty_is_move(
            selected_ty,
            &self.graph.program.structs,
            &self.graph.program.tuples,
            &self.graph.program.enums,
            &self.graph.program.tagged_types,
        ) {
            equation.seed = merge_xml_access(equation.seed, XmlAccessProvenance::Owned);
            return;
        }
        for source in captured_sources {
            Self::add_source(equation, source);
        }
        for root in roots {
            let Some((operand, expected)) = args.get(root as usize).zip(facts.params.get(root as usize)) else {
                equation.invalid = true;
                return;
            };
            match facts.modes.get(root as usize) {
                Some(align_ast::ParamMode::Borrow) => Self::add_source(
                    equation,
                    XmlAccessSource::Seed(XmlAccessProvenance::Shared),
                ),
                Some(align_ast::ParamMode::BorrowMut) => Self::add_source(
                    equation,
                    XmlAccessSource::Seed(XmlAccessProvenance::Exclusive),
                ),
                Some(align_ast::ParamMode::Out) => Self::add_source(
                    equation,
                    XmlAccessSource::Seed(xml_parameter_access(*expected, align_ast::ParamMode::Out)),
                ),
                Some(align_ast::ParamMode::ByValue) => {
                    if matches!(operand, Operand::BorrowedPlace(_)) {
                        // A rooted view must have an independently founded source, exactly like
                        // an ordinary ByValue SSA argument. A check-only edge plus a new seed
                        // would let an uninitialized call/slot cycle authenticate itself.
                        if let Some(sources) = copy_place_sources.get(&(root as usize)) {
                            equation.dependencies.extend(sources.iter().cloned());
                        } else {
                            equation.invalid = true;
                        }
                    } else {
                        self.add_operand(equation, operand, *expected, Vec::new());
                    }
                }
                None => equation.invalid = true,
            }
        }
    }

    fn same_operand(left: &Operand, right: &Operand) -> bool {
        matches!((left, right),
            (Operand::Value(a), Operand::Value(b)) | (Operand::Arg(a), Operand::Arg(b)) if a == b)
            || matches!((left, right),
                (Operand::Const(Const::Int(a, at)), Operand::Const(Const::Int(b, bt)))
                    if a == b && at == bt)
    }

    /// Authenticate the allocation count behind a caller-owned runtime output buffer. Merely
    /// proving that the pointer has the expected scalar type does not prove that the runtime may
    /// write its declared bound through it.
    fn heap_buffer_capacity_matches(&self, output: &Operand, bound: &Operand) -> bool {
        let Operand::Value(output) = output else { return false; };
        matches!(
            self.graph.value_definitions.get(*output as usize),
            Some(Some(Rvalue::HeapAllocBuf { count, .. }))
                if Self::same_operand(count, bound)
        )
    }

    fn heap_buffer_capacity_matches_slice_len(
        &self,
        output: &Operand,
        source: &Operand,
    ) -> bool {
        let Operand::Value(output) = output else { return false; };
        let Some(Some(Rvalue::HeapAllocBuf { count: Operand::Value(count), .. })) =
            self.graph.value_definitions.get(*output as usize)
        else { return false; };
        matches!(
            self.graph.value_definitions.get(*count as usize),
            Some(Some(Rvalue::SliceLen(actual))) if self.same_runtime_row_count(actual, source)
        )
    }

    fn same_runtime_row_count(&self, left: &Operand, right: &Operand) -> bool {
        if Self::same_operand(left, right) {
            return true;
        }
        let (Operand::Value(left), Operand::Value(right)) = (left, right) else {
            return false;
        };
        let dictionary_field = |value: ValueId| match self
            .graph
            .value_definitions
            .get(value as usize)
        {
            Some(Some(Rvalue::DictField { base, idx })) => Some((*base, *idx)),
            _ => None,
        };
        matches!(
            (dictionary_field(*left), dictionary_field(*right)),
            (Some((left_base, left_field)), Some((right_base, right_field)))
                if left_base == right_base
                    && matches!((left_field, right_field), (0, 1) | (1, 0))
        )
    }

    fn heap_buffer_capacity_matches_slot_len(&self, output: &Operand, source: Slot) -> bool {
        let Operand::Value(output) = output else { return false; };
        let Some(Some(Rvalue::HeapAllocBuf { count: Operand::Value(count), .. })) =
            self.graph.value_definitions.get(*output as usize)
        else { return false; };
        let Some(Some(Rvalue::SliceLen(Operand::Value(array)))) =
            self.graph.value_definitions.get(*count as usize)
        else { return false; };
        matches!(
            self.graph.value_definitions.get(*array as usize),
            Some(Some(Rvalue::Load(actual))) if *actual == source
        )
    }

    fn add_column_buffer_writer(
        &mut self,
        equation: &mut XmlAccessEquation,
        writer: (ValueId, &Rvalue),
        output: (&Operand, &Operand, Ty, &[XmlAccessPathSegment]),
    ) -> bool {
        let (count, runtime) = writer;
        let (ptr, len, selected_ty, remaining) = output;
        let (keys, vals, out_keys, out_vals, op, key_scalar) = match runtime {
            Rvalue::GroupAgg { keys, vals, out_keys, out_vals, op } =>
                (keys, vals, out_keys, out_vals, *op,
                    Scalar::Int(IntTy { bits: 64, signed: true })),
            Rvalue::GroupAggStrCols { keys, vals, out_keys, out_vals, op } =>
                (keys, vals, out_keys, out_vals, *op, Scalar::Str),
            _ => return false,
        };
        let same = Self::same_operand;
        if !same(ptr, out_keys) && !same(ptr, out_vals) {
            return false;
        }
        let integer_scalar = Scalar::Int(IntTy { bits: 64, signed: true });
        let i64_ty = scalar_to_ty(integer_scalar);
        let keys_ty = xml_operand_base_ty(self.graph.function, keys);
        let vals_ty = xml_operand_base_ty(self.graph.function, vals);
        let valid_column = |ty, scalar| {
            matches!(ty, Some(Ty::Slice(actual) | Ty::DynArray(actual)) if actual == scalar)
        };
        let count_only = matches!(op, hir::GroupOp::Count);
        if self.graph.function.value_tys.get(count as usize) != Some(&i64_ty)
            || !same(len, &Operand::Value(count))
            || !valid_column(keys_ty, key_scalar)
            || (!count_only && !valid_column(vals_ty, integer_scalar))
            || xml_operand_base_ty(self.graph.function, out_keys) != Some(Ty::Box(key_scalar))
            || xml_operand_base_ty(self.graph.function, out_vals) != Some(Ty::Box(integer_scalar))
            || !self.heap_buffer_capacity_matches_slice_len(out_keys, keys)
            || !self.heap_buffer_capacity_matches_slice_len(out_vals, keys)
            || same(out_keys, out_vals)
            || selected_ty != if same(out_keys, ptr) { scalar_to_ty(key_scalar) } else { i64_ty }
            || !remaining.is_empty()
        {
            equation.invalid = true;
            return true;
        }
        if let Some(keys_ty) = keys_ty {
            self.check_whole_operand(equation, keys, keys_ty);
            let source = self.source(keys, scalar_to_ty(key_scalar),
                vec![XmlAccessPathSegment::Element]);
            Self::add_required_source(equation, source, OperandRequirement::READ);
        }
        if !count_only && let Some(vals_ty) = vals_ty {
            self.check_whole_operand(equation, vals, vals_ty);
            let source = self.source(vals, i64_ty, vec![XmlAccessPathSegment::Element]);
            Self::add_required_source(equation, source, OperandRequirement::READ);
        }
        self.check_operand(equation, out_keys, Ty::Box(key_scalar));
        self.check_operand(equation, out_vals, Ty::Box(integer_scalar));
        if same(out_keys, ptr) {
            self.add_operand(equation, keys, selected_ty, vec![XmlAccessPathSegment::Element]);
        } else {
            Self::add_source(equation, XmlAccessSource::Seed(XmlAccessProvenance::Owned));
        }
        true
    }

    /// Runtime AoS writers share the source row layout and output-buffer contract. Numeric
    /// outputs own their copied values; key views retain only the selected source key field.
    fn add_aos_buffer_writer(
        &mut self,
        equation: &mut XmlAccessEquation,
        writer: (ValueId, &Rvalue),
        output: (&Operand, &Operand, Ty, &[XmlAccessPathSegment]),
    ) -> bool {
        let (count, runtime) = writer;
        let (ptr, len, selected_ty, remaining) = output;
        let (base, struct_id, key_field, aggs, out_keys, out_vals, dictionary) = match runtime {
            Rvalue::GroupAggStr { base, struct_id, key_field, value_field, op, out_keys, out_vals } =>
                (*base, *struct_id, *key_field, vec![(*op, *value_field)], out_keys, vec![out_vals], false),
            Rvalue::GroupAggMultiStr { base, struct_id, key_field, aggs, out_keys, out_vals } =>
                (*base, *struct_id, *key_field, aggs.clone(), out_keys, out_vals.iter().collect(), false),
            Rvalue::DictEncode { base, struct_id, key_field, out_ids, out_dict } =>
                (*base, *struct_id, *key_field, Vec::new(), out_dict, vec![out_ids], true),
            _ => return false,
        };
        let same = Self::same_operand;
        let key_output = same(ptr, out_keys);
        if !key_output && !out_vals.iter().any(|out| same(ptr, out)) { return false; }
        let integer = Scalar::Int(IntTy { bits: 64, signed: true });
        let i64_ty = scalar_to_ty(integer);
        let base_ty = Ty::DynStructArray(struct_id, Layout::Aos);
        let field_ty = |field| self.graph.program.structs.get(struct_id as usize)
            .and_then(|record| record.fields.get(field as usize)).map(|field| field.ty);
        let valid_agg = |(op, field): &(hir::GroupOp, Option<u32>)| match (op, field) {
            (hir::GroupOp::Count, None) => true,
            (hir::GroupOp::Sum | hir::GroupOp::Min | hir::GroupOp::Max, Some(field)) =>
                field_ty(*field) == Some(i64_ty),
            _ => false,
        };
        if self.graph.function.slots.get(base as usize) != Some(&base_ty)
            || field_ty(key_field) != Some(Ty::Str)
            || self.graph.function.value_tys.get(count as usize) != Some(&i64_ty)
            || (!dictionary && (aggs.is_empty() || aggs.len() != out_vals.len() || !aggs.iter().all(valid_agg)))
            || ((!dictionary || key_output) && !same(len, &Operand::Value(count)))
            || selected_ty != if key_output { Ty::Str } else { i64_ty }
            || !remaining.is_empty()
        {
            equation.invalid = true;
            return true;
        }
        let mut outputs = vec![(out_keys, Scalar::Str)];
        outputs.extend(out_vals.iter().map(|out| (*out, integer)));
        for (index, (out, scalar)) in outputs.iter().enumerate() {
            if outputs[..index].iter().any(|(other, _)| same(out, other)) {
                equation.invalid = true;
            }
            if !self.heap_buffer_capacity_matches_slot_len(out, base) {
                equation.invalid = true;
            }
            self.check_operand(equation, out, Ty::Box(*scalar));
        }
        let source = self.queue(XmlAccessNode::Slot(base, Vec::new()));
        Self::add_required_source(equation, source, OperandRequirement::READ);
        if key_output {
            let source = self.queue(XmlAccessNode::Slot(base, vec![
                XmlAccessPathSegment::Element, XmlAccessPathSegment::StructField(key_field),
            ]));
            Self::add_source(equation, source);
        } else {
            Self::add_source(equation, XmlAccessSource::Seed(XmlAccessProvenance::Owned));
        }
        true
    }

    fn add_dictionary_buffer_writer(
        &mut self,
        equation: &mut XmlAccessEquation,
        writer: (ValueId, &Rvalue),
        output: (&Operand, &Operand, Ty, &[XmlAccessPathSegment]),
    ) -> bool {
        let (value, runtime) = writer;
        let (ptr, len, selected_ty, remaining) = output;
        let same = Self::same_operand;
        let integer = Scalar::Int(IntTy { bits: 64, signed: true });
        let i64_ty = scalar_to_ty(integer);
        match runtime {
            Rvalue::GatherColumnI64 { source, struct_id, field, out } if same(ptr, out) => {
                let base_ty = Ty::DynStructArray(*struct_id, Layout::Aos);
                if self.graph.function.value_tys.get(value as usize) != Some(&Ty::Unit)
                    || self.graph.program.structs.get(*struct_id as usize)
                        .and_then(|row| row.fields.get(*field as usize)).map(|field| field.ty) != Some(i64_ty)
                    || !self.heap_buffer_capacity_matches_slice_len(out, source)
                    || selected_ty != i64_ty || !remaining.is_empty()
                { equation.invalid = true; return true; }
                self.check_whole_operand(equation, source, base_ty);
                self.check_operand(equation, out, Ty::Box(integer));
                equation.seed = Some(XmlAccessProvenance::Owned);
                true
            }
            Rvalue::DictLookup { ids, n, dict, out } if same(ptr, out) => {
                if self.graph.function.value_tys.get(value as usize) != Some(&Ty::Unit)
                    || !same(len, n)
                    || !self.heap_buffer_capacity_matches(out, n)
                    || selected_ty != Ty::Str || !remaining.is_empty()
                { equation.invalid = true; return true; }
                self.check_operand(equation, ids, Ty::Box(integer));
                self.check_operand(equation, n, i64_ty);
                self.check_operand(equation, out, Ty::Box(Scalar::Str));
                self.check_whole_operand(equation, dict, Ty::DynArray(Scalar::Str));
                self.add_operand(equation, dict, Ty::Str, vec![XmlAccessPathSegment::Element]);
                true
            }
            _ => false,
        }
    }

    fn value_equation(
        &mut self,
        value: ValueId,
        path: Vec<XmlAccessPathSegment>,
    ) -> XmlAccessEquation {
        let mut equation = XmlAccessEquation::default();
        let Some(result_ty) = self.graph.function.value_tys.get(value as usize).copied() else {
            equation.invalid = true;
            return equation;
        };
        let Some(selected_ty) = xml_selected_ty(self.graph.program, result_ty, &path) else {
            equation.invalid = true;
            return equation;
        };
        if path.is_empty()
            && result_ty == Ty::Bool
            && self.graph.primary_definitions.get(value as usize) == Some(&0)
            && self.graph.auxiliary_definitions.get(value as usize) == Some(&1)
            && self
                .graph
                .auxiliary_value_definitions
                .get(value as usize)
                .is_some_and(|definition| {
                    definition.is_some_and(|definition| match definition {
                        Rvalue::CallWithCleanup(call) => call.cleanup == value,
                        Rvalue::CallIndirectWithCleanup(call) => call.cleanup == value,
                        Rvalue::XmlParse { cleanup, .. } => *cleanup == value,
                        _ => false,
                    })
                })
        {
            equation.seed = Some(XmlAccessProvenance::Owned);
            return equation;
        }
        let Some(Some(definition)) = self.graph.value_definitions.get(value as usize) else {
            equation.invalid = true;
            return equation;
        };
        if self.graph.duplicate_values.get(value as usize) != Some(&false) {
            equation.invalid = true;
            return equation;
        }
        let definition = (*definition).clone();
        if let Some(contract) = native_owner_mir_contract(self.graph.program, self.graph.function, &definition) {
            // Independent builder copies authenticate the entire result graph at the opcode.
            // Its selected inline fields inherit that proof, never the builder's storage.
            let independent_read = matches!(definition, Rvalue::ArrayBuilderRead { .. });
            // The constructor has no reachable scratch slot. Its typed, active
            // Result arm owns storage independently of the name descriptor.
            let shm_result = matches!(definition, Rvalue::ProcessLive { kind, .. } if kind.shm_constructor());
            if (if independent_read {
                !xml_value_flow_matches(self.graph.program, result_ty, contract.result)
            } else { result_ty != contract.result }) || (!path.is_empty() && !independent_read && !shm_result)
                || contract.outputs.iter().any(|&(slot, ty)| {
                    self.graph.function.slots.get(slot as usize) != Some(&ty)
                        || self.graph.function.params.contains(&slot)
                        || self.graph.slot_stores.roots.get(slot as usize).is_none_or(|stores| !stores.is_empty())
                        || self.graph.slot_stores.producers.get(slot as usize).is_none_or(|producers| producers.len() != 1 || producers[0].0 != value)
                })
            {
                equation.invalid = true;
            }
            for (operand, expected, requirement) in contract.operands {
                if requirement.move_value && !matches!(operand, Operand::Value(_) | Operand::Arg(_)) {
                    equation.invalid = true;
                }
                let source = self.read_source(&mut equation, operand, expected, Vec::new());
                Self::add_required_source(&mut equation, source, requirement);
            }
            for operand in contract.writable_buffers {
                let source = self.buffer_source(operand, Vec::new());
                Self::add_required_source(&mut equation, source, OperandRequirement {
                    write: true, exclusive: true, ..OperandRequirement::default()
                });
            }
            equation.seed = Some(if !contract.outputs.is_empty() { XmlAccessProvenance::Owned } else { contract.access });
            return equation;
        }
        let slice_index_noalias = matches!(&definition, Rvalue::SliceIndexNoalias { .. });
        match definition {
            Rvalue::Use(operand) => {
                if let Operand::BorrowedPlace(place)=&operand {
                    let physical=self.graph.function.slots.get(place.slot as usize)
                        .and_then(|root| xml_borrowed_path(self.graph.program,*root,&place.path))
                        .map(|(ty,_)| ty);
                    if result_ty == Ty::Str && place.ty == Ty::Str && path.is_empty()
                        && matches!(physical,Some(Ty::String | Ty::Str)) {
                        // Read the authenticated descriptor, retaining its founded slot/arm proof.
                        // A descriptor read grants shared access, never owner-transfer authority.
                        self.check_read_operand(&mut equation,&operand,Ty::Str);
                        equation.seed=Some(XmlAccessProvenance::Shared);
                    } else { equation.invalid=true; }
                    return equation;
                }

                let Some(source_ty) = xml_operand_base_ty(self.graph.function, &operand) else {
                    equation.invalid = true;
                    return equation;
                };
                let needs_value = matches!(source_ty, Ty::Bitset | Ty::Vec(..) | Ty::Mask(..) | Ty::Bool | Ty::Char | Ty::Str | Ty::String | Ty::Slice(_))
                    || xml_numeric_scalar_ty(source_ty);
                let compatible = xml_value_flow_matches(self.graph.program, source_ty, result_ty)
                    || xml_ty_is_view_retype(source_ty, result_ty);
                if !compatible || (needs_value && !direct_value_form(self.graph.function, &operand)) {
                    equation.invalid = true;
                } else if path.is_empty() {
                    self.add_operand(&mut equation, &operand, source_ty, Vec::new());
                } else {
                    // Text has no Element type path. A byte-view retype exposes its bytes,
                    // so an element read is grounded in the text at the enclosing path.
                    // Keep that source as a read dependency; it must still be initialized
                    // and readable, and the view never gains writable backing authority.
                    if path.last() == Some(&XmlAccessPathSegment::Element) {
                        let prefix = &path[..path.len() - 1];
                        let source = xml_selected_ty(self.graph.program, source_ty, prefix);
                        let view = xml_selected_ty(self.graph.program, result_ty, prefix);
                        if let (
                            Some(text @ (Ty::String | Ty::Str)),
                            Some(Ty::Slice(Scalar::Int(IntTy { bits: 8, signed: false }))),
                        ) = (source, view)
                        {
                            self.add_read_operand(&mut equation, &operand, text, prefix.to_vec());
                            return equation;
                        }
                    }
                    let path = xml_rebase_path(self.graph.program, source_ty, path);
                    let Some(source_selected) =
                        xml_selected_ty(self.graph.program, source_ty, &path)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if !xml_value_flow_matches(
                        self.graph.program,
                        source_selected,
                        selected_ty,
                    ) && !xml_ty_is_view_retype(source_selected, selected_ty) {
                        equation.invalid = true;
                    } else {
                        self.add_operand(&mut equation, &operand, source_selected, path);
                    }
                }
            }
            ref native @ Rvalue::RawCall { ref callee, ref args, ref param_tys, ret_ty, .. } => {
                let unprotected = xml_owned_leaf_paths(self.graph.program, result_ty)
                    .is_some_and(|leaves| leaves.is_empty());
                if ret_ty != result_ty || (!unprotected && !self.native_view_call_matches(value, native)) {
                    equation.invalid = true;
                } else if unprotected {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                } else {
                    self.check_operand(&mut equation, callee, Ty::Raw);
                    if let Operand::Value(callee) = callee
                        && let Some(Some(Rvalue::RawPointerLoad { ptr, .. })) = self.graph.value_definitions.get(*callee as usize)
                    {
                        self.check_operand(&mut equation, ptr, Ty::Raw);
                    }
                    for (argument, expected) in args.iter().zip(param_tys) {
                        self.check_whole_operand(&mut equation, argument, *expected);
                    }
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::ColumnBatchRow { payload, owner, index, struct_id, resource } => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                if result_ty != Ty::Struct(struct_id)
                    || !db_resource_matches_row(self.graph.program, resource, struct_id, "batch")
                    || xml_operand_base_ty(self.graph.function, &payload) != Some(Ty::Raw)
                    || xml_operand_base_ty(self.graph.function, &owner) != Some(Ty::ResourceRef(resource))
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &payload, Ty::Raw);
                    self.check_operand(&mut equation, &owner, Ty::ResourceRef(resource));
                    self.check_operand(&mut equation, &index, i64_ty);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::ColumnBatchSoa { payload, owner, struct_id, resource } => {
                if result_ty != Ty::Soa(struct_id)
                    || !db_resource_matches_row(self.graph.program, resource, struct_id, "batch")
                    || xml_operand_base_ty(self.graph.function, &payload) != Some(Ty::Raw)
                    || xml_operand_base_ty(self.graph.function, &owner) != Some(Ty::ResourceRef(resource))
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &payload, Ty::Raw);
                    self.check_operand(&mut equation, &owner, Ty::ResourceRef(resource));
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::ResourceViewFromRaw {
                owner,
                ptr,
                len,
                resource,
                view,
                allow_null_if_empty,
                check_nonnegative_len,
                check_alignment,
                check_utf8,
            } => {
                let expected = match view {
                    hir::ResourceViewKind::StrUtf8 => Some((
                        Ty::Option(Scalar::Str),
                        Ty::Str,
                        1,
                        true,
                    )),
                    hir::ResourceViewKind::Slice(scalar) | hir::ResourceViewKind::SliceMut(scalar) => {
                        let bits = match scalar {
                            Scalar::Int(integer) => integer.bits,
                            Scalar::Float(float) => float.bits,
                            _ => {
                                equation.invalid = true;
                                return equation;
                            }
                        };
                        align_sema::scalar_to_prim(scalar).map(|primitive| {
                            let payload = Ty::Slice(align_sema::prim_to_scalar(primitive));
                            (
                                Ty::Option(Scalar::Slice(primitive)),
                                payload,
                                u32::from(bits) / 8,
                                false,
                            )
                        })
                    }
                };
                let Some((expected_result, payload_ty, alignment, utf8)) = expected else {
                    equation.invalid = true;
                    return equation;
                };
                let path_valid = path.is_empty()
                    || path.as_slice() == [XmlAccessPathSegment::OptionSome]
                        && selected_ty == payload_ty;
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                if !xml_ty_matches_tagged_body(
                    self.graph.program,
                    result_ty,
                    expected_result,
                ) || !path_valid
                    || self
                        .graph
                        .program
                        .resources
                        .get(resource as usize)
                        .is_none()
                    || xml_operand_base_ty(self.graph.function, &owner)
                        != Some(view.owner_ty(resource))
                    || xml_operand_base_ty(self.graph.function, &ptr) != Some(Ty::Raw)
                    || xml_operand_base_ty(self.graph.function, &len) != Some(i64_ty)
                    || !allow_null_if_empty
                    || !check_nonnegative_len
                    || check_alignment != alignment
                    || check_utf8 != utf8
                {
                    equation.invalid = true;
                } else {
                    let source = self.read_source(&mut equation, &owner, view.owner_ty(resource), Vec::new());
                    Self::add_required_source(&mut equation, source, OperandRequirement {
                        write: view.is_mutable(), exclusive: view.is_mutable(), ..OperandRequirement::READ
                    });
                    self.check_operand(&mut equation, &ptr, Ty::Raw);
                    self.check_operand(&mut equation, &len, i64_ty);
                    equation.seed = Some(if view.is_mutable() { XmlAccessProvenance::Exclusive } else { XmlAccessProvenance::Shared });
                }
            }
            Rvalue::Load(slot) => {
                if !self.graph.function.slots.get(slot as usize)
                    .is_some_and(|actual| xml_flow_matches(self.graph.program, *actual, result_ty)) {
                    equation.invalid = true;
                } else if selected_ty == Ty::Bitset || (self.checks_packed_headers && path.is_empty() && packed_backing::read_type(selected_ty)) {
                    return self.packed_slot_at(slot, path, value, false);
                } else if path.is_empty()
                    && let Some((element, length, _)) = xml_fixed_construction_shape(self.graph.program, result_ty)
                {
                    // A whole inline scalar array copies its elements, not a backing header.
                    // Keep the initialization proof and every reaching element producer;
                    // the copied-bits transform below changes only the resulting SSA authority.
                    if !self.check_fixed_array_construction_operand(
                        &mut equation, &Operand::Value(value), result_ty,
                    ) {
                        equation.invalid = true;
                    } else if (length == 0 || matches!(element, Ty::Struct(_))
                        && xml_inline_initialization_paths(self.graph.program, element).is_some_and(|paths| paths.is_empty()))
                        && !self.graph.function.params.contains(&slot)
                        && self.graph.slot_stores.roots.get(slot as usize).is_some_and(Vec::is_empty)
                    {
                        // A checked empty literal has no element edge to found its zero bits.
                        equation.seed = Some(XmlAccessProvenance::Owned);
                    } else {
                        // Empty arrays still copy their complete zero-bit value through
                        // parameters/root stores. There is no element producer to select.
                        let source_path = if length == 0 { Vec::new() }
                            else { vec![XmlAccessPathSegment::Element] };
                        Self::add_source(
                            &mut equation,
                            self.queue(XmlAccessNode::Slot(slot, source_path)),
                        );
                    }
                } else {
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(slot, path)),
                    );
                }
            }
            Rvalue::Index(slot, index) => {
                let Some(slot_ty) = self.graph.function.slots.get(slot as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(element_ty) = xml_inline_array_element(self.graph.program, slot_ty) else {
                    equation.invalid = true;
                    return equation;
                };
                let mut source_path = vec![XmlAccessPathSegment::Element];
                source_path.extend(path);
                let source_path = xml_rebase_path(self.graph.program, slot_ty, source_path);
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                let string_view = element_ty == Ty::String && result_ty == Ty::Str;
                let result_matches = if element_ty == Ty::String {
                    string_view
                } else {
                    xml_source_ty_matches(self.graph.program, result_ty, element_ty)
                };
                if !result_matches
                    || !xml_selected_ty(self.graph.program, slot_ty, &source_path)
                        .is_some_and(|source| {
                            xml_source_ty_matches(self.graph.program, source, selected_ty)
                                || (string_view && source == Ty::String && selected_ty == Ty::Str)
                        })
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &index, i64_ty);
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(slot, source_path)),
                    );
                }
            }
            Rvalue::IndexField(slot, index, fields) => {
                let Some(slot_ty) = self.graph.function.slots.get(slot as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let Ty::StructArray(struct_id, _) = slot_ty else {
                    equation.invalid = true;
                    return equation;
                };
                let mut result_path = vec![XmlAccessPathSegment::Element];
                result_path.extend(
                    fields
                        .iter()
                        .copied()
                        .map(XmlAccessPathSegment::StructField),
                );
                let Some(expected_result) =
                    inline_struct_path_ty(self.graph.program, struct_id, &fields)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let mut source_path = result_path;
                source_path.extend(path);
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                let result_matches = if expected_result == Ty::String {
                    result_ty == Ty::Str
                } else {
                    result_ty == expected_result && (matches!(expected_result, Ty::Resource(_)) || !align_sema::ty_is_move(
                        expected_result, &self.graph.program.structs, &self.graph.program.tuples,
                        &self.graph.program.enums, &self.graph.program.tagged_types,
                    ))
                };
                if fields.is_empty()
                    || !result_matches
                    || !xml_selected_ty(self.graph.program, slot_ty, &source_path).is_some_and(|source|
                        xml_source_ty_matches(self.graph.program, source, selected_ty)
                            || xml_ty_is_view_retype(source, selected_ty))
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &index, i64_ty);
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(slot, source_path)),
                    );
                }
            }
            Rvalue::MakeSlice(slot, length) => {
                let Some(slot_ty) = self.graph.function.slots.get(slot as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let view_matches = match (slot_ty, result_ty) {
                    (Ty::Array(element, actual), Ty::Slice(view)) => {
                        xml_source_ty_matches(
                            self.graph.program,
                            scalar_to_ty(element),
                            scalar_to_ty(view),
                        ) && u32::try_from(length) == Ok(actual)
                    }
                    (Ty::StructArray(id, actual), Ty::Slice(Scalar::Struct(view))) => {
                        xml_source_ty_matches(
                            self.graph.program,
                            Ty::Struct(id),
                            Ty::Struct(view),
                        ) && u32::try_from(length) == Ok(actual)
                    }
                    _ => false,
                };
                if !view_matches {
                    equation.invalid = true;
                } else if length == 0 {
                    // Exact zero-length inline storage has no element producer to follow.
                    // Bounds validation keeps every element read unreachable; this is a
                    // readable empty view, not an uninitialized nonempty payload.
                    // Its backing authority comes from the inline slot, never from the view
                    // descriptor. Shared incoming arrays remain shared even when empty.
                    equation.seed = Some(self.graph.function.params.iter().position(|parameter| *parameter == slot)
                        .map_or(XmlAccessProvenance::Owned, |position| xml_argument_access(self.graph.function, position as u32)));
                } else if path.is_empty() {
                    let source = self.queue(XmlAccessNode::Slot(
                        slot,
                        vec![XmlAccessPathSegment::Element],
                    ));
                    Self::add_required_source(
                        &mut equation,
                        source,
                        OperandRequirement::READ,
                    );
                    equation.seed = Some(self.graph.function.params.iter().position(|parameter| *parameter == slot)
                        .map_or(XmlAccessProvenance::Owned, |position| xml_argument_access(self.graph.function, position as u32)));
                } else if let Some(remaining) =
                    path.strip_prefix(&[XmlAccessPathSegment::Element])
                {
                    let mut source_path = vec![XmlAccessPathSegment::Element];
                    source_path.extend_from_slice(remaining);
                    if !xml_selected_ty(self.graph.program, slot_ty, &source_path)
                        .is_some_and(|source_selected| {
                            xml_source_ty_matches(
                                self.graph.program,
                                source_selected,
                                selected_ty,
                            )
                        })
                    {
                        equation.invalid = true;
                        return equation;
                    }
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(slot, source_path)),
                    );
                } else {
                    equation.invalid = true;
                }
            }
            Rvalue::MakeFieldSlice(slot, fields, length) => {
                let Some(slot_ty) = self.graph.function.slots.get(slot as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let field_path = fields
                    .iter()
                    .copied()
                    .map(XmlAccessPathSegment::StructField)
                    .collect::<Vec<_>>();
                let Some(field_ty) = xml_selected_ty(self.graph.program, slot_ty, &field_path)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let view_matches = match (field_ty, result_ty) {
                    (Ty::Array(element, actual), Ty::Slice(view)) => {
                        xml_source_ty_matches(
                            self.graph.program,
                            scalar_to_ty(element),
                            scalar_to_ty(view),
                        ) && (xml_plain_fixed_array_element(element)
                            || align_sema::fixed_owned_header_scalar(scalar_to_ty(element)).is_some())
                            && u32::try_from(length) == Ok(actual)
                    }
                    (Ty::StructArray(id, actual), Ty::Slice(Scalar::Struct(view))) => {
                        xml_source_ty_matches(self.graph.program, Ty::Struct(id), Ty::Struct(view))
                            && u32::try_from(length) == Ok(actual)
                    }
                    _ => false,
                };
                if fields.is_empty() || !view_matches {
                    equation.invalid = true;
                } else if length == 0 {
                    equation.seed = Some(self.graph.function.params.iter().position(|parameter| *parameter == slot)
                        .map_or(XmlAccessProvenance::Owned, |position| xml_argument_access(self.graph.function, position as u32)));
                } else if path.is_empty() {
                    let mut source_path = field_path;
                    source_path.push(XmlAccessPathSegment::Element);
                    let source = self.queue(XmlAccessNode::Slot(slot, source_path));
                    Self::add_required_source(
                        &mut equation,
                        source,
                        OperandRequirement::READ,
                    );
                    equation.seed = Some(self.graph.function.params.iter().position(|parameter| *parameter == slot)
                        .map_or(XmlAccessProvenance::Owned, |position| xml_argument_access(self.graph.function, position as u32)));
                } else if let Some(remaining) = path.strip_prefix(&[XmlAccessPathSegment::Element]) {
                    let mut source_path = field_path;
                    source_path.push(XmlAccessPathSegment::Element);
                    source_path.extend_from_slice(remaining);
                    if !xml_selected_ty(self.graph.program, slot_ty, &source_path)
                        .is_some_and(|source| xml_source_ty_matches(self.graph.program, source, selected_ty))
                    {
                        equation.invalid = true;
                        return equation;
                    }
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(slot, source_path)),
                    );
                } else {
                    equation.invalid = true;
                }
            }
            Rvalue::ConstArray { elems, elem } => {
                let result_matches = align_sema::ty_to_scalar(elem)
                    .is_some_and(|element| result_ty == Ty::Slice(element));
                let path_matches = path.is_empty()
                    || path.as_slice() == [XmlAccessPathSegment::Element]
                        && selected_ty == elem;
                if !result_matches
                    || !path_matches
                    || elems
                        .iter()
                        .any(|element| !xml_const_element_matches_ty(element, elem))
                {
                    equation.invalid = true;
                } else {
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::SliceIndex(source, index)
            | Rvalue::SliceIndexNoalias {
                slice: source,
                index,
                ..
            } => {
                let Some(source_ty) = xml_operand_base_ty(self.graph.function, &source) else {
                    equation.invalid = true;
                    return equation;
                };
                let mut source_path = vec![XmlAccessPathSegment::Element];
                source_path.extend(path);
                let source_path = xml_rebase_path(self.graph.program, source_ty, source_path);
                let Some(source_selected) =
                    xml_selected_ty(self.graph.program, source_ty, &source_path)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let selection_matches = {
                    slice_index_value_type_matches(self.graph.program, source_selected, selected_ty)
                        || (source_selected == Ty::String && selected_ty == Ty::Str)
                };
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                if !slice_index_result_matches(
                    self.graph.program,
                    source_ty,
                    result_ty,
                    slice_index_noalias,
                ) || !selection_matches
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                if let Operand::BorrowedElementPlace(place) = &source {
                    if slice_index_noalias
                        || align_sema::indexed_array_field_copy_element(source_ty,
                            &self.graph.program.structs, &self.graph.program.tuples,
                            &self.graph.program.enums, &self.graph.program.tagged_types).is_none()
                    {
                        equation.invalid = true;
                    } else {
                        self.check_indexed_array_field_read(&mut equation, place, false);
                        self.check_operand(&mut equation, &index, i64_ty);
                        // Only an authenticated read of the closed independent-data graph loses
                        // its parent dependency. Both guards/preservation are checked before LLVM.
                        equation.seed = Some(XmlAccessProvenance::Owned);
                    }
                    return equation;
                }
                self.check_whole_read_operand(&mut equation, &source, source_ty);
                self.check_operand(&mut equation, &index, i64_ty);
                if source_ty == Ty::DynResponseArray {
                    // Indexing a batch borrows its response; it never transfers the owning leaf.
                    equation.seed = Some(XmlAccessProvenance::Shared);
                    return equation;
                }
                self.add_read_operand(
                    &mut equation,
                    &source,
                    source_selected,
                    source_path,
                );
            }
            Rvalue::SoaColumn {
                base,
                struct_id,
                field,
            } => {
                let Some(field_ty) = self
                    .graph
                    .program
                    .structs
                    .get(struct_id as usize)
                    .and_then(|definition| definition.fields.get(field as usize))
                    .map(|field| field.ty)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(field_scalar) = align_sema::ty_to_scalar(field_ty) else {
                    equation.invalid = true;
                    return equation;
                };
                if self.graph.function.slots.get(base as usize) != Some(&Ty::Soa(struct_id))
                    || result_ty != Ty::Slice(field_scalar)
                {
                    equation.invalid = true;
                    return equation;
                }
                let mut source_path = vec![XmlAccessPathSegment::StructField(field)];
                if path.is_empty() {
                    let source = self.queue(XmlAccessNode::Slot(base, source_path));
                    Self::add_required_source(
                        &mut equation,
                        source,
                        OperandRequirement::READ,
                    );
                    equation.seed = Some(XmlAccessProvenance::Shared);
                } else if let Some(remaining) =
                    path.strip_prefix(&[XmlAccessPathSegment::Element])
                {
                    source_path.extend_from_slice(remaining);
                    if xml_selected_ty(self.graph.program, Ty::Soa(struct_id), &source_path)
                        != Some(selected_ty)
                    {
                        equation.invalid = true;
                        return equation;
                    }
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(base, source_path)),
                    );
                } else {
                    equation.invalid = true;
                }
            }
            Rvalue::IndexFieldPtr {
                base,
                index,
                path: fields,
                struct_id,
            } => {
                let base_ty = match xml_operand_base_ty(self.graph.function, &base) {
                    Some(ty @ Ty::DynStructArray(id, Layout::Aos))
                    | Some(ty @ Ty::Slice(Scalar::Struct(id))) if id == struct_id => ty,
                    _ => { equation.invalid = true; return equation; }
                };
                if fields.is_empty() { equation.invalid = true; return equation; }
                let mut source_path = vec![XmlAccessPathSegment::Element];
                source_path.extend(fields.iter().copied().map(XmlAccessPathSegment::StructField));
                let Some(field_ty) = inline_struct_path_ty(self.graph.program, struct_id, &fields) else {
                    equation.invalid = true;
                    return equation;
                };
                source_path.extend(path);
                let Some(source_selected) =
                    xml_selected_ty(self.graph.program, base_ty, &source_path)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                // Source indexing may read a Copy field as itself or borrow an owned `string`
                // field as `str`; it can never load a recursively Move field as a new owner.
                let result_matches = if field_ty == Ty::String {
                    result_ty == Ty::Str
                } else {
                    result_ty == field_ty
                        && !align_sema::ty_is_move(
                            field_ty,
                            &self.graph.program.structs,
                            &self.graph.program.tuples,
                            &self.graph.program.enums,
                            &self.graph.program.tagged_types,
                        )
                };
                if !result_matches
                    || xml_operand_base_ty(self.graph.function, &base) != Some(base_ty)
                    || (!xml_value_flow_matches(
                        self.graph.program,
                        source_selected,
                        selected_ty,
                    ) && !xml_ty_is_view_retype(source_selected, selected_ty))
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &index, i64_ty);
                self.add_read_operand(
                    &mut equation,
                    &base,
                    source_selected,
                    source_path,
                );
            }
            Rvalue::IndexColumn {
                base,
                index,
                field,
                struct_id,
            } => {
                let base_ty = Ty::Soa(struct_id);
                let Some(field_ty) = self
                    .graph
                    .program
                    .structs
                    .get(struct_id as usize)
                    .and_then(|record| record.fields.get(field as usize))
                    .map(|field| field.ty)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let mut source_path = vec![XmlAccessPathSegment::StructField(field)];
                source_path.extend(path);
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                if result_ty != field_ty
                    || xml_operand_base_ty(self.graph.function, &base) != Some(base_ty)
                    || xml_selected_ty(self.graph.program, base_ty, &source_path)
                        != Some(selected_ty)
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &index, i64_ty);
                self.add_operand(
                    &mut equation,
                    &base,
                    selected_ty,
                    source_path,
                );
            }
            Rvalue::IndexPtr {
                base,
                index,
                struct_id,
            } => {
                let base_ty = match xml_operand_base_ty(self.graph.function, &base) {
                    Some(ty @ Ty::DynStructArray(id, Layout::Aos))
                    | Some(ty @ Ty::Slice(Scalar::Struct(id))) if id == struct_id => ty,
                    _ => { equation.invalid = true; return equation; }
                };
                let mut source_path = vec![XmlAccessPathSegment::Element];
                source_path.extend(path);
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                if self
                    .graph
                    .program
                    .structs
                    .get(struct_id as usize)
                    .is_none()
                    || result_ty != Ty::Struct(struct_id)
                    || xml_selected_ty(self.graph.program, base_ty, &source_path)
                        != Some(selected_ty)
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &index, i64_ty);
                self.add_operand(
                    &mut equation,
                    &base,
                    selected_ty,
                    source_path,
                );
            }
            Rvalue::SoaGather {
                base,
                index,
                struct_id,
            } => {
                let Some(definition) = self.graph.program.structs.get(struct_id as usize) else {
                    equation.invalid = true;
                    return equation;
                };
                let base_ty = Ty::Soa(struct_id);
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                if result_ty != Ty::Struct(struct_id)
                    || xml_operand_base_ty(self.graph.function, &base) != Some(base_ty)
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &index, i64_ty);
                if path.is_empty() {
                    for (field, field_definition) in definition.fields.iter().enumerate() {
                        let Ok(field) = u32::try_from(field) else {
                            equation.invalid = true;
                            return equation;
                        };
                        let source = self.source(
                            &base,
                            field_definition.ty,
                            vec![XmlAccessPathSegment::StructField(field)],
                        );
                        Self::add_required_source(
                            &mut equation,
                            source,
                            OperandRequirement::READ,
                        );
                    }
                    equation.seed = Some(XmlAccessProvenance::Shared);
                } else {
                    if xml_selected_ty(self.graph.program, base_ty, &path) != Some(selected_ty) {
                        equation.invalid = true;
                        return equation;
                    }
                    self.add_operand(&mut equation, &base, selected_ty, path);
                }
            }
            Rvalue::ArenaAlloc {
                handle,
                count,
                elem,
            } => {
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                let expected_result = align_sema::ty_to_scalar(elem).map(Ty::Box);
                if !path.is_empty()
                    || expected_result != Some(result_ty)
                    || xml_operand_base_ty(self.graph.function, &handle)
                        != Some(Ty::ArenaHandle)
                    || xml_operand_base_ty(self.graph.function, &count) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &handle, Ty::ArenaHandle);
                self.check_operand(&mut equation, &count, i64_ty);
                equation.seed = Some(XmlAccessProvenance::Shared);
            }
            Rvalue::HeapAllocBuf { count, elem } => {
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                let expected_result = align_sema::ty_to_scalar(elem).map(Ty::Box);
                if !path.is_empty()
                    || expected_result != Some(result_ty)
                    || xml_operand_base_ty(self.graph.function, &count) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &count, i64_ty);
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::SoaAlloc { handle, len, struct_id } => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                let expected = self.graph.program.structs.get(struct_id as usize)
                    .and_then(|record| record.fields.first())
                    .and_then(|field| align_sema::ty_to_scalar(field.ty))
                    .map(Ty::Box);
                if !path.is_empty() || expected != Some(result_ty)
                    || xml_operand_base_ty(self.graph.function, &handle) != Some(Ty::ArenaHandle)
                    || xml_operand_base_ty(self.graph.function, &len) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &handle, Ty::ArenaHandle);
                self.check_operand(&mut equation, &len, i64_ty);
                equation.seed = Some(XmlAccessProvenance::Shared);
            }
            Rvalue::MakeDynArray { ptr, len } => {
                let same_operand = |left: &Operand, right: &Operand| match (left, right) {
                    (Operand::Value(a), Operand::Value(b)) | (Operand::Arg(a), Operand::Arg(b)) => a == b,
                    (Operand::Const(Const::Int(a, at)), Operand::Const(Const::Int(b, bt))) => a == b && at == bt,
                    _ => false,
                };
                let Operand::Value(ptr_value) = ptr else {
                    equation.invalid = true;
                    return equation;
                };
                let ptr = Operand::Value(ptr_value);
                let Some(Ty::Box(element)) = xml_operand_base_ty(self.graph.function, &ptr) else {
                    equation.invalid = true;
                    return equation;
                };
                let element_ty = scalar_to_ty(element);
                let expected_result = match element {
                    Scalar::Struct(id) => Ty::DynStructArray(id, Layout::Aos),
                    _ => Ty::DynArray(element),
                };
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                if let Ty::Soa(struct_id) = result_ty {
                    let Some(Some(Rvalue::SoaAlloc { struct_id: allocated, len: allocated_len, .. })) =
                        self.graph.value_definitions.get(ptr_value as usize)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if *allocated != struct_id || !same_operand(allocated_len, &len)
                        || xml_operand_base_ty(self.graph.function, &len) != Some(i64_ty)
                    {
                        equation.invalid = true;
                        return equation;
                    }
                    self.check_operand(&mut equation, &ptr, Ty::Box(element));
                    self.check_operand(&mut equation, &len, i64_ty);
                    if path.is_empty() {
                        self.add_operand(&mut equation, &ptr, Ty::Box(element), Vec::new());
                        return equation;
                    }
                    let Some((XmlAccessPathSegment::StructField(selected_field), remaining)) = path.split_first() else {
                        equation.invalid = true;
                        return equation;
                    };
                    let mut found_store = false;
                    for statement in self.graph.function.blocks.iter().flat_map(|block| &block.stmts) {
                        let Stmt::StoreColumn { base, len: stored_len, index, field, struct_id: stored_id, value: stored } = statement else {
                            continue;
                        };
                        if !same_operand(base, &ptr) { continue; }
                        let field_ty = self.graph.program.structs.get(struct_id as usize)
                            .and_then(|record| record.fields.get(*field as usize))
                            .map(|field| field.ty);
                        if *stored_id != struct_id || !same_operand(stored_len, &len)
                            || xml_operand_base_ty(self.graph.function, index) != Some(i64_ty)
                            || field_ty.is_none()
                            || xml_operand_base_ty(self.graph.function, stored) != field_ty
                        {
                            equation.invalid = true;
                            continue;
                        }
                        self.check_operand(&mut equation, index, i64_ty);
                        if *field == *selected_field {
                            found_store = true;
                            self.add_operand(&mut equation, stored, selected_ty, remaining.to_vec());
                        }
                    }
                    if !found_store { equation.invalid = true; }
                    return equation;
                }
                if result_ty != expected_result
                    || xml_operand_base_ty(self.graph.function, &len) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &ptr, Ty::Box(element));
                self.check_operand(&mut equation, &len, i64_ty);
                if path.is_empty() {
                    self.add_operand(
                        &mut equation,
                        &ptr,
                        Ty::Box(element),
                        Vec::new(),
                    );
                    return equation;
                }
                let Some(remaining) = path.strip_prefix(&[XmlAccessPathSegment::Element]) else {
                    equation.invalid = true;
                    return equation;
                };
                if xml_selected_ty(self.graph.program, element_ty, remaining)
                    != Some(selected_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                let mut found_store = false;
                // A sort of a consumed array keeps its storage, and with it the elements. A map
                // to another element type must store every element it returns.
                if let Some(Some(Rvalue::SlicePtr(donated))) =
                    self.graph.value_definitions.get(ptr_value as usize)
                    && xml_operand_base_ty(self.graph.function, donated) == Some(result_ty)
                    && xml_plain_copy_type(self.graph.program, element_ty)
                {
                    found_store = true;
                    self.add_operand(&mut equation, donated, selected_ty, path.clone());
                }
                for statement in self
                    .graph
                    .function
                    .blocks
                    .iter()
                    .flat_map(|block| &block.stmts)
                {
                    if let Stmt::Let(count, runtime) = statement {
                        let output = (&ptr, &len, selected_ty, remaining);
                        if self.add_column_buffer_writer(&mut equation, (*count, runtime), output)
                            || self.add_aos_buffer_writer(&mut equation, (*count, runtime), output)
                            || self.add_dictionary_buffer_writer(&mut equation, (*count, runtime), output)
                        {
                            found_store = true;
                            continue;
                        }
                    }
                    let (stored_ptr, index, stored) = match statement {
                        Stmt::PtrStore(stored_ptr, index, stored) => {
                            (stored_ptr, index, stored)
                        }
                        Stmt::PtrStoreNoalias {
                            ptr: stored_ptr,
                            index,
                            value: stored,
                            ..
                        } => (stored_ptr, index, stored),
                        _ => continue,
                    };
                    if !matches!(stored_ptr, Operand::Value(value) if *value == ptr_value) {
                        continue;
                    }
                    found_store = true;
                    if xml_operand_base_ty(self.graph.function, index) != Some(i64_ty)
                        || xml_operand_base_ty(self.graph.function, stored) != Some(element_ty)
                    {
                        equation.invalid = true;
                        continue;
                    }
                    self.check_operand(&mut equation, index, i64_ty);
                    self.check_whole_operand(&mut equation, stored, element_ty);
                    self.add_operand(
                        &mut equation,
                        stored,
                        selected_ty,
                        remaining.to_vec(),
                    );
                }
                if !found_store {
                    equation.invalid = true;
                }
            }
            runtime @ (Rvalue::GroupAgg { .. } | Rvalue::GroupAggStrCols { .. }) => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                let (out, key) = match &runtime {
                    Rvalue::GroupAgg { out_keys, .. } => (out_keys, i64_ty),
                    Rvalue::GroupAggStrCols { out_keys, .. } => (out_keys, Ty::Str),
                    _ => { equation.invalid = true; return equation; }
                };
                let mut inputs = XmlAccessEquation::default();
                if result_ty != i64_ty || !path.is_empty()
                    || !self.add_column_buffer_writer(&mut inputs, (value, &runtime),
                        (out, &Operand::Value(value), key, &[]))
                { equation.invalid = true; return equation; }
                equation.invalid |= inputs.invalid;
                equation.extend_checks(inputs);
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::GroupAggMultiCols { base, struct_id, key_field, aggs } => {
                let integer = Scalar::Int(IntTy { bits: 64, signed: true });
                let fields = self.graph.program.structs.get(struct_id as usize);
                let field = |i: u32| fields?.fields.get(i as usize).map(|f| f.ty);
                let key = field(key_field).and_then(align_sema::ty_to_scalar);
                let tuple = match result_ty {
                    Ty::Tuple(id) => self.graph.program.tuples.get(id as usize),
                    _ => None,
                };
                let width = aggs.len().checked_add(1).and_then(|k| u32::try_from(k).ok());
                let valid = self.graph.function.slots.get(base as usize) == Some(&Ty::Soa(struct_id))
                    && matches!(key, Some(k) if k == integer || k == Scalar::Str)
                    && !aggs.is_empty() && width.is_some()
                    && tuple.is_some_and(|t| Some(t.elems.len()) == width.map(|n| n as usize)
                        && t.elems.iter().enumerate().all(|(i, t)| {
                            matches!(scalar_to_ty(*t), Ty::DynArray(k) if Some(k) == if i == 0 { key } else { Some(integer) })
                        }))
                    && aggs.iter().all(|(op, index)| match (op, index) {
                        (hir::GroupOp::Count, None) => true,
                        (hir::GroupOp::Sum | hir::GroupOp::Min | hir::GroupOp::Max, Some(i)) => field(*i) == Some(scalar_to_ty(integer)),
                        _ => false,
                    });
                if !valid {
                    equation.invalid = true;
                    return equation;
                }
                let source = self.queue(XmlAccessNode::Slot(base, Vec::new()));
                Self::add_required_source(&mut equation, source, OperandRequirement::READ);
                for index in std::iter::once(key_field).chain(aggs.iter().filter_map(|(_, i)| *i)) {
                    let column = self.queue(XmlAccessNode::Slot(base, vec![XmlAccessPathSegment::StructField(index)]));
                    Self::add_required_source(&mut equation, column, OperandRequirement::READ);
                }
                equation.seed = Some(if key == Some(Scalar::Str) && path == [
                    XmlAccessPathSegment::TupleElement(0), XmlAccessPathSegment::Element,
                ] { XmlAccessProvenance::Shared } else { XmlAccessProvenance::Owned });
            }
            runtime @ (Rvalue::GroupAggStr { .. } | Rvalue::GroupAggMultiStr { .. } | Rvalue::DictEncode { .. }) => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                let out = match &runtime {
                    Rvalue::GroupAggStr { out_keys, .. } | Rvalue::GroupAggMultiStr { out_keys, .. } => out_keys,
                    Rvalue::DictEncode { out_dict, .. } => out_dict,
                    _ => { equation.invalid = true; return equation; }
                };
                let mut inputs = XmlAccessEquation::default();
                if result_ty != i64_ty || !path.is_empty()
                    || !self.add_aos_buffer_writer(&mut inputs, (value, &runtime),
                        (out, &Operand::Value(value), Ty::Str, &[]))
                { equation.invalid = true; return equation; }
                equation.invalid |= inputs.invalid;
                equation.extend_checks(inputs);
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            runtime @ (Rvalue::GatherColumnI64 { .. } | Rvalue::DictLookup { .. }) => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                let unused_length = Operand::Const(Const::Int(0, i64_ty));
                let (out, length, element) = match &runtime {
                    Rvalue::GatherColumnI64 { out, .. } => (out, &unused_length, i64_ty),
                    Rvalue::DictLookup { out, n, .. } => (out, n, Ty::Str),
                    _ => { equation.invalid = true; return equation; }
                };
                let mut inputs = XmlAccessEquation::default();
                if result_ty != Ty::Unit || !path.is_empty()
                    || !self.add_dictionary_buffer_writer(&mut inputs, (value, &runtime), (out, length, element, &[]))
                { equation.invalid = true; return equation; }
                equation.invalid |= inputs.invalid;
                equation.extend_checks(inputs);
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::MakeDictEncoded { source, ids, dict } => {
                let Ty::DictEncoded(id, key) = result_ty else {
                    equation.invalid = true;
                    return equation;
                };
                let operands = [&source, &ids, &dict];
                for (index, operand) in operands.iter().enumerate() {
                    let Some(expected) = u32::try_from(index).ok()
                        .and_then(|index| xml_dict_field_ty(self.graph.program, id, key, index))
                    else { equation.invalid = true; return equation; };
                    self.check_whole_operand(&mut equation, operand, expected);
                }
                if path.is_empty() {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                } else if let Some((XmlAccessPathSegment::TupleElement(index), tail)) = path.split_first() {
                    if let Some(operand) = operands.get(*index as usize) {
                        self.add_operand(&mut equation, operand, selected_ty, tail.to_vec());
                    } else { equation.invalid = true; }
                } else { equation.invalid = true; }
            }
            Rvalue::DictField { base, idx } => {
                let Some(Ty::DictEncoded(id, key)) = self.graph.function.slots.get(base as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                if xml_dict_field_ty(self.graph.program, id, key, idx) != Some(result_ty) {
                    equation.invalid = true;
                } else {
                    let mut source_path = vec![XmlAccessPathSegment::TupleElement(idx)];
                    source_path.extend(path);
                    let source = self.queue(XmlAccessNode::Slot(base, source_path));
                    Self::add_source(&mut equation, source);
                }
            }
            Rvalue::Field(slot, fields) => {
                let Some(slot_ty) = self.graph.function.slots.get(slot as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let mut selected_path = fields
                    .iter()
                    .copied()
                    .map(XmlAccessPathSegment::StructField)
                    .collect::<Vec<_>>();
                if fields.is_empty()
                    || xml_selected_ty(self.graph.program, slot_ty, &selected_path) != Some(result_ty)
                {
                    equation.invalid = true;
                } else {
                    let direct = path.is_empty();
                    selected_path.extend(path);
                    if selected_ty == Ty::Bitset || (self.checks_packed_headers && direct && packed_backing::read_type(selected_ty)) {
                        return self.packed_slot_at(slot, selected_path, value, false);
                    }
                    Self::add_source(
                        &mut equation,
                        self.queue(XmlAccessNode::Slot(slot, selected_path)),
                    );
                }
            }
            Rvalue::MakeVec { elems, elem, n } => {
                if !path.is_empty()
                    || !xml_numeric_vector_shape(result_ty).is_some_and(|(element, lanes)| {
                        scalar_to_ty(element) == elem && lanes == n && elems.len() == n as usize
                    })
                    || elems.iter().any(|lane| {
                        !direct_value_form(self.graph.function, lane)
                            || xml_operand_base_ty(self.graph.function, lane) != Some(elem)
                    })
                {
                    equation.invalid = true;
                } else {
                    for lane in &elems {
                        self.check_operand(&mut equation, lane, elem);
                    }
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::Select { cond, a, b } => {
                let condition_ty = xml_operand_base_ty(self.graph.function, &cond);
                let condition_matches = condition_ty == Some(Ty::Bool)
                    || xml_numeric_vector_shape(result_ty).is_some_and(|(element, lanes)| {
                        // Structural mask: lane count and lane width, not element identity
                        // (`align_sema::mask_gates_vector`, shared with sema and checked HIR).
                        path.is_empty()
                            && condition_ty.is_some_and(|ty| {
                                align_sema::mask_gates_vector(ty, element, lanes)
                            })
                    });
                if !condition_matches
                    || (matches!(result_ty, Ty::Vec(..)) && [&cond, &a, &b].into_iter()
                        .any(|op| !direct_value_form(self.graph.function, op)))
                    || !xml_operand_base_ty(self.graph.function, &a)
                        .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, result_ty))
                    || !xml_operand_base_ty(self.graph.function, &b)
                        .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, result_ty))
                {
                    equation.invalid = true;
                } else {
                    // A condition is checked without contributing its access to either result
                    // arm, for both scalar branchless selection and lane-wise SIMD selection.
                    let Some(condition_ty) = condition_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.check_operand(&mut equation, &cond, condition_ty);
                    self.add_operand(&mut equation, &a, selected_ty, path.clone());
                    self.add_operand(&mut equation, &b, selected_ty, path);
                }
            }
            Rvalue::MakeTuple { tuple_id, elems } => {
                let Some(tuple) = self.graph.program.tuples.get(tuple_id as usize) else {
                    equation.invalid = true;
                    return equation;
                };
                let operand_tys = elems
                    .iter()
                    .map(|operand| xml_operand_base_ty(self.graph.function, operand))
                    .collect::<Option<Vec<_>>>();
                if result_ty != Ty::Tuple(tuple_id)
                    || elems.len() != tuple.elems.len()
                    || operand_tys.as_ref().is_none_or(|actual| {
                        actual.iter().zip(&tuple.elems).any(|(actual, expected)| {
                            !xml_value_flow_matches(
                                self.graph.program,
                                *actual,
                                scalar_to_ty(*expected),
                            )
                        })
                    })
                {
                    equation.invalid = true;
                    return equation;
                }
                let Some(operand_tys) = operand_tys else {
                    equation.invalid = true;
                    return equation;
                };
                for (operand, actual) in elems.iter().zip(&operand_tys) {
                    self.check_operand(&mut equation, operand, *actual);
                }
                if path.is_empty() {
                    if elems.is_empty() {
                        equation.seed = Some(XmlAccessProvenance::Owned);
                    } else {
                        for (operand, actual) in elems.iter().zip(&operand_tys) {
                            self.add_operand(
                                &mut equation,
                                operand,
                                *actual,
                                Vec::new(),
                            );
                        }
                    }
                    return equation;
                }
                let Some((XmlAccessPathSegment::TupleElement(index), rest)) = path.split_first()
                else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(operand) = elems.get(*index as usize) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(actual) = operand_tys.get(*index as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let rest = xml_rebase_path(self.graph.program, actual, rest.to_vec());
                let Some(actual_selected) =
                    xml_selected_ty(self.graph.program, actual, &rest)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if !xml_value_flow_matches(
                    self.graph.program,
                    actual_selected,
                    selected_ty,
                ) {
                    equation.invalid = true;
                } else {
                    self.add_operand(
                        &mut equation,
                        operand,
                        actual_selected,
                        rest,
                    );
                }
            }
            Rvalue::TupleIndex { tuple, index } => {
                let Some(tuple_ty) = xml_operand_base_ty(self.graph.function, &tuple) else {
                    equation.invalid = true;
                    return equation;
                };
                let Ty::Tuple(tuple_id) = tuple_ty else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(payload_ty) = self
                    .graph
                    .program
                    .tuples
                    .get(tuple_id as usize)
                    .and_then(|definition| definition.elems.get(index as usize))
                    .copied()
                    .map(scalar_to_ty)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if !xml_value_flow_matches(self.graph.program, payload_ty, result_ty) {
                    equation.invalid = true;
                } else {
                    let mut selected_path = vec![XmlAccessPathSegment::TupleElement(index)];
                    selected_path.extend(path);
                    let selected_path = xml_rebase_path(self.graph.program, tuple_ty, selected_path);
                    let Some(source_selected) =
                        xml_selected_ty(self.graph.program, tuple_ty, &selected_path)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if !xml_value_flow_matches(
                        self.graph.program,
                        source_selected,
                        selected_ty,
                    ) {
                        equation.invalid = true;
                    } else {
                        self.add_operand(
                            &mut equation,
                            &tuple,
                            source_selected,
                            selected_path,
                        );
                    }
                }
            }
            Rvalue::MakeEnum {
                enum_id,
                variant,
                payload,
            } => {
                let Some(definition) = self
                    .graph
                    .program
                    .enums
                    .get(enum_id as usize)
                    .and_then(|definition| definition.variants.get(variant as usize))
                else {
                    equation.invalid = true;
                    return equation;
                };
                let operand_tys = payload
                    .iter()
                    .map(|operand| xml_operand_base_ty(self.graph.function, operand))
                    .collect::<Option<Vec<_>>>();
                if result_ty != Ty::Enum(enum_id)
                    || payload.len() != definition.payload.len()
                    || operand_tys.as_ref().is_none_or(|actual| {
                        actual
                            .iter()
                            .zip(&definition.payload)
                            .any(|(actual, expected)| {
                                !xml_value_flow_matches(
                                    self.graph.program,
                                    *actual,
                                    scalar_to_ty(*expected),
                                )
                            })
                    })
                {
                    equation.invalid = true;
                    return equation;
                }
                let Some(operand_tys) = operand_tys else {
                    equation.invalid = true;
                    return equation;
                };
                if let Some(XmlAccessPathSegment::EnumPayload {
                    enum_id: path_enum,
                    variant: path_variant,
                    ..
                }) = path.first()
                    && (*path_enum != enum_id || *path_variant != variant)
                {
                    equation.absent = true;
                    return equation;
                }
                for (operand, actual) in payload.iter().zip(&operand_tys) {
                    self.check_operand(&mut equation, operand, *actual);
                }
                if path.is_empty() {
                    if payload.is_empty() {
                        equation.seed = Some(XmlAccessProvenance::Owned);
                    } else {
                        for (operand, actual) in payload.iter().zip(&operand_tys) {
                            self.add_operand(
                                &mut equation,
                                operand,
                                *actual,
                                Vec::new(),
                            );
                        }
                    }
                    return equation;
                }
                let Some((XmlAccessPathSegment::EnumPayload {
                    enum_id: path_enum,
                    variant: path_variant,
                    slot,
                }, rest)) = path.split_first()
                else {
                    equation.invalid = true;
                    return equation;
                };
                if *path_enum != enum_id || *path_variant != variant {
                    equation.invalid = true;
                    return equation;
                }
                let Some(operand) = payload.get(*slot as usize) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(actual) = operand_tys.get(*slot as usize).copied() else {
                    equation.invalid = true;
                    return equation;
                };
                let rest = xml_rebase_path(self.graph.program, actual, rest.to_vec());
                let Some(actual_selected) =
                    xml_selected_ty(self.graph.program, actual, &rest)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if !xml_value_flow_matches(
                    self.graph.program,
                    actual_selected,
                    selected_ty,
                ) {
                    equation.invalid = true;
                } else {
                    self.add_operand(
                        &mut equation,
                        operand,
                        actual_selected,
                        rest,
                    );
                }
            }
            Rvalue::EnumPayload {
                enum_id,
                variant,
                slot,
                operand,
            } => {
                let Some(payload_ty) = self
                    .graph
                    .program
                    .enums
                    .get(enum_id as usize)
                    .and_then(|definition| definition.variants.get(variant as usize))
                    .and_then(|definition| definition.payload.get(slot as usize))
                    .copied()
                    .map(scalar_to_ty)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if xml_operand_base_ty(self.graph.function, &operand) != Some(Ty::Enum(enum_id))
                    || !xml_value_flow_matches(
                        self.graph.program,
                        payload_ty,
                        result_ty,
                    )
                {
                    equation.invalid = true;
                } else {
                    equation.require_present = true;
                    equation.guarded_absence = self.extraction_guard_matches(value, &operand,
                        &XmlAccessPathSegment::EnumPayload { enum_id, variant, slot });
                    let mut selected_path = vec![XmlAccessPathSegment::EnumPayload {
                        enum_id,
                        variant,
                        slot,
                    }];
                    selected_path.extend(path);
                    let selected_path = xml_rebase_path(self.graph.program, Ty::Enum(enum_id), selected_path);
                    let Some(source_selected) = xml_selected_ty(
                        self.graph.program,
                        Ty::Enum(enum_id),
                        &selected_path,
                    ) else {
                        equation.invalid = true;
                        return equation;
                    };
                    if !xml_value_flow_matches(
                        self.graph.program,
                        source_selected,
                        selected_ty,
                    ) {
                        equation.invalid = true;
                    } else {
                        self.add_operand(
                            &mut equation,
                            &operand,
                            source_selected,
                            selected_path,
                        );
                    }
                }
            }
            Rvalue::OptionSome(operand) => {
                let Some(payload_ty) = xml_option_payload(self.graph.program, result_ty) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(actual_payload_ty) =
                    xml_operand_base_ty(self.graph.function, &operand)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if !xml_value_flow_matches(
                    self.graph.program,
                    actual_payload_ty,
                    payload_ty,
                ) {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &operand, actual_payload_ty);
                if path.is_empty() {
                    self.add_operand(
                        &mut equation,
                        &operand,
                        actual_payload_ty,
                        Vec::new(),
                    );
                    return equation;
                }
                let Some((XmlAccessPathSegment::OptionSome, rest)) = path.split_first() else {
                    equation.invalid = true;
                    return equation;
                };
                let rest = xml_rebase_path(self.graph.program, actual_payload_ty, rest.to_vec());
                let Some(actual_selected) =
                    xml_selected_ty(self.graph.program, actual_payload_ty, &rest)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if !xml_value_flow_matches(
                    self.graph.program,
                    actual_selected,
                    selected_ty,
                ) {
                    equation.invalid = true;
                } else {
                    self.add_operand(
                        &mut equation,
                        &operand,
                        actual_selected,
                        rest,
                    );
                }
            }
            Rvalue::OptionNone => {
                if xml_option_payload(self.graph.program, result_ty).is_none() {
                    equation.invalid = true;
                } else if path.is_empty() {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                } else if matches!(path.first(), Some(XmlAccessPathSegment::OptionSome)) {
                    equation.absent = true;
                } else {
                    equation.invalid = true;
                }
            }
            Rvalue::OptionUnwrap(operand) => {
                let Some(option_ty) = xml_operand_base_ty(self.graph.function, &operand) else {
                    equation.invalid = true;
                    return equation;
                };
                let payload_matches = xml_option_payload(self.graph.program, option_ty)
                    .is_some_and(|payload| {
                        xml_value_flow_matches(self.graph.program, payload, result_ty)
                    });
                if !payload_matches {
                    equation.invalid = true;
                } else {
                    equation.require_present = true;
                    equation.guarded_absence = self.extraction_guard_matches(value, &operand,
                        &XmlAccessPathSegment::OptionSome);
                    let mut selected_path = vec![XmlAccessPathSegment::OptionSome];
                    selected_path.extend(path);
                    let selected_path = xml_rebase_path(self.graph.program, option_ty, selected_path);
                    let Some(source_selected) =
                        xml_selected_ty(self.graph.program, option_ty, &selected_path)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if !xml_value_flow_matches(
                        self.graph.program,
                        source_selected,
                        selected_ty,
                    ) {
                        equation.invalid = true;
                    } else {
                        self.add_operand(
                            &mut equation,
                            &operand,
                            source_selected,
                            selected_path,
                        );
                    }
                }
            }
            Rvalue::OptionIsSome(operand) => {
                let wrapper_ty = xml_operand_base_ty(self.graph.function, &operand);
                if result_ty != Ty::Bool
                    || !path.is_empty()
                    || !wrapper_ty.is_some_and(|ty| {
                        xml_option_payload(self.graph.program, ty).is_some()
                    })
                {
                    equation.invalid = true;
                } else {
                    let Some(wrapper_ty) = wrapper_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.check_operand(
                        &mut equation,
                        &operand,
                        wrapper_ty,
                    );
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::ResultOk(ref operand) | Rvalue::ResultErr(ref operand) => {
                let ok = matches!(&definition, Rvalue::ResultOk(_));
                let Some(payload_ty) = xml_result_payload(self.graph.program, result_ty, ok) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(actual_payload_ty) =
                    xml_operand_base_ty(self.graph.function, operand)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if !xml_value_flow_matches(
                    self.graph.program,
                    actual_payload_ty,
                    payload_ty,
                ) {
                    equation.invalid = true;
                    return equation;
                }
                let expected_segment = if ok {
                    XmlAccessPathSegment::ResultOk
                } else {
                    XmlAccessPathSegment::ResultErr
                };
                if let Some(segment) = path.first()
                    && matches!(segment, XmlAccessPathSegment::ResultOk | XmlAccessPathSegment::ResultErr)
                    && segment != &expected_segment
                {
                    equation.absent = true;
                    return equation;
                }
                self.check_operand(&mut equation, operand, actual_payload_ty);
                if path.is_empty() {
                    self.add_operand(
                        &mut equation,
                        operand,
                        actual_payload_ty,
                        Vec::new(),
                    );
                    return equation;
                }
                let Some((segment, rest)) = path.split_first() else {
                    equation.invalid = true;
                    return equation;
                };
                if segment != &expected_segment {
                    equation.invalid = true;
                } else {
                    let rest = xml_rebase_path(self.graph.program, actual_payload_ty, rest.to_vec());
                    let Some(actual_selected) =
                        xml_selected_ty(self.graph.program, actual_payload_ty, &rest)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if !xml_value_flow_matches(
                        self.graph.program,
                        actual_selected,
                        selected_ty,
                    ) {
                        equation.invalid = true;
                    } else {
                        self.add_operand(
                            &mut equation,
                            operand,
                            actual_selected,
                            rest,
                        );
                    }
                }
            }
            Rvalue::ResultUnwrapOk(ref operand) | Rvalue::ResultUnwrapErr(ref operand) => {
                let ok = matches!(&definition, Rvalue::ResultUnwrapOk(_));
                let Some(wrapper_ty) = xml_operand_base_ty(self.graph.function, operand) else {
                    equation.invalid = true;
                    return equation;
                };
                let payload_matches = xml_result_payload(self.graph.program, wrapper_ty, ok)
                    .is_some_and(|payload| {
                        xml_value_flow_matches(self.graph.program, payload, result_ty)
                    });
                if !payload_matches {
                    equation.invalid = true;
                } else {
                    equation.require_present = true;
                    equation.guarded_absence = self.extraction_guard_matches(value, operand,
                        &if ok { XmlAccessPathSegment::ResultOk } else { XmlAccessPathSegment::ResultErr });
                    let mut selected_path = vec![if ok {
                        XmlAccessPathSegment::ResultOk
                    } else {
                        XmlAccessPathSegment::ResultErr
                    }];
                    selected_path.extend(path);
                    let selected_path = xml_rebase_path(self.graph.program, wrapper_ty, selected_path);
                    let Some(source_selected) =
                        xml_selected_ty(self.graph.program, wrapper_ty, &selected_path)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if !xml_value_flow_matches(
                        self.graph.program,
                        source_selected,
                        selected_ty,
                    ) {
                        equation.invalid = true;
                    } else {
                        self.add_operand(
                            &mut equation,
                            operand,
                            source_selected,
                            selected_path,
                        );
                    }
                }
            }
            Rvalue::ResultIsOk(operand) => {
                let wrapper_ty = xml_operand_base_ty(self.graph.function, &operand);
                if result_ty != Ty::Bool
                    || !path.is_empty()
                    || !wrapper_ty.is_some_and(|ty| {
                        xml_result_payload(self.graph.program, ty, true).is_some()
                            && xml_result_payload(self.graph.program, ty, false).is_some()
                    })
                {
                    equation.invalid = true;
                } else {
                    let Some(wrapper_ty) = wrapper_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.check_operand(
                        &mut equation,
                        &operand,
                        wrapper_ty,
                    );
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::EnumTagEq {
                enum_id,
                scrutinee,
                variant,
            } => {
                let variant_valid = self
                    .graph
                    .program
                    .enums
                    .get(enum_id as usize)
                    .is_some_and(|definition| (variant as usize) < definition.variants.len());
                if result_ty != Ty::Bool
                    || !path.is_empty()
                    || !variant_valid
                    || xml_operand_base_ty(self.graph.function, &scrutinee)
                        != Some(Ty::Enum(enum_id))
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &scrutinee, Ty::Enum(enum_id));
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::MakeError { enum_id, tag, code } => {
                let i32_ty = Ty::Int(IntTy {
                    bits: 32,
                    signed: true,
                });
                let code_path = [XmlAccessPathSegment::EnumPayload {
                    enum_id,
                    variant: ERROR_VARIANT_CODE,
                    slot: 0,
                }];
                if result_ty != Ty::Enum(enum_id)
                    || !(path.is_empty() || path.as_slice() == code_path)
                    || !builtin_error_enum_is_exact(self.graph.program, enum_id)
                    || xml_operand_base_ty(self.graph.function, &tag) != Some(i32_ty)
                    || xml_operand_base_ty(self.graph.function, &code) != Some(i32_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &tag, i32_ty);
                    if path.is_empty() {
                        self.check_operand(&mut equation, &code, i32_ty);
                        equation.seed = Some(XmlAccessProvenance::Owned);
                    } else {
                        // `Error.Code(n)` extracts the native status operand itself.
                        self.add_operand(&mut equation, &code, i32_ty, Vec::new());
                    }
                }
            }
            Rvalue::FnAddr { target, signature } => {
                let Ty::Fn(id) = result_ty else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(canonical) = xml_fn_type_facts(self.graph.program, id) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(target_facts) = xml_direct_call_facts(
                    self.graph.program,
                    &target,
                    self.graph.local_contracts,
                ) else {
                    equation.invalid = true;
                    return equation;
                };
                if !path.is_empty()
                    || canonical != target_facts
                    || !xml_signature_matches_facts(&signature, &canonical)
                {
                    equation.invalid = true;
                } else {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::Closure {
                lifted,
                captures,
                capture_tys,
                signature,
            } => {
                let Ty::Fn(id) = result_ty else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(canonical) = xml_fn_type_facts(self.graph.program, id) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(target) = self
                    .graph
                    .program
                    .fns
                    .iter()
                    .find(|function| function.name == lifted)
                else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(explicit) = target.params.len().checked_sub(capture_tys.len()) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(explicit_param_slots) = target.params.get(..explicit) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(target_capture_slots) = target.params.get(explicit..) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some(explicit_modes) = target.param_modes.get(..explicit) else {
                    equation.invalid = true;
                    return equation;
                };
                let explicit_params = explicit_param_slots
                    .iter()
                    .map(|slot| target.slots.get(*slot as usize).copied())
                    .collect::<Option<Vec<_>>>();
                let target_capture_tys = target_capture_slots
                    .iter()
                    .map(|slot| target.slots.get(*slot as usize).copied())
                    .collect::<Option<Vec<_>>>();
                let explicit = u32::try_from(explicit).ok();
                let capture_count = u32::try_from(capture_tys.len()).ok();
                let facts = explicit_params
                    .zip(explicit)
                    .zip(capture_count)
                    .and_then(|((params, explicit), capture_count)| {
                        Some(XmlCallFacts {
                            params,
                            modes: explicit_modes.to_vec(),
                            ret: target.ret,
                            borrow: xml_closure_borrow_summary(
                                &target.return_borrow,
                                explicit,
                                capture_count,
                            )?,
                            region: xml_closure_region_summary(
                                &target.return_region,
                                explicit,
                                capture_count,
                            )?,
                            cleanup: target.return_cleanup,
                        })
                    });
                let captures_match = captures.len() == capture_tys.len()
                    && target_capture_tys.as_ref() == Some(&capture_tys)
                    && captures.iter().zip(&capture_tys).all(|(operand, expected)| {
                        xml_operand_base_ty(self.graph.function, operand) == Some(*expected)
                    });
                if !path.is_empty()
                    || facts.as_ref() != Some(&canonical)
                    || !xml_signature_matches_facts(&signature, &canonical)
                    || !captures_match
                {
                    equation.invalid = true;
                } else {
                    for (capture, expected) in captures.iter().zip(&capture_tys) {
                        self.check_operand(&mut equation, capture, *expected);
                    }
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::Call(DirectCall::Runtime(key), args) => {
                let Some(argument_types) = args
                    .iter()
                    .map(|operand| xml_operand_base_ty(self.graph.function, operand))
                    .collect::<Option<Vec<_>>>()
                else {
                    equation.invalid = true;
                    return equation;
                };
                let result_is_unprotected = xml_owned_leaf_paths(self.graph.program, result_ty)
                    .is_some_and(|leaves| leaves.is_empty());
                if !path.is_empty()
                    || !result_is_unprotected
                    || !direct_runtime_key_is_valid(
                        key,
                        &argument_types,
                        result_ty,
                        self.graph.program,
                    )
                {
                    equation.invalid = true;
                    return equation;
                }
                for (argument, expected) in args.iter().zip(argument_types) {
                    self.check_whole_operand(&mut equation, argument, expected);
                }
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::Call(DirectCall::Program(target), args) => {
                if let Some(facts) = xml_direct_call_facts(
                    self.graph.program,
                    &target,
                    self.graph.local_contracts,
                ) {
                    self.add_call_result(&mut equation, XmlCallResult {
                        result: value,
                        result_ty,
                        selected_ty,
                        args: &args,
                        callee: None,
                        facts: &facts,
                        cleanup: None,
                        modes_match: direct_operands_match_modes(
                            &target,
                            &args,
                            &facts.modes,
                            &facts.params,
                            self.graph.program,
                        ),
                    });
                    return equation;
                }
                let has_align_declaration = self
                    .graph
                    .program
                    .fns
                    .iter()
                    .any(|function| function.name == target)
                    || self
                        .graph
                        .program
                        .imported_fns
                        .iter()
                        .any(|function| function.name == target);
                let mut externs = self
                    .graph
                    .program
                    .externs
                    .iter()
                    .filter(|declaration| declaration.name == target);
                let Some(extern_) = externs.next() else {
                    equation.invalid = true;
                    return equation;
                };
                let result_is_unprotected = xml_owned_leaf_paths(self.graph.program, result_ty)
                    .is_some_and(|leaves| leaves.is_empty());
                // A by-value C record without view or owner leaves is one complete native
                // result, so each selected field has the authority of the whole value.
                if has_align_declaration
                    || externs.next().is_some()
                    || !result_is_unprotected
                    || extern_.ret != result_ty
                    || !direct_operands_match_modes(
                        &target,
                        &args,
                        &extern_.param_modes,
                        &extern_.params,
                        self.graph.program,
                    )
                    || args.len() != extern_.params.len()
                    || args.iter().zip(&extern_.params).any(|(argument, expected)| {
                        xml_operand_base_ty(self.graph.function, argument) != Some(*expected)
                    })
                {
                    equation.invalid = true;
                    return equation;
                }
                for (argument, expected) in args.iter().zip(&extern_.params) {
                    self.check_whole_operand(&mut equation, argument, *expected);
                }
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::CallWithCleanup(call) => {
                let Some(facts) = xml_direct_call_facts(
                    self.graph.program,
                    &call.target,
                    self.graph.local_contracts,
                ) else {
                    equation.invalid = true;
                    return equation;
                };
                self.add_call_result(&mut equation, XmlCallResult {
                    result: value,
                    result_ty,
                    selected_ty,
                    args: &call.args,
                    callee: None,
                    facts: &facts,
                    cleanup: Some(call.cleanup),
                    modes_match: direct_operands_match_modes(
                        &call.target,
                        &call.args,
                        &facts.modes,
                        &facts.params,
                        self.graph.program,
                    ),
                });
            }
            Rvalue::CallIndirect {
                callee,
                args,
                param_tys,
                ret_ty,
                signature,
            } => {
                let Some(Ty::Fn(id)) = xml_operand_base_ty(self.graph.function, &callee) else {
                    equation.invalid = true;
                    return equation;
                };
                let facts = XmlCallFacts {
                    params: param_tys,
                    modes: signature.param_modes,
                    ret: ret_ty,
                    borrow: signature.return_borrow,
                    region: signature.return_region,
                    cleanup: signature.return_cleanup,
                };
                if !xml_fn_type_facts(self.graph.program, id)
                    .is_some_and(|declared| xml_call_facts_match(self.graph.program, &declared, &facts))
                {
                    equation.invalid = true;
                    return equation;
                }
                let callee_source = self.check_source(&callee, Ty::Fn(id));
                Self::add_required_source(
                    &mut equation,
                    callee_source,
                    OperandRequirement {
                        read: true,
                        callable: true,
                        ..OperandRequirement::default()
                    },
                );
                self.add_call_result(&mut equation, XmlCallResult {
                    result: value,
                    result_ty,
                    selected_ty,
                    args: &args,
                    callee: Some(&callee),
                    facts: &facts,
                    cleanup: None,
                    modes_match: operands_match_modes(
                        &args,
                        &facts.modes,
                        &facts.params,
                        self.graph.program,
                    ),
                });
            }
            Rvalue::CallIndirectWithCleanup(call) => {
                let Some(Ty::Fn(id)) = xml_operand_base_ty(self.graph.function, &call.callee) else {
                    equation.invalid = true;
                    return equation;
                };
                let facts = XmlCallFacts {
                    params: call.param_tys,
                    modes: call.signature.param_modes,
                    ret: call.ret_ty,
                    borrow: call.signature.return_borrow,
                    region: call.signature.return_region,
                    cleanup: call.signature.return_cleanup,
                };
                if !xml_fn_type_facts(self.graph.program, id)
                    .is_some_and(|declared| xml_call_facts_match(self.graph.program, &declared, &facts))
                {
                    equation.invalid = true;
                    return equation;
                }
                let callee_source = self.check_source(&call.callee, Ty::Fn(id));
                Self::add_required_source(
                    &mut equation,
                    callee_source,
                    OperandRequirement {
                        read: true,
                        callable: true,
                        ..OperandRequirement::default()
                    },
                );
                self.add_call_result(&mut equation, XmlCallResult {
                    result: value,
                    result_ty,
                    selected_ty,
                    args: &call.args,
                    callee: Some(&call.callee),
                    facts: &facts,
                    cleanup: Some(call.cleanup),
                    modes_match: operands_match_modes(
                        &call.args,
                        &facts.modes,
                        &facts.params,
                        self.graph.program,
                    ),
                });
            }
            Rvalue::Bitset { op, operands } => {
                let (inputs, result) = op.signature();
                if result != result_ty || !path.is_empty() || inputs.len() != operands.len() {
                    equation.invalid = true;
                    return equation;
                }
                for (operand, ty) in operands.iter().zip(inputs) {
                    if !packed_backing::native_value(self.graph.function, operand, *ty) { equation.invalid = true; }
                    if let Operand::BorrowedPlace(place) = operand {
                        let Some((_, selected)) = self.graph.function.slots.get(place.slot as usize)
                            .and_then(|root| xml_borrowed_path(self.graph.program, *root, &place.path)) else {
                            equation.invalid = true;
                            return equation;
                        };
                        let proof = self.queue(XmlAccessNode::PackedSlotAt(place.slot, selected, value, false));
                        Self::add_required_source(&mut equation, proof, OperandRequirement::READ);
                    }
                    self.check_operand(&mut equation, operand, *ty);
                }
                if result == Ty::Bitset {
                    self.add_operand(&mut equation, &operands[0], inputs[0], Vec::new());
                } else {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::BytesView { bytes, elem } => {
                let bytes_ty = Ty::Slice(Scalar::Int(IntTy { bits: 8, signed: false }));
                let Some(primitive) = align_sema::ty_to_scalar(elem)
                    .filter(|element| align_sema::checked_byte_view_element(*element))
                    .and_then(align_sema::scalar_to_prim)
                else {
                    equation.invalid = true;
                    return equation;
                };
                if result_ty != Ty::Option(Scalar::Slice(primitive))
                    || xml_operand_base_ty(self.graph.function, &bytes) != Some(bytes_ty)
                    || !(path.is_empty() || path.starts_with(&[XmlAccessPathSegment::OptionSome]))
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &bytes, bytes_ty);
                self.add_operand(&mut equation, &bytes, bytes_ty, Vec::new());
            }
            Rvalue::SliceAsBytes { slice, elem } => {
                let source_ty = align_sema::ty_to_scalar(elem).map(Ty::Slice);
                let valid_elem = align_sema::ty_to_scalar(elem)
                    .is_some_and(align_sema::checked_byte_view_element);
                if !valid_elem
                    || result_ty != Ty::Slice(Scalar::Int(IntTy { bits: 8, signed: false }))
                    || source_ty.is_none()
                    || xml_operand_base_ty(self.graph.function, &slice) != source_ty
                    || !path.is_empty()
                {
                    equation.invalid = true;
                    return equation;
                }
                let Some(source_ty) = source_ty else {
                    equation.invalid = true;
                    return equation;
                };
                self.check_operand(&mut equation, &slice, source_ty);
                self.add_operand(&mut equation, &slice, source_ty, Vec::new());
            }
            Rvalue::Chunks { src, n, elem } => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                let Some(primitive) = align_sema::ty_to_scalar(elem)
                    .and_then(align_sema::scalar_to_prim)
                    .filter(|_| xml_numeric_scalar_ty(elem) || matches!(elem, Ty::Bool | Ty::Char | Ty::Str))
                else {
                    equation.invalid = true;
                    return equation;
                };
                let source_ty = Ty::Slice(align_sema::prim_to_scalar(primitive));
                if result_ty != Ty::DynSliceArray(primitive)
                    || xml_operand_base_ty(self.graph.function, &src) != Some(source_ty)
                    || xml_operand_base_ty(self.graph.function, &n) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, &n, i64_ty);
                self.check_whole_operand(&mut equation, &src, source_ty);
                match path.split_first() {
                    // Only the new array of headers is owned. Its views retain their source.
                    None => equation.seed = Some(XmlAccessProvenance::Owned),
                    // Each header is a view of the source; a further Element reads its items.
                    Some((XmlAccessPathSegment::Element, rest)) => {
                        self.add_operand(&mut equation, &src, selected_ty, rest.to_vec());
                    }
                    Some(_) => equation.invalid = true,
                }
            }
            Rvalue::IndexedFieldView(input) => {
                let Operand::BorrowedElementPlace(place) = input else {
                    equation.invalid = true;
                    return equation;
                };
                let element = align_sema::indexed_field_view_element(place.element_ty,
                    &self.graph.program.structs, &self.graph.program.tuples,
                    &self.graph.program.enums, &self.graph.program.tagged_types);
                if element.map(Ty::Slice) != Some(result_ty)
                    || !(path.is_empty() || path.starts_with(&[XmlAccessPathSegment::Element]))
                {
                    equation.invalid = true;
                } else {
                    self.check_indexed_array_field_read(&mut equation, &place, true);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::SubSlice {
                base,
                start,
                len,
                elem,
            } => {
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                let base_ty = xml_operand_base_ty(self.graph.function, &base);
                let relation_matches = match base_ty {
                    Some(Ty::Str | Ty::String) => {
                        result_ty == Ty::Str
                            && elem
                                == Ty::Int(IntTy {
                                    bits: 8,
                                    signed: false,
                                })
                    }
                    Some(Ty::Slice(element) | Ty::DynArray(element)) => {
                        result_ty == Ty::Slice(element) && elem == scalar_to_ty(element)
                    }
                    Some(Ty::Array(element, _)) => {
                        result_ty == Ty::Slice(element) && elem == scalar_to_ty(element)
                    }
                    Some(Ty::DynStructArray(id, Layout::Aos)) => {
                        result_ty == Ty::Slice(Scalar::Struct(id)) && elem == Ty::Struct(id)
                    }
                    // Some of the headers which `chunks` stored.
                    Some(Ty::DynSliceArray(element)) => {
                        result_ty == Ty::DynSliceArray(element)
                            && elem == Ty::Slice(align_sema::prim_to_scalar(element))
                    }
                    _ => false,
                };
                let source_path = if path.is_empty() {
                    Some(Vec::new())
                } else if path.starts_with(&[XmlAccessPathSegment::Element]) {
                    Some(path.clone())
                } else {
                    None
                };
                if source_path.is_none()
                    || !relation_matches
                    || xml_operand_base_ty(self.graph.function, &start) != Some(i64_ty)
                    || xml_operand_base_ty(self.graph.function, &len) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &start, i64_ty);
                    self.check_operand(&mut equation, &len, i64_ty);
                    let Some(base_ty) = base_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    let source_path = source_path.unwrap_or_default();
                    let Some(source_selected) =
                        xml_selected_ty(self.graph.program, base_ty, &source_path)
                    else {
                        equation.invalid = true;
                        return equation;
                    };
                    if path.is_empty() || source_selected == selected_ty {
                        self.add_read_operand(
                            &mut equation,
                            &base,
                            source_selected,
                            source_path,
                        );
                    } else {
                        equation.invalid = true;
                    }
                }
            }
            Rvalue::SliceLen(input) => {
                let i64_ty = Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                });
                let input_ty = xml_operand_base_ty(self.graph.function, &input);
                let input_is_view = matches!(
                    input_ty,
                    Some(
                        Ty::Str
                            | Ty::String
                            | Ty::Slice(_)
                            | Ty::Array(_, _)
                            | Ty::StructArray(_, _)
                            | Ty::DynArray(_)
                            | Ty::DynStructArray(_, _)
                            | Ty::DynSliceArray(_)
                            | Ty::DynVecArray(..)
                            | Ty::DynMaskArray(..)
                            | Ty::DynFixedArray(..)
                            | Ty::DynFixedStructArray(..)
                            | Ty::DynResponseArray
                            | Ty::Soa(_)
                    )
                );
                if result_ty != i64_ty || !path.is_empty() || !input_is_view {
                    equation.invalid = true;
                } else {
                    let Some(input_ty) = input_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    if let Operand::BorrowedElementPlace(place) = &input {
                        self.check_indexed_array_field_read(&mut equation, place, false);
                    } else {
                        self.check_operand(&mut equation, &input, input_ty);
                    }
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::FsReadFile { path: input, out }
            | Rvalue::FsCreatePrivateTempDir { prefix: input, out } => {
                let i32_ty = Ty::Int(IntTy {
                    bits: 32,
                    signed: true,
                });
                if result_ty != i32_ty
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &input) != Some(Ty::Str)
                    || self.graph.function.slots.get(out as usize) != Some(&Ty::String)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &input, Ty::Str);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::StrLit(_) => {
                if result_ty != Ty::Str || !path.is_empty() {
                    equation.invalid = true;
                } else {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::Template(pieces, arena) => {
                if result_ty != Ty::Str || !path.is_empty()
                    || pieces.iter().any(|piece| matches!(piece, crate::TemplatePiece::JsonDoc(_))) {
                    equation.invalid = true;
                } else {
                    for piece in &pieces {
                        if !self.check_template_piece(&mut equation, piece) {
                            equation.invalid = true;
                        }
                    }
                    if let Some(arena) = &arena {
                        if xml_operand_base_ty(self.graph.function, arena)
                            != Some(Ty::ArenaHandle)
                        {
                            equation.invalid = true;
                        } else {
                            self.check_operand(&mut equation, arena, Ty::ArenaHandle);
                        }
                    }
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::StrTrim { recv, .. } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &recv) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else {
                    self.add_operand(&mut equation, &recv, Ty::Str, Vec::new());
                }
            }
            Rvalue::StrClone(operand) => {
                let source_ty = xml_operand_base_ty(self.graph.function, &operand);
                if result_ty != Ty::String
                    || !path.is_empty()
                    || !matches!(source_ty, Some(Ty::Str | Ty::String))
                {
                    equation.invalid = true;
                } else {
                    let Some(source_ty) = source_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.check_read_operand(&mut equation, &operand, source_ty);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::CloneIn { value, handle } => {
                let source_ty = xml_operand_base_ty(self.graph.function, &value);
                let byte_view = Ty::Slice(Scalar::Int(IntTy {
                    bits: 8,
                    signed: false,
                }));
                let cloneable = matches!(result_ty, Ty::Str) || result_ty == byte_view
                    || align_sema::region_plain_type_ok(
                        result_ty,
                        &self.graph.program.structs,
                        &self.graph.program.enums,
                        &self.graph.program.tagged_types,
                    );
                if source_ty != Some(result_ty)
                    || !cloneable
                    || xml_operand_base_ty(self.graph.function, &handle)
                        != Some(Ty::ArenaHandle)
                {
                    equation.invalid = true;
                } else {
                    self.check_whole_operand(&mut equation, &value, result_ty);
                    let source = self.source(&value, selected_ty, path);
                    Self::add_required_source(
                        &mut equation,
                        source,
                        OperandRequirement::READ,
                    );
                    self.check_operand(&mut equation, &handle, Ty::ArenaHandle);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::BufferNew { capacity, fill, alignment, pages } => {
                self.check_operand(&mut equation, &alignment, Ty::Int(align_sema::IntTy { bits: 64, signed: true }));
                self.check_operand(&mut equation, &pages, Ty::Int(align_sema::IntTy { bits: 32, signed: true }));
                if result_ty != Ty::Buffer { equation.invalid = true; }
                self.check_operand(&mut equation, &capacity, Ty::Int(align_sema::IntTy { bits: 64, signed: true }));
                if let Some(fill) = &fill {
                    self.check_operand(&mut equation, fill, Ty::Int(align_sema::IntTy { bits: 8, signed: false }));
                }
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::ArrayBuilderNew { elem, region, capacity } => {
                self.check_operand(&mut equation, &capacity, Ty::Int(align_sema::IntTy { bits: 64, signed: true }));
                let element = xml_selected_ty(
                    self.graph.program,
                    result_ty,
                    &[XmlAccessPathSegment::Element],
                );
                let builder_shape = xml_array_builder_output(result_ty).is_some();
                let region_valid = region.as_ref().is_none_or(|region| {
                    xml_operand_base_ty(self.graph.function, region) == Some(Ty::ArenaHandle)
                });
                if !builder_shape || element != Some(elem) || !region_valid {
                    equation.invalid = true;
                } else {
                    if let Some(region) = &region {
                        self.check_operand(&mut equation, region, Ty::ArenaHandle);
                    }
                    equation.seed = Some(if path.is_empty() || region.is_none() {
                        XmlAccessProvenance::Owned
                    } else {
                        XmlAccessProvenance::Shared
                    });
                }
            }
            Rvalue::ArrayBuilderBuild { builder } => {
                let Some(builder_ty) = xml_operand_base_ty(self.graph.function, &builder) else {
                    equation.invalid = true;
                    return equation;
                };
                if xml_array_builder_output(builder_ty) != Some(result_ty) {
                    equation.invalid = true;
                } else {
                    self.check_whole_operand(&mut equation, &builder, builder_ty);
                    if path.is_empty() {
                        self.add_operand(&mut equation, &builder, builder_ty, Vec::new());
                    } else {
                        self.add_operand(&mut equation, &builder, selected_ty, path);
                    }
                }
            }
            Rvalue::StrSplit { source, separator } => {
                self.check_operand(&mut equation, &source, Ty::Str);
                self.check_operand(&mut equation, &separator, Ty::Str);
                if result_ty != Ty::DynArray(Scalar::Str)
                    || xml_operand_base_ty(self.graph.function, &source) != Some(Ty::Str)
                    || xml_operand_base_ty(self.graph.function, &separator) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else if path.is_empty() {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                } else if path.as_slice() == [XmlAccessPathSegment::Element] {
                    self.add_read_operand(&mut equation, &source, Ty::Str, Vec::new());
                } else {
                    equation.invalid = true;
                }
            }
            Rvalue::PathJoin { a, b } => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &a) != Some(Ty::Str)
                    || xml_operand_base_ty(self.graph.function, &b) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &a, Ty::Str);
                    self.check_operand(&mut equation, &b, Ty::Str);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::PathNormalize { path: source } => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &source) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &source, Ty::Str);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::EncodingEncode { kind, data } => {
                let data_ty = xml_operand_base_ty(self.graph.function, &data);
                let byte_view = matches!(
                    data_ty,
                    Some(Ty::Str | Ty::String | Ty::Slice(Scalar::Int(IntTy {
                        bits: 8,
                        signed: false,
                    })))
                );
                let valid_input = if kind == hir::EncodingKind::Html {
                    data_ty == Some(Ty::Str)
                } else {
                    byte_view
                };
                if result_ty != Ty::String || !path.is_empty() || !valid_input {
                    equation.invalid = true;
                } else {
                    let Some(data_ty) = data_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.check_operand(
                        &mut equation,
                        &data,
                        data_ty,
                    );
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::RegexReplace {
                regex, text, repl, ..
            } => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &regex) != Some(Ty::Regex)
                    || xml_operand_base_ty(self.graph.function, &text) != Some(Ty::Str)
                    || xml_operand_base_ty(self.graph.function, &repl) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &regex, Ty::Regex);
                    self.check_operand(&mut equation, &text, Ty::Str);
                    self.check_operand(&mut equation, &repl, Ty::Str);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::CliUsage { cmd } => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &cmd) != Some(Ty::CliCommand)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &cmd, Ty::CliCommand);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::StaticData(_) => {
                if result_ty != Ty::Raw || !path.is_empty() {
                    equation.invalid = true;
                } else {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::StaticDescriptorView { ptr, .. } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &ptr) != Some(Ty::Raw)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &ptr, Ty::Raw);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::PathComponent { path: source, .. } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &source) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else {
                    self.add_operand(&mut equation, &source, Ty::Str, Vec::new());
                }
            }
            Rvalue::CliGetStr { parsed, name } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &parsed) != Some(Ty::CliParsed)
                    || xml_operand_base_ty(self.graph.function, &name) != Some(Ty::Str)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &parsed, Ty::CliParsed);
                    self.check_operand(&mut equation, &name, Ty::Str);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::RunOutputView { out, .. } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &out) != Some(Ty::RunOutput)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &out, Ty::RunOutput);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::HttpSseStreamLastEventId { stream } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &stream)
                        != Some(Ty::HttpSseStream)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &stream, Ty::HttpSseStream);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::HttpCtxMethod { ctx } | Rvalue::HttpCtxPath { ctx } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || !matches!(xml_operand_base_ty(self.graph.function, &ctx), Some(Ty::HttpRequestCtx | Ty::HttpRequestView))
                {
                    equation.invalid = true;
                } else {
                    if let Some(ty) = xml_operand_base_ty(self.graph.function, &ctx) {
                        self.check_operand(&mut equation, &ctx, ty);
                    }
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::BuilderToString(builder) => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &builder) != Some(Ty::Builder)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &builder, Ty::Builder);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::BuilderNew { capacity } => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                if result_ty != Ty::Builder
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &capacity) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &capacity, i64_ty);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::TemplateHtmlToString { resource, output } => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &output)
                        != Some(Ty::Resource(resource))
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(
                        &mut equation,
                        &output,
                        Ty::Resource(resource),
                    );
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::TemplateHtmlNew { resource } => {
                if result_ty != Ty::Resource(resource)
                    || !path.is_empty()
                    || self.graph.program.resources.get(resource as usize).is_none()
                {
                    equation.invalid = true;
                } else {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::CodecOpen { input, error_enum } => {
                let bytes = Ty::Slice(Scalar::Int(IntTy { bits: 8, signed: false }));
                let whole = path.is_empty();
                let ok = path.as_slice() == [XmlAccessPathSegment::ResultOk];
                let err = path.as_slice() == [XmlAccessPathSegment::ResultErr];
                if result_ty != Ty::Result(Scalar::CodecBatch, Scalar::Enum(error_enum))
                    || !builtin_error_enum_is_exact(self.graph.program, error_enum)
                    || !(whole || ok || err)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &input, bytes);
                    equation.seed = Some(XmlAccessProvenance::Shared);
                    // Only the complete Result is always present. A payload needs its tag guard.
                    equation.absent = !whole;
                }
            }
            Rvalue::XmlParse {
                input,
                error_enum,
                cleanup,
            } => {
                let valid = result_ty
                    == Ty::Result(Scalar::XmlReader, Scalar::Enum(error_enum))
                    && xml_operand_base_ty(self.graph.function, &input) == Some(Ty::String)
                    && cleanup != value
                    && self.graph.function.value_tys.get(cleanup as usize) == Some(&Ty::Bool)
                    && self.graph.primary_definitions.get(cleanup as usize) == Some(&0)
                    && self.graph.auxiliary_definitions.get(cleanup as usize) == Some(&1);
                if !valid {
                    equation.invalid = true;
                    return equation;
                }
                let input = self.check_source(&input, Ty::String);
                Self::add_required_source(
                    &mut equation,
                    input,
                    OperandRequirement {
                        read: true,
                        move_value: true,
                        ..OperandRequirement::default()
                    },
                );
                let whole_result = path.is_empty() && selected_ty == result_ty;
                let reader_payload = path.as_slice() == [XmlAccessPathSegment::ResultOk]
                    && selected_ty == Ty::XmlReader;
                let error_payload = path.as_slice() == [XmlAccessPathSegment::ResultErr]
                    && selected_ty == Ty::Enum(error_enum);
                if whole_result || reader_payload || error_payload {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                } else {
                    equation.invalid = true;
                }
            }
            Rvalue::XmlAttributeValue { reader, index } => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &reader) != Some(Ty::XmlReader)
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &reader, Ty::XmlReader);
                    self.check_operand(&mut equation, &index, i64_ty);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::XmlText { reader } => {
                if result_ty != Ty::String
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &reader) != Some(Ty::XmlReader)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &reader, Ty::XmlReader);
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::XmlAttributeCount(reader) => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                if result_ty != i64_ty
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &reader) != Some(Ty::XmlReader)
                {
                    equation.invalid = true;
                } else {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::XmlNext { reader, event_enum } => {
                if result_ty != Ty::Option(Scalar::Enum(event_enum))
                    || !xml_event_definition_valid(self.graph.program, event_enum)
                    || !(path.is_empty() || path.as_slice() == [XmlAccessPathSegment::OptionSome])
                {
                    equation.invalid = true;
                } else {
                    let source = self.check_source(&reader, Ty::XmlReader);
                    Self::add_required_source(&mut equation, source,
                        xml_mode_requirement(self.graph.program, Ty::XmlReader, align_ast::ParamMode::BorrowMut));
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            Rvalue::CodecBatchName(batch, index) => {
                if result_ty != Ty::Option(Scalar::Str)
                    || !(path.is_empty() || path.as_slice() == [XmlAccessPathSegment::OptionSome])
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &batch, Ty::CodecBatch);
                    self.check_operand(&mut equation, &index, Ty::Int(IntTy { bits: 64, signed: true }));
                    equation.seed = Some(XmlAccessProvenance::Shared);
                }
            }
            Rvalue::CodecColumnAt { column, index, kind } => {
                let (column_ty, scalar) = match kind {
                    hir::CodecPutKind::I64 => (Ty::CodecI64Column, Scalar::Int(IntTy { bits: 64, signed: true })),
                    hir::CodecPutKind::F64 => (Ty::CodecF64Column, Scalar::Float(FloatTy { bits: 64 })),
                    hir::CodecPutKind::Bool => (Ty::CodecBoolColumn, Scalar::Bool),
                    hir::CodecPutKind::Str => (Ty::CodecStrColumn, Scalar::Str),
                };
                if result_ty != Ty::Option(scalar)
                    || !(path.is_empty() || path.as_slice() == [XmlAccessPathSegment::OptionSome])
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &column, column_ty);
                    self.check_operand(&mut equation, &index, Ty::Int(IntTy { bits: 64, signed: true }));
                    equation.seed = Some(if scalar == Scalar::Str { XmlAccessProvenance::Shared } else { XmlAccessProvenance::Owned });
                }
            }
            Rvalue::XmlName { reader } => {
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &reader) != Some(Ty::XmlReader)
                {
                    equation.invalid = true;
                } else {
                    self.add_operand(
                        &mut equation,
                        &reader,
                        Ty::XmlReader,
                        Vec::new(),
                    );
                }
            }
            Rvalue::XmlAttributeName { reader, index } => {
                let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
                if result_ty != Ty::Str
                    || !path.is_empty()
                    || xml_operand_base_ty(self.graph.function, &reader) != Some(Ty::XmlReader)
                    || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                {
                    equation.invalid = true;
                } else {
                    self.check_operand(&mut equation, &index, i64_ty);
                    self.add_operand(
                        &mut equation,
                        &reader,
                        Ty::XmlReader,
                        Vec::new(),
                    );
                }
            }
            Rvalue::Un(operation, operand) => {
                let operation_matches = match operation {
                    // Source has no vector negation; `v - a * b` contracts to `fma(-a, b, v)`.
                    UnOp::Neg => xml_numeric_scalar_ty(result_ty)
                        || xml_numeric_vector_shape(result_ty)
                            .is_some_and(|(element, _)| matches!(element, Scalar::Float(_))),
                    UnOp::Not => result_ty == Ty::Bool,
                    UnOp::BitNot => {
                        matches!(result_ty, Ty::Int(_)) && xml_numeric_scalar_ty(result_ty)
                            || xml_numeric_vector_shape(result_ty)
                                .is_some_and(|(element, _)| matches!(element, Scalar::Int(_)))
                    }
                };
                if !path.is_empty()
                    || !operation_matches
                    || xml_operand_base_ty(self.graph.function, &operand) != Some(result_ty)
                {
                    equation.invalid = true;
                } else {
                    self.add_operand(&mut equation, &operand, result_ty, Vec::new());
                }
            }
            Rvalue::Cast { operand, from, to } => {
                if !path.is_empty()
                    || result_ty != to
                    || xml_operand_base_ty(self.graph.function, &operand) != Some(from)
                    || align_sema::ty_is_move(result_ty, &self.graph.program.structs, &self.graph.program.tuples, &self.graph.program.enums, &self.graph.program.tagged_types)
                {
                    equation.invalid = true;
                } else {
                    self.add_operand(&mut equation, &operand, from, Vec::new());
                }
            }
            Rvalue::Bin(operation, left, right) => {
                let left_ty = xml_operand_base_ty(self.graph.function, &left);
                let right_ty = xml_operand_base_ty(self.graph.function, &right);
                // Sema and gen_bin retain the scalar operand for broadcasts in either order.
                // The vector fixes both the numeric element and lane count; masks are results
                // of comparisons only, never numeric operands or logical vectors.
                if matches!(left_ty, Some(Ty::Vec(..)))
                    || matches!(right_ty, Some(Ty::Vec(..)))
                {
                    let vector = left_ty.and_then(xml_numeric_vector_shape)
                        .or_else(|| right_ty.and_then(xml_numeric_vector_shape));
                    let relation_matches = vector.is_some_and(|(element, lanes)| {
                        let vector_ty = Ty::Vec(element, lanes);
                        let scalar_ty = scalar_to_ty(element);
                        let operand_matches = |ty| ty == Some(vector_ty) || ty == Some(scalar_ty);
                        operand_matches(left_ty)
                            && operand_matches(right_ty)
                            && match operation {
                                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                                    result_ty == vector_ty
                                }
                                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                                    result_ty == Ty::Mask(element, lanes)
                                }
                                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor
                                | BinOp::Shl | BinOp::Shr => {
                                    matches!(element, Scalar::Int(_)) && result_ty == vector_ty
                                }
                                BinOp::And | BinOp::Or => false,
                            }
                    });
                    if !path.is_empty() || !relation_matches {
                        equation.invalid = true;
                    } else if let (Some(left_ty), Some(right_ty)) = (left_ty, right_ty) {
                        self.add_operand(&mut equation, &left, left_ty, Vec::new());
                        self.add_operand(&mut equation, &right, right_ty, Vec::new());
                    }
                    return equation;
                }
                let operand_ty = left_ty.filter(|left_ty| Some(*left_ty) == right_ty);
                let relation_matches = match operation {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        operand_ty == Some(result_ty)
                            && xml_numeric_scalar_ty(result_ty)
                    }
                    BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr => {
                        operand_ty == Some(result_ty)
                            && matches!(result_ty, Ty::Int(_))
                            && xml_numeric_scalar_ty(result_ty)
                    }
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge => {
                        result_ty == Ty::Bool
                            && operand_ty.is_some_and(|ty| {
                                xml_numeric_scalar_ty(ty)
                                    || matches!(ty, Ty::Char | Ty::Str)
                                    || (ty == Ty::Bool && matches!(operation, BinOp::Eq | BinOp::Ne))
                            })
                    }
                    BinOp::And | BinOp::Or => {
                        result_ty == Ty::Bool && operand_ty == Some(Ty::Bool)
                    }
                };
                if !path.is_empty()
                    || !relation_matches
                {
                    equation.invalid = true;
                } else {
                    let Some(operand_ty) = operand_ty else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.add_operand(&mut equation, &left, operand_ty, Vec::new());
                    self.add_operand(&mut equation, &right, operand_ty, Vec::new());
                }
            }
            Rvalue::FloatBin { op, a, b, mode } => {
                let left_ty = xml_operand_base_ty(self.graph.function, &a);
                let right_ty = xml_operand_base_ty(self.graph.function, &b);
                let operand_matches = if let Ty::Vec(Scalar::Float(float), lanes) = result_ty {
                    let scalar = Ty::Float(float);
                    [left_ty, right_ty]
                        .into_iter()
                        .all(|ty| ty == Some(result_ty) || ty == Some(scalar))
                        && lanes > 0
                } else {
                    left_ty == Some(result_ty) && right_ty == Some(result_ty)
                };
                if !path.is_empty()
                    || mode.has_unknown()
                    || !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul)
                    || !matches!(result_ty, Ty::Float(_) | Ty::Vec(Scalar::Float(_), _))
                    || !operand_matches
                {
                    equation.invalid = true;
                } else {
                    let (Some(left_ty), Some(right_ty)) = (left_ty, right_ty) else {
                        equation.invalid = true;
                        return equation;
                    };
                    self.add_operand(
                        &mut equation,
                        &a,
                        left_ty,
                        Vec::new(),
                    );
                    self.add_operand(
                        &mut equation,
                        &b,
                        right_ty,
                        Vec::new(),
                    );
                }
            }
            Rvalue::FloatFma { ty, a, b, c, mode } => {
                let operand_tys = [
                    xml_operand_base_ty(self.graph.function, &a),
                    xml_operand_base_ty(self.graph.function, &b),
                    xml_operand_base_ty(self.graph.function, &c),
                ];
                let operands_match = if let Ty::Vec(Scalar::Float(float), lanes) = ty {
                    let scalar = Ty::Float(float);
                    operand_tys
                        .iter()
                        .all(|operand| *operand == Some(ty) || *operand == Some(scalar))
                        && lanes > 0
                } else {
                    operand_tys.iter().all(|operand| *operand == Some(ty))
                };
                if !path.is_empty()
                    || result_ty != ty
                    || !mode.contract()
                    || mode.has_unknown()
                    || !matches!(ty, Ty::Float(_) | Ty::Vec(Scalar::Float(_), _))
                    || !operands_match
                {
                    equation.invalid = true;
                } else {
                    for (operand, operand_ty) in
                        [a, b, c].into_iter().zip(operand_tys.into_iter().flatten())
                    {
                        self.add_operand(&mut equation, &operand, operand_ty, Vec::new());
                    }
                }
            }
            Rvalue::IntArith {
                mode, int_ty, a, b, ..
            } => {
                let (payload_path, relation_matches) = match mode {
                    align_sema::ArithMode::Saturating => (Vec::new(), result_ty == int_ty),
                    align_sema::ArithMode::Checked => (
                        vec![XmlAccessPathSegment::OptionSome],
                        xml_option_payload(self.graph.program, result_ty) == Some(int_ty),
                    ),
                };
                if !relation_matches
                    || !(path.is_empty() || path == payload_path)
                    || xml_operand_base_ty(self.graph.function, &a) != Some(int_ty)
                    || xml_operand_base_ty(self.graph.function, &b) != Some(int_ty)
                {
                    equation.invalid = true;
                } else {
                    self.add_operand(&mut equation, &a, int_ty, Vec::new());
                    self.add_operand(&mut equation, &b, int_ty, Vec::new());
                }
            }
            Rvalue::MathOp { fn_, ty, operands } => {
                let expected = math_operation_result(self.graph.function, fn_, ty, &operands);
                if !path.is_empty() || Some(result_ty) != expected {
                    equation.invalid = true;
                } else {
                    for operand in &operands {
                        self.add_operand(&mut equation, operand, ty, Vec::new());
                    }
                }
            }
            Rvalue::VecSumWhere { ref vec, elem, n, mode, .. }
            | Rvalue::VecDot { a: ref vec, elem, n, mode, .. }
            | Rvalue::VecSum { ref vec, elem, n, mode } => {
                let function = self.graph.function;
                let Some(vec_ty) = xml_operand_base_ty(function, vec) else {
                    equation.invalid = true;
                    return equation;
                };
                let Some((element, lanes)) = xml_numeric_vector_shape(vec_ty) else {
                    equation.invalid = true;
                    return equation;
                };
                if !path.is_empty() || result_ty != elem || scalar_to_ty(element) != elem
                    || lanes != n || !direct_value_form(function, vec) || mode.has_unknown()
                    || (!matches!(elem, Ty::Float(_)) && !mode.is_empty())
                {
                    equation.invalid = true;
                    return equation;
                }
                self.check_operand(&mut equation, vec, vec_ty);
                match &definition {
                    Rvalue::VecDot { b, .. } if direct_value_form(function, b) => {
                        self.check_operand(&mut equation, b, vec_ty);
                    }
                    Rvalue::VecSumWhere { mask, .. } if direct_value_form(function, mask) => {
                        let mask_ty = xml_operand_base_ty(function, mask);
                        if let Some(ty) = mask_ty.filter(|t| align_sema::mask_gates_vector(*t, element, n)) {
                            self.check_operand(&mut equation, mask, ty);
                        } else {
                            equation.invalid = true;
                        }
                    }
                    Rvalue::VecSum { .. } => {}
                    _ => equation.invalid = true,
                }
                equation.seed = Some(XmlAccessProvenance::Owned);
            }
            Rvalue::TaskTake(task) => {
                let program = self.graph.program;
                if xml_operand_base_ty(self.graph.function, &task) != align_sema::ty_to_scalar(result_ty).map(Ty::Task)
                    || !align_sema::task_result_type(result_ty, &program.structs, &program.tuples, &program.enums, &program.tagged_types)
                    || !align_sema::needs_drop_flag(result_ty, &program.structs, &program.tuples, &program.enums, &program.tagged_types)
                {
                    equation.invalid = true;
                } else {
                    // Every selected payload belongs to this fresh owner; the admitted complete
                    // graph contains no borrowed/native authority. Wait/move replay and callable
                    // preflight independently authenticate the Task producer and extraction.
                    equation.seed = Some(XmlAccessProvenance::Owned);
                }
            }
            // Exhaustive non-protected producers. Keeping this in the equation match
            // makes a missing semantic producer arm a compiler error, not a fallback.
            Rvalue::SqliteCallbackDescriptor(..)
            | Rvalue::ArenaBegin
            | Rvalue::TgBegin
            | Rvalue::SpawnTask { .. }
            | Rvalue::TgWaitResult { .. }
            | Rvalue::HeapAlloc(..)
            | Rvalue::RawAlloc(..)
            | Rvalue::RawTryAlloc { .. }
            | Rvalue::ColumnBatchCreate { .. }
            | Rvalue::ColumnBatchAppend { .. }
            | Rvalue::RawNull
            | Rvalue::RawLoad { .. }
            | Rvalue::RawPointerLoad { .. }
            | Rvalue::RawOffset { .. }
            | Rvalue::RawIsNull(..)
            | Rvalue::ResourceFromRaw { .. }
            | Rvalue::ResourceBorrow { .. }
            | Rvalue::ResourceRaw { .. }
            | Rvalue::ResourceIntoRaw { .. }
            | Rvalue::BoxGet(..)
            | Rvalue::BoxClone(..)
            | Rvalue::VecExtract { .. }
            | Rvalue::VecInsert { .. }
            | Rvalue::VecMinMax { .. }
            | Rvalue::MaskAny { .. }
            | Rvalue::VecLoad { .. }
            | Rvalue::ParMap { .. }
            | Rvalue::SlicePtr(..)
            | Rvalue::ViewsApart(..)
            | Rvalue::StrPredicate { .. }
            | Rvalue::StrIsTrimmed { .. }
            | Rvalue::BuilderWriteStr(..)
            | Rvalue::BuilderWriteInt(..)
            | Rvalue::BuilderWriteBool(..)
            | Rvalue::BuilderWriteChar(..)
            | Rvalue::BuilderWriteFloat(..)
            | Rvalue::TemplateHtmlWrite { .. }
            | Rvalue::TemplateHtmlRaw { .. }
            | Rvalue::JsonEncode { .. }
            | Rvalue::JsonDecode { .. }
            | Rvalue::JsonOwnedDecode { .. }
            | Rvalue::JsonDecodeArray { .. }
            | Rvalue::StrParseI64 { .. }
            | Rvalue::JsonDecodeScalar { .. }
            | Rvalue::JsonDecodeStructArray { .. }
            | Rvalue::JsonDecodeSoa { .. }
            | Rvalue::CsvDecode { .. }
            | Rvalue::JsonDecodeUnion { .. }
            | Rvalue::JsonDoc { .. }
            | Rvalue::JsonDocKind { .. }
            | Rvalue::JsonDocGet { .. }
            | Rvalue::JsonDocAt { .. }
            | Rvalue::JsonDocAsStr { .. }
            | Rvalue::JsonDocAsScalar { .. }
            | Rvalue::JsonDocLen { .. }
            | Rvalue::JsonDocKey { .. }
            | Rvalue::JsonDocCollect { .. }
            | Rvalue::JsonScanNew { .. }
            | Rvalue::JsonScanNext { .. }
            | Rvalue::ReaderOpen { .. }
            | Rvalue::ReaderOpenBeneath { .. }
            | Rvalue::ReaderOpenBeneathSingleLink { .. }
            | Rvalue::WriterCreate { .. }
            | Rvalue::WriterCreateExclusive { .. }
            | Rvalue::WriterCreateExclusiveBeneath { .. }
            | Rvalue::ReaderStdin
            | Rvalue::WriterStd { .. }
            | Rvalue::ReaderRead(..)
            | Rvalue::ReaderBuffered(..)
            | Rvalue::ReaderReadLine(..)
            | Rvalue::BytesAsStr { .. }
            | Rvalue::WriterWrite(..)
            | Rvalue::WriterWriteBuilder(..)
            | Rvalue::WriterFlush(..) | Rvalue::WriterSync(..)
            | Rvalue::LogNew(..)
            | Rvalue::LogEnabled(..)
            | Rvalue::LogLine(..)
            | Rvalue::LogLineBuilder(..)
            | Rvalue::LogFlush(..)
            | Rvalue::CodecBatchRows(..)
            | Rvalue::CodecBatchColumns(..)
            | Rvalue::CodecBatchKind(..)
            | Rvalue::CodecBatchFind(..)
            | Rvalue::CodecBatchColumn { .. }
            | Rvalue::CodecColumnLen(..)
            | Rvalue::CodecEncoderNew { .. }
            | Rvalue::CodecEncoderPut { .. }
            | Rvalue::CodecEncoderFinish(..)
            | Rvalue::OsHost { .. }
            | Rvalue::OsIdentity { .. }
            | Rvalue::OsMemory { .. }
            | Rvalue::FrameInnerJoin { .. }
            | Rvalue::CompressStream { .. } | Rvalue::IoCopy(..)
            | Rvalue::FileCreateRw { .. }
            | Rvalue::FileOpenRw { .. }
            | Rvalue::FileOpenRo { .. } | Rvalue::FileCreateRwExclusive { .. }
            | Rvalue::FilePread { .. } | Rvalue::FilePreadInto { .. } | Rvalue::FileReadAt { .. }
            | Rvalue::FilePwrite { .. }
            | Rvalue::FileLen { .. } | Rvalue::FileSync(..)
            | Rvalue::BufferBytes(..) | Rvalue::BuilderBytes(..)
            | Rvalue::BufferLen(..)
            | Rvalue::BufferCapacity(..)
            | Rvalue::BuilderLen(..) | Rvalue::ArrayBuilderLen(..) | Rvalue::ArrayBuilderRead { .. }
            | Rvalue::BytesRead { .. }
            | Rvalue::BytesSet { .. }
            | Rvalue::BytesFill { .. }
            | Rvalue::BytesCopyFrom { .. }
            | Rvalue::BufferPut { .. }
            | Rvalue::BufferAppend { .. }
            | Rvalue::BufferAppendFilled { .. }
            | Rvalue::ArrayBuilderPush { .. }
            | Rvalue::ArrayBuilderPushStr { .. }
            | Rvalue::ArrayBuilderAppend { .. }
            | Rvalue::FsWriteFile { .. }
            | Rvalue::FsWriteFileBuilder { .. }
            | Rvalue::FsExists { .. }
            | Rvalue::FsRemove { .. }
            | Rvalue::FsCreateDir { .. } | Rvalue::FsIsDir { .. } | Rvalue::FsTree { .. } | Rvalue::ProcessLive { .. }
            | Rvalue::FsRemoveEmptyDir { .. }
            | Rvalue::RenameNoReplace { .. }
            | Rvalue::FsReadDir { .. }
            | Rvalue::DnsResolve { .. }
            | Rvalue::TcpConnect { .. }
            | Rvalue::ConnReader(..)
            | Rvalue::ConnWriter(..)
            | Rvalue::TcpReadTimeout { .. }
            | Rvalue::TcpWriteTimeout { .. }
            | Rvalue::TcpListen { .. }
            | Rvalue::TcpAccept { .. }
            | Rvalue::UdpBind { .. }
            | Rvalue::UdpSendTo { .. }
            | Rvalue::UnixSocket { .. } | Rvalue::SocketObserve { .. }
            | Rvalue::ProcessSpawn { .. }
            | Rvalue::ChildWait { .. }
            | Rvalue::ChildKill { .. }
            | Rvalue::ProcessExec { .. }
            | Rvalue::FsReadFileView { .. }
            | Rvalue::FsReadBytesView { .. }
            | Rvalue::EnvGet { .. }
            | Rvalue::EnvSet { .. }
            | Rvalue::TimeNow
            | Rvalue::ProcessCpuCount
            | Rvalue::TimeInstant
            | Rvalue::TimeSleep { .. }
            | Rvalue::RegexCompile { .. }
            | Rvalue::RegexIsMatch { .. }
            | Rvalue::RegexFind { .. }
            | Rvalue::RegexFindAll { .. }
            | Rvalue::RegexSplit { .. }
            | Rvalue::RegexCaptures { .. }
            | Rvalue::RegexGroupCount { .. }
            | Rvalue::RegexGroupIndex { .. }
            | Rvalue::CapturesGroup { .. }
            | Rvalue::TimeFormat { .. }
            | Rvalue::TimeParse { .. }
            | Rvalue::BufferTryNew { .. }
            | Rvalue::UnicodeNfc { .. }
            | Rvalue::EncodingDecode { .. }
            | Rvalue::CompressCompress { .. }
            | Rvalue::CompressDecompress { .. }
            | Rvalue::Utf8Valid { .. }
            | Rvalue::CryptoCtEqual { .. }
            | Rvalue::CryptoRandom { .. }
            | Rvalue::CryptoDigestNew | Rvalue::CryptoDigestUpdate { .. } | Rvalue::CryptoDigestFinish(_)
            | Rvalue::CryptoHash { .. }
            | Rvalue::CryptoHmac { .. }
            | Rvalue::CryptoHkdf { .. }
            | Rvalue::CryptoAead { .. }
            | Rvalue::CryptoArgon2(..)
            | Rvalue::CryptoPrivateKeyFromPem { .. }
            | Rvalue::CryptoPublicKeyFromPem { .. }
            | Rvalue::CryptoPublicKeyFromJwk(..)
            | Rvalue::CryptoSign { .. }
            | Rvalue::CryptoVerify(..)
            | Rvalue::RandSeed { .. }
            | Rvalue::RandNext { .. }
            | Rvalue::RandRange { .. }
            | Rvalue::RandShuffle { .. }
            | Rvalue::RandSample { .. }
            | Rvalue::CliCommand { .. }
            | Rvalue::CliFlag { .. }
            | Rvalue::CliParse { .. }
            | Rvalue::CliGetBool { .. }
            | Rvalue::CliGetI64 { .. } | Rvalue::CliGetF64 { .. } | Rvalue::CliOccurrences { .. }
            | Rvalue::HttpRequest { .. }
            | Rvalue::HttpHeader { .. }
            | Rvalue::HttpBody { .. }
            | Rvalue::HttpRequestTimeout { .. }
            | Rvalue::HttpRequestMaxResponseBodyBytes { .. }
            | Rvalue::HttpClientTimeout { .. }
            | Rvalue::HttpClientMaxResponseBodyBytes { .. }
            | Rvalue::Command { .. }
            | Rvalue::CommandCwd { .. }
            | Rvalue::CommandTimeout { .. }
            | Rvalue::CommandMaxCapture { .. }
            | Rvalue::CommandEnv { .. }
            | Rvalue::CommandEnvClear { .. }
            | Rvalue::CommandRun { .. }
            | Rvalue::CommandRunBytes { .. }
            | Rvalue::RunBytesView { .. }
            | Rvalue::HttpParse { .. }
            | Rvalue::HttpRespStatus { .. }
            | Rvalue::HttpRespHeader { .. }
            | Rvalue::HttpRespBody { .. }
            | Rvalue::HttpClient
            | Rvalue::HttpClientGet { .. }
            | Rvalue::HttpClientPost { .. }
            | Rvalue::HttpClientRequest { .. }
            | Rvalue::HttpClientRequestStream { .. }
            | Rvalue::HttpReadStreamStatus { .. }
            | Rvalue::HttpReadStreamHeader { .. }
            | Rvalue::HttpReadStreamRead { .. }
            | Rvalue::HttpReadStreamSse { .. }
            | Rvalue::HttpSseStreamRetryMs { .. }
            | Rvalue::HttpSseStreamNext { .. }
            | Rvalue::HttpTlsClient { .. } | Rvalue::HttpGetMany { .. }
            | Rvalue::HttpServe { .. }
            | Rvalue::HttpAccept { .. }
            | Rvalue::HttpServerMaxRequestBodyBytes { .. }
            | Rvalue::HttpCtxHeader { .. }
            | Rvalue::HttpHeadersCount { .. }
            | Rvalue::HttpHeadersTokensValid { .. }
            | Rvalue::HttpHeadersContainsToken { .. }
            | Rvalue::HttpCtxUpgradeReady { .. }
            | Rvalue::HttpCtxPeerEof { .. }
            | Rvalue::HttpCtxBody { .. }
            | Rvalue::HttpResponseBuilder { .. }
            | Rvalue::HttpRbHeader { .. }
            | Rvalue::HttpRbBody { .. }
            | Rvalue::HttpRespondTimeoutNs { .. } | Rvalue::HttpRespond { .. }
            | Rvalue::HttpRespondStream { .. }
            | Rvalue::HttpRespondUpgrade { .. }
            | Rvalue::HttpUpgradeReadExact { .. }
            | Rvalue::HttpUpgradeWrite { .. }
            | Rvalue::HttpUpgradeDeadline { .. }
            | Rvalue::HttpStreamWriteTimeoutNs { .. } | Rvalue::HttpServerAcceptTimeoutNs { .. }
            | Rvalue::HttpUpgradeShutdown { .. }
            | Rvalue::HttpStreamSend { .. }
            | Rvalue::HttpStreamFinish { .. }
            | Rvalue::HttpStreamReject { .. } => {
                if xml_owned_leaf_paths(self.graph.program, result_ty)
                    .is_some_and(|leaves| leaves.is_empty())
                {
                    equation.seed = Some(XmlAccessProvenance::Owned);
                } else {
                    equation.invalid = true;
                }
            }
        }
        equation
    }

    fn add_out_producer(
        &mut self,
        equation: &mut XmlAccessEquation,
        slot: Slot,
        slot_ty: Ty,
        selected_ty: Ty,
        path: &[XmlAccessPathSegment],
        producer: (ValueId, &Rvalue),
    ) {
        let (value, rvalue) = producer;
        let i64_ty = Ty::Int(IntTy {
            bits: 64,
            signed: true,
        });
        let bytes_ty = Ty::Slice(Scalar::Int(IntTy {
            bits: 8,
            signed: false,
        }));
        let native_contract = native_owner_mir_contract(self.graph.program, self.graph.function, rvalue);
        // Native value and out-slot queries must use the same instruction ABI. An
        // infallible scratch writer returns Unit, not an errno-status integer.
        let expected_result = native_contract
            .as_ref()
            .map(|contract| contract.result)
            .or_else(|| xml_out_producer_result_ty(rvalue));
        let result_is_unique = expected_result.is_some()
            && self.graph.function.value_tys.get(value as usize) == expected_result.as_ref()
            && self.graph.primary_definitions.get(value as usize) == Some(&1)
            && self.graph.auxiliary_definitions.get(value as usize) == Some(&0)
            && !self
                .graph
                .duplicate_values
                .get(value as usize)
                .copied()
                .unwrap_or(true)
            && self
                .graph
                .value_definitions
                .get(value as usize)
                .is_some_and(|definition| {
                    definition.is_some_and(|candidate| std::ptr::eq(candidate, rvalue))
                });
        let Some(recorded_access) = xml_written_slots(rvalue)
            .into_iter()
            .find_map(|(written, access)| (written == slot).then_some(access))
        else {
            equation.invalid = true;
            return;
        };
        if !result_is_unique
            || xml_selected_ty(self.graph.program, slot_ty, path) != Some(selected_ty)
        {
            equation.invalid = true;
            return;
        }

        if let Some(contract) = native_contract {
            // The exact output type and selected path were authenticated above.
            // Structural projections follow that type, not a second opcode list;
            // an opaque handle cannot acquire fields through this path.
            if !contract.outputs.contains(&(slot, slot_ty))
                || contract.access != recorded_access {
                equation.invalid = true;
            }
            for (operand, expected, requirement) in contract.operands {
                if requirement.move_value && !matches!(operand, Operand::Value(_) | Operand::Arg(_)) {
                    equation.invalid = true;
                }
                let source = self.read_source(equation, operand, expected, Vec::new());
                Self::add_required_source(equation, source, requirement);
            }
            for operand in contract.writable_buffers {
                let source = self.buffer_source(operand, Vec::new());
                Self::add_required_source(equation, source, OperandRequirement {
                    write: true, exclusive: true, ..OperandRequirement::default()
                });
            }
            equation.seed = merge_xml_access(equation.seed, contract.access);
            return;
        }

        // Only the authenticated client-family operations above can produce these owners.
        // A foreign native opcode cannot claim one merely by naming a pointer-sized out slot,
        // including an HTTP leaf selected inside an otherwise valid aggregate decoder result.
        if http_client_owner_leaf(selected_ty) {
            equation.invalid = true;
            return;
        }

        let (expected_out, access) = match rvalue {
            Rvalue::JsonEncode {
                pieces,
                max_bytes,
                options,
                out,
            } => {
                if slot_ty != Ty::String
                    || (pieces.iter().any(|piece| matches!(piece, crate::TemplatePiece::JsonDoc(_)))
                        && !matches!(pieces.as_slice(), [crate::TemplatePiece::JsonDoc(_)]))
                    || max_bytes.as_ref().is_some_and(|limit| xml_operand_base_ty(self.graph.function, limit) != Some(i64_ty))
                {
                    equation.invalid = true;
                    return;
                }
                if let Some(limit) = max_bytes { self.check_operand(equation, limit, i64_ty); }
                if let Some(options) = options {
                    let ty = xml_operand_base_ty(self.graph.function, options).unwrap_or(Ty::Error);
                    if !matches!(pieces.as_slice(), [crate::TemplatePiece::JsonDoc(_)])
                        || !align_sema::json_encode_options_type(ty, &self.graph.program.structs) {
                        equation.invalid = true;
                        return;
                    }
                    self.check_operand(equation, options, ty);
                }

                for piece in pieces {
                    if !self.check_template_piece(equation, piece) {
                        equation.invalid = true;
                    }
                }
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonDecode {
                struct_id,
                input,
                out,
                arena,
            } => {
                if slot_ty != Ty::Struct(*struct_id)
                    || self
                        .graph
                        .program
                        .structs
                        .get(*struct_id as usize)
                        .is_none()
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                    || arena.as_ref().is_some_and(|arena| {
                        xml_operand_base_ty(self.graph.function, arena) != Some(Ty::ArenaHandle)
                    })
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                if let Some(arena) = arena {
                    self.check_operand(equation, arena, Ty::ArenaHandle);
                }
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonOwnedDecode { root_kind, plan, input, out, arena } => {
                let canonical = align_sema::owned_json_graph_plan_v4(
                        &self.graph.program.structs,
                        plan.root,
                    )
                    .is_ok_and(|canonical| canonical == *plan);
                if slot_ty != root_kind.ty(plan.root)
                    || !canonical
                    || !plan.owns_text()
                    || (arena.is_some() && !plan.borrows_text())
                    || arena.as_ref().is_some_and(|value| xml_operand_base_ty(self.graph.function, value) != Some(Ty::ArenaHandle))
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                if let Some(arena) = arena { self.check_operand(equation, arena, Ty::ArenaHandle); }
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonDecodeArray { elem, input, out, arena } => {
                let Some(scalar) = align_sema::ty_to_scalar(*elem)
                    .filter(|_| matches!(elem, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Str | Ty::String))
                else {
                    equation.invalid = true;
                    return;
                };
                if slot_ty != Ty::DynArray(scalar)
                    || (arena.is_some() && *elem != Ty::Str)
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                if let Some(arena) = arena { self.check_operand(equation, arena, Ty::ArenaHandle); }
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonDecodeScalar { scalar, input, out } => {
                if slot_ty != *scalar
                    || !matches!(scalar, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::String)
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonDecodeStructArray {
                struct_id,
                input,
                out,
                arena,
            } => {
                if slot_ty != Ty::DynStructArray(*struct_id, align_sema::Layout::Aos)
                    || self
                        .graph
                        .program
                        .structs
                        .get(*struct_id as usize)
                        .is_none()
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                    || arena.as_ref().is_some_and(|arena| {
                        xml_operand_base_ty(self.graph.function, arena) != Some(Ty::ArenaHandle)
                    })
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                if let Some(arena) = arena {
                    self.check_operand(equation, arena, Ty::ArenaHandle);
                }
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonDecodeSoa {
                struct_id,
                input,
                out,
                arena,
            } => {
                if slot_ty != Ty::Soa(*struct_id)
                    || self
                        .graph
                        .program
                        .structs
                        .get(*struct_id as usize)
                        .is_none()
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                    || xml_operand_base_ty(self.graph.function, arena) != Some(Ty::ArenaHandle)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                self.check_operand(equation, arena, Ty::ArenaHandle);
                (*out, XmlAccessProvenance::Shared)
            }
            Rvalue::CsvDecode {
                struct_id,
                options_struct_id,
                input,
                arena,
                options,
                out,
            } => {
                if slot_ty != Ty::Soa(*struct_id)
                    || self
                        .graph
                        .program
                        .structs
                        .get(*struct_id as usize)
                        .is_none()
                    || self
                        .graph
                        .program
                        .structs
                        .get(*options_struct_id as usize)
                        .is_none()
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                    || xml_operand_base_ty(self.graph.function, arena) != Some(Ty::ArenaHandle)
                    || xml_operand_base_ty(self.graph.function, options)
                        != Some(Ty::Struct(*options_struct_id))
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                self.check_operand(equation, arena, Ty::ArenaHandle);
                self.check_whole_operand(equation, options, Ty::Struct(*options_struct_id));
                (*out, XmlAccessProvenance::Shared)
            }
            Rvalue::JsonDecodeUnion {
                enum_id,
                input,
                out,
                arena,
            } => {
                if slot_ty != Ty::Enum(*enum_id)
                    || self.graph.program.enums.get(*enum_id as usize).is_none()
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                    || arena.as_ref().is_some_and(|arena| {
                        xml_operand_base_ty(self.graph.function, arena) != Some(Ty::ArenaHandle)
                    })
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                if let Some(arena) = arena {
                    self.check_operand(equation, arena, Ty::ArenaHandle);
                }
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonScanNext {
                scanner,
                struct_id,
                cursor,
                row,
            } => {
                if slot != *row
                    || slot_ty != Ty::StructArray(*struct_id, 1)
                    || self
                        .graph
                        .program
                        .structs
                        .get(*struct_id as usize)
                        .is_none()
                    || xml_operand_base_ty(self.graph.function, scanner)
                        != Some(Ty::JsonScanner(*struct_id))
                    || self.graph.function.slots.get(*cursor as usize) != Some(&i64_ty)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, scanner, Ty::JsonScanner(*struct_id));
                (*row, XmlAccessProvenance::Shared)
            }
            Rvalue::FsReadFile { path: input, out }
            | Rvalue::FsCreatePrivateTempDir { prefix: input, out } => {
                if slot_ty != Ty::String
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::TimeFormat { ns, out, .. } => {
                if slot_ty != Ty::String || xml_operand_base_ty(self.graph.function, ns) != Some(i64_ty) {
                    equation.invalid = true;
                    return;
                }
                self.check_read_operand(equation, ns, i64_ty);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::UnicodeNfc { input, out } => {
                if slot_ty != Ty::String || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str) {
                    equation.invalid = true;
                    return;
                }
                self.check_read_operand(equation, input, Ty::Str);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::TimeParse { input, out, .. } => {
                if slot_ty != i64_ty || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str) {
                    equation.invalid = true;
                    return;
                }
                self.check_read_operand(equation, input, Ty::Str);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::EnvGet { name, out } => {
                if slot_ty != Ty::String
                    || xml_operand_base_ty(self.graph.function, name) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_read_operand(equation, name, Ty::Str);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::FsReadDir { path: input, out } | Rvalue::DnsResolve { host: input, out } => {
                if slot_ty != Ty::DynArray(Scalar::String)
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                (*out, XmlAccessProvenance::Owned)
            }
            Rvalue::JsonDocAsStr { doc, out } => {
                if slot_ty != Ty::Str
                    || xml_operand_base_ty(self.graph.function, doc) != Some(Ty::JsonDoc)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, doc, Ty::JsonDoc);
                (*out, XmlAccessProvenance::Shared)
            }
            Rvalue::JsonDocKey { doc, index, out } => {
                if slot_ty != Ty::Str
                    || xml_operand_base_ty(self.graph.function, doc) != Some(Ty::JsonDoc)
                    || xml_operand_base_ty(self.graph.function, index) != Some(i64_ty)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, doc, Ty::JsonDoc);
                self.check_operand(equation, index, i64_ty);
                (*out, XmlAccessProvenance::Shared)
            }
            Rvalue::BytesAsStr { bytes, out } => {
                if slot_ty != Ty::Str
                    || xml_operand_base_ty(self.graph.function, bytes) != Some(bytes_ty)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, bytes, bytes_ty);
                (*out, XmlAccessProvenance::Shared)
            }
            Rvalue::FsReadFileView {
                path: input,
                arena,
                out,
            } => {
                if slot_ty != Ty::Str
                    || xml_operand_base_ty(self.graph.function, input) != Some(Ty::Str)
                    || xml_operand_base_ty(self.graph.function, arena) != Some(Ty::ArenaHandle)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, input, Ty::Str);
                self.check_operand(equation, arena, Ty::ArenaHandle);
                (*out, XmlAccessProvenance::Shared)
            }
            Rvalue::HttpCtxHeader { ctx, name, out } => {
                if slot_ty != Ty::Str
                    || xml_operand_base_ty(self.graph.function, ctx) != Some(Ty::HttpHeaders)
                    || xml_operand_base_ty(self.graph.function, name) != Some(Ty::Str)
                {
                    equation.invalid = true;
                    return;
                }
                self.check_operand(equation, ctx, Ty::HttpHeaders);
                self.check_operand(equation, name, Ty::Str);
                (*out, XmlAccessProvenance::Shared)
            }
            _ => {
                for operand in xml_out_producer_operands(rvalue) {
                    let Some(expected) = xml_operand_base_ty(self.graph.function, operand) else {
                        equation.invalid = true;
                        continue;
                    };
                    self.check_whole_operand(equation, operand, expected);
                }
                (slot, recorded_access)
            }
        };
        if expected_out != slot || access != recorded_access {
            equation.invalid = true;
        } else {
            // The output slot owns its record/array, while an exact Str projection borrows
            // input or arena text. Never promote that text to exclusive storage authority.
            let selected_access = if matches!(rvalue, Rvalue::JsonOwnedDecode { .. }
                | Rvalue::JsonDecodeArray { elem: Ty::Str, .. }
                | Rvalue::JsonDecode { .. } | Rvalue::JsonDecodeStructArray { .. }
                | Rvalue::JsonDecodeUnion { .. })
                && selected_ty == Ty::Str
            {
                XmlAccessProvenance::Shared
            } else {
                access
            };
            equation.seed = merge_xml_access(equation.seed, selected_access);
        }
    }

    fn check_fixed_array_construction_operand(
        &mut self,
        equation: &mut XmlAccessEquation,
        operand: &Operand,
        expected: Ty,
    ) -> bool {
        let Some((element_ty, length, copy)) = xml_fixed_construction_shape(self.graph.program, expected) else {
            return false;
        };
        if xml_operand_base_ty(self.graph.function, operand) != Some(expected) {
            return false;
        }
        let Operand::Value(value) = operand else {
            self.check_operand(equation, operand, expected);
            self.check_whole_operand(equation, operand, expected);
            return true;
        };
        let Some(Some(Rvalue::Load(array_slot))) =
            self.graph.value_definitions.get(*value as usize)
        else {
            // Forwarding values must retain a path-empty construction query. Selecting
            // only owned/text leaves lets Use/Select hide an incomplete inline Load.
            // The worklist follows wrappers without recursive traversal or new authority.
            self.check_operand(equation, operand, expected);
            self.check_whole_operand(equation, operand, expected);
            return true;
        };
        if self.graph.duplicate_values.get(*value as usize) != Some(&false)
            || self.graph.function.slots.get(*array_slot as usize) != Some(&expected)
        {
            return false;
        }
        if self.graph.function.params.contains(array_slot) {
            return true;
        }
        if self.graph.slot_stores.roots.get(*array_slot as usize)
            .is_some_and(|stores| !stores.is_empty())
            || (length > 0 && copy
                && self.graph.function.blocks.iter().flat_map(|block| &block.stmts).any(|statement|
                    matches!(statement, Stmt::StoreConstArray { slot, .. } if slot == array_slot)))
        {
            // Whole values retain their projected input checks. Copy named roots also need
            // a complete publication on every path before this load, including branch joins.
            return !copy
                || xml_copy_array_root_initialized_at(self.graph, *array_slot, expected, *value);
        }
        let mut load_site = None;
        for block in &self.graph.function.blocks {
            for (position, statement) in block.stmts.iter().enumerate() {
                if matches!(statement, Stmt::Let(candidate, Rvalue::Load(slot))
                    if candidate == value && slot == array_slot)
                    && load_site.replace((block.id, position)).is_some()
                {
                    return false;
                }
            }
        }
        let Some((load_block, load_position)) = load_site else {
            return false;
        };
        let Some(fields) = xml_inline_initialization_paths(self.graph.program, element_ty) else {
            return false;
        };
        let Some(required) = usize::try_from(length).ok().and_then(|length| length.checked_mul(fields.len())) else {
            return false;
        };
        let mut initialized = HashSet::default();
        let mut constant_array = false;
        if mir_block_reachable_avoiding(self.graph.function, load_block, None) != Some(true) {
            return false;
        }
        for block in &self.graph.function.blocks {
            // An element expression may contain a materializer loop or a fallible branch.
            // Its unique initialization must still occur on every path reaching publication.
            let mut dominates_load = None;
            for (position, statement) in block.stmts.iter().enumerate() {
                let precedes_load = |cached: &mut Option<bool>| {
                    if block.id == load_block {
                        position < load_position
                    } else {
                        *cached.get_or_insert_with(|| {
                            mir_block_reachable_avoiding(self.graph.function, load_block, Some(block.id)) == Some(false)
                        })
                    }
                };
                match statement {
                    Stmt::StoreIndex(slot, index, value) if slot == array_slot => {
                        if !precedes_load(&mut dominates_load) || constant_array {
                            return false;
                        }
                        let Operand::Const(Const::Int(index_value, index_ty)) = index else {
                            return false;
                        };
                        if *index_ty != Ty::Int(IntTy { bits: 64, signed: true })
                            || *index_value < 0
                            || *index_value >= i128::from(length)
                            || fields.iter().any(|field| !initialized.insert((*index_value, field.clone())))
                            || xml_operand_base_ty(self.graph.function, value) != Some(element_ty)
                        {
                            return false;
                        }
                        self.check_operand(equation, index, Ty::Int(IntTy {
                            bits: 64,
                            signed: true,
                        }));
                        self.check_whole_operand(equation, value, element_ty);
                    }
                    Stmt::StoreElemField(slot, index, path, input) if slot == array_slot
                        && matches!(expected, Ty::StructArray(..)) => {
                        let Operand::Const(Const::Int(index_value, index_ty)) = index else { return false; };
                        let selected_path = path.iter().copied().map(XmlAccessPathSegment::StructField).collect::<Vec<_>>();
                        let Some(field_ty) = xml_selected_ty(self.graph.program, element_ty, &selected_path) else { return false; };
                        if !precedes_load(&mut dominates_load) || constant_array || path.is_empty()
                            || *index_ty != Ty::Int(IntTy { bits: 64, signed: true })
                            || *index_value < 0 || *index_value >= i128::from(length)
                            || xml_operand_base_ty(self.graph.function, input) != Some(field_ty)
                            || fields.iter().filter(|field| field.starts_with(path))
                                .any(|field| !initialized.insert((*index_value, field.clone())))
                        { return false; }
                        self.check_operand(equation, index, Ty::Int(IntTy { bits: 64, signed: true }));
                        self.check_whole_operand(equation, input, field_ty);
                    }
                    Stmt::StoreConstArray { slot, elems, elem } if slot == array_slot => {
                        if !precedes_load(&mut dominates_load)
                            || constant_array
                            || !initialized.is_empty()
                            || !matches!(expected, Ty::Array(..))
                            || *elem != element_ty
                            || usize::try_from(length) != Ok(elems.len())
                            || elems.iter().any(|element| {
                                !xml_const_element_matches_ty(element, element_ty)
                            })
                        {
                            return false;
                        }
                        constant_array = true;
                    }
                    Stmt::Store(slot, _)
                    | Stmt::StoreField(slot, _, _)
                    | Stmt::StoreElemField(slot, _, _, _)
                        if slot == array_slot =>
                    {
                        return false;
                    }
                    Stmt::Let(_, rvalue)
                        if xml_written_slots(rvalue)
                            .iter()
                            .any(|(slot, _)| slot == array_slot) =>
                    {
                        return false;
                    }
                    _ => {}
                }
            }
        }
        constant_array || required == initialized.len()
    }

    fn slot_equation(
        &mut self,
        slot: Slot,
        path: Vec<XmlAccessPathSegment>,
    ) -> XmlAccessEquation {
        let mut equation = XmlAccessEquation::default();
        let Some(slot_ty) = self.graph.function.slots.get(slot as usize).copied() else {
            equation.invalid = true;
            return equation;
        };
        let Some(selected_ty) = xml_selected_ty(self.graph.program, slot_ty, &path) else {
            equation.invalid = true;
            return equation;
        };
        // Borrow parameters alias caller storage at function entry; unlike by-value
        // locals, LLVM does not wait for an explicit MIR Store to initialize them.
        // Keep every later store as a dependency so this seed cannot hide corruption.
        if let Some(parameter) = self.graph.function.params.iter().position(|candidate| *candidate == slot)
            && matches!(self.graph.function.param_modes.get(parameter),
                Some(align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut))
            && let Ok(parameter) = u32::try_from(parameter)
        {
            equation.seed = Some(xml_argument_access(self.graph.function, parameter));
        }
        let (Some(root_stores), Some(field_stores)) = (
            self.graph.slot_stores.roots.get(slot as usize),
            self.graph.slot_stores.fields.get(slot as usize),
        ) else {
            equation.invalid = true;
            return equation;
        };
        let root_stores = root_stores.iter().map(|operand| (*operand).clone()).collect::<Vec<_>>();
        let field_stores = field_stores
            .iter()
            .map(|(fields, operand)| ((*fields).to_vec(), (*operand).clone()))
            .collect::<Vec<_>>();
        let Some(element_stores) = self.graph.slot_stores.elements.get(slot as usize) else {
            equation.invalid = true;
            return equation;
        };
        let element_stores = element_stores
            .iter()
            .map(|(index, operand)| ((*index).clone(), (*operand).clone()))
            .collect::<Vec<_>>();
        let Some(element_field_stores) = self.graph.slot_stores.element_fields.get(slot as usize)
        else {
            equation.invalid = true;
            return equation;
        };
        let element_field_stores = element_field_stores
            .iter()
            .map(|(index, fields, operand)| {
                ((*index).clone(), (*fields).to_vec(), (*operand).clone())
            })
            .collect::<Vec<_>>();
        let whole_element_from_fields = if path.as_slice() == [XmlAccessPathSegment::Element] {
            match slot_ty {
                Ty::StructArray(id, _) => self
                    .graph
                    .program
                    .structs
                    .get(id as usize)
                    .is_some_and(|definition| {
                        !definition.fields.is_empty()
                            && definition.fields.iter().enumerate().all(|(field, _)| {
                                element_field_stores.iter().any(|(_, path, _)| {
                                    path.first().copied() == u32::try_from(field).ok()
                                })
                            })
                    }),
                _ => false,
            }
        } else {
            false
        };
        let Some(constant_stores) = self.graph.slot_stores.constant_elements.get(slot as usize)
        else {
            equation.invalid = true;
            return equation;
        };
        let constant_stores = constant_stores
            .iter()
            .map(|(elements, element)| ((*elements).to_vec(), *element))
            .collect::<Vec<_>>();
        let Some(producers) = self.graph.slot_stores.producers.get(slot as usize) else {
            equation.invalid = true;
            return equation;
        };
        let producers = producers.clone();
        if path.is_empty()
            && matches!(slot_ty, Ty::Array(_, 0) | Ty::StructArray(_, 0))
            && root_stores.is_empty()
            && field_stores.is_empty()
            && element_stores.is_empty()
            && element_field_stores.is_empty()
            && constant_stores.is_empty()
            && producers.is_empty()
            && self.graph.function.blocks.iter().flat_map(|block| &block.stmts)
                .any(|statement| matches!(statement, Stmt::DropFlagInit(candidate) if *candidate == slot))
        {
            // A zeroed empty inline owner has no element producer. Seed only the bare
            // construction: stores and producer edges must retain their ordinary proof, so
            // an empty type cannot ground a forged cyclic or type-mismatched assignment.
            equation.seed = merge_xml_access(equation.seed, XmlAccessProvenance::Owned);
        }
        for operand in root_stores {
            if !xml_operand_base_ty(self.graph.function, &operand)
                .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, slot_ty)) {
                equation.invalid = true;
            } else {
                if matches!(operand, Operand::BorrowedPlace(_)) {
                    // A match binding may materialize a physical Move leaf from a borrowed
                    // aggregate before it is retyped to a view (`string` -> `str`). It has read
                    // authority only; treating the descriptor as a transferable whole value
                    // would reject the valid borrowed source (and could later mint ownership).
                    self.check_whole_read_operand(&mut equation, &operand, slot_ty);
                    self.add_read_operand(&mut equation, &operand, selected_ty, path.clone());
                } else {
                    // Selected text/owner leaves alone cannot prove that every inline
                    // element was constructed before the complete value was published.
                    if matches!(slot_ty, Ty::Array(element, _) if xml_fixed_array_load_needs_construction_proof(element))
                        && !self.check_fixed_array_construction_operand(&mut equation, &operand, slot_ty)
                    {
                        equation.invalid = true;
                        continue;
                    }
                    self.check_whole_operand(&mut equation, &operand, slot_ty);
                    self.add_operand(&mut equation, &operand, selected_ty, path.clone());
                }
            }
        }
        for (fields, operand) in field_stores {
            let stored_path = fields
                .iter()
                .copied()
                .map(XmlAccessPathSegment::StructField)
                .collect::<Vec<_>>();
            let Some(stored_ty) = xml_selected_ty(self.graph.program, slot_ty, &stored_path) else {
                equation.invalid = true;
                continue;
            };
            if fields.is_empty()
                || !xml_operand_base_ty(self.graph.function, &operand)
                .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, stored_ty))
            {
                equation.invalid = true;
                continue;
            }
            if matches!(stored_ty, Ty::Array(element, _) if xml_fixed_array_load_needs_construction_proof(element)) {
                if !self.check_fixed_array_construction_operand(&mut equation, &operand, stored_ty) {
                    equation.invalid = true;
                    continue;
                }
                if matches!(stored_ty, Ty::Array(element, _) if xml_copy_fixed_array_element(element)) {
                    // An owned-sibling projection must not discard this array's typed inputs.
                    self.check_whole_operand(&mut equation, &operand, stored_ty);
                }
            } else {
                self.check_whole_operand(&mut equation, &operand, stored_ty);
            }
            if path.is_empty() {
                self.add_operand(&mut equation, &operand, stored_ty, Vec::new());
            } else if path.starts_with(&stored_path) {
                self.add_operand(
                    &mut equation,
                    &operand,
                    selected_ty,
                    path[stored_path.len()..].to_vec(),
                );
            }
        }
        let element_path = path
            .strip_prefix(&[XmlAccessPathSegment::Element])
            .map(<[_]>::to_vec);
        for (index, operand) in element_stores {
            let i64_ty = Ty::Int(IntTy {
                bits: 64,
                signed: true,
            });
            let Some(element_ty) = xml_inline_array_element(self.graph.program, slot_ty) else {
                equation.invalid = true;
                continue;
            };
            if xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                || !xml_operand_base_ty(self.graph.function, &operand)
                .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, element_ty))
            {
                equation.invalid = true;
                continue;
            }
            self.check_operand(&mut equation, &index, i64_ty);
            self.check_whole_operand(&mut equation, &operand, element_ty);
            let Some(remaining) = element_path.as_ref() else {
                equation.invalid = true;
                continue;
            };
            if !xml_selected_ty(self.graph.program, element_ty, remaining).is_some_and(
                |stored_selected| {
                    xml_source_ty_matches(self.graph.program, stored_selected, selected_ty)
                },
            ) {
                equation.invalid = true;
                continue;
            }
            self.add_operand(
                &mut equation,
                &operand,
                selected_ty,
                remaining.clone(),
            );
        }
        for (index, fields, operand) in element_field_stores {
            let i64_ty = Ty::Int(IntTy {
                bits: 64,
                signed: true,
            });
            let mut stored_path = vec![XmlAccessPathSegment::Element];
            stored_path.extend(
                fields
                    .iter()
                    .copied()
                    .map(XmlAccessPathSegment::StructField),
            );
            let Some(stored_ty) = xml_selected_ty(self.graph.program, slot_ty, &stored_path)
            else {
                equation.invalid = true;
                continue;
            };
            if fields.is_empty()
                || !matches!(slot_ty, Ty::StructArray(..))
                || xml_operand_base_ty(self.graph.function, &index) != Some(i64_ty)
                || !xml_operand_base_ty(self.graph.function, &operand)
                .is_some_and(|actual| xml_flow_matches(self.graph.program, actual, stored_ty))
            {
                equation.invalid = true;
                continue;
            }
            self.check_operand(&mut equation, &index, i64_ty);
            self.check_whole_operand(&mut equation, &operand, stored_ty);
            if path.starts_with(&stored_path) {
                self.add_operand(
                    &mut equation,
                    &operand,
                    selected_ty,
                    path[stored_path.len()..].to_vec(),
                );
            }
        }
        let field_seed_inputs = whole_element_from_fields.then(||
            equation.checked_inputs(0, 0));
        for (elements, element_ty) in constant_stores {
            let valid_shape = match slot_ty {
                Ty::Array(element, length) => {
                    scalar_to_ty(element) == element_ty
                        && usize::try_from(length) == Ok(elements.len())
                }
                _ => false,
            };
            if !valid_shape
                || elements
                    .iter()
                    .any(|element| !xml_const_element_matches_ty(element, element_ty))
                || element_path.as_deref() != Some(&[])
                || selected_ty != element_ty
            {
                equation.invalid = true;
                continue;
            }
            equation.seed = merge_xml_access(equation.seed, XmlAccessProvenance::Shared);
        }
        let independent_seed = equation.seed.is_some();
        let mut seed_inputs = Vec::new();
        if let Some(inputs) = field_seed_inputs {
            equation.seed = merge_xml_access(equation.seed, XmlAccessProvenance::Owned);
            seed_inputs.push(inputs);
        }
        for (value, producer) in producers {
            let (checks, whole_checks) = (equation.checks.len(), equation.whole_checks.len());
            self.add_out_producer(
                &mut equation,
                slot,
                slot_ty,
                selected_ty,
                &path,
                (value, producer),
            );
            seed_inputs.push(equation.checked_inputs(checks, whole_checks));
        }
        if !independent_seed && !seed_inputs.is_empty() {
            equation.seed_inputs = Some(seed_inputs);
        }
        if equation.seed.is_none()
            && equation.dependencies.is_empty()
            && equation.read_dependencies.is_empty()
            && !equation.invalid
        {
            equation.invalid = true;
        }
        equation
    }

    fn build(
        mut self,
        root: XmlAccessSource,
        cache: Option<&std::cell::RefCell<XmlAccessCache>>,
    ) -> XmlProducerState {
        let root_node = match root {
            XmlAccessSource::Seed(access) => return XmlProducerState::Present(access),
            XmlAccessSource::Invalid => return XmlProducerState::Invalid,
            XmlAccessSource::Node(node) => node,
            XmlAccessSource::ReadNode(node) => node,
        };
        // source()/the selected-node constructor has already authenticated this root.
        if let Some(state) = cache.and_then(|cache| cache.borrow().states.get(&root_node).copied()) {
            return state;
        }
        self.reuses_results = cache.is_some();
        while let Some(node) = self.pending.pop_front() {
            if self.equations.contains_key(&node) {
                continue;
            }
            if let Some(XmlProducerState::Present(access @ (
                XmlAccessProvenance::Owned | XmlAccessProvenance::Shared
                | XmlAccessProvenance::Exclusive | XmlAccessProvenance::Unreadable
            ))) = cache.and_then(|cache| cache.borrow().states.get(&node).copied())
            {
                self.equations.insert(
                    node,
                    XmlAccessEquation {
                        seed: Some(access),
                        ..XmlAccessEquation::default()
                    },
                );
                continue;
            }
            self.equations
                .insert(node.clone(), XmlAccessEquation::default());
            let mut equation = match &node {
                XmlAccessNode::Value(value, path) => {
                    let mut equation = self.value_equation(*value, path.clone());
                    // Closed inline Copy SSA results copy bits out of
                    // storage without inheriting its borrow authority. Retain every grounding,
                    // check and absence fact; never transform storage or view-bearing values.
                    equation.copied_bits = path.is_empty()
                        && self.graph.function.value_tys.get(*value as usize)
                            .is_some_and(|ty| xml_plain_copy_type(self.graph.program, *ty));
                    equation
                },
                XmlAccessNode::Slot(slot, path) => self.slot_equation(*slot, path.clone()),
                XmlAccessNode::CaptureValue(value, path) => {
                    self.capture_equation(XmlAccessNode::Value(*value, path.clone()))
                }
                XmlAccessNode::CaptureSlot(slot, path) => {
                    self.capture_equation(XmlAccessNode::Slot(*slot, path.clone()))
                }
                XmlAccessNode::BufferValue(value, path) => self.buffer_value_equation(*value, path.clone()),
                XmlAccessNode::BufferSlot(slot, path) => self.buffer_slot_equation(*slot, path.clone()),
                XmlAccessNode::PackedSlotAt(slot, path, at, writable) => self.packed_slot_at(*slot, path.clone(), *at, *writable),
            };
            equation.requires_inputs = matches!(node,
                XmlAccessNode::Value(..) | XmlAccessNode::CaptureValue(..) | XmlAccessNode::BufferValue(..));
            self.equations.insert(node, equation);
        }

        #[cfg(test)]
        {
            self.graph.access_cache.borrow_mut().distinct_whole_checks =
                self.whole_checks.len();
        }
        let states = solve_xml_access_equations(&self.equations);
        let Some(cache) = cache else {
            return states.iter().find(|(node, _)| **node == root_node)
                .map_or(XmlProducerState::Invalid, |(_, state)| *state);
        };
        let mut cache = cache.borrow_mut();
        #[cfg(test)]
        { cache.solved_nodes += states.len(); }
        // Publish only a complete dependency closure with final invalidity applied.
        // Equations depend on graph+node, so every solved node is also an exact root result.
        for (node, state) in states {
            cache.states.insert(node.clone(), state);
        }
        let XmlAccessCache { states, readable_operands, .. } = &mut *cache;
        let readable = |node: &XmlAccessNode| states.get(node).is_some_and(|state|
            matches!(state, XmlProducerState::Present(_)) && OperandRequirement::READ.is_satisfied_by(*state));
        readable_operands.extend(self.whole_checks.iter()
            .filter(|(_, group)| group.as_ref().is_some_and(|group| group.iter().all(readable)))
            .map(|(key, _)| *key));
        states.get(&root_node).copied().unwrap_or(XmlProducerState::Invalid)
    }
}

fn xml_operand_access(
    graph: &ValidatedProducerGraph<'_>,
    operand: &Operand,
    expected: Ty,
) -> XmlProducerState {
    let mut analysis = XmlAccessAnalyzer::new(graph);
    let root = analysis.source(operand, expected, Vec::new());
    analysis.build(root, Some(&graph.access_cache))
}

fn xml_operand_path_access(
    graph: &ValidatedProducerGraph<'_>,
    operand: &Operand,
    selected: Ty,
    path: Vec<XmlAccessPathSegment>,
) -> XmlProducerState {
    let mut analysis = XmlAccessAnalyzer::new(graph);
    let root = analysis.source(operand, selected, path);
    analysis.build(root, Some(&graph.access_cache))
}

fn xml_slot_path_access(
    graph: &ValidatedProducerGraph<'_>,
    slot: Slot,
    selected: Ty,
    path: Vec<XmlAccessPathSegment>,
) -> XmlProducerState {
    if graph
        .function
        .slots
        .get(slot as usize)
        .copied()
        .and_then(|root| xml_selected_ty(graph.program, root, &path))
        != Some(selected)
    {
        return XmlProducerState::Invalid;
    }
    let mut analysis = XmlAccessAnalyzer::new(graph);
    let root = analysis.queue(XmlAccessNode::Slot(slot, path));
    analysis.build(root, Some(&graph.access_cache))
}

fn xml_borrowed_path(
    program: &Program,
    mut ty: Ty,
    path: &[hir::BorrowedPathSegment],
) -> Option<(Ty, Vec<XmlAccessPathSegment>)> {
    let mut selected = Vec::with_capacity(path.len());
    for segment in path {
        match *segment {
            hir::BorrowedPathSegment::RootSlot => return None,
            hir::BorrowedPathSegment::StructField(field) => {
                let Ty::Struct(id) = ty else { return None };
                ty = program
                    .structs
                    .get(id as usize)?
                    .fields
                    .get(field as usize)?
                    .ty;
                selected.push(XmlAccessPathSegment::StructField(field));
            }
            hir::BorrowedPathSegment::EnumPayload {
                variant,
                payload_ordinal,
            } => {
                let Ty::Enum(enum_id) = ty else { return None };
                ty = scalar_to_ty(
                    *program
                        .enums
                        .get(enum_id as usize)?
                        .variants
                        .get(variant as usize)?
                        .payload
                        .get(payload_ordinal as usize)?,
                );
                selected.push(XmlAccessPathSegment::EnumPayload {
                    enum_id,
                    variant,
                    slot: payload_ordinal,
                });
            }
            hir::BorrowedPathSegment::OptionSome => {
                ty = xml_option_payload(program, ty)?;
                selected.push(XmlAccessPathSegment::OptionSome);
            }
            hir::BorrowedPathSegment::ResultOk => {
                ty = xml_result_payload(program, ty, true)?;
                selected.push(XmlAccessPathSegment::ResultOk);
            }
            hir::BorrowedPathSegment::ResultErr => {
                ty = xml_result_payload(program, ty, false)?;
                selected.push(XmlAccessPathSegment::ResultErr);
            }
        }
        // Borrowed sum bindings have no SSA discriminant proof. Apply the same
        // payload predicate as checked HIR, including nested owners.
        if !matches!(segment, hir::BorrowedPathSegment::StructField(_))
            && !align_sema::borrowed_sum_payload_is_admissible(
                ty, &program.structs, &program.enums, &program.tagged_types)
        {
            return None;
        }
    }
    Some((ty, selected))
}

fn xml_borrowed_access(
    graph: &ValidatedProducerGraph<'_>,
    operand: &Operand,
) -> XmlProducerState {
    let (slot, path, expected) = match operand {
        Operand::BorrowedPlace(place) => {
            let Some(root) = graph.function.slots.get(place.slot as usize).copied() else {
                return XmlProducerState::Invalid;
            };
            let Some((selected, path)) = xml_borrowed_path(graph.program, root, &place.path) else {
                return XmlProducerState::Invalid;
            };
            let view_retype = xml_borrowed_place_ty_is_view_retype(selected, place.ty);
            if selected != place.ty && !view_retype {
                return XmlProducerState::Invalid;
            }
            (place.slot, path, selected)
        }
        Operand::BorrowedElementPlace(place) => {
            let Some(root) = graph
                .function
                .slots
                .get(place.base.slot as usize)
                .copied()
            else {
                return XmlProducerState::Invalid;
            };
            let Some((base_selected, mut base_path)) =
                xml_borrowed_path(graph.program, root, &place.base.path)
            else {
                return XmlProducerState::Invalid;
            };
            let base_retype = xml_borrowed_place_ty_is_view_retype(base_selected, place.base.ty);
            if (base_selected != place.base.ty && !base_retype)
                || (matches!(base_selected, Ty::Array(..) | Ty::StructArray(..))
                    != matches!(place.base.ty, Ty::Array(..) | Ty::StructArray(..)))
            {
                return XmlProducerState::Invalid;
            }
            let Some(physical_element) = align_sema::shared_index_element_type(base_selected) else {
                return XmlProducerState::Invalid;
            };
            let selected = if place.field_path.is_empty() {
                physical_element
            } else {
                let mut selected = physical_element;
                for (depth, field) in place.field_path.iter().copied().enumerate() {
                    let Ty::Struct(id) = selected else {
                        return XmlProducerState::Invalid;
                    };
                    let Some(field_ty) = graph
                        .program
                        .structs
                        .get(id as usize)
                        .and_then(|definition| definition.fields.get(field as usize))
                        .map(|field| field.ty)
                    else {
                        return XmlProducerState::Invalid;
                    };
                    if depth + 1 < place.field_path.len()
                        && !matches!(field_ty, Ty::Struct(_))
                    {
                        return XmlProducerState::Invalid;
                    }
                    selected = field_ty;
                }
                selected
            };
            let view_retype = xml_borrowed_place_ty_is_view_retype(selected, place.element_ty);
            if selected != place.element_ty && !view_retype {
                return XmlProducerState::Invalid;
            }
            if matches!(base_selected, Ty::Array(..) | Ty::StructArray(..)) {
                if matches!(base_selected, Ty::Array(_, 0) | Ty::StructArray(_, 0)) {
                    // Empty storage has no element producer. Authenticate the complete zero-bit
                    // value instead; the independent exact bounds proof prevents any access.
                    return xml_slot_path_access(graph, place.base.slot, base_selected, base_path);
                }
                // Inline construction records element producers, not a heap-header producer at
                // the array root. Read the selected element graph; the exact bounds reservation
                // and stable backing are certified independently before pointer formation.
                base_path.push(XmlAccessPathSegment::Element);
                base_path.extend(place.field_path.iter().copied().map(XmlAccessPathSegment::StructField));
                return xml_slot_path_access(graph, place.base.slot, selected, base_path);
            }
            return xml_borrowed_access(
                graph,
                &Operand::BorrowedPlace(Box::new(place.base.clone())),
            );
        }
        Operand::BorrowedFixedElementPlace(place) => {
            let Some(mut ty) = graph.function.slots.get(place.base as usize).copied() else {
                return XmlProducerState::Invalid;
            };
            let Ty::StructArray(struct_id, len) = ty else {
                return XmlProducerState::Invalid;
            };
            if place.index >= len {
                return XmlProducerState::Invalid;
            }
            ty = Ty::Struct(struct_id);
            let mut path = Vec::with_capacity(place.path.len());
            for field in &place.path {
                let Ty::Struct(id) = ty else {
                    return XmlProducerState::Invalid;
                };
                let Some(next) = graph
                    .program
                    .structs
                    .get(id as usize)
                    .and_then(|definition| definition.fields.get(*field as usize))
                    .map(|field| field.ty)
                else {
                    return XmlProducerState::Invalid;
                };
                ty = next;
                path.push(XmlAccessPathSegment::StructField(*field));
            }
            if ty != place.ty && !(ty == Ty::String && place.ty == Ty::Str) {
                return XmlProducerState::Invalid;
            }
            // This restricted resource-field call derives borrow authority from the owning
            // fixed local/parameter after the ordinary place validator authenticates the path.
            let access = graph
                .function
                .params
                .iter()
                .position(|candidate| *candidate == place.base)
                .map_or(XmlAccessProvenance::Owned, |index| {
                    xml_argument_access(graph.function, index as u32)
                });
            return XmlProducerState::Present(access);
        }
        _ => return XmlProducerState::Invalid,
    };
    if let Some(index) = graph
        .function
        .params
        .iter()
        .position(|candidate| *candidate == slot)
    {
        XmlProducerState::Present(xml_argument_access(graph.function, index as u32))
    } else {
        xml_slot_path_access(graph, slot, expected, path)
    }
}

/// Prove that every path to a local use has published one complete inline value.
/// Anonymous literal construction retains its separate strict producer proof.
fn xml_copy_array_root_initialized_at(
    graph: &ValidatedProducerGraph<'_>,
    slot: Slot,
    array: Ty,
    use_value: ValueId,
) -> bool {
    let (Ok(slot_index), Ok(value_index)) = (usize::try_from(slot), usize::try_from(use_value))
    else {
        return false;
    };
    if graph.function.slots.get(slot_index) != Some(&array)
        || graph.duplicate_values.get(value_index) != Some(&false)
    {
        return false;
    }
    let mut use_site = None;
    for block in &graph.function.blocks {
        for (position, statement) in block.stmts.iter().enumerate() {
            if matches!(statement, Stmt::Let(value, _) if *value == use_value)
                && use_site.replace((block.id, position)).is_some()
            {
                return false;
            }
        }
    }
    let Some((use_block, use_position)) = use_site else {
        return false;
    };
    if mir_block_reachable_avoiding(graph.function, use_block, None) != Some(true) {
        return false;
    }
    let Some((element, length, _)) = xml_fixed_construction_shape(graph.program, array) else {
        return false;
    };
    // Pooling and ordinary whole-value initialization are disjoint. A forged mixed writer
    // set must never fall through to the more general mutable-root graph.
    let pooled = graph.function.blocks.iter().flat_map(|block| &block.stmts).any(|statement|
        matches!(statement, Stmt::StoreConstArray { slot: destination, .. } if *destination == slot));
    let mut initialized_blocks = HashSet::default();
    for block in &graph.function.blocks {
        for (position, statement) in block.stmts.iter().enumerate() {
            let complete = if pooled {
                match statement {
                    Stmt::StoreConstArray {
                        slot: destination,
                        elems,
                        elem,
                    } if *destination == slot => {
                        if !matches!(array, Ty::Array(..)) || length == 0
                            || *elem != element
                            || usize::try_from(length) != Ok(elems.len())
                            || elems
                                .iter()
                                .any(|value| !xml_const_element_matches_ty(value, *elem))
                        {
                            return false;
                        }
                        true
                    }
                    Stmt::Store(destination, _)
                    | Stmt::StoreIndex(destination, _, _)
                    | Stmt::StoreField(destination, _, _)
                    | Stmt::StoreElemField(destination, _, _, _)
                        if *destination == slot =>
                    {
                        return false;
                    }
                    Stmt::Let(_, rvalue)
                        if xml_written_slots(rvalue)
                            .iter()
                            .any(|(destination, _)| *destination == slot) =>
                    {
                        return false;
                    }
                    _ => false,
                }
            } else {
                matches!(statement, Stmt::Store(destination, input)
                    if *destination == slot && xml_operand_base_ty(graph.function, input) == Some(array))
            };
            if complete && (block.id != use_block || position < use_position) {
                initialized_blocks.insert(block.id);
            }
        }
    }
    // Either branch (including duplicated fast/slow loop bodies) may publish the complete
    // value; every path must cross a store before this use.
    !initialized_blocks.is_empty()
        && mir_block_reachable_without(graph.function, use_block, |block| {
            initialized_blocks.contains(&block)
        }) == Some(false)
}

/// Keep readable element payload and exclusive storage authority independent.
fn xml_copy_array_borrow_at_call(
    graph: &ValidatedProducerGraph<'_>,
    operand: &Operand,
    call: ValueId,
) -> Option<XmlProducerState> {
    let Operand::BorrowedPlace(place) = operand else {
        return None;
    };
    let Ty::Array(element, length) = place.ty else {
        return None;
    };
    if !place.path.is_empty()
        || !xml_copy_fixed_array_element(element)
        || graph.function.params.contains(&place.slot)
    {
        return None;
    }
    if !xml_copy_array_root_initialized_at(graph, place.slot, place.ty, call) {
        return Some(XmlProducerState::Invalid);
    }
    let (selected, path) = if length == 0 {
        (place.ty, Vec::new())
    } else {
        (scalar_to_ty(element), vec![XmlAccessPathSegment::Element])
    };
    Some(xml_slot_path_access(graph, place.slot, selected, path))
}

/// Canonical whole/field calls read selected payloads and authorize owners separately.
/// Indexed descriptors keep their existing, independently restricted place proof.
fn xml_place_call_access_valid(
    graph: &ValidatedProducerGraph<'_>,
    place: &crate::BorrowedPlace,
    expected: Ty,
    mode: align_ast::ParamMode,
    call: ValueId,
    leaves: &[(Ty, Vec<XmlAccessPathSegment>)],
) -> bool {
    let operand = Operand::BorrowedPlace(Box::new(place.clone()));
    let Some((physical, prefix)) = graph.function.slots.get(place.slot as usize)
        .and_then(|root| xml_borrowed_path(graph.program, *root, &place.path)) else { return false; };
    let storage = xml_borrowed_storage_access(graph, &operand);
    let exclusive = OperandRequirement { write: true, exclusive: true, ..OperandRequirement::default() };
    if matches!(mode, align_ast::ParamMode::BorrowMut | align_ast::ParamMode::Out)
        && !exclusive.is_satisfied_by(storage) { return false; }
    if mode == align_ast::ParamMode::Out { return true; }
    // Plans170/197 require complete local publication for Copy scalar/text arrays.
    // Text readability is separate from authority to replace its inline headers.
    if prefix.is_empty() && matches!(physical, Ty::Array(..)) {
        let initialized = xml_copy_array_borrow_at_call(graph, &operand, call)
            .unwrap_or_else(|| xml_borrowed_access(graph, &operand));
        if !OperandRequirement::READ.is_satisfied_by(initialized) { return false; }
    }
    let selected_access = |selected: Ty, tail: &[XmlAccessPathSegment], buffer: bool| {
        let mut path = prefix.clone();
        path.extend_from_slice(tail);
        let Some(root) = graph.function.slots.get(place.slot as usize).copied() else {
            return XmlProducerState::Invalid;
        };
        let path = xml_rebase_path(graph.program, root, path);
        let Some(actual) = xml_selected_ty(graph.program, root, &path) else {
            return XmlProducerState::Invalid;
        };
        if !xml_flow_matches(graph.program, actual, selected)
            && !xml_ty_is_view_retype(actual, selected) { return XmlProducerState::Invalid; }
        if buffer {
            let mut analysis = XmlAccessAnalyzer::new(graph);
            let source = analysis.buffer_node(XmlAccessNode::Slot(place.slot, path));
            analysis.build(source, Some(&graph.access_cache))
        } else { xml_slot_path_access(graph, place.slot, actual, path) }
    };
    if leaves.is_empty() {
        let payload = xml_copy_array_borrow_at_call(graph, &operand, call)
            .unwrap_or_else(|| xml_borrowed_access(graph, &operand));
        if !OperandRequirement::READ.is_satisfied_by(payload) { return false; }
    } else if !leaves.iter().all(|(selected, path)| {
        let mut requirement = OperandRequirement::READ;
        requirement.callable = matches!(selected, Ty::Fn(_));
        requirement.is_satisfied_by(selected_access(*selected, path, false))
    }) { return false; }
    for (leaf, tail) in leaves {
        if *leaf == Ty::Bitset {
            let mut selected = prefix.clone();
            selected.extend_from_slice(tail);
            let mut analyzer = XmlAccessAnalyzer::new(graph);
            let proof = analyzer.queue(XmlAccessNode::PackedSlotAt(place.slot, selected, call, false));
            if !OperandRequirement::READ.is_satisfied_by(analyzer.build(proof, Some(&graph.access_cache))) { return false; }
        }
    }
    if mode != align_ast::ParamMode::BorrowMut { return true; }
    if packed_backing::parameter_type(expected) {
        let mut analyzer = XmlAccessAnalyzer::new(graph);
        analyzer.packed_backing = true;
        let proof = analyzer.queue(XmlAccessNode::PackedSlotAt(place.slot, prefix.clone(), call, true));
        let required = OperandRequirement { read: true, ..exclusive };
        if !required.is_satisfied_by(analyzer.build(proof, None)) { return false; }
    }
    let Some(owners) = xml_access_paths(graph.program, expected, true) else { return false; };
    owners.iter().all(|(selected, path)| {
        OperandRequirement { read: true, ..exclusive }
            .is_satisfied_by(selected_access(*selected, path, xml_owning_buffer_ty(*selected)))
    })
}

fn xml_borrowed_storage_access(
    graph: &ValidatedProducerGraph<'_>,
    operand: &Operand,
) -> XmlProducerState {
    let slot = match operand {
        Operand::BorrowedPlace(place) => place.slot,
        Operand::BorrowedElementPlace(place) => place.base.slot,
        Operand::BorrowedFixedElementPlace(place) => place.base,
        _ => return XmlProducerState::Invalid,
    };
    if graph.function.slots.get(slot as usize).is_none() {
        return XmlProducerState::Invalid;
    }
    let access = graph
        .function
        .params
        .iter()
        .position(|candidate| *candidate == slot)
        .map_or(XmlAccessProvenance::Owned, |index| {
            xml_argument_access(graph.function, index as u32)
        });
    XmlProducerState::Present(access)
}

fn xml_borrowed_mode_satisfied(
    program: &Program,
    parameter: Ty,
    selected: Ty,
    mode: align_ast::ParamMode,
    payload: XmlProducerState,
    storage: XmlProducerState,
) -> bool {
    let mut readable_payload = OperandRequirement::READ;
    readable_payload.callable = matches!(selected, Ty::Fn(_));
    match mode {
        // A canonical borrowed descriptor is also the physical representation of a Copy view
        // passed by value. The call-shape check above already rejects a borrowed carrier for a
        // Move parameter; the remaining Copy case needs only readable payload provenance.
        align_ast::ParamMode::ByValue => readable_payload.is_satisfied_by(payload),
        align_ast::ParamMode::Borrow => readable_payload.is_satisfied_by(payload),
        align_ast::ParamMode::BorrowMut => {
            if align_sema::ty_is_move(
                parameter,
                &program.structs,
                &program.tuples,
                &program.enums,
                &program.tagged_types,
            ) {
                xml_mode_requirement(program, selected, mode)
                    .is_satisfied_by(payload)
            } else {
                readable_payload.is_satisfied_by(payload)
                    && OperandRequirement {
                        write: true,
                        exclusive: true,
                        ..OperandRequirement::default()
                    }
                    .is_satisfied_by(storage)
            }
        }
        align_ast::ParamMode::Out => OperandRequirement {
            write: true,
            exclusive: true,
            ..OperandRequirement::default()
        }
        .is_satisfied_by(storage),
    }
}

fn xml_borrowed_descriptor_path_valid(
    graph: &ValidatedProducerGraph<'_>,
    operand: &Operand,
) -> bool {
    let (place, element_base) = match operand {
        Operand::BorrowedPlace(place) => (place.as_ref(), false),
        Operand::BorrowedElementPlace(place) => (&place.base, true),
        Operand::BorrowedFixedElementPlace(place) => {
            return graph.function.slots.get(place.base as usize).is_some();
        }
        _ => return false,
    };
    let path = if element_base
        && matches!(place.path.first(), Some(hir::BorrowedPathSegment::RootSlot))
    {
        let Some(path) = place.path.get(1..) else {
            return false;
        };
        path
    } else {
        &place.path
    };
    let Some((selected, _)) = graph
        .function
        .slots
        .get(place.slot as usize)
        .copied()
        .and_then(|root| xml_borrowed_path(graph.program, root, path))
    else {
        return false;
    };
    // A traversable projection is canonical enough to defer its final retype check to callable
    // preflight, which owns the precise borrowed-place diagnostic. Root descriptors still need an
    // exact type here so a relabeled whole value cannot bypass producer authentication.
    !path.is_empty()
        || selected == place.ty
        || (!element_base && xml_borrowed_place_ty_is_view_retype(selected, place.ty))
}

fn xml_return_cleanup_companion(
    graph: &ValidatedProducerGraph<'_>,
    returned: &Operand,
) -> Option<Option<ValueId>> {
    let Operand::Value(initial) = returned else {
        return Some(None);
    };
    let mut value = *initial;
    let mut seen = HashSet::default();
    loop {
        if !seen.insert(value) || graph.duplicate_values.get(value as usize) != Some(&false) {
            return None;
        }
        let definition = graph.value_definitions.get(value as usize)?.as_ref()?;
        match definition {
            Rvalue::CallWithCleanup(call) => return Some(Some(call.cleanup)),
            Rvalue::CallIndirectWithCleanup(call) => return Some(Some(call.cleanup)),
            Rvalue::XmlParse { cleanup, .. } => return Some(Some(*cleanup)),
            Rvalue::Use(Operand::Value(next)) => value = *next,
            _ => return Some(None),
        }
    }
}

fn xml_local_call_components(program: &Program) -> Result<Vec<Vec<usize>>, ProducerError> {
    let mut indices = HashMap::default();
    for (index, function) in program.fns.iter().enumerate() {
        if indices.insert(function.name.clone(), index).is_some() {
            return Err(ProducerError::Lowering(
                "MIR producer certification contains duplicate local function names".to_owned(),
            ));
        }
    }

    let mut edges = vec![Vec::<usize>::new(); program.fns.len()];
    for (source, function) in program.fns.iter().enumerate() {
        for rvalue in function
            .blocks
            .iter()
            .flat_map(|block| &block.stmts)
            .filter_map(|statement| match statement {
                Stmt::Let(_, rvalue) => Some(rvalue),
                _ => None,
            })
        {
            let target = match rvalue {
                Rvalue::Call(DirectCall::Program(target), _) | Rvalue::FnAddr { target, .. } => {
                    Some(target)
                }
                Rvalue::CallWithCleanup(call) => Some(&call.target),
                Rvalue::Closure { lifted, .. } | Rvalue::SpawnTask { lifted, .. } => Some(lifted),
                _ => None,
            };
            if let Some(target) = target.and_then(|target| indices.get(target).copied()) {
                edges[source].push(target);
            }
        }
        edges[source].sort_unstable();
        edges[source].dedup();
    }

    // Iterative Kosaraju keeps a malformed enormous call graph from consuming the native stack.
    let mut visited = vec![false; edges.len()];
    let mut finish = Vec::with_capacity(edges.len());
    for start in 0..edges.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut pending = vec![(start, 0usize)];
        while let Some((node, next)) = pending.last_mut() {
            if let Some(target) = edges[*node].get(*next).copied() {
                *next += 1;
                if !visited[target] {
                    visited[target] = true;
                    pending.push((target, 0));
                }
            } else {
                finish.push(*node);
                pending.pop();
            }
        }
    }
    let mut reverse = vec![Vec::<usize>::new(); edges.len()];
    for (source, targets) in edges.iter().enumerate() {
        for target in targets {
            reverse[*target].push(source);
        }
    }
    visited.fill(false);
    let mut components = Vec::new();
    for start in finish.into_iter().rev() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut component = Vec::new();
        let mut pending = vec![start];
        while let Some(node) = pending.pop() {
            component.push(node);
            for source in &reverse[node] {
                if !visited[*source] {
                    visited[*source] = true;
                    pending.push(*source);
                }
            }
        }
        component.sort_unstable();
        components.push(component);
    }

    let mut owner = vec![usize::MAX; edges.len()];
    for (component, members) in components.iter().enumerate() {
        for member in members {
            owner[*member] = component;
        }
    }
    let mut dependencies = vec![HashSet::<usize>::default(); components.len()];
    for (source, targets) in edges.iter().enumerate() {
        for target in targets {
            if owner[source] != owner[*target] {
                dependencies[owner[source]].insert(owner[*target]);
            }
        }
    }
    let mut ordered = Vec::with_capacity(components.len());
    let mut complete = HashSet::default();
    while ordered.len() != components.len() {
        let Some(next) = (0..components.len()).find(|candidate| {
            !complete.contains(candidate)
                && dependencies[*candidate]
                    .iter()
                    .all(|dependency| complete.contains(dependency))
        }) else {
            return Err(ProducerError::Lowering(
                "MIR producer call-graph condensation is cyclic".to_owned(),
            ));
        };
        complete.insert(next);
        ordered.push(components[next].clone());
    }
    Ok(ordered)
}

/// Validate the complete MIR producer graph and return the exact local bodies whose declared
/// contracts were certified together. Interface publication consumes this set; it must never infer
/// certification from a declaration alone.
pub fn validate_mir_producers(program: &Program) -> Result<HashSet<String>, ProducerError> {
    validate_tagged_program(program)?;
    validate_resource_program(program)?;
    validate_slice_index_rvalues(program)?;
    validate_str_match_terminators(program)?;
    validate_fixed_element_nulling(program)?;
    validate_partial_field_nulling(program)?;
    validate_fixed_field_slices(program)?;
    validate_checked_byte_views(program)?;
    // Publication certifies the typed producer graph, not final native codegen.
    // Generated callback/parallel-kernel preflight runs at emission, after the
    // consumer's interface checks and diagnostic precedence have completed.
    // Running it here both repeats canonical ABI construction for every imported
    // declaration and rejects dependency bodies before their consumer can report
    // the owning source-level error. Callable producers and copied call facts are
    // authenticated below by the same graph used at emission.
    validate_resource_rvalues(program)?;
    let certified = program
        .fns
        .iter()
        .map(|function| function.name.as_str().to_owned())
        .collect::<HashSet<_>>();
    if certified.len() != program.fns.len() {
        return Err(ProducerError::Lowering(
            "MIR producer certification contains duplicate local function names".to_owned(),
        ));
    }
    Ok(certified)
}

/// Authenticate the exact operand, element, and result equations for descriptor-only byte views.
/// This is deliberately independent of the broader producer graph: even a view whose result is
/// dead must not let malformed MIR reach an interface artifact, cache entry, or LLVM module.
pub fn validate_checked_byte_views(program: &Program) -> Result<(), ProducerError> {
    let bytes_ty = Ty::Slice(Scalar::Int(IntTy { bits: 8, signed: false }));
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            let Stmt::Let(value, rvalue) = statement else { continue };
            let result_ty = function.value_tys.get(*value as usize).copied();
            let valid = match rvalue {
                Rvalue::BytesView { bytes, elem } => {
                    let primitive = align_sema::ty_to_scalar(*elem)
                        .and_then(align_sema::scalar_to_prim);
                    checked_byte_view_element(*elem)
                        && xml_operand_base_ty(function, bytes) == Some(bytes_ty)
                        && primitive.is_some_and(|primitive| {
                            result_ty == Some(Ty::Option(Scalar::Slice(primitive)))
                        })
                }
                Rvalue::Bitset { op, operands } => {
                    let (inputs, result) = op.signature();
                    result_ty == Some(result) && inputs.len() == operands.len() && inputs.iter().zip(operands)
                        .all(|(ty, operand)| xml_operand_base_ty(function, operand) == Some(*ty)
                            && packed_backing::native_value(function, operand, *ty))
                }
                Rvalue::SliceAsBytes { slice, elem } => {
                    checked_byte_view_element(*elem)
                        && align_sema::ty_to_scalar(*elem).is_some_and(|elem| {
                            xml_operand_base_ty(function, slice) == Some(Ty::Slice(elem))
                        })
                        && result_ty == Some(bytes_ty)
                }
                _ => continue,
            };
            if !valid {
                return Err(ProducerError::Lowering(
                    "malformed checked byte view".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

fn checked_byte_view_element(ty: Ty) -> bool {
    align_sema::ty_to_scalar(ty).is_some_and(align_sema::checked_byte_view_element)
}

fn validate_fixed_field_slices(program: &Program) -> Result<(), ProducerError> {
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            let Stmt::Let(value, Rvalue::MakeFieldSlice(slot, path, length)) = statement else {
                continue;
            };
            let Some(mut current) = function.slots.get(*slot as usize).copied() else {
                return Err(ProducerError::Lowering(
                    "fixed-field slice references a missing root slot".to_string(),
                ));
            };
            if path.is_empty() {
                return Err(ProducerError::Lowering(
                    "fixed-field slice has an empty field path".to_string(),
                ));
            }
            for field in path {
                let Ty::Struct(id) = current else {
                    return Err(ProducerError::Lowering(
                        "fixed-field slice path crosses a non-struct type".to_string(),
                    ));
                };
                current = program
                    .structs
                    .get(id as usize)
                    .and_then(|definition| definition.fields.get(*field as usize))
                    .map(|field| field.ty)
                    .ok_or_else(|| {
                        ProducerError::Lowering(
                            "fixed-field slice path is outside the record definition".to_string(),
                        )
                    })?;
            }
            let expected = match current {
                Ty::Array(element, actual) if i128::from(actual) == *length => Ty::Slice(element),
                Ty::StructArray(id, actual) if i128::from(actual) == *length => {
                    Ty::Slice(Scalar::Struct(id))
                }
                _ => {
                    return Err(ProducerError::Lowering(
                        "fixed-field slice leaf or length is inconsistent".to_string(),
                    ));
                }
            };
            if function.value_tys.get(*value as usize).copied() != Some(expected) {
                return Err(ProducerError::Lowering(
                    "fixed-field slice result type is inconsistent".to_string(),
                ));
            }
        }
    }
    Ok(())
}

fn validate_host_mir(program: &Program) -> Result<(), ProducerError> {
    if !align_sema::process_live::schemas_valid(&program.structs, &program.enums) {
        return Err(ProducerError::Lowering("malformed process observation schema".to_string()));
    }
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            if let Stmt::Let(value,Rvalue::ProcessLive { kind,args,out }) = statement {
                use align_sema::process_live::{input_type,payload_type};
                let payload = payload_type(*kind,&program.structs,&program.enums);
                let native_ty = if kind.shm_constructor() {
                    align_sema::process_live::result_type(*kind, &program.structs, &program.enums, &program.tagged_types)
                        .filter(|ty| matches!(ty, Ty::Result(Scalar::ShmRegion, Scalar::Enum(id))
                            if builtin_error_enum_is_exact(program, *id)))
                } else if kind.fallible() { Some(Ty::Int(IntTy { bits:32,signed:true })) }
                    else if kind.scratch() { Some(Ty::Unit) } else { payload };
                let output_valid = match out { Some(slot) => kind.scratch() && function.slots.get(*slot as usize).copied()==payload,
                    None => !kind.scratch() };
                if payload.is_none() || native_ty.is_none() || !output_valid || function.value_tys.get(*value as usize).copied()!=native_ty
                    || args.len()!=kind.inputs().len() || kind.inputs().iter().zip(args).any(|(input,operand)|
                        xml_operand_base_ty(function,operand).is_none_or(|actual| {
                            if let align_sema::process_live::Input::Window(action) = input {
                                let Ty::Fn(id) = actual else { return true; };
                                return program.fn_types.get(id as usize).is_none_or(|sig| {
                                    !action.accepts(&sig.params, sig.ret, sig.return_cleanup)
                                });
                            }
                            !align_sema::process_live::view_input_matches(*input,actual)
                                .unwrap_or(Some(actual)==input_type(*input,&program.structs,&program.enums))
                        })) {
                    return Err(ProducerError::Lowering("malformed live process producer".to_string()));
                }
            }
            if let Stmt::Let(value, Rvalue::ChildWait { child, out }) = statement {
                let result = align_sema::fs_tree::record_id(&program.structs, "process.wait_result").map(Ty::Struct);
                if result.is_none() || function.slots.get(*out as usize).copied() != result
                    || xml_operand_base_ty(function, child) != Some(Ty::Child)
                    || function.value_tys.get(*value as usize).copied() != Some(Ty::Int(IntTy { bits: 32, signed: true })) {
                    return Err(ProducerError::Lowering("malformed child wait producer".to_string()));
                }
            }
        }
    }

    if !align_sema::net::schemas_valid(&program.structs) {
        return Err(ProducerError::Lowering("malformed standard socket record".into()));
    }
    if !align_sema::fs_tree_schemas_valid(&program.structs, &program.enums) {
        return Err(ProducerError::Lowering("malformed retained filesystem schema".to_string()));
    }
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            let Stmt::Let(value, Rvalue::FsTree { kind, args, output }) = statement else { continue; };
            use align_sema::fs_tree::{Output, input_matches, record_id};
            use crate::FsTreeOutput;
            let slot_ty = |slot: Slot| function.slots.get(slot as usize).copied();
            let valid_output = match (kind.output(), *output) {
                (Output::Unit, FsTreeOutput::None) => true,
                (Output::I64, FsTreeOutput::I64(slot)) => slot_ty(slot) == Some(Ty::Int(IntTy { bits: 64, signed: true })),
                (Output::Bool, FsTreeOutput::Bool(slot)) => slot_ty(slot) == Some(Ty::Bool),
                (Output::OwnedBytes, FsTreeOutput::Bytes(slot)) => slot_ty(slot) == Some(Ty::DynArray(Scalar::Int(IntTy { bits:8, signed:false }))),
                (Output::Directory, FsTreeOutput::Owner(slot)) => slot_ty(slot) == Some(Ty::FsDirectory),
                (Output::Cursor, FsTreeOutput::Owner(slot)) => slot_ty(slot) == Some(Ty::FsDirCursor),
                (Output::Watcher, FsTreeOutput::Owner(slot)) => slot_ty(slot) == Some(Ty::FsWatcher),
                (Output::Reader, FsTreeOutput::Owner(slot)) => slot_ty(slot) == Some(Ty::Reader),
                (Output::Writer, FsTreeOutput::Owner(slot)) => slot_ty(slot) == Some(Ty::Writer),
                (Output::WatchEvent, FsTreeOutput::Owner(slot)) => record_id(&program.structs, "fs.watch_event")
                    .is_some_and(|id| slot_ty(slot) == Some(Ty::Struct(id))),
                (Output::Metadata, FsTreeOutput::Metadata(slot)) => record_id(&program.structs, "fs.metadata")
                    .is_some_and(|id| slot_ty(slot) == Some(Ty::Struct(id))),
                (Output::EntryOption, FsTreeOutput::CursorNext { entry, present }) => entry != present
                    && slot_ty(present) == Some(Ty::Bool)
                    && record_id(&program.structs, "fs.dir_entry").is_some_and(|id| slot_ty(entry) == Some(Ty::Struct(id))),
                _ => false,
            };
            if !valid_output || args.len() != kind.inputs().len()
                || function.value_tys.get(*value as usize).copied() != Some(Ty::Int(IntTy { bits: 32, signed: true }))
                || kind.inputs().iter().zip(args).any(|(input, operand)|
                    xml_operand_base_ty(function, operand).is_none_or(|ty| !input_matches(*input, ty, &program.structs))) {
                return Err(ProducerError::Lowering("malformed retained filesystem producer".to_string()));
            }
        }
    }
    let mut host = None;
    for (id, definition) in program.structs.iter().enumerate() {
        if definition.name == "os.host_info" || definition.source_name == "os.host_info" {
            if host.is_some() || !align_sema::host_info_schema_valid(definition) {
                return Err(ProducerError::Lowering("malformed os.host_info schema".to_string()));
            }
            host = u32::try_from(id).ok();
        }
    }
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            if let Stmt::Let(value, Rvalue::OsHost { out }) = statement
                && (host.is_none()
                    || function.slots.get(*out as usize).copied() != host.map(Ty::Struct)
                    || function.value_tys.get(*value as usize).copied() != Some(Ty::Int(IntTy { bits: 32, signed: true }))) {
                return Err(ProducerError::Lowering("malformed os.host producer".to_string()));
            }
        }
    }
    let mut identity = None;
    for (id, definition) in program.structs.iter().enumerate() {
        if definition.name == "os.identity_info" || definition.source_name == "os.identity_info" {
            if identity.is_some() || !align_sema::identity_info_schema_valid(definition) {
                return Err(ProducerError::Lowering("malformed os.identity_info schema".to_string()));
            }
            identity = u32::try_from(id).ok();
        }
    }
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            if let Stmt::Let(value, Rvalue::OsIdentity { out }) = statement
                && (identity.is_none()
                    || function.slots.get(*out as usize).copied() != identity.map(Ty::Struct)
                    || function.value_tys.get(*value as usize).copied() != Some(Ty::Int(IntTy { bits: 32, signed: true }))) {
                return Err(ProducerError::Lowering("malformed os.identity producer".to_string()));
            }
        }
    }
    Ok(())
}

/// Whole-program owned-leaf call provenance: every body is validated, and every local contract is
/// re-derived from a call table that is complete by construction.
pub fn validate_resource_rvalues(program: &Program) -> Result<(), ProducerError> {
    validate_resource_rvalues_inner(program, None)
}

/// Partition-scoped counterpart of [`validate_resource_rvalues`], mirroring the
/// [`validate_tagged_program`] / [`validate_partition_tagged_program`] split.
///
/// A function-partition `Program` deliberately carries only the emitted function plus the
/// one-call-deep peer declarations it references, so a peer's own callees are usually absent from
/// `program.fns`. [`xml_direct_call_facts`] is fail-closed on a target it cannot see, so re-deriving
/// a peer body's call facts from that truncated table makes a correct program look malformed. Every
/// function in the partition was already certified over the *complete* unit before partitioning
/// (`align_codegen_llvm::validate_thin_partition_program`), so this variant:
///
/// * validates exactly the bodies the partition emits (`defined`), applying the same component
///   checks and the same rejection of a genuinely malformed resource rvalue inside them, and
/// * pre-seeds the certified set with the partition's peers, exactly as a `producer_certified`
///   imported declaration is trusted, instead of re-deriving their facts from the truncated table.
///
/// The only relaxation is a reference the partition cannot see, and only in a body it does not
/// emit. Inside an emitted body an unresolvable call target behaves exactly as it does whole-program:
/// rejected at an owned-leaf (protected) call boundary, and accepted elsewhere here because
/// `align_codegen_llvm`'s `callable_preflight` owns the unconditional rejection of an undeclared
/// target for every body it emits.
pub fn validate_partition_resource_rvalues(
    program: &Program,
    defined: &BTreeSet<ProgramCall>,
) -> Result<(), ProducerError> {
    validate_partition_scope(program, defined)?;
    validate_resource_rvalues_inner(program, Some(defined))
}

/// Whether any table in `program` declares `name`. A name no table declares is the only shape a
/// partition may be missing merely because it is truncated.
fn declares_call_target(program: &Program, name: &ProgramCall) -> bool {
    program.fns.iter().any(|function| &function.name == name)
        || program
            .imported_fns
            .iter()
            .any(|function| &function.name == name)
        || program
            .externs
            .iter()
            .any(|function| &function.name == name)
}

/// A partition validator is only as strong as the set of bodies it is told to emit, so an empty or
/// unrecognized `defined` would silently validate nothing. Fail closed instead: a partition must
/// emit at least one function, and every emitted name must be a body the partition carries.
fn validate_partition_scope(
    program: &Program,
    defined: &BTreeSet<ProgramCall>,
) -> Result<(), ProducerError> {
    if defined.is_empty() {
        return Err(ProducerError::Lowering(
            "partition MIR validation has no emitted function".to_owned(),
        ));
    }
    for name in defined {
        if !program.fns.iter().any(|function| &function.name == name) {
            return Err(ProducerError::Lowering(format!(
                "partition MIR validation names emitted function '{name}', which the partition does not carry"
            )));
        }
    }
    Ok(())
}

// Mixed decode's optional arena is exactly the active lexical arena, never a typed but
// expired/foreign capability. Check CFG paths before producer trust, including partition peers.
fn validate_json_decode_arenas(program: &Program) -> Result<(), ProducerError> {
    for function in &program.fns {
        if !function.blocks.iter().flat_map(|block| &block.stmts)
            .any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::JsonOwnedDecode { .. } | Rvalue::JsonDecodeArray { elem: Ty::Str, .. } | Rvalue::JsonDecodeArray { arena: Some(_), .. })))
        {
            continue;
        }
        let fail = || ProducerError::Lowering(format!(
            "mixed JSON arena in function '{}' is not the active lexical capability", function.name,
        ));
        let mut entries: Vec<Option<Vec<ValueId>>> = vec![None; function.blocks.len()];
        let entry_index = usize::try_from(function.entry).map_err(|_| fail())?;
        let Some(entry) = entries.get_mut(entry_index) else { return Err(fail()); };
        *entry = Some(Vec::new());
        let mut work = VecDeque::from([entry_index]);
        while let Some(index) = work.pop_front() {
            let block = function.blocks.get(index).ok_or_else(&fail)?;
            let mut stack = entries.get(index).and_then(Clone::clone).ok_or_else(&fail)?;
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Let(value, Rvalue::ArenaBegin) => {
                        if function.value_tys.get(*value as usize) != Some(&Ty::ArenaHandle)
                            || stack.contains(value)
                        { return Err(fail()); }
                        stack.push(*value);
                    }
                    Stmt::ArenaEnd(Operand::Value(value)) if stack.last() == Some(value) => {
                        stack.pop();
                    }
                    Stmt::ArenaEnd(_) => return Err(fail()),
                    Stmt::Let(_, op @ (Rvalue::JsonOwnedDecode { arena, .. } | Rvalue::JsonDecodeArray { arena, .. })) => {
                        let borrows_text = matches!(op, Rvalue::JsonDecodeArray { elem: Ty::Str, .. })
                            || matches!(op, Rvalue::JsonOwnedDecode { plan, .. } if plan.borrows_text());
                        let expected = if borrows_text { stack.last().copied() } else { None };
                        if !match (arena, expected) {
                            (None, None) => true,
                            (Some(Operand::Value(actual)), Some(expected)) => *actual == expected,
                            _ => false,
                        } { return Err(fail()); }
                    }
                    _ => {}
                }
            }
            for successor in crate::byte_ranges::successors(&block.term) {
                let successor = usize::try_from(successor).map_err(|_| fail())?;
                let entry = entries.get_mut(successor).ok_or_else(&fail)?;
                if let Some(previous) = entry {
                    if *previous != stack { return Err(fail()); }
                } else {
                    *entry = Some(stack.clone());
                    work.push_back(successor);
                }
            }
        }
        for (block, entry) in function.blocks.iter().zip(entries) {
            if entry.is_none() && block.stmts.iter().any(|stmt|
                matches!(stmt, Stmt::Let(_, Rvalue::JsonOwnedDecode { arena: Some(_), .. } | Rvalue::JsonDecodeArray { arena: Some(_), .. })))
            { return Err(fail()); }
        }
    }
    Ok(())
}

fn validate_resource_rvalues_inner(
    program: &Program,
    defined: Option<&BTreeSet<ProgramCall>>,
) -> Result<(), ProducerError> {
    validate_host_mir(program)?;
    validate_json_decode_arenas(program)?;
    // Peers of an emitted partition retain signatures, but their own callees need not
    // be in this partition. The complete-unit pass already certified their bodies.
    for function in &program.fns {
        if defined.is_none_or(|emitted| emitted.contains(&function.name)) {
            crate::group_source::validate(program, function)?;
            crate::socket_observation::validate(function)?;
            validate_operand_availability(function)?;
            shm_ownership::validate(program, function)?;
        }
    }
    validate_template_html_mir_signatures(program)?;
    let components = xml_local_call_components(program)?;
    // A partition peer carries its real signature in `program.fns`; seeding it grants the same
    // trust the whole-program run grants once the peer's own component has been certified.
    let mut certified = match defined {
        Some(defined) => program
            .fns
            .iter()
            .map(|function| &function.name)
            .filter(|name| !defined.contains(*name))
            .cloned()
            .collect::<HashSet<ProgramCall>>(),
        None => HashSet::default(),
    };
    for component in components {
        // A component may rely on its own members. If one of them fails, so does the program.
        certified.extend(
            component
                .iter()
                .map(|member| program.fns[*member].name.clone()),
        );
        // `component` is sorted, so the emitted subset stays sorted for its member binary search.
        let emitted;
        let members = match defined {
            Some(defined) => {
                emitted = component
                    .iter()
                    .copied()
                    .filter(|member| defined.contains(&program.fns[*member].name))
                    .collect::<Vec<_>>();
                emitted.as_slice()
            }
            None => component.as_slice(),
        };
        if !members.is_empty() {
            validate_resource_rvalues_component(program, members, &certified)?;
        }
    }
    Ok(())
}

/// Boolean branch pruning is sound only for slots with a closed writer inventory.
/// Native output slots and handed-out addresses cannot retain a local Store fact.
fn builder_boolean_slots(function: &Function) -> Vec<bool> {
    fn exclude(eligible: &mut [bool], slot: Slot) {
        if let Some(value) = eligible.get_mut(slot as usize) { *value = false; }
    }
    fn address(eligible: &mut [bool], operand: &Operand) {
        let mut pending = vec![operand];
        while let Some(operand) = pending.pop() {
            match operand {
                Operand::BorrowedPlace(place) => {
                    exclude(eligible, place.slot);
                    if let Some(flag) = place.cleanup { exclude(eligible, flag); }
                }
                Operand::BorrowedFixedElementPlace(place) => {
                    exclude(eligible, place.base);
                    if let Some(flag) = place.cleanup { exclude(eligible, flag); }
                }
                Operand::BorrowedElementPlace(place) => {
                    exclude(eligible, place.base.slot);
                    if let Some(flag) = place.base.cleanup { exclude(eligible, flag); }
                    pending.extend([&place.index, &place.guard.len]);
                }
                Operand::Const(_) | Operand::Value(_) | Operand::Arg(_)
                | Operand::BorrowedCleanupArg(_) => {}
            }
        }
    }
    let mut eligible = function.slots.iter().map(|ty| *ty == Ty::Bool).collect::<Vec<_>>();
    for slot in function.params.iter().chain(function.borrow_mut_cleanup_slots.iter().flatten()) {
        exclude(&mut eligible, *slot);
    }
    for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
        match statement {
            Stmt::Let(_, value) => {
                for (slot, _) in xml_written_slots(value) { exclude(&mut eligible, slot); }
                match crate::loop_facts::drop_state_call(value) {
                    crate::loop_facts::DropStateCall::Direct(_, args)
                    | crate::loop_facts::DropStateCall::Unknown(args) => {
                        for argument in args { address(&mut eligible, argument); }
                    }
                    crate::loop_facts::DropStateCall::None => {}
                }
                if let Rvalue::Use(operand) = value { address(&mut eligible, operand); }
                if let Rvalue::Closure { captures, .. } | Rvalue::SpawnTask { captures, .. } = value {
                    for capture in captures { address(&mut eligible, capture); }
                }
            }
            Stmt::Store(_, operand) => address(&mut eligible, operand),
            Stmt::StoreField(slot, ..) | Stmt::StoreIndex(slot, ..)
            | Stmt::StoreConstArray { slot, .. } | Stmt::StoreElemField(slot, ..)
            | Stmt::DropFlagInit(slot) | Stmt::DropFlagMoveOut { slot, .. }
            | Stmt::NullTupleField(slot, _) | Stmt::NullStructField(slot, _)
            | Stmt::NullElemField(slot, ..) | Stmt::Drop(slot) | Stmt::DropField(slot, _)
            | Stmt::DropElem(slot, ..) | Stmt::DropElemField(slot, ..)
            | Stmt::ArrayTruncate { root: slot, .. } => exclude(&mut eligible, *slot),
            // Pointer writes cannot reach an unexposed local Bool slot. The only local
            // address carriers are the borrowed-place family, excluded independently.
            Stmt::PtrStore(ptr, _, _) | Stmt::PtrStoreNoalias { ptr, .. }
            | Stmt::RawStore { ptr, .. } => address(&mut eligible, ptr),
            Stmt::VecStore { slice, .. } => address(&mut eligible, slice),
            Stmt::StoreElemFieldPtr { base, .. } | Stmt::StoreColumn { base, .. } => address(&mut eligible, base),
            Stmt::ArenaEnd(_) | Stmt::RawFree(_) | Stmt::ColumnBatchFinish { .. }
            | Stmt::ColumnBatchDrop { .. } | Stmt::TgWait(_) | Stmt::TgEnd(_)
            | Stmt::BorrowedElementReservation { .. } | Stmt::DropValue(_) => {}
        }
    }
    eligible
}

#[derive(Clone, Copy)]
enum BuilderReadAction { Observe, Change, Retire }

/// Shared state-read inventory for the reservation transfer and its SSA liveness projection.
fn builder_read_action(value: &Rvalue) -> Option<(BuilderReadAction, &Operand)> {
    use BuilderReadAction::*;
    Some(match value {
        Rvalue::BuilderBytes(builder) | Rvalue::BuilderLen(builder)
        | Rvalue::ArrayBuilderLen(builder) | Rvalue::ArrayBuilderRead { builder, .. } => (Observe, builder),
        Rvalue::BuilderToString(builder) | Rvalue::ArrayBuilderBuild { builder } => (Retire, builder),
        Rvalue::BuilderWriteStr(builder, _) | Rvalue::BuilderWriteInt(builder, _)
        | Rvalue::BuilderWriteBool(builder, _) | Rvalue::BuilderWriteChar(builder, _)
        | Rvalue::BuilderWriteFloat(builder, _)
        | Rvalue::ArrayBuilderPush { builder, .. } | Rvalue::ArrayBuilderPushStr { builder, .. }
        | Rvalue::ArrayBuilderAppend { builder, .. } => (Change, builder),
        _ => return None,
    })
}

#[derive(Clone, Default, PartialEq, Eq)]
struct BuilderReadLiveness {
    values: BTreeSet<ValueId>,
    slot_bools: BTreeSet<Slot>,
}

/// Project dead SSA and Boolean facts only. Builder slots, arguments and the pending
/// reservation retain their exact state. Structural successors overapproximate every
/// boolean-pruned path, so a fact observed before its next definition is always kept.
fn builder_read_liveness(function: &Function, boolean_slots: &[bool]) -> Result<Vec<BuilderReadLiveness>, ProducerError> {
    fn operand(live: &mut BTreeSet<ValueId>, operand: &Operand) {
        if let Operand::Value(value) = operand { live.insert(*value); }
    }
    let mut incoming = vec![BuilderReadLiveness::default(); function.blocks.len()];
    loop {
        let mut changed = false;
        for (index, block) in function.blocks.iter().enumerate().rev() {
            let mut live = BuilderReadLiveness::default();
            for successor in crate::byte_ranges::successors(&block.term) {
                let Some(next) = usize::try_from(successor).ok().and_then(|id| incoming.get(id)) else {
                    return Err(ProducerError::Lowering(format!("builder read in '{}' has an invalid successor", function.name)));
                };
                live.values.extend(next.values.iter().copied());
                live.slot_bools.extend(next.slot_bools.iter().copied());
            }
            if let Term::Branch(condition, ..) = &block.term { operand(&mut live.values, condition); }
            for statement in block.stmts.iter().rev() {
                match statement {
                    Stmt::Store(destination, source) => {
                        if usize::try_from(*destination).ok().and_then(|id| function.slots.get(id)) == Some(&Ty::Bool) {
                            live.slot_bools.remove(destination);
                        }
                        operand(&mut live.values, source);
                    }
                    Stmt::DropValue(source) => operand(&mut live.values, source),
                    Stmt::Let(id, value) => {
                        live.values.remove(id);
                        if let Rvalue::Use(source) = value { operand(&mut live.values, source); }
                        if let Rvalue::Load(source) = value
                            && usize::try_from(*source).ok().and_then(|id| boolean_slots.get(id)) == Some(&true) {
                            live.slot_bools.insert(*source);
                        }
                        if let Some((_, receiver)) = builder_read_action(value) { operand(&mut live.values, receiver); }
                        match crate::loop_facts::drop_state_call(value) {
                            crate::loop_facts::DropStateCall::Direct(_, args)
                            | crate::loop_facts::DropStateCall::Unknown(args) => {
                                for argument in args { operand(&mut live.values, argument); }
                            }
                            crate::loop_facts::DropStateCall::None => {}
                        }
                    }
                    _ => {}
                }
            }
            if incoming[index] != live { incoming[index] = live; changed = true; }
        }
        if !changed { return Ok(incoming); }
    }
}

/// A read snapshots a stable builder header before its index runs. Authenticate that snapshot
/// against every CFG path, preserving ownership identity through moves, forwarded SSA and stores.
fn validate_builder_read_reservations(
    program: &Program,
    function: &Function,
    local_contracts: &HashSet<ProgramCall>,
    #[cfg(test)] project_live: bool,
) -> Result<usize, ProducerError> {
    if !function.blocks.iter().flat_map(|block| &block.stmts)
        .any(|statement| matches!(statement, Stmt::Let(_, Rvalue::ArrayBuilderRead { .. } | Rvalue::BuilderBytes(_)))) {
        return Ok(0);
    }
    let boolean_slots = builder_boolean_slots(function);
    let liveness = builder_read_liveness(function, &boolean_slots)?;
    #[cfg(not(test))]
    let project_live = true;
    let mut visited_states = 0usize;
    #[derive(Clone, Default, PartialEq, Eq, Hash)]
    struct State {
        slots: BTreeMap<Slot, usize>,
        values: BTreeMap<ValueId, usize>,
        args: BTreeMap<u32, usize>,
        slot_bools: BTreeMap<Slot, bool>,
        value_bools: BTreeMap<ValueId, bool>,
        reserved: bool,
    }
    impl State {
        fn operand(&self, operand: &Operand) -> usize {
            match operand {
                Operand::Value(value) => self.values.get(value).copied().unwrap_or(0),
                Operand::Arg(argument) => self.args.get(argument).copied().unwrap_or(0),
                Operand::BorrowedPlace(place) => self.slots.get(&place.slot).copied().unwrap_or(0),
                _ => 0,
            }
        }
        fn boolean(&self, operand: &Operand) -> Option<bool> {
            match operand {
                Operand::Const(Const::Bool(value)) => Some(*value),
                Operand::Value(value) => self.value_bools.get(value).copied(),
                _ => None,
            }
        }
        fn fresh(&self) -> usize {
            self.slots.values().chain(self.values.values()).chain(self.args.values()).copied().max().unwrap_or(0) + 1
        }
        fn put_identity(map: &mut BTreeMap<u32, usize>, key: u32, identity: usize) {
            if identity == 0 { map.remove(&key); } else { map.insert(key, identity); }
        }
        fn put_boolean(map: &mut BTreeMap<u32, bool>, key: u32, value: Option<bool>) {
            if let Some(value) = value { map.insert(key, value); } else { map.remove(&key); }
        }
        fn retire(&mut self, identity: usize) {
            if identity == 0 { return; }
            for map in [&mut self.slots, &mut self.values, &mut self.args] {
                map.retain(|_, token| *token != identity);
            }
        }
        fn project(&mut self, live: &BuilderReadLiveness) {
            self.values.retain(|value, _| live.values.contains(value));
            self.value_bools.retain(|value, _| live.values.contains(value));
            self.slot_bools.retain(|slot, _| live.slot_bools.contains(slot));
        }
        // Identities are equality classes, not allocation counters. Canonical renaming makes
        // repeated allocations through loops a finite state space without reviving stale aliases.
        fn normalize(&mut self) {
            let mut names = HashMap::default();
            for token in self.slots.values_mut().chain(self.values.values_mut()).chain(self.args.values_mut()) {
                if *token != 0 {
                    let next = names.len() + 1;
                    *token = *names.entry(*token).or_insert(next);
                }
            }
        }
    }
    let definitions: HashMap<_, _> = function.blocks.iter().flat_map(|block| &block.stmts)
        .filter_map(|statement| match statement { Stmt::Let(id, value) => Some((*id, value)), _ => None })
        .collect();
    let is_builder_operand = |operand: &Operand| match operand {
        Operand::Value(value) => function.value_tys.get(*value as usize).is_some_and(|ty| ty.is_array_builder() || *ty == Ty::Builder),
        Operand::Arg(argument) => function.params.get(*argument as usize)
            .and_then(|slot| function.slots.get(*slot as usize)).is_some_and(|ty| ty.is_array_builder() || *ty == Ty::Builder),
        Operand::BorrowedPlace(place) => place.ty.is_array_builder() || place.ty == Ty::Builder,
        _ => false,
    };
    let is_null = |operand: &Operand| {
        let mut operand = operand;
        let mut seen = HashSet::default();
        loop {
            match operand {
                Operand::Value(value) if seen.insert(*value) => match definitions.get(value).copied() {
                    Some(Rvalue::RawNull) => break true,
                    Some(Rvalue::Use(source)) => operand = source,
                    _ => break false,
                },
                _ => break false,
            }
        }
    };
    let reads = definitions.iter().filter_map(|(&id, value)| match value {
        Rvalue::ArrayBuilderRead { builder, .. } | Rvalue::BuilderBytes(builder) => Some((id, builder)), _ => None,
    }).collect::<Vec<_>>();
    for (read, owner) in reads {
        let fail = || ProducerError::Lowering(format!(
            "builder read in '{}' has no live unchanged owner snapshot", function.name));
        let Operand::Value(snapshot) = owner else { return Err(fail()) };
        let Some(Rvalue::Load(slot)) = definitions.get(snapshot).copied() else { return Err(fail()) };
        if !function.slots.get(*slot as usize).is_some_and(|ty| ty.is_array_builder() || *ty == Ty::Builder) {
            return Err(fail());
        }
        let mut initial = State::default();
        for (index, parameter) in function.params.iter().enumerate() {
            if function.slots.get(*parameter as usize).is_some_and(|ty| ty.is_array_builder() || *ty == Ty::Builder) {
                initial.args.insert(u32::try_from(index).map_err(|_| fail())?, index + 1);
            }
        }
        initial.normalize();
        let mut pending = VecDeque::from([(function.entry, initial)]);
        let mut seen = HashSet::default();
        while let Some((block, mut state)) = pending.pop_front() {
            let live = usize::try_from(block).ok().and_then(|index| liveness.get(index)).ok_or_else(&fail)?;
            if project_live { state.project(live); }
            state.normalize();
            if !seen.insert((block, state.clone())) { continue; }
            let block = function.blocks.get(block as usize).ok_or_else(&fail)?;
            for statement in &block.stmts {
                let tracked = state.slots.get(slot).copied().unwrap_or(0);
                match statement {
                    Stmt::Store(destination, source)
                        if function.slots.get(*destination as usize).is_some_and(|ty| ty.is_array_builder() || *ty == Ty::Builder) => {
                        let identity = state.operand(source);
                        if identity == 0 && !is_null(source) { return Err(fail()); }
                        if destination == slot { state.reserved = false; }
                        // Store copies a native pointer, including borrowed control and cleanup
                        // staging. Only explicit Drop/finish retires its physical allocation.
                        // Source nulling clears that place without reviving an ended identity.
                        State::put_identity(&mut state.slots, *destination, identity);
                    }
                    Stmt::Store(destination, source)
                        if function.slots.get(*destination as usize) == Some(&Ty::Bool) => {
                        let value = if boolean_slots[*destination as usize] { state.boolean(source) } else { None };
                        State::put_boolean(&mut state.slot_bools, *destination, value);
                    }
                    Stmt::DropFlagMoveOut { slot: source, .. } => {
                        if source == slot { state.reserved = false; }
                        state.slots.remove(source);
                    }
                    Stmt::Drop(source) => {
                        let identity = state.slots.get(source).copied().unwrap_or(0);
                        if identity != 0 && identity == tracked { state.reserved = false; }
                        state.retire(identity);
                    }
                    Stmt::DropValue(source) => {
                        let identity = state.operand(source);
                        if identity == 0 && is_builder_operand(source) && !is_null(source) { return Err(fail()); }
                        if identity != 0 && identity == tracked { state.reserved = false; }
                        state.retire(identity);
                    }
                    Stmt::Let(id, value) => {
                        if *id == read && (!state.reserved || tracked == 0 || state.operand(owner) != tracked) {
                            return Err(fail());
                        }
                        let (mut changed, mut retired, mut exclusive) = (Vec::new(), Vec::new(), Vec::new());
                        if let Some((action, builder)) = builder_read_action(value) {
                            let identity = state.operand(builder);
                            if identity == 0 { return Err(fail()); }
                            match action {
                                BuilderReadAction::Observe => {}
                                BuilderReadAction::Change => changed.push(identity),
                                BuilderReadAction::Retire => retired.push(identity),
                            }
                        }
                        let call = match value {
                            Rvalue::Call(DirectCall::Program(target), args) => Some((args.as_slice(),
                                xml_direct_call_facts(program, target, local_contracts).map(|facts| facts.modes))),
                            Rvalue::CallWithCleanup(call) => Some((call.args.as_slice(),
                                xml_direct_call_facts(program, &call.target, local_contracts).map(|facts| facts.modes))),
                            Rvalue::CallIndirect { args, signature, .. }
                            | Rvalue::RawCall { args, signature, .. } => Some((args.as_slice(), Some(signature.param_modes.clone()))),
                            Rvalue::CallIndirectWithCleanup(call) => Some((call.args.as_slice(), Some(call.signature.param_modes.clone()))),
                            Rvalue::Call(DirectCall::Runtime(_), args) => Some((args.as_slice(), None)),
                            _ => None,
                        };
                        if let Some((args, modes)) = call {
                            for (index, argument) in args.iter().enumerate() {
                                let identity = state.operand(argument);
                                if identity == 0 {
                                    if is_builder_operand(argument) { return Err(fail()); }
                                    continue;
                                }
                                match modes.as_ref().and_then(|modes| modes.get(index)) {
                                    Some(align_ast::ParamMode::Borrow) => {}
                                    Some(align_ast::ParamMode::BorrowMut | align_ast::ParamMode::Out) => {
                                        let actual = match argument {
                                            Operand::BorrowedPlace(place) if place.path.is_empty() => Some(place.slot),
                                            Operand::Value(value) => match definitions.get(value).copied() {
                                                Some(Rvalue::Load(place)) => Some(*place), _ => None,
                                            },
                                            Operand::Arg(parameter) => function.params.get(*parameter as usize).copied(),
                                            _ => None,
                                        }.ok_or_else(&fail)?;
                                        if state.slots.get(&actual).copied() != Some(identity) { return Err(fail()); }
                                        exclusive.push((identity, actual));
                                    },
                                    _ => retired.push(identity),
                                }
                            }
                        }
                        if tracked != 0 && changed.iter().chain(&retired).chain(exclusive.iter().map(|(identity, _)| identity)).any(|identity| *identity == tracked) {
                            state.reserved = false;
                        }
                        for identity in retired { state.retire(identity); }
                        for (identity, actual) in exclusive {
                            // Replacement updates only the caller place passed by reference.
                            // Any copied slot or pre-call SSA still names the retired allocation.
                            let replacement = state.fresh();
                            state.retire(identity);
                            State::put_identity(&mut state.slots, actual, replacement);
                        }
                        if function.value_tys.get(*id as usize) == Some(&Ty::Bool) {
                            let boolean = match value {
                                Rvalue::Use(source) => state.boolean(source),
                                Rvalue::Load(source) if boolean_slots.get(*source as usize) == Some(&true) =>
                                    state.slot_bools.get(source).copied(),
                                _ => None,
                            };
                            State::put_boolean(&mut state.value_bools, *id, boolean);
                        }
                        if function.value_tys.get(*id as usize).is_some_and(|ty| ty.is_array_builder() || *ty == Ty::Builder) {
                            let identity = match value {
                                Rvalue::Load(source) => state.slots.get(source).copied().unwrap_or(0),
                                Rvalue::Use(source) => state.operand(source),
                                Rvalue::RawNull => 0,
                                // The mandatory producer graph separately authenticates creation
                                // and returned-owner contracts; it cannot establish temporal life.
                                Rvalue::BuilderNew { .. } | Rvalue::ArrayBuilderNew { .. } | Rvalue::Call(..) | Rvalue::CallWithCleanup(_)
                                | Rvalue::CallIndirect { .. } | Rvalue::CallIndirectWithCleanup(_) | Rvalue::RawCall { .. } => state.fresh(),
                                _ => 0,
                            };
                            State::put_identity(&mut state.values, *id, identity);
                        }
                        if id == snapshot {
                            state.reserved = state.slots.get(slot).copied().unwrap_or(0) != 0;
                        }
                    }
                    _ => {}
                }
            }
            let successors = match &block.term {
                crate::Term::Branch(condition, then, els) => state.boolean(condition)
                    .map(|value| vec![if value { *then } else { *els }])
                    .unwrap_or_else(|| vec![*then, *els]),
                _ => crate::byte_ranges::successors(&block.term),
            };
            for successor in successors { pending.push_back((successor, state.clone())); }
        }
        visited_states = visited_states.saturating_add(seen.len());
    }
    Ok(visited_states)
}

fn validate_resource_rvalues_component(
    program: &Program,
    component: &[usize],
    local_contracts: &HashSet<ProgramCall>,
) -> Result<(), ProducerError> {
    fn operand_ty(function: &crate::Function, operand: &crate::Operand) -> Option<Ty> {
        Some(match operand {
            crate::Operand::Const(crate::Const::Int(_, ty))
            | crate::Operand::Const(crate::Const::Float(_, ty)) => *ty,
            crate::Operand::Const(crate::Const::Char(_)) => Ty::Char,
            crate::Operand::Const(crate::Const::Bool(_)) => Ty::Bool,
            crate::Operand::Const(crate::Const::Unit) => Ty::Unit,
            crate::Operand::Value(value) => *function.value_tys.get(*value as usize)?,
            crate::Operand::Arg(index) => {
                let slot = *function.params.get(*index as usize)?;
                *function.slots.get(slot as usize)?
            }
            crate::Operand::BorrowedPlace(place) => place.ty,
            crate::Operand::BorrowedElementPlace(place) => place.element_ty,
            crate::Operand::BorrowedFixedElementPlace(place) => place.ty,
            crate::Operand::BorrowedCleanupArg(_) => Ty::Bool,
        })
    }

    let fail = |function: &crate::Function, detail: &str| {
        ProducerError::Lowering(format!(
            "resource MIR in function '{}' is malformed: {detail}",
            function.name
        ))
    };
    let i32_ty = Ty::Int(IntTy {
        bits: 32,
        signed: true,
    });
    let i64_ty = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    let batch_fields = |struct_id: u32| {
        program.structs.get(struct_id as usize).and_then(|definition| {
            definition
                .fields
                .iter()
                .map(|field| {
                    let (base, nullable) = match field.ty {
                        Ty::Option(payload) => (scalar_to_ty(payload), true),
                        ty => (ty, false),
                    };
                    let view = matches!(
                        base,
                        Ty::Str
                            | Ty::Slice(Scalar::Int(IntTy {
                                bits: 8,
                                signed: false,
                            }))
                    );
                    matches!(
                        base,
                        Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Str
                    )
                    .then_some((base, nullable, view))
                    .or_else(|| {
                        matches!(
                            base,
                            Ty::Slice(Scalar::Int(IntTy {
                                bits: 8,
                                signed: false,
                            }))
                        )
                        .then_some((base, nullable, view))
                    })
                })
                .collect::<Option<Vec<_>>>()
        })
    };
    for (function_index, function) in program.fns.iter().enumerate() {
        if component.binary_search(&function_index).is_err() {
            continue;
        }
        validate_builder_read_reservations(program, function, local_contracts, #[cfg(test)] true)?;
        let mut primary_definitions = vec![0u32; function.value_tys.len()];
        let mut auxiliary_definitions = vec![0u32; function.value_tys.len()];
        let mut value_definitions = vec![None; function.value_tys.len()];
        let mut auxiliary_value_definitions = vec![None; function.value_tys.len()];
        let mut duplicate_values = vec![false; function.value_tys.len()];
        let mut slot_stores = XmlSlotStores {
            roots: vec![Vec::new(); function.slots.len()],
            fields: vec![Vec::new(); function.slots.len()],
            elements: vec![Vec::new(); function.slots.len()],
            element_fields: vec![Vec::new(); function.slots.len()],
            constant_elements: vec![Vec::new(); function.slots.len()],
            producers: vec![Vec::new(); function.slots.len()],
        };
        for block in &function.blocks {
            for statement in &block.stmts {
                assert_xml_stmt_variant_classified(statement);
                match statement {
                    Stmt::Let(value, rvalue) => {
                        // Scalar provenance can be trivially founded, and a dead
                        // result need not enter the access equation graph. Shape
                        // validation therefore owns every MathOp here first.
                        if let Rvalue::MathOp { fn_, ty, operands } = rvalue {
                            let expected = math_operation_result(function, *fn_, *ty, operands);
                            let value = usize::try_from(*value)
                                .map_err(|_| fail(function, "unrepresentable math result"))?;
                            if expected.is_none()
                                || expected != function.value_tys.get(value).copied()
                            {
                                return Err(fail(function, "invalid math operation signature"));
                            }
                        }
                        if let Some(count) = primary_definitions.get_mut(*value as usize) {
                            *count = count.saturating_add(1);
                        }
                        if let Some(definition) = value_definitions.get_mut(*value as usize) {
                            if definition.is_some() {
                                if let Some(duplicate) =
                                    duplicate_values.get_mut(*value as usize)
                                {
                                    *duplicate = true;
                                }
                            } else {
                                *definition = Some(rvalue);
                            }
                        }
                        let auxiliary = rvalue.auxiliary_result();
                        if let Some(auxiliary) = auxiliary
                            && let Some(count) = auxiliary_definitions.get_mut(auxiliary as usize)
                        {
                            *count = count.saturating_add(1);
                            if let Some(definition) =
                                auxiliary_value_definitions.get_mut(auxiliary as usize)
                                && definition.is_none()
                            {
                                *definition = Some(rvalue);
                            }
                        }
                        for (out, _) in xml_written_slots(rvalue) {
                            if let Some(producers) = slot_stores.producers.get_mut(out as usize) {
                                producers.push((*value, rvalue));
                            }
                        }
                    }
                    Stmt::Store(slot, operand) => {
                        if let Some(stores) = slot_stores.roots.get_mut(*slot as usize) {
                            stores.push(operand);
                        }
                    }
                    Stmt::StoreField(slot, path, operand) => {
                        if let Some(stores) = slot_stores.fields.get_mut(*slot as usize) {
                            stores.push((path.as_slice(), operand));
                        }
                    }
                    Stmt::StoreIndex(slot, index, operand) => {
                        if let Some(stores) = slot_stores.elements.get_mut(*slot as usize) {
                            stores.push((index, operand));
                        }
                    }
                    Stmt::StoreElemField(slot, index, path, operand) => {
                        if let Some(stores) = slot_stores.element_fields.get_mut(*slot as usize) {
                            stores.push((index, path.as_slice(), operand));
                        }
                    }
                    Stmt::StoreConstArray { slot, elems, elem } => {
                        if let Some(stores) =
                            slot_stores.constant_elements.get_mut(*slot as usize)
                        {
                            stores.push((elems.as_slice(), *elem));
                        }
                    }
                    _ => {}
                }
            }
        }
        let access_graph = ValidatedProducerGraph {
            access_cache: std::cell::RefCell::new(XmlAccessCache::default()),
            leaf_paths: std::cell::RefCell::default(),
            function,
            program,
            local_contracts,
            value_definitions: &value_definitions,
            auxiliary_value_definitions: &auxiliary_value_definitions,
            duplicate_values: &duplicate_values,
            slot_stores: &slot_stores,
            primary_definitions: &primary_definitions,
            auxiliary_definitions: &auxiliary_definitions,
        };
        // Every query below uses this immutable function graph. Complete results may answer
        // exact source-validated roots; only valid Present states may seed a different graph.
        let cached_path_access =
            |operand: &Operand, selected: Ty, path: Vec<XmlAccessPathSegment>| {
                xml_operand_path_access(
                    &access_graph,
                    operand,
                    selected,
                    path,
                )
            };
        let xml_access = |operand: &Operand, expected: Ty| {
            cached_path_access(operand, expected, Vec::new())
        };
        // Copy HTTP views still carry native pointer authority. Memoize type-graph
        // membership so every producer is checked, including unused aggregate values.
        let mut checked_view_types = HashMap::default();
        let mut has_checked_view = |ty| {
            *checked_view_types.entry(ty).or_insert_with(|| {
                xml_owned_leaf_paths(program, ty).is_none_or(|leaves| {
                    leaves.iter().any(|(leaf, _)| matches!(leaf, Ty::Bitset | Ty::HttpHeaders | Ty::HttpRequestView))
                })
            })
        };
        let return_leaves = xml_owned_leaf_paths(program, function.ret)
            .ok_or_else(|| fail(function, "producer return type graph is malformed"))?;
        let return_leaf_valid = |operand: &Operand, selected: Ty, path: &[XmlAccessPathSegment]| {
            let state = if matches!(
                operand,
                Operand::BorrowedPlace(_)
                    | Operand::BorrowedElementPlace(_)
                    | Operand::BorrowedFixedElementPlace(_)
            ) {
                xml_borrowed_access(&access_graph, operand)
            } else {
                cached_path_access(operand, selected, path.to_vec())
            };
            if align_sema::ty_is_move(selected, &program.structs, &program.tuples, &program.enums, &program.tagged_types) {
                state.owned_if_present()
            } else {
                matches!(
                    state,
                    XmlProducerState::Present(
                        XmlAccessProvenance::Owned
                            | XmlAccessProvenance::Shared
                            | XmlAccessProvenance::Exclusive
                    )
                        | XmlProducerState::MaybeAbsent(
                            XmlAccessProvenance::Owned
                                | XmlAccessProvenance::Shared
                                | XmlAccessProvenance::Exclusive
                        )
                        | XmlProducerState::Absent
                )
            }
        };
        for block in &function.blocks {
            let (returned, cleanup) = match &block.term {
                Term::Return(Some(returned)) => (Some(returned), None),
                Term::ReturnWithCleanup(returned) => {
                    (Some(&returned.0), Some(&returned.1))
                }
                Term::Return(None) => {
                    if function.ret != Ty::Unit
                        || function.return_cleanup != hir::ReturnCleanupAbi::None
                    {
                        return Err(fail(
                            function,
                            "producer return omitted its declared value or cleanup bit",
                        ));
                    }
                    (None, None)
                }
                Term::Goto(_) | Term::Branch(..) | Term::StrMatch { .. } | Term::Unreachable => (None, None),
            };
            if let Some(returned) = returned
            {
                let return_type_matches = match xml_operand_base_ty(function, returned) {
                    Some(actual) => source_ty_matches(actual, function.ret, program)?,
                    None => false,
                };
                if !return_type_matches {
                    return Err(fail(
                        function,
                        "producer return operand disagrees with its declared result type",
                    ));
                }
                if let Some((selected, path)) = return_leaves
                    .iter()
                    .find(|(selected, path)| !return_leaf_valid(returned, *selected, path))
                {
                    return Err(fail(
                        function,
                        &format!(
                            "producer return leaf {selected:?} at {path:?} is not certified by its body"
                        ),
                    ));
                }
                if cleanup.is_some()
                    != (function.return_cleanup == hir::ReturnCleanupAbi::DynamicBit)
                {
                    return Err(fail(
                        function,
                        "producer return cleanup mode is not certified by its body",
                    ));
                }
                let companion = xml_return_cleanup_companion(&access_graph, returned)
                    .ok_or_else(|| fail(function, "producer return cleanup source is malformed"))?;
                if let Some(expected) = companion
                    && !matches!(cleanup, Some(Operand::Value(actual)) if *actual == expected)
                {
                    return Err(fail(
                        function,
                        "producer return cleanup is detached from its value producer",
                    ));
                }
                if cleanup.is_some_and(|cleanup| {
                    !matches!(
                        xml_access(cleanup, Ty::Bool),
                        XmlProducerState::Present(
                            XmlAccessProvenance::Owned
                                | XmlAccessProvenance::Shared
                                | XmlAccessProvenance::Exclusive
                        )
                    )
                }) {
                    return Err(fail(
                        function,
                        "producer return cleanup operand is not certified by its body",
                    ));
                }
                if return_leaves.is_empty()
                    && align_sema::ty_is_move(
                        function.ret,
                        &program.structs,
                        &program.tuples,
                        &program.enums,
                        &program.tagged_types,
                    )
                    && !xml_mode_requirement(
                        program,
                        function.ret,
                        align_ast::ParamMode::ByValue,
                    )
                    .is_satisfied_by(xml_access(returned, function.ret))
                {
                    return Err(fail(
                        function,
                        "producer return does not transfer its declared Move value",
                    ));
                }
            }
        }
        let indirect_call_valid = |
            callee: &Operand,
            params: &[Ty],
            ret: Ty,
            signature: &crate::FnSignatureFacts,
        | {
            let Some(Ty::Fn(id)) = xml_operand_base_ty(function, callee) else {
                return false;
            };
            let copied = XmlCallFacts {
                params: params.to_vec(),
                modes: signature.param_modes.clone(),
                ret,
                borrow: signature.return_borrow.clone(),
                region: signature.return_region.clone(),
                cleanup: signature.return_cleanup,
            };
            xml_fn_type_facts(program, id)
                .is_some_and(|facts| xml_call_facts_match(program, &facts, &copied))
                && matches!(
                    xml_access(callee, Ty::Fn(id)),
                    XmlProducerState::Present(
                        XmlAccessProvenance::Owned
                            | XmlAccessProvenance::Shared
                            | XmlAccessProvenance::Exclusive
                    )
                )
        };
        let canonical_xml_value = |operand: &Operand| {
            matches!(operand, Operand::Value(_) | Operand::Arg(_))
        };
        let readable_xml_index = |operand: &Operand| {
            matches!(
                operand,
                Operand::Value(_) | Operand::Arg(_) | Operand::Const(Const::Int(_, _))
            ) && matches!(
                xml_access(operand, i64_ty),
                XmlProducerState::Present(
                    XmlAccessProvenance::Owned
                        | XmlAccessProvenance::Shared
                        | XmlAccessProvenance::Exclusive
                )
            )
        };
        let xml_call_arguments_valid =
            |args: &[Operand], params: &[Ty], modes: &[align_ast::ParamMode], call: ValueId| {
                args.len() == params.len()
                    && modes.len() == params.len()
                    && args
                        .iter()
                        .zip(params)
                        .zip(modes)
                        .all(|((operand, expected), mode)| {
                            let Some(leaves) = xml_owned_leaf_paths(program, *expected) else {
                                return false;
                            };
                            if *mode == align_ast::ParamMode::Out && packed_backing::parameter_type(*expected) {
                                if !matches!(expected, Ty::Slice(_)) || !xml_operand_base_ty(function, operand)
                                    .is_some_and(|ty| xml_source_ty_matches(program, ty, *expected)) { return false; }
                                let mut analyzer = XmlAccessAnalyzer::new(&access_graph);
                                analyzer.packed_backing = true;
                                let source = analyzer.buffer_source(operand, Vec::new());
                                return OperandRequirement { read: true, write: true, exclusive: true, ..Default::default() }
                                    .is_satisfied_by(analyzer.build(source, None));
                            }
                            if *mode == align_ast::ParamMode::Out && !leaves.is_empty() {
                                if !matches!(expected, Ty::Slice(_))
                                    || !xml_operand_base_ty(function, operand).is_some_and(
                                        |actual| xml_source_ty_matches(program, actual, *expected),
                                    )
                                    || !matches!(operand, Operand::Value(_) | Operand::Arg(_))
                                { return false; }
                                let mut analysis = XmlAccessAnalyzer::new(&access_graph);
                                let source = analysis.buffer_source(operand, Vec::new());
                                return OperandRequirement {
                                    write: true, exclusive: true, ..OperandRequirement::default()
                                }.is_satisfied_by(analysis.build(source, Some(&access_graph.access_cache)));
                            }
                            let canonical_borrow = matches!(
                                operand,
                                Operand::BorrowedPlace(_)
                                    | Operand::BorrowedElementPlace(_)
                                    | Operand::BorrowedFixedElementPlace(_)
                            );
                            let canonical_borrow_path = canonical_borrow
                                && xml_borrowed_descriptor_path_valid(&access_graph, operand);
                            let canonical_shape = !matches!(mode, align_ast::ParamMode::Out)
                                || canonical_borrow;
                            let parameter_moves = align_sema::ty_is_move(
                                *expected,
                                &program.structs,
                                &program.tuples,
                                &program.enums,
                                &program.tagged_types,
                            );
                            let by_value_shape = !matches!(mode, align_ast::ParamMode::ByValue)
                                || !parameter_moves
                                || matches!(operand, Operand::Value(_) | Operand::Arg(_));
                            if canonical_borrow {
                                if !canonical_borrow_path {
                                    return false;
                                }
                                if let Operand::BorrowedPlace(place) = operand {
                                    return canonical_shape && by_value_shape
                                        && xml_place_call_access_valid(&access_graph, place,
                                            *expected, *mode, call, &leaves);
                                }
                                let payload = xml_copy_array_borrow_at_call(&access_graph, operand, call)
                                    .unwrap_or_else(|| xml_borrowed_access(&access_graph, operand));
                                let storage =
                                    xml_borrowed_storage_access(&access_graph, operand);
                                if leaves.is_empty() {
                                    return canonical_shape
                                        && by_value_shape
                                        && xml_borrowed_mode_satisfied(
                                            program,
                                            *expected,
                                            *expected,
                                            *mode,
                                            payload,
                                            storage,
                                        );
                                }
                                return canonical_shape
                                    && by_value_shape
                                    && leaves.iter().all(|(selected, _)| {
                                        xml_borrowed_mode_satisfied(
                                            program,
                                            *expected,
                                            *selected,
                                            *mode,
                                            payload,
                                            storage,
                                        )
                                    });
                            }
                            if leaves.is_empty() {
                                if !parameter_moves {
                                    // Copy-only carriers have no producer capability for this
                                    // validator to authenticate. Callable preflight owns their
                                    // exact Out/Borrow/BorrowMut destination and mode shape.
                                    return true;
                                }
                                let state = xml_operand_access(
                                    &access_graph,
                                    operand,
                                    *expected,
                                );
                                return canonical_shape
                                    && by_value_shape
                                    && xml_mode_requirement(
                                        program,
                                        *expected,
                                        *mode,
                                    )
                                    .is_satisfied_by(state);
                            }
                            canonical_shape
                                && by_value_shape
                                && leaves.iter().all(|(selected, path)| {
                                    let state =
                                        cached_path_access(operand, *selected, path.clone());
                                    // A Copy carrier such as `slice<Row>` exposes Move leaves
                                    // (`String`) without transferring those elements. For an
                                    // owning carrier, retain each selected leaf's own authority:
                                    // a nested `str` remains a read-only view even when its
                                    // sibling is an owning `string`. This keeps the requirement
                                    // per leaf while suppressing element transfer only for the
                                    // non-owning carrier.
                                    let requirement_ty =
                                        if parameter_moves { *selected } else { *expected };
                                    xml_mode_requirement(program, requirement_ty, *mode)
                                        .is_satisfied_by(state)
                                })
                        })
            };
        for block in &function.blocks {
            for statement in &block.stmts {
                match statement {
                    Stmt::ColumnBatchFinish { payload, struct_id }
                    | Stmt::ColumnBatchDrop { payload, struct_id }
                        if operand_ty(function, payload) != Some(Ty::Raw)
                            || batch_fields(*struct_id).is_none() =>
                    {
                        return Err(fail(function, "column-batch statement contract mismatch"));
                    }
                    _ => {}
                }
                let crate::Stmt::Let(value, rvalue) = statement else {
                    continue;
                };
                let result = function
                    .value_tys
                    .get(*value as usize)
                    .copied()
                    .ok_or_else(|| fail(function, "result value id is absent"))?;
                let produces_checked_view = has_checked_view(result);
                let retypes_checked_view = if let Rvalue::Use(source) = rvalue {
                    xml_operand_base_ty(function, source).is_some_and(&mut has_checked_view)
                } else { false };
                if (produces_checked_view || retypes_checked_view)
                    && !OperandRequirement::READ.is_satisfied_by(xml_access(&Operand::Value(*value), result))
                {
                    return Err(fail(function, "view producer or retype contract mismatch"));
                }
                if let Rvalue::Bitset { op, operands } = rvalue {
                    if !OperandRequirement::READ.is_satisfied_by(xml_access(&Operand::Value(*value), result)) {
                        return Err(fail(function, "invalid packed bit operation producer"));
                    }
                    if *op == crate::BitsetOp::Write {
                        let Some(view) = operands.first() else { return Err(fail(function, "missing packed bit destination")); };
                        let mut analyzer = XmlAccessAnalyzer::new(&access_graph);
                        analyzer.packed_backing = true;
                        let source = analyzer.buffer_source(view, Vec::new());
                        let required = OperandRequirement { read: true, write: true, exclusive: true, ..OperandRequirement::default() };
                        if !required.is_satisfied_by(analyzer.build(source, None)) {
                            return Err(fail(function, "packed bit write lacks writable backing"));
                        }
                    }
                }
                // Builder construction certifies its allocation, not arbitrary bytes later
                // pushed into it. Authenticate every transferred owner at the writer boundary,
                // including numeric buffers below allocating record/container leaves.
                if let Rvalue::ArrayBuilderPush { builder, value, .. }
                    | Rvalue::ArrayBuilderPushStr { builder, value } = rvalue
                {
                    let element = xml_operand_base_ty(function, builder)
                        .filter(|ty| xml_array_builder_output(*ty).is_some())
                        .and_then(|ty| xml_selected_ty(program, ty, &[XmlAccessPathSegment::Element]));
                    let declared = match rvalue {
                        Rvalue::ArrayBuilderPush { scalar, .. } => *scalar,
                        _ => Ty::String,
                    };
                    let valid = result == Ty::Unit
                        && element.is_some_and(|element| xml_value_flow_matches(program, element, declared))
                        && xml_operand_base_ty(function, value)
                            .is_some_and(|actual| xml_value_flow_matches(program, actual, declared))
                        && xml_access_paths(program, declared, true).is_some_and(|owners| {
                            owners.into_iter().all(|(owner, path)| {
                                xml_mode_requirement(program, owner, align_ast::ParamMode::ByValue)
                                    .is_satisfied_by(cached_path_access(value, owner, path))
                            })
                        });
                    if !valid { return Err(fail(function, "array builder owner transfer provenance mismatch")); }
                }
                let vector_producer = match rvalue {
                    Rvalue::MakeVec { .. } => true,
                    Rvalue::Select { cond, .. } => matches!(result, Ty::Vec(..))
                        || matches!(xml_operand_base_ty(function, cond), Some(Ty::Mask(..))),
                    _ => false,
                };
                if vector_producer && !OperandRequirement::READ.is_satisfied_by(xml_access(&Operand::Value(*value), result)) {
                    return Err(fail(function, "vector construction or selection has an invalid type or operand producer"));
                }
                if native_owner_mir_contract(program, function, rvalue).is_some()
                    && !OperandRequirement::READ.is_satisfied_by(xml_access(&Operand::Value(*value), result))
                {
                    return Err(fail(function, &format!("native owner producer contract mismatch: {rvalue:?}")));
                }
                if matches!(rvalue, Rvalue::ResourceViewFromRaw { .. } | Rvalue::IndexedFieldView(_)
                    | Rvalue::SliceLen(Operand::BorrowedElementPlace(_))
                    | Rvalue::SliceIndex(Operand::BorrowedElementPlace(_), _)
                    | Rvalue::SliceIndexNoalias { slice: Operand::BorrowedElementPlace(_), .. })
                    && !OperandRequirement::READ.is_satisfied_by(xml_access(&Operand::Value(*value), result))
                {
                    return Err(fail(function, "indexed array-field read producer mismatch"));
                }
                let protected_call_boundary = |args: &[Operand]| {
                    xml_owned_leaf_paths(program, result)
                        .is_none_or(|leaves| !leaves.is_empty())
                        || args.iter().any(|operand| {
                            xml_operand_base_ty(function, operand)
                                .and_then(|ty| xml_owned_leaf_paths(program, ty))
                                .is_none_or(|leaves| !leaves.is_empty())
                        })
                };
                let call_arguments_valid = match rvalue {
                    Rvalue::SpawnTask { lifted, captures, capture_tys, .. } => {
                        // Direct task inputs are ordinary owning parameters. A matching type
                        // alone cannot turn a shared borrowed origin into a transferable owner.
                        xml_direct_call_facts(program, lifted, local_contracts).is_some_and(|facts| {
                            facts.params == *capture_tys
                                && facts.modes.iter().all(|mode| *mode == align_ast::ParamMode::ByValue)
                                && operands_match_modes(captures, &facts.modes, &facts.params, program)
                                && xml_call_arguments_valid(captures, &facts.params, &facts.modes, *value)
                        })
                    }
                    Rvalue::Call(DirectCall::Program(target), args) => {
                        xml_direct_call_facts(program, target, local_contracts).map_or_else(
                            || {
                                let has_align_declaration = program
                                    .fns
                                    .iter()
                                    .any(|function| &function.name == target)
                                    || program
                                        .imported_fns
                                        .iter()
                                        .any(|function| &function.name == target);
                                let matching = program
                                    .externs
                                    .iter()
                                    .filter(|declaration| &declaration.name == target)
                                    .collect::<Vec<_>>();
                                if !protected_call_boundary(args) {
                                    true
                                } else if !has_align_declaration
                                    && let [declaration] = matching.as_slice()
                                {
                                    direct_operands_match_modes(
                                        target,
                                        args,
                                        &declaration.param_modes,
                                        &declaration.params,
                                        program,
                                    ) && xml_call_arguments_valid(
                                        args,
                                        &declaration.params,
                                        &declaration.param_modes,
                                        *value,
                                    )
                                } else {
                                    false
                                }
                            },
                            |facts| {
                                let deferred_borrowed = args.iter().any(|operand| {
                                    xml_borrowed_descriptor_path_valid(&access_graph, operand)
                                });
                                let mode_valid = deferred_borrowed || direct_operands_match_modes(
                                    target,
                                    args,
                                    &facts.modes,
                                    &facts.params,
                                    program,
                                );
                                let producer_valid =
                                    xml_call_arguments_valid(args, &facts.params, &facts.modes, *value);
                                mode_valid && producer_valid
                            },
                        )
                    }
                    Rvalue::CallWithCleanup(call) => {
                        xml_direct_call_facts(program, &call.target, local_contracts).map_or_else(
                            || !protected_call_boundary(&call.args),
                            |facts| {
                                (call.args.iter().any(|operand| {
                                    xml_borrowed_descriptor_path_valid(&access_graph, operand)
                                }) || direct_operands_match_modes(
                                    &call.target,
                                    &call.args,
                                    &facts.modes,
                                    &facts.params,
                                    program,
                                )) && xml_call_arguments_valid(
                                    &call.args,
                                    &facts.params,
                                    &facts.modes,
                                    *value,
                                )
                            },
                        )
                    }
                    Rvalue::CallIndirect {
                        callee,
                        args,
                        param_tys,
                        ret_ty,
                        signature,
                        ..
                    } => {
                        indirect_call_valid(callee, param_tys, *ret_ty, signature)
                            && operands_match_modes(
                                args,
                                &signature.param_modes,
                                param_tys,
                                program,
                            )
                            && xml_call_arguments_valid(
                                args,
                                param_tys,
                                &signature.param_modes,
                                *value,
                            )
                    }
                    Rvalue::CallIndirectWithCleanup(call) => {
                        indirect_call_valid(
                            &call.callee,
                            &call.param_tys,
                            call.ret_ty,
                            &call.signature,
                        ) && operands_match_modes(
                            &call.args,
                            &call.signature.param_modes,
                            &call.param_tys,
                            program,
                        ) && xml_call_arguments_valid(
                            &call.args,
                            &call.param_tys,
                            &call.signature.param_modes,
                            *value,
                        )
                    }
                    _ => true,
                };
                if !call_arguments_valid {
                    let detail = match rvalue {
                        Rvalue::SpawnTask { lifted, .. } => {
                            format!("owned-leaf argument provenance mismatch at task '{lifted}'")
                        }
                        Rvalue::Call(DirectCall::Program(target), _) => {
                            format!("owned-leaf argument provenance mismatch at call to '{target}'")
                        }
                        Rvalue::CallWithCleanup(call) => format!(
                            "owned-leaf argument provenance mismatch at call to '{}'",
                            call.target
                        ),
                        _ => "owned-leaf argument provenance mismatch at an indirect call".to_string(),
                    };
                    return Err(fail(function, &detail));
                }
                if matches!(
                    rvalue,
                    Rvalue::XmlParse { .. }
                        | Rvalue::XmlNext { .. }
                        | Rvalue::XmlName { .. }
                        | Rvalue::XmlAttributeCount(_)
                        | Rvalue::XmlAttributeName { .. }
                        | Rvalue::XmlAttributeValue { .. }
                        | Rvalue::XmlText { .. }
                ) && primary_definitions.get(*value as usize) != Some(&1)
                {
                    return Err(fail(function, "XML primary result definition is not unique"));
                }
                let valid = match rvalue {
                    Rvalue::UnicodeNfc { out, .. } | Rvalue::TimeFormat { out, .. } | Rvalue::TimeParse { out, .. } => {
                        let output_ty = if matches!(rvalue, Rvalue::UnicodeNfc { .. } | Rvalue::TimeFormat { .. }) { Ty::String } else { i64_ty };
                        // Scalar parser outputs also require the complete native producer proof:
                        // they do not otherwise reach the protected string/callable leaf walk.
                        result == i32_ty && matches!(
                            xml_slot_path_access(&access_graph, *out, output_ty, Vec::new()),
                            XmlProducerState::Present(XmlAccessProvenance::Owned)
                        )
                    }
                    Rvalue::RawTryAlloc { size, error_enum } => {
                        operand_ty(function, size) == Some(i64_ty)
                            && result == Ty::Result(Scalar::Raw, Scalar::Enum(*error_enum))
                            && builtin_error_enum_is_exact(program, *error_enum)
                            && primary_definitions.get(*value as usize) == Some(&1)
                    }
                    Rvalue::RawIsNull(pointer) => {
                        operand_ty(function, pointer) == Some(Ty::Raw) && result == Ty::Bool
                    }
                    Rvalue::ResourceFromRaw {
                        raw,
                        resource,
                        parent,
                        abort_on_null,
                    } => {
                        program.resources.get(*resource as usize).is_some()
                            && operand_ty(function, raw) == Some(Ty::Raw)
                            && result == Ty::Resource(*resource)
                            && *abort_on_null
                            && parent.as_ref().is_none_or(|parent| {
                                matches!(operand_ty(function, parent), Some(Ty::ResourceRef(id))
                                    if program.resources.get(id as usize).is_some())
                            })
                    }
                    Rvalue::ResourceBorrow { owner, resource } => {
                        program.resources.get(*resource as usize).is_some()
                            && operand_ty(function, owner) == Some(Ty::Resource(*resource))
                            && result == Ty::ResourceRef(*resource)
                    }
                    Rvalue::ResourceRaw {
                        reference,
                        resource,
                    } => {
                        program.resources.get(*resource as usize).is_some()
                            && operand_ty(function, reference) == Some(Ty::ResourceRef(*resource))
                            && result == Ty::Raw
                    }
                    Rvalue::ResourceIntoRaw { owner, resource } => {
                        program.resources.get(*resource as usize).is_some()
                            && operand_ty(function, owner) == Some(Ty::Resource(*resource))
                            && result == Ty::Raw
                    }
                    Rvalue::CodecOpen { .. } => OperandRequirement::READ
                        .is_satisfied_by(xml_access(&Operand::Value(*value), result)),
                    Rvalue::ResultUnwrapOk(input) | Rvalue::ResultUnwrapErr(input)
                        if operand_ty(function, input).is_some_and(|ty| [true, false].into_iter()
                            .any(|ok| matches!(xml_result_payload(program, ty, ok), Some(Ty::CodecBatch | Ty::ShmRegion)))) =>
                    {
                        let selected = if matches!(rvalue, Rvalue::ResultUnwrapOk(_)) {
                            XmlAccessPathSegment::ResultOk
                        } else {
                            XmlAccessPathSegment::ResultErr
                        };
                        // Scalar codec views are outside the protected-owner walk. Check even
                        // discarded projections, including call/argument results with no tag fact.
                        XmlAccessAnalyzer::new(&access_graph)
                            .extraction_guard_matches(*value, input, &selected)
                            && OperandRequirement::READ
                                .is_satisfied_by(xml_access(&Operand::Value(*value), result))
                    }
                    Rvalue::XmlParse {
                        input,
                        error_enum,
                        cleanup,
                    } => {
                        let input_state = xml_access(input, Ty::String);
                        canonical_xml_value(input)
                            && operand_ty(function, input) == Some(Ty::String)
                            && input_state == XmlProducerState::Present(XmlAccessProvenance::Owned)
                            && result
                                == Ty::Result(Scalar::XmlReader, Scalar::Enum(*error_enum))
                            && builtin_error_enum_is_exact(program, *error_enum)
                            && *cleanup != *value
                            && function.value_tys.get(*cleanup as usize) == Some(&Ty::Bool)
                            && primary_definitions.get(*cleanup as usize) == Some(&0)
                            && auxiliary_definitions.get(*cleanup as usize) == Some(&1)
                    }
                    Rvalue::XmlNext { reader, event_enum } => {
                        canonical_xml_value(reader)
                            && operand_ty(function, reader) == Some(Ty::XmlReader)
                            && matches!(
                                xml_access(reader, Ty::XmlReader),
                                XmlProducerState::Present(
                                    XmlAccessProvenance::Owned
                                        | XmlAccessProvenance::Exclusive
                                )
                            )
                            && result == Ty::Option(Scalar::Enum(*event_enum))
                            && xml_event_definition_valid(program, *event_enum)
                    }
                    Rvalue::XmlAttributeCount(reader) => {
                        canonical_xml_value(reader)
                            && operand_ty(function, reader) == Some(Ty::XmlReader)
                            && matches!(
                                xml_access(reader, Ty::XmlReader),
                                XmlProducerState::Present(
                                    XmlAccessProvenance::Owned
                                        | XmlAccessProvenance::Shared
                                        | XmlAccessProvenance::Exclusive
                                )
                            )
                            && result == i64_ty
                    }
                    Rvalue::XmlName { reader } => {
                        canonical_xml_value(reader)
                            && operand_ty(function, reader) == Some(Ty::XmlReader)
                            && matches!(
                                xml_access(reader, Ty::XmlReader),
                                XmlProducerState::Present(
                                    XmlAccessProvenance::Owned
                                        | XmlAccessProvenance::Shared
                                        | XmlAccessProvenance::Exclusive
                                )
                            )
                            && result == Ty::Str
                    }
                    Rvalue::XmlAttributeName { reader, index } => {
                        canonical_xml_value(reader)
                            && operand_ty(function, reader) == Some(Ty::XmlReader)
                            && matches!(
                                xml_access(reader, Ty::XmlReader),
                                XmlProducerState::Present(
                                    XmlAccessProvenance::Owned
                                        | XmlAccessProvenance::Shared
                                        | XmlAccessProvenance::Exclusive
                                )
                            )
                            && operand_ty(function, index) == Some(i64_ty)
                            && readable_xml_index(index)
                            && result == Ty::Str
                    }
                    Rvalue::XmlAttributeValue { reader, index } => {
                        canonical_xml_value(reader)
                            && operand_ty(function, reader) == Some(Ty::XmlReader)
                            && matches!(
                                xml_access(reader, Ty::XmlReader),
                                XmlProducerState::Present(
                                    XmlAccessProvenance::Owned
                                        | XmlAccessProvenance::Shared
                                        | XmlAccessProvenance::Exclusive
                                )
                            )
                            && operand_ty(function, index) == Some(i64_ty)
                            && readable_xml_index(index)
                            && result == Ty::String
                    }
                    Rvalue::XmlText { reader } => {
                        canonical_xml_value(reader)
                            && operand_ty(function, reader) == Some(Ty::XmlReader)
                            && matches!(
                                xml_access(reader, Ty::XmlReader),
                                XmlProducerState::Present(
                                    XmlAccessProvenance::Owned
                                        | XmlAccessProvenance::Shared
                                        | XmlAccessProvenance::Exclusive
                                )
                            )
                            && result == Ty::String
                    }
                    Rvalue::GroupAgg { .. }
                    | Rvalue::GroupAggStrCols { .. }
                    | Rvalue::GroupAggStr { .. }
                    | Rvalue::GroupAggMultiStr { .. }
                    | Rvalue::GroupAggMultiCols { .. }
                    | Rvalue::DictEncode { .. }
                    | Rvalue::GatherColumnI64 { .. }
                    | Rvalue::DictLookup { .. } => matches!(
                        xml_access(&Operand::Value(*value), result),
                        XmlProducerState::Present(
                            XmlAccessProvenance::Owned
                                | XmlAccessProvenance::Shared
                                | XmlAccessProvenance::Exclusive
                        )
                    ),
                    Rvalue::ResourceViewFromRaw {
                        owner,
                        ptr,
                        len,
                        resource,
                        view,
                        allow_null_if_empty,
                        check_nonnegative_len,
                        check_alignment,
                        check_utf8,
                    } => {
                        let expected = match view {
                            hir::ResourceViewKind::StrUtf8 => Some((Ty::Option(Scalar::Str), 1, true)),
                            hir::ResourceViewKind::Slice(Scalar::Int(integer)) | hir::ResourceViewKind::SliceMut(Scalar::Int(integer)) => {
                                align_sema::scalar_to_prim(Scalar::Int(*integer)).map(|primitive| {
                                    (
                                        Ty::Option(Scalar::Slice(primitive)),
                                        u32::from(integer.bits) / 8,
                                        false,
                                    )
                                })
                            }
                            hir::ResourceViewKind::Slice(Scalar::Float(float)) | hir::ResourceViewKind::SliceMut(Scalar::Float(float)) => {
                                align_sema::scalar_to_prim(Scalar::Float(*float)).map(|primitive| {
                                    (
                                        Ty::Option(Scalar::Slice(primitive)),
                                        u32::from(float.bits) / 8,
                                        false,
                                    )
                                })
                            }
                            hir::ResourceViewKind::Slice(_) | hir::ResourceViewKind::SliceMut(_) => None,
                        };
                        expected.is_some_and(|(expected, alignment, utf8)| {
                            program.resources.get(*resource as usize).is_some()
                                && operand_ty(function, owner)
                                    == Some(view.owner_ty(*resource))
                                && operand_ty(function, ptr) == Some(Ty::Raw)
                                && operand_ty(function, len)
                                    == Some(Ty::Int(IntTy {
                                        bits: 64,
                                        signed: true,
                                    }))
                                && result == expected
                                && *allow_null_if_empty
                                && *check_nonnegative_len
                                && *check_alignment == alignment
                                && *check_utf8 == utf8
                        })
                    }
                    Rvalue::ColumnBatchCreate {
                        max_rows,
                        struct_id,
                    } => {
                        batch_fields(*struct_id).is_some()
                            && operand_ty(function, max_rows) == Some(i64_ty)
                            && result == Ty::Raw
                    }
                    Rvalue::ColumnBatchAppend {
                        payload,
                        inputs,
                        struct_id,
                    } => batch_fields(*struct_id).is_some_and(|fields| {
                        operand_ty(function, payload) == Some(Ty::Raw)
                            && result == i32_ty
                            && inputs.len() == fields.len()
                            && inputs.iter().zip(fields).all(|(input, (base, _, view))| {
                                match input {
                                    crate::ColumnBatchInput::Scalar(value) => {
                                        !view
                                            && align_sema::ty_to_scalar(base).is_some_and(|base| {
                                                operand_ty(function, value)
                                                    == Some(Ty::Option(base))
                                            })
                                    }
                                    crate::ColumnBatchInput::View { ptr, len } => {
                                        view
                                            && operand_ty(function, ptr) == Some(Ty::Raw)
                                            && operand_ty(function, len) == Some(i64_ty)
                                    }
                                }
                            })
                    }),
                    Rvalue::ColumnBatchRow {
                        payload,
                        owner,
                        index,
                        struct_id,
                        resource,
                    } => {
                        batch_fields(*struct_id).is_some()
                            && db_resource_matches_row(program, *resource, *struct_id, "batch")
                            && operand_ty(function, payload) == Some(Ty::Raw)
                            && operand_ty(function, owner)
                                == Some(Ty::ResourceRef(*resource))
                            && operand_ty(function, index) == Some(i64_ty)
                            && result == Ty::Struct(*struct_id)
                    }
                    Rvalue::ColumnBatchSoa {
                        payload,
                        owner,
                        struct_id,
                        resource,
                    } => batch_fields(*struct_id).is_some()
                        && program.structs.get(*struct_id as usize).is_some_and(|definition| {
                            !definition.fields.is_empty()
                                && definition.fields.iter().all(|field| {
                                    matches!(
                                        field.ty,
                                        Ty::Bool
                                            | Ty::Char
                                            | Ty::Int(_)
                                            | Ty::Float(_)
                                            | Ty::Str
                                    )
                                })
                        })
                            && db_resource_matches_row(program, *resource, *struct_id, "batch")
                            && operand_ty(function, payload) == Some(Ty::Raw)
                            && operand_ty(function, owner)
                                == Some(Ty::ResourceRef(*resource))
                            && result == Ty::Soa(*struct_id)
                    ,
                    Rvalue::TemplateHtmlNew { resource } => {
                        function.name.as_str() == "pkg.template$html"
                            && template_html_resource_matches(program, *resource)
                            && result == Ty::Resource(*resource)
                    }
                    Rvalue::TemplateHtmlWrite {
                        resource,
                        output,
                        value,
                    } => {
                        function.name.as_str() == "pkg.template$write"
                            && template_html_resource_matches(program, *resource)
                            && operand_ty(function, output) == Some(Ty::Resource(*resource))
                            && operand_ty(function, value) == Some(Ty::Str)
                            && result == Ty::Unit
                    }
                    Rvalue::TemplateHtmlRaw {
                        resource,
                        output,
                        value,
                    } => {
                        function.name.as_str() == "pkg.template$raw"
                            && template_html_resource_matches(program, *resource)
                            && operand_ty(function, output) == Some(Ty::Resource(*resource))
                            && operand_ty(function, value) == Some(Ty::Str)
                            && result == Ty::Unit
                    }
                    Rvalue::StrSplit { .. } => {
                        result == Ty::DynArray(Scalar::Str)
                            && xml_access(&Operand::Value(*value), result) == XmlProducerState::Present(XmlAccessProvenance::Owned)
                    }
                    // Check even discarded results: owned-value provenance is demand-driven.
                    Rvalue::EncodingEncode { kind: hir::EncodingKind::Html, data } => {
                        result == Ty::String
                            && operand_ty(function, data) == Some(Ty::Str)
                            && xml_call_arguments_valid(
                                std::slice::from_ref(data),
                                &[Ty::Str],
                                &[align_ast::ParamMode::ByValue],
                                *value,
                            )
                    }
                    Rvalue::TemplateHtmlToString { resource, output } => {
                        function.name.as_str() == "pkg.template$to_string"
                            && template_html_resource_matches(program, *resource)
                            && operand_ty(function, output) == Some(Ty::Resource(*resource))
                            && result == Ty::String
                    }
                    _ => continue,
                };
                if !valid {
                    let detail = if matches!(
                        rvalue,
                        Rvalue::XmlParse { .. }
                            | Rvalue::XmlNext { .. }
                            | Rvalue::XmlName { .. }
                            | Rvalue::XmlAttributeCount(_)
                            | Rvalue::XmlAttributeName { .. }
                            | Rvalue::XmlAttributeValue { .. }
                            | Rvalue::XmlText { .. }
                    ) {
                        "XML operation contract mismatch"
                    } else {
                        "resource operation contract mismatch"
                    };
                    return Err(fail(function, detail));
                }
            }
        }
    }
    Ok(())
}

/// Validate producer-owned resource records before LLVM symbols or types are created. Normal HIR
/// lowering constructs these fields canonically; cached or hand-built MIR must not be able to
/// redirect Drop to an arbitrary symbol, alias two incompatible resources onto one thunk, or call
/// a hook through a disagreeing ABI.
pub fn validate_resource_program(program: &Program) -> Result<(), ProducerError> {
    let fail = |detail: String| {
        ProducerError::Lowering(format!("resource metadata is malformed: {detail}"))
    };
    let valid_text = |value: &str| !value.is_empty() && !value.as_bytes().contains(&0);
    let mut names = align_hash::HashSet::default();
    let mut source_names = align_hash::HashSet::default();
    let mut thunks = align_hash::HashMap::default();

    for resource in &program.resources {
        for (field, value) in [
            ("name", resource.name.as_str()),
            ("source name", resource.source_name.as_str()),
            ("declaring module", resource.declaring_module.as_str()),
            ("Drop hook", resource.drop_hook.as_str()),
            ("Drop thunk", resource.drop_thunk.as_str()),
        ] {
            if !valid_text(value) {
                return Err(fail(format!("resource {field} is empty or contains NUL")));
            }
        }
        if !names.insert(resource.name.as_str()) {
            return Err(fail(format!(
                "duplicate concrete resource name '{}'",
                resource.name
            )));
        }
        if !source_names.insert(resource.source_name.as_str()) {
            return Err(fail(format!(
                "duplicate resource source identity '{}'",
                resource.source_name
            )));
        }
        if resource.representation_version != 1 {
            return Err(fail(format!(
                "resource '{}' uses representation version {}",
                resource.source_name, resource.representation_version
            )));
        }
        if resource.drop_abi_fingerprint != *b"align-res-drop-1" {
            return Err(fail(format!(
                "resource '{}' has an unsupported Drop ABI fingerprint",
                resource.source_name
            )));
        }
        if !resource.drop_thunk.starts_with("__align_resource_drop$") {
            return Err(fail(format!(
                "resource '{}' has a noncanonical Drop thunk",
                resource.source_name
            )));
        }
        if resource.generic_arity == 0
            && resource.drop_thunk
                != format!("__align_resource_drop${}", resource.source_name)
        {
            return Err(fail(format!(
                "resource '{}' Drop thunk disagrees with its nominal identity",
                resource.source_name
            )));
        }
        let thunk_contract = (
            resource.drop_hook.as_str(),
            resource.representation_version,
            resource.drop_abi_fingerprint,
        );
        if let Some(previous) = thunks.insert(resource.drop_thunk.as_str(), thunk_contract)
            && previous != thunk_contract
        {
            return Err(fail(format!(
                "Drop thunk '{}' is shared by incompatible resource records",
                resource.drop_thunk
            )));
        }

        if let Some(function) = program
            .fns
            .iter()
            .find(|function| function.name.as_str() == resource.drop_hook)
        {
            let params = function
                .params
                .iter()
                .filter_map(|slot| function.slots.get(*slot as usize))
                .copied()
                .collect::<Vec<_>>();
            if params != [Ty::Raw]
                || function.params.len() != 1
                || function.param_modes != [align_ast::ParamMode::ByValue]
                || function.ret != Ty::Unit
            {
                return Err(fail(format!(
                    "resource '{}' Drop hook has a disagreeing stored-function ABI",
                    resource.source_name
                )));
            }
        }
        if let Some(function) = program
            .imported_fns
            .iter()
            .find(|function| function.name.as_str() == resource.drop_hook)
            && (function.params != [Ty::Raw]
                || function.param_modes != [align_ast::ParamMode::ByValue]
                || function.ret != Ty::Unit)
        {
            return Err(fail(format!(
                "resource '{}' Drop hook has a disagreeing imported-function ABI",
                resource.source_name
            )));
        }
    }
    Ok(())
}

/// Validate the nested tagged table before any LLVM type lookup. This is the fail-closed seam for
/// malformed cached/interface-derived MIR: an absent id, abstract parameter, or inline cycle is a
/// `ProducerError`, never an out-of-bounds panic or the scalar `i32` fallback.
pub fn validate_tagged_program(program: &Program) -> Result<(), ProducerError> {
    validate_tagged_program_inner(program, None)
}

/// Partition-scoped counterpart of [`validate_tagged_program`].
///
/// Beyond relaxing the compact-table requirement, this variant tolerates one thing: an
/// `FnAddr`/`Closure` target that a body the partition does **not** emit names and the truncated
/// `program.fns` does not contain. Resolving such a name is fail-closed, so a correct peer body
/// otherwise looks malformed — the same scope mismatch [`validate_partition_resource_rvalues`]
/// exists to avoid. Every other check, including all of them for an emitted body, is unchanged.
pub fn validate_partition_tagged_program(
    program: &Program,
    defined: &BTreeSet<ProgramCall>,
) -> Result<(), ProducerError> {
    validate_partition_scope(program, defined)?;
    validate_tagged_program_inner(program, Some(defined))
}

fn validate_tagged_program_inner(
    program: &Program,
    defined: Option<&BTreeSet<ProgramCall>>,
) -> Result<(), ProducerError> {
    let require_compact_tables = defined.is_none();
    struct SignatureFacts<'a> {
        owner: &'a str,
        modes: &'a [align_ast::ParamMode],
        param_types: &'a [Ty],
        ret: Ty,
        borrow: &'a hir::ReturnBorrowSummary,
        region: &'a hir::ReturnRegionSummary,
        cleanup: hir::ReturnCleanupAbi,
        allow_out: bool,
        allow_return_roots: bool,
    }

    fn check_signature_facts(
        facts: SignatureFacts<'_>,
        program: &Program,
        type_graph: &mut TypeGraph<'_>,
    ) -> Result<(), ProducerError> {
        let SignatureFacts {
            owner,
            modes,
            param_types,
            ret,
            borrow,
            region,
            cleanup,
            allow_out,
            allow_return_roots,
        } = facts;
        if modes.len() != param_types.len() {
            return Err(ProducerError::Lowering(format!(
                "{owner} has {} parameter modes for {} parameters",
                modes.len(),
                param_types.len()
            )));
        }
        type_graph.check_ty(ret)?;
        let expected_cleanup = if align_sema::needs_drop_flag(
            ret,
            &program.structs,
            &program.tuples,
            &program.enums,
            &program.tagged_types,
        ) {
            hir::ReturnCleanupAbi::DynamicBit
        } else {
            hir::ReturnCleanupAbi::None
        };
        if cleanup != expected_cleanup {
            return Err(ProducerError::Lowering(format!(
                "{owner} return cleanup ABI disagrees with its return type"
            )));
        }
        for &ty in param_types {
            type_graph.check_ty(ty)?;
        }
        for (&mode, &ty) in modes.iter().zip(param_types) {
            match mode {
                align_ast::ParamMode::ByValue => {}
                align_ast::ParamMode::Out if allow_out => {}
                align_ast::ParamMode::Out => {
                    return Err(ProducerError::Lowering(format!(
                        "{owner} uses `out` in a function-value ABI"
                    )));
                }
                align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut
                    if ty == Ty::ArenaHandle =>
                {
                    return Err(ProducerError::Lowering(format!(
                        "{owner} borrows a region capability instead of passing it by value"
                    )));
                }
                align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut => {}
            }
        }
        let validate_summary =
            |kind: &str, params: &[u32], captures: &[u32]| -> Result<(), ProducerError> {
                if params.is_empty() && captures.is_empty() {
                    return Err(ProducerError::Lowering(format!(
                        "{owner} has a non-canonical empty {kind} root set"
                    )));
                }
                if params.windows(2).any(|pair| pair[0] >= pair[1])
                    || captures.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return Err(ProducerError::Lowering(format!(
                        "{owner} has unsorted or duplicate {kind} roots"
                    )));
                }
                if params
                    .iter()
                    .any(|root| *root as usize >= param_types.len())
                {
                    return Err(ProducerError::Lowering(format!(
                        "{owner} has an out-of-range {kind} parameter root"
                    )));
                }
                Ok(())
            };
        if let hir::ReturnBorrowSummary::Roots { params, captures } = borrow {
            validate_summary("return-borrow", params, captures)?;
        }
        if let hir::ReturnRegionSummary::Roots { params, captures } = region {
            validate_summary("return-region", params, captures)?;
        }
        let summaries_agree = match (borrow, region) {
            (hir::ReturnBorrowSummary::None, hir::ReturnRegionSummary::None) => true,
            (
                hir::ReturnBorrowSummary::Roots {
                    params: borrow_params,
                    captures: borrow_captures,
                },
                hir::ReturnRegionSummary::Roots {
                    params: region_params,
                    captures: region_captures,
                },
            ) => borrow_params == region_params && borrow_captures == region_captures,
            _ => false,
        };
        if !summaries_agree {
            return Err(ProducerError::Lowering(format!(
                "{owner} has disagreeing return-borrow and return-region roots in L2b-a1"
            )));
        }
        if !allow_return_roots
            && (!matches!(borrow, hir::ReturnBorrowSummary::None)
                || !matches!(region, hir::ReturnRegionSummary::None))
        {
            return Err(ProducerError::Lowering(format!(
                "{owner} cannot carry return provenance across an unanalyzed extern boundary"
            )));
        }
        if let hir::ReturnBorrowSummary::Roots { params, .. } = borrow {
            if !align_sema::ty_may_borrow(
                ret,
                &program.structs,
                &program.tuples,
                &program.enums,
                &program.tagged_types,
            ) {
                return Err(ProducerError::Lowering(format!(
                    "{owner} has return provenance on type {ret:?}, which cannot borrow"
                )));
            }
            for &root in params {
                let ty = param_types[root as usize];
                let borrowed_owner = matches!(
                    modes[root as usize],
                    align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut
                );
                if !borrowed_owner
                    && !align_sema::ty_may_borrow(
                        ty,
                        &program.structs,
                        &program.tuples,
                        &program.enums,
                        &program.tagged_types,
                    )
                {
                    return Err(ProducerError::Lowering(format!(
                        "{owner} return provenance root {root} has type {ty:?}, which cannot supply a borrow"
                    )));
                }
            }
        }
        Ok(())
    }

    fn check_mode_types(
        owner: &str,
        modes: &[align_ast::ParamMode],
        types: &[Ty],
    ) -> Result<(), ProducerError> {
        for (index, (mode, ty)) in modes.iter().zip(types).enumerate() {
            if *mode == align_ast::ParamMode::Out && !matches!(ty, Ty::Slice(_)) {
                return Err(ProducerError::Lowering(format!(
                    "{owner} parameter {index} has mode Out but type {ty:?}, not a slice"
                )));
            }
        }
        Ok(())
    }

    fn main_result_is_exact(program: &Program, ret: Ty) -> bool {
        matches!(
            ret,
            Ty::Result(Scalar::Unit, Scalar::Enum(id))
                if builtin_error_enum_is_exact(program, id)
        )
    }

    fn validate_main_abi(
        function: &Function,
        param_types: &[Ty],
        program: &Program,
    ) -> Result<(), ProducerError> {
        if function.name.as_str() != "main" {
            return Ok(());
        }
        if function.exportable || function.available_externally {
            return Err(ProducerError::Lowering(
                "entry function `main` cannot have per-unit dependency linkage".to_string(),
            ));
        }
        let exact_i32 = Ty::Int(IntTy {
            bits: 32,
            signed: true,
        });
        let valid = match param_types {
            [] => {
                function.ret == Ty::Unit
                    || function.ret == exact_i32
                    || main_result_is_exact(program, function.ret)
            }
            [Ty::DynArray(Scalar::Str)] => {
                function.param_modes.as_slice() == [align_ast::ParamMode::ByValue]
                    && main_result_is_exact(program, function.ret)
            }
            _ => false,
        };
        if !valid {
            return Err(ProducerError::Lowering(format!(
                "entry function `main` has invalid C ABI: modes {:?}, parameters {param_types:?}, return {:?}",
                function.param_modes, function.ret
            )));
        }
        Ok(())
    }

    type NamedSignature<'a> = (
        Vec<Ty>,
        Ty,
        &'a [align_ast::ParamMode],
        &'a hir::ReturnBorrowSummary,
        &'a hir::ReturnRegionSummary,
        hir::ReturnCleanupAbi,
    );

    fn named_signature<'a>(
        program: &'a Program,
        name: &ProgramCall,
    ) -> Option<NamedSignature<'a>> {
        if let Some(function) = program.fns.iter().find(|function| &function.name == name) {
            return Some((
                function
                    .params
                    .iter()
                    .map(|slot| function.slots.get(*slot as usize).copied())
                    .collect::<Option<Vec<_>>>()?,
                function.ret,
                &function.param_modes,
                &function.return_borrow,
                &function.return_region,
                function.return_cleanup,
            ));
        }
        if let Some(function) = program
            .imported_fns
            .iter()
            .find(|function| &function.name == name)
        {
            return Some((
                function.params.clone(),
                function.ret,
                &function.param_modes,
                &function.return_borrow,
                &function.return_region,
                function.return_cleanup,
            ));
        }
        program
            .externs
            .iter()
            .find(|function| &function.name == name)
            .map(|function| {
                (
                    function.params.clone(),
                    function.ret,
                    function.param_modes.as_slice(),
                    &function.return_borrow,
                    &function.return_region,
                    function.return_cleanup,
                )
            })
    }

    /// Validate every MIR type reference and the complete inline layout graph before any semantic
    /// classifier or LLVM type constructor sees it. Pointer/header wrappers still validate their
    /// referenced ids, but they break the inline-cycle path; fixed arrays, tuples, tagged values,
    /// structs, and sums preserve it.
    enum TypeGraphWork {
        Ty(Ty),
        InlineScalar(Scalar),
        ExitStruct(u32),
        ExitEnum(u32),
        ExitTuple(u32),
        ExitTagged(u32),
    }

    struct TypeGraph<'a> {
        program: &'a Program,
        active_structs: HashSet<u32>,
        completed_structs: HashSet<u32>,
        active_enums: HashSet<u32>,
        completed_enums: HashSet<u32>,
        active_tuples: HashSet<u32>,
        completed_tuples: HashSet<u32>,
        active_tagged: HashSet<u32>,
        completed_tagged: HashSet<u32>,
    }

    impl<'a> TypeGraph<'a> {
        fn new(program: &'a Program) -> Self {
            Self {
                program,
                active_structs: HashSet::default(),
                completed_structs: HashSet::default(),
                active_enums: HashSet::default(),
                completed_enums: HashSet::default(),
                active_tuples: HashSet::default(),
                completed_tuples: HashSet::default(),
                active_tagged: HashSet::default(),
                completed_tagged: HashSet::default(),
            }
        }

        fn invalid(message: String) -> ProducerError {
            ProducerError::Lowering(message)
        }

        fn require_struct(&self, id: u32) -> Result<(), ProducerError> {
            self.program.structs.get(id as usize).map(|_| ()).ok_or_else(|| {
                Self::invalid(format!("tagged payload struct type id {id} is missing"))
            })
        }

        fn require_enum(&self, id: u32) -> Result<(), ProducerError> {
            self.program.enums.get(id as usize).map(|_| ()).ok_or_else(|| {
                Self::invalid(format!("tagged payload sum type id {id} is missing"))
            })
        }

        fn require_tuple(&self, id: u32) -> Result<(), ProducerError> {
            self.program.tuples.get(id as usize).map(|_| ()).ok_or_else(|| {
                Self::invalid(format!("tuple type id {id} is missing"))
            })
        }

        fn require_tagged(&self, id: u32) -> Result<(), ProducerError> {
            self.program
                .tagged_types
                .get(id as usize)
                .map(|_| ())
                .ok_or_else(|| Self::invalid(format!("nested tagged type id {id} is missing")))
        }

        fn require_resource(&self, id: u32) -> Result<(), ProducerError> {
            self.program
                .resources
                .get(id as usize)
                .map(|_| ())
                .ok_or_else(|| Self::invalid(format!("resource type id {id} is missing")))
        }

        fn enter_struct(
            &mut self,
            id: u32,
            work: &mut Vec<TypeGraphWork>,
        ) -> Result<(), ProducerError> {
            self.require_struct(id)?;
            if self.completed_structs.contains(&id) {
                return Ok(());
            }
            if !self.active_structs.insert(id) {
                return Err(Self::invalid(format!(
                    "struct type id {id} has a missing or recursive by-value definition"
                )));
            }
            work.push(TypeGraphWork::ExitStruct(id));
            for field in self.program.structs[id as usize].fields.iter().rev() {
                work.push(TypeGraphWork::Ty(field.ty));
            }
            Ok(())
        }

        fn enter_enum(
            &mut self,
            id: u32,
            work: &mut Vec<TypeGraphWork>,
        ) -> Result<(), ProducerError> {
            self.require_enum(id)?;
            if self.completed_enums.contains(&id) {
                return Ok(());
            }
            if !self.active_enums.insert(id) {
                return Err(Self::invalid(format!(
                    "sum type id {id} has a missing or recursive by-value definition"
                )));
            }
            work.push(TypeGraphWork::ExitEnum(id));
            for variant in self.program.enums[id as usize].variants.iter().rev() {
                for &payload in variant.payload.iter().rev() {
                    work.push(TypeGraphWork::InlineScalar(payload));
                }
            }
            Ok(())
        }

        fn enter_tuple(
            &mut self,
            id: u32,
            work: &mut Vec<TypeGraphWork>,
        ) -> Result<(), ProducerError> {
            self.require_tuple(id)?;
            if self.completed_tuples.contains(&id) {
                return Ok(());
            }
            if !self.active_tuples.insert(id) {
                return Err(Self::invalid(format!(
                    "tuple type id {id} has a missing or recursive by-value definition"
                )));
            }
            work.push(TypeGraphWork::ExitTuple(id));
            let tuple = self.program.tuples.get(id as usize).ok_or_else(||
                Self::invalid(format!("tuple type id {id} is missing")))?;
            // Checked HIR owns the narrower source element grammar. Private MIR also
            // uses flat handle leaves to exercise storage/nulling independently. Inline
            // aggregates cannot be completed before the tuple layout and stay forbidden.
            if tuple.elems.len() < 2 || tuple.elems.iter().any(|element| matches!(element,
                Scalar::Struct(_) | Scalar::Tuple(_) | Scalar::Enum(_) | Scalar::Tagged(_))) {
                return Err(Self::invalid(format!("tuple type id {id} has unsupported elements or arity")));
            }
            for &element in tuple.elems.iter().rev() {
                work.push(TypeGraphWork::InlineScalar(element));
            }
            Ok(())
        }

        fn enter_tagged(
            &mut self,
            id: u32,
            work: &mut Vec<TypeGraphWork>,
        ) -> Result<(), ProducerError> {
            self.require_tagged(id)?;
            if self.completed_tagged.contains(&id) {
                return Ok(());
            }
            if !self.active_tagged.insert(id) {
                return Err(Self::invalid(format!(
                    "nested tagged type id {id} has a missing or recursive by-value definition"
                )));
            }
            work.push(TypeGraphWork::ExitTagged(id));
            match self.program.tagged_types[id as usize] {
                hir::TaggedType::Option(payload) => {
                    work.push(TypeGraphWork::InlineScalar(payload));
                }
                hir::TaggedType::Result(ok, err) => {
                    work.push(TypeGraphWork::InlineScalar(err));
                    work.push(TypeGraphWork::InlineScalar(ok));
                }
            }
            Ok(())
        }

        fn check_scalar_reference(&self, scalar: Scalar) -> Result<(), ProducerError> {
            match scalar {
                Scalar::Struct(id) | Scalar::DynStructArray(id) | Scalar::Soa(id) => {
                    self.require_struct(id)
                }
                Scalar::Enum(id) => self.require_enum(id),
                Scalar::Tuple(id) => self.require_tuple(id),
                Scalar::Tagged(id) => self.require_tagged(id),
                Scalar::Resource(id) | Scalar::ResourceRef(id) => self.require_resource(id),
                Scalar::Param(id) => Err(Self::invalid(format!(
                    "abstract tagged payload parameter {id} survived into MIR"
                ))),
                Scalar::SoaParam(id) => Err(Self::invalid(format!(
                    "abstract soa payload parameter {id} survived into MIR"
                ))),
                Scalar::Raw | Scalar::Int(_)
                | Scalar::Float(_)
                | Scalar::Bool
                | Scalar::Char
                | Scalar::Unit
                | Scalar::String
                | Scalar::DynArray(_)
                | Scalar::DynResponseArray
                | Scalar::Str
                | Scalar::Slice(_)
                | Scalar::JsonDoc
                | Scalar::Reader
                | Scalar::Writer
                | Scalar::Logger
                | Scalar::XmlReader
                | Scalar::Buffer
                | Scalar::CodecBatch
                | Scalar::CodecI64Column
                | Scalar::CodecF64Column
                | Scalar::CodecBoolColumn
                | Scalar::Bitset
                | Scalar::CodecStrColumn
                | Scalar::CryptoDigest
                | Scalar::FsDirectory
                | Scalar::FsDirCursor | Scalar::FsWatcher
                | Scalar::ProcessSignalSubscription | Scalar::ProcessChildScope | Scalar::ProcessMember | Scalar::FsMemoryWriter | Scalar::FsSealedFile | Scalar::ShmRegion | Scalar::ProcessImage | Scalar::ProcessUserNamespace | Scalar::Command
                | Scalar::CodecEncoder
                | Scalar::SignatureKey(_)
                | Scalar::Regex
                | Scalar::Captures
                | Scalar::CliParsed
                | Scalar::TcpConn
                | Scalar::TcpListener | Scalar::UnixConn | Scalar::UnixListener
                | Scalar::UdpSocket
                | Scalar::Child
                | Scalar::File
                | Scalar::HttpClient
                | Scalar::HttpRequest | Scalar::Http2Streams
                | Scalar::HttpResponse
                | Scalar::HttpServer
                | Scalar::HttpRequestCtx
                | Scalar::ResponseBuilder
                | Scalar::HttpStream
                | Scalar::HttpUpgrade
                | Scalar::HttpReadStream
                | Scalar::HttpSseStream
                | Scalar::RunOutput
                | Scalar::RunBytes
                // MIR carries no function-type table; the embedded signature facts are validated
                // at every function-value producer/consumer, and the physical closure ABI is
                // independent of this sema-local identity.
                | Scalar::Fn(_) => Ok(()),
            }
        }

        fn check_ty(&mut self, ty: Ty) -> Result<(), ProducerError> {
            let mut work = vec![TypeGraphWork::Ty(ty)];
            while let Some(next) = work.pop() {
                match next {
                    TypeGraphWork::Ty(ty) => match ty {
                        Ty::Param(id) => {
                            return Err(Self::invalid(format!(
                                "abstract type parameter {id} survived into MIR"
                            )));
                        }
                        Ty::SoaParam(id) => {
                            return Err(Self::invalid(format!(
                                "abstract soa type parameter {id} survived into MIR"
                            )));
                        }
                        Ty::IntVar(id) => {
                            return Err(Self::invalid(format!(
                                "unresolved integer type variable {id} survived into MIR"
                            )));
                        }
                        Ty::FloatVar(id) => {
                            return Err(Self::invalid(format!(
                                "unresolved float type variable {id} survived into MIR"
                            )));
                        }
                        Ty::Error => {
                            return Err(Self::invalid(
                                "error-sentinel type survived into MIR".to_string(),
                            ));
                        }
                        Ty::Struct(id) => self.enter_struct(id, &mut work)?,
                        Ty::Enum(id) => self.enter_enum(id, &mut work)?,
                        Ty::Tuple(id) => self.enter_tuple(id, &mut work)?,
                        Ty::Tagged(id) => self.enter_tagged(id, &mut work)?,
                        Ty::Resource(id) | Ty::ResourceRef(id) => self.require_resource(id)?,
                        Ty::Box(Scalar::Tuple(_)) | Ty::Slice(Scalar::Tuple(_))
                        | Ty::DynArray(Scalar::Tuple(_)) | Ty::Array(Scalar::Tuple(_), _)
                        | Ty::Vec(Scalar::Tuple(_), _) | Ty::Mask(Scalar::Tuple(_), _)
                        | Ty::ArrayBuilder(Scalar::Tuple(_)) => {
                            return Err(Self::invalid("a tuple is not a collection or box element".into()));
                        }
                        Ty::Option(payload)
                        | Ty::Array(payload, _)
                        | Ty::Vec(payload, _)
                        | Ty::Mask(payload, _) => {
                            work.push(TypeGraphWork::InlineScalar(payload));
                        }
                        Ty::Result(ok, err) => {
                            work.push(TypeGraphWork::InlineScalar(err));
                            work.push(TypeGraphWork::InlineScalar(ok));
                        }
                        Ty::StructArray(id, _) => self.enter_struct(id, &mut work)?,
                        Ty::Box(payload)
                        | Ty::Slice(payload)
                        | Ty::DynArray(payload) => self.check_scalar_reference(payload)?,
                        Ty::Task(payload) => {
                            let program = self.program;
                            if !align_sema::task_result_type(scalar_to_ty(payload), &program.structs,
                                &program.tuples, &program.enums, &program.tagged_types) {
                                return Err(Self::invalid("invalid task result graph".into()));
                            }
                            self.check_scalar_reference(payload)?;
                        }
                        Ty::ArrayBuilder(payload) => {
                            self.check_scalar_reference(payload)?
                        }
                        ty @ (Ty::VecArrayBuilder(..)
                        | Ty::MaskArrayBuilder(..)
                        | Ty::FixedArrayBuilder(..)
                        | Ty::FixedStructArrayBuilder(..)
                        | Ty::DynVecArray(..)
                        | Ty::DynMaskArray(..)
                        | Ty::DynFixedArray(..)
                        | Ty::DynFixedStructArray(..)) => {
                            let payload = ty
                                .array_builder_element()
                                .and_then(|element| match element {
                                    ArrayBuilderElem::Aggregate(element) => Some(element),
                                    ArrayBuilderElem::Scalar(_) => None,
                                })
                                .or_else(|| ty.dyn_aggregate_array_element())
                                .expect("matched aggregate type");
                            if !align_sema::region_plain_type_ok(
                                payload.ty(),
                                &self.program.structs,
                                &self.program.enums,
                                &self.program.tagged_types,
                            ) {
                                return Err(Self::invalid(format!(
                                    "aggregate array element {:?} is not RegionPlain",
                                    payload.ty()
                                )));
                            }
                            work.push(TypeGraphWork::Ty(payload.ty()));
                        }
                        Ty::DynStructArray(id, _)
                        | Ty::Soa(id)
                        | Ty::JsonScanner(id) => self.require_struct(id)?,
                        Ty::DictEncoded(id, field) => {
                            self.require_struct(id)?;
                            if field as usize >= self.program.structs[id as usize].fields.len() {
                                return Err(Self::invalid(format!(
                                    "dictionary-encoded type refers to missing field {field} on struct type id {id}"
                                )));
                            }
                        }
                        Ty::Int(_)
                        | Ty::Float(_)
                        | Ty::Bool
                        | Ty::Char
                        | Ty::DynSliceArray(_)
                        | Ty::DynResponseArray
                        | Ty::Str
                        | Ty::String
                        | Ty::ArenaHandle
                        | Ty::Raw
                        | Ty::Builder
                        | Ty::Writer
                        | Ty::Reader
                        | Ty::Logger
                        | Ty::XmlReader
                        | Ty::Buffer
                        | Ty::CodecBatch
                        | Ty::CodecI64Column
                        | Ty::CodecF64Column
                        | Ty::CodecBoolColumn
                        | Ty::Bitset
                        | Ty::CodecStrColumn
                        | Ty::CryptoDigest
                        | Ty::FsDirectory
                        | Ty::FsDirCursor | Ty::FsWatcher
                        | Ty::ProcessSignalSubscription | Ty::ProcessChildScope | Ty::ProcessMember | Ty::FsMemoryWriter | Ty::FsSealedFile | Ty::ShmRegion | Ty::ProcessImage | Ty::ProcessUserNamespace
                        | Ty::CodecEncoder
                        | Ty::SignatureKey(_)
                        | Ty::File
                        | Ty::Rng
                        | Ty::Regex
                        | Ty::Captures
                        | Ty::CliCommand
                        | Ty::CliParsed
                        | Ty::TcpConn
                        | Ty::TcpListener | Ty::UnixConn | Ty::UnixListener
                        | Ty::UdpSocket
                        | Ty::Child
                        | Ty::Command
                        | Ty::RunOutput
                        | Ty::RunBytes
                        | Ty::HttpRequest | Ty::Http2Streams
                        | Ty::HttpResponse
                        | Ty::HttpClient
                        | Ty::HttpServer
                        | Ty::HttpRequestCtx
                        | Ty::ResponseBuilder
                        | Ty::HttpStream
                        | Ty::HttpUpgrade
                        | Ty::HttpReadStream
                        | Ty::HttpSseStream
                        | Ty::HttpRequestView
                        | Ty::HttpHeaders
                        | Ty::JsonDoc
                        | Ty::Fn(_)
                        | Ty::Unit => {}
                    },
                    TypeGraphWork::InlineScalar(scalar) => match scalar {
                        Scalar::Tuple(id) => self.enter_tuple(id, &mut work)?,
                        Scalar::Struct(id) => self.enter_struct(id, &mut work)?,
                        Scalar::Enum(id) => self.enter_enum(id, &mut work)?,
                        Scalar::Tagged(id) => self.enter_tagged(id, &mut work)?,
                        Scalar::DynStructArray(id) | Scalar::Soa(id) => {
                            self.require_struct(id)?;
                        }
                        other => self.check_scalar_reference(other)?,
                    },
                    TypeGraphWork::ExitStruct(id) => {
                        if !self.active_structs.remove(&id) {
                            return Err(Self::invalid(format!(
                                "struct type id {id} exited validation without an active entry"
                            )));
                        }
                        self.completed_structs.insert(id);
                    }
                    TypeGraphWork::ExitEnum(id) => {
                        if !self.active_enums.remove(&id) {
                            return Err(Self::invalid(format!(
                                "sum type id {id} exited validation without an active entry"
                            )));
                        }
                        self.completed_enums.insert(id);
                    }
                    TypeGraphWork::ExitTuple(id) => {
                        if !self.active_tuples.remove(&id) {
                            return Err(Self::invalid(format!(
                                "tuple type id {id} exited validation without an active entry"
                            )));
                        }
                        self.completed_tuples.insert(id);
                    }
                    TypeGraphWork::ExitTagged(id) => {
                        if !self.active_tagged.remove(&id) {
                            return Err(Self::invalid(format!(
                                "nested tagged type id {id} exited validation without an active entry"
                            )));
                        }
                        self.completed_tagged.insert(id);
                    }
                }
            }
            Ok(())
        }
    }

    fn check_ty(
        ty: Ty,
        type_graph: &mut TypeGraph<'_>,
    ) -> Result<(), ProducerError> {
        type_graph.check_ty(ty)
    }

    enum SourceAbiKeyWork {
        Ty(Ty),
        Text(&'static str),
        ExitTagged(u32),
    }

    fn source_abi_key(
        ty: Ty,
        program: &Program,
    ) -> Result<String, ProducerError> {
        let mut key = String::new();
        let mut active_tagged = HashSet::default();
        let mut work = vec![SourceAbiKeyWork::Ty(ty)];
        while let Some(next) = work.pop() {
            match next {
                SourceAbiKeyWork::Text(text) => key.push_str(text),
                SourceAbiKeyWork::ExitTagged(id) => {
                    if !active_tagged.remove(&id) {
                        return Err(ProducerError::Lowering(format!(
                            "nested tagged type id {id} exited source ABI key generation without an active entry"
                        )));
                    }
                }
                SourceAbiKeyWork::Ty(ty) => match ty {
                    Ty::Struct(id) => {
                        let definition = program.structs.get(id as usize).ok_or_else(|| {
                            ProducerError::Lowering(format!(
                                "source ABI key refers to missing struct type id {id}"
                            ))
                        })?;
                        key.push('S');
                        key.push_str(&definition.source_name);
                    }
                    Ty::Enum(id) => {
                        let definition = program.enums.get(id as usize).ok_or_else(|| {
                            ProducerError::Lowering(format!(
                                "source ABI key refers to missing sum type id {id}"
                            ))
                        })?;
                        key.push('E');
                        key.push_str(&definition.source_name);
                    }
                    Ty::Fn(_) => key.push_str("FnClosure"),
                    Ty::Tagged(id) => {
                        if !active_tagged.insert(id) {
                            return Err(ProducerError::Lowering(format!(
                                "recursive nested tagged type id {id} survived into a source ABI key"
                            )));
                        }
                        let tagged = program.tagged_types.get(id as usize).ok_or_else(|| {
                            ProducerError::Lowering(format!(
                                "source ABI key refers to missing nested tagged type id {id}"
                            ))
                        })?;
                        work.push(SourceAbiKeyWork::ExitTagged(id));
                        match *tagged {
                            hir::TaggedType::Option(payload) => {
                                key.push('O');
                                work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                            }
                            hir::TaggedType::Result(ok, err) => {
                                key.push('R');
                                work.push(SourceAbiKeyWork::Ty(scalar_to_ty(err)));
                                work.push(SourceAbiKeyWork::Text("_"));
                                work.push(SourceAbiKeyWork::Ty(scalar_to_ty(ok)));
                            }
                        }
                    }
                    Ty::Option(payload) => {
                        key.push('O');
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                    }
                    Ty::Result(ok, err) => {
                        key.push('R');
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(err)));
                        work.push(SourceAbiKeyWork::Text("_"));
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(ok)));
                    }
                    Ty::Box(payload) => {
                        key.push('B');
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                    }
                    Ty::Slice(payload) => {
                        key.push('V');
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                    }
                    Ty::DynArray(payload) => {
                        key.push('D');
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                    }
                    Ty::ArrayBuilder(element) => {
                        key.push_str("AB_");
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(element)));
                    }
                    ty @ (Ty::VecArrayBuilder(..)
                    | Ty::MaskArrayBuilder(..)
                    | Ty::FixedArrayBuilder(..)
                    | Ty::FixedStructArrayBuilder(..)) => {
                        key.push_str("AB_");
                        work.push(SourceAbiKeyWork::Ty(
                            ty.array_builder_element().expect("matched aggregate builder").ty(),
                        ));
                    }
                    ty @ (Ty::DynVecArray(..)
                    | Ty::DynMaskArray(..)
                    | Ty::DynFixedArray(..)
                    | Ty::DynFixedStructArray(..)) => {
                        key.push_str("DA_");
                        work.push(SourceAbiKeyWork::Ty(
                            ty.dyn_aggregate_array_element().expect("matched aggregate array").ty(),
                        ));
                    }
                    Ty::Array(payload, count) => {
                        key.push_str(&format!("A{count}_"));
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                    }
                    Ty::Task(payload) => {
                        key.push('K');
                        work.push(SourceAbiKeyWork::Ty(scalar_to_ty(payload)));
                    }
                    Ty::StructArray(id, count) => {
                        key.push_str(&format!("A{count}_"));
                        work.push(SourceAbiKeyWork::Ty(Ty::Struct(id)));
                    }
                    Ty::DynStructArray(id, layout) => {
                        key.push_str(&format!("D{layout:?}_"));
                        work.push(SourceAbiKeyWork::Ty(Ty::Struct(id)));
                    }
                    Ty::Soa(id) => {
                        key.push('Q');
                        work.push(SourceAbiKeyWork::Ty(Ty::Struct(id)));
                    }
                    Ty::Tuple(id) => {
                        let tuple = program.tuples.get(id as usize).ok_or_else(|| {
                            ProducerError::Lowering(format!(
                                "source ABI key refers to missing tuple type id {id}"
                            ))
                        })?;
                        key.push('T');
                        for &element in tuple.elems.iter().rev() {
                            work.push(SourceAbiKeyWork::Ty(scalar_to_ty(element)));
                            work.push(SourceAbiKeyWork::Text("_"));
                        }
                    }
                    other => key.push_str(&format!("{other:?}")),
                },
            }
        }
        Ok(key)
    }

    // Validate every retained entry, including an otherwise-unused corrupt one from a decoded
    // artifact. Production lowering removes unused valid entries, so rejecting extra invalid state
    // does not narrow a valid program. One graph instance retains completed nodes across every
    // root; each successful root leaves the active paths empty.
    let mut type_graph = TypeGraph::new(program);
    for id in 0..program.tagged_types.len() {
        check_ty(Ty::Tagged(id as u32), &mut type_graph)?;
    }
    for (id, def) in program.structs.iter().enumerate() {
        check_ty(Ty::Struct(id as u32), &mut type_graph)?;
        for field in &def.fields {
            check_ty(field.ty, &mut type_graph)?;
        }
    }
    for id in 0..program.enums.len() {
        check_ty(Ty::Enum(id as u32), &mut type_graph)?;
    }
    let mut struct_source_shapes = HashMap::default();
    for def in &program.structs {
        let mut shape = format!("align={:?};c_repr={};", def.align, def.c_repr);
        for field in &def.fields {
            shape.push_str(&field.name);
            shape.push(':');
            shape.push_str(&source_abi_key(field.ty, program)?);
            shape.push(';');
        }
        if let Some(previous) = struct_source_shapes.insert(def.source_name.as_str(), shape.clone())
            && previous != shape
        {
            return Err(ProducerError::Lowering(format!(
                "struct source identity `{}` has inconsistent origin-specific ABI shapes",
                def.source_name
            )));
        }
    }
    let mut enum_source_shapes = HashMap::default();
    for def in &program.enums {
        let mut shape = String::new();
        for variant in &def.variants {
            shape.push_str(&variant.name);
            shape.push('@');
            shape.push_str(&variant.field_base.to_string());
            for &payload in &variant.payload {
                shape.push(':');
                shape.push_str(&source_abi_key(scalar_to_ty(payload), program)?);
            }
            shape.push(';');
        }
        if let Some(previous) = enum_source_shapes.insert(def.source_name.as_str(), shape.clone())
            && previous != shape
        {
            return Err(ProducerError::Lowering(format!(
                "sum source identity `{}` has inconsistent origin-specific ABI shapes",
                def.source_name
            )));
        }
    }
    for id in 0..program.tuples.len() {
        check_ty(Ty::Tuple(id as u32), &mut type_graph)?;
    }
    for f in &program.fns {
        let param_types = f
            .params
            .iter()
            .map(|slot| {
                f.slots.get(*slot as usize).copied().ok_or_else(|| {
                    ProducerError::Lowering(format!(
                        "function `{}` parameter slot {slot} is missing",
                        f.name
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if !f.borrow_mut_cleanup_slots.is_empty()
            && f.borrow_mut_cleanup_slots.len() != f.params.len()
        {
            return Err(ProducerError::Lowering(format!(
                "function `{}` has a malformed BorrowMut cleanup vector",
                f.name
            )));
        }
        for (index, (mode, ty)) in f
            .param_modes
            .iter()
            .zip(&param_types)
            .enumerate()
        {
            let effect = program.drop_state_effects
                .get(&f.name)
                .and_then(|effects| effects.get(index))
                .copied()
                .unwrap_or(hir::DropStateEffect::MayChange);
            let expected = *mode == align_ast::ParamMode::BorrowMut
                && effect != hir::DropStateEffect::Invariant
                && align_sema::needs_drop_flag(
                    *ty,
                    &program.structs,
                    &program.tuples,
                    &program.enums,
                    &program.tagged_types,
                );
            let cleanup = f
                .borrow_mut_cleanup_slots
                .get(index)
                .copied()
                .flatten();
            if cleanup.is_some() != expected
                || cleanup.is_some_and(|slot| f.slots.get(slot as usize) != Some(&Ty::Bool))
            {
                return Err(ProducerError::Lowering(format!(
                    "function `{}` parameter {index} has malformed BorrowMut cleanup storage",
                    f.name
                )));
            }
        }
        check_signature_facts(
            SignatureFacts {
                owner: &format!("function `{}`", f.name),
                modes: &f.param_modes,
                param_types: &param_types,
                ret: f.ret,
                borrow: &f.return_borrow,
                region: &f.return_region,
                cleanup: f.return_cleanup,
                allow_out: true,
                allow_return_roots: true,
            },
            program,
            &mut type_graph,
        )?;
        check_mode_types(&format!("function `{}`", f.name), &f.param_modes, &param_types)?;
        if f.exportable && f.available_externally {
            return Err(ProducerError::Lowering(format!(
                "function `{}` cannot be both exportable and available externally",
                f.name
            )));
        }
        validate_main_abi(f, &param_types, program)?;
        check_ty(f.ret, &mut type_graph)?;
        for &ty in f.slots.iter().chain(&f.value_tys) {
            check_ty(ty, &mut type_graph)?;
        }
        for ty in crate::function_embedded_types(f) {
            check_ty(ty, &mut type_graph)?;
        }
        // A partition carries peer bodies it never emits, and those bodies routinely name a
        // callable the truncated `program.fns` does not contain. Resolving such a target is
        // fail-closed, so an unresolvable name is tolerated only outside the emitted bodies —
        // every other check below still applies to a peer.
        let emitted = defined.is_none_or(|defined| defined.contains(&f.name));
        for block in &f.blocks {
            for statement in &block.stmts {
                let Stmt::Let(value, rvalue) = statement else {
                    continue;
                };
                if !aggregate_constructor_matches(program, f, *value, rvalue) {
                    return Err(ProducerError::Lowering(format!(
                        "function `{}` value {value} has mismatched aggregate constructor operands",
                        f.name
                    )));
                }
                match rvalue {
                    Rvalue::FnAddr { target, signature } => {
                        let Some((param_types, ret, modes, borrow, region, cleanup)) =
                            named_signature(program, target)
                        else {
                            // `named_signature` is also None for a *declared* target whose own
                            // parameter slots are malformed. Only a genuinely undeclared name is
                            // the cross-partition case, so keep every other shape rejected.
                            if emitted || declares_call_target(program, target) {
                                return Err(callable_target_error(target));
                            }
                            continue;
                        };
                        check_signature_facts(
                            SignatureFacts {
                                owner: "function address",
                                modes: &signature.param_modes,
                                param_types: &param_types,
                                ret,
                                borrow: &signature.return_borrow,
                                region: &signature.return_region,
                                cleanup: signature.return_cleanup,
                                allow_out: false,
                                allow_return_roots: true,
                            },
                            program,
                            &mut type_graph,
                        )?;
                        if signature.param_modes != modes
                            || &signature.return_borrow != borrow
                            || &signature.return_region != region
                            || signature.return_cleanup != cleanup
                        {
                            return Err(callable_target_error(target));
                        }
                    }
                    Rvalue::Closure {
                        lifted,
                        captures,
                        capture_tys,
                        signature,
                        ..
                    } => {
                        let Some(target) =
                            program.fns.iter().find(|function| function.name == *lifted)
                        else {
                            if emitted {
                                return Err(callable_target_error(lifted));
                            }
                            continue;
                        };
                        let explicit = target.params.len().checked_sub(capture_tys.len()).ok_or_else(
                            || callable_target_error(lifted),
                        )?;
                        let target_modes = target
                            .param_modes
                            .get(..explicit)
                            .ok_or_else(|| callable_target_error(lifted))?;
                        let explicit_u32 = u32::try_from(explicit)
                            .map_err(|_| callable_target_error(lifted))?;
                        let capture_count = u32::try_from(capture_tys.len())
                            .map_err(|_| callable_target_error(lifted))?;
                        let target_borrow = xml_closure_borrow_summary(
                            &target.return_borrow,
                            explicit_u32,
                            capture_count,
                        )
                        .ok_or_else(|| callable_target_error(lifted))?;
                        let target_region = xml_closure_region_summary(
                            &target.return_region,
                            explicit_u32,
                            capture_count,
                        )
                        .ok_or_else(|| callable_target_error(lifted))?;
                        let capture_modes =
                            target.param_modes.get(explicit..).ok_or_else(|| callable_target_error(lifted))?;
                        if capture_modes
                            .iter()
                            .any(|mode| *mode != align_ast::ParamMode::ByValue)
                        {
                            return Err(callable_target_error(lifted));
                        }
                        if captures.len() != capture_tys.len() {
                            return Err(callable_target_error(lifted));
                        }
                        let target_capture_tys = target
                            .params
                            .get(explicit..)
                            .ok_or_else(|| callable_target_error(lifted))?
                            .iter()
                            .map(|slot| {
                                target
                                    .slots
                                    .get(*slot as usize)
                                    .copied()
                                    .ok_or_else(|| callable_target_error(lifted))
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        let target_explicit_tys = target
                            .params
                            .get(..explicit)
                            .ok_or_else(|| callable_target_error(lifted))?
                            .iter()
                            .map(|slot| {
                                target
                                    .slots
                                    .get(*slot as usize)
                                    .copied()
                                    .ok_or_else(|| callable_target_error(lifted))
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        if target_capture_tys != *capture_tys {
                            return Err(callable_target_error(lifted));
                        }
                        check_signature_facts(
                            SignatureFacts {
                                owner: "closure",
                                modes: &signature.param_modes,
                                param_types: &target_explicit_tys,
                                ret: target.ret,
                                borrow: &signature.return_borrow,
                                region: &signature.return_region,
                                cleanup: signature.return_cleanup,
                                allow_out: false,
                                allow_return_roots: true,
                            },
                            program,
                            &mut type_graph,
                        )?;
                        if signature.param_modes != target_modes
                            || signature.return_borrow != target_borrow
                            || signature.return_region != target_region
                            || signature.return_cleanup != target.return_cleanup
                        {
                            return Err(callable_target_error(lifted));
                        }
                    }
                    Rvalue::CallIndirect {
                        args,
                        param_tys,
                        ret_ty,
                        signature,
                        ..
                    } => {
                        if !operands_match_modes(args, &signature.param_modes, param_tys, program) {
                            return Err(callable_metadata_error());
                        }
                        check_signature_facts(SignatureFacts {
                            owner: "indirect call",
                            modes: &signature.param_modes,
                            param_types: param_tys,
                            ret: *ret_ty,
                            borrow: &signature.return_borrow,
                            region: &signature.return_region,
                            cleanup: signature.return_cleanup,
                            allow_out: false,
                            allow_return_roots: true,
                        }, program, &mut type_graph)?;
                    }
                    Rvalue::CallIndirectWithCleanup(call) => {
                        let crate::IndirectCallWithCleanup {
                            param_tys,
                            args,
                            ret_ty,
                            signature,
                            cleanup,
                            ..
                        } = call.as_ref();
                        if f.value_tys.get(*cleanup as usize) != Some(&Ty::Bool) {
                            return Err(callable_metadata_error());
                        }
                        if !operands_match_modes(args, &signature.param_modes, param_tys, program) {
                            return Err(callable_metadata_error());
                        }
                        check_signature_facts(
                            SignatureFacts {
                                owner: "indirect call",
                                modes: &signature.param_modes,
                                param_types: param_tys,
                                ret: *ret_ty,
                                borrow: &signature.return_borrow,
                                region: &signature.return_region,
                                cleanup: signature.return_cleanup,
                                allow_out: false,
                                allow_return_roots: true,
                            },
                            program,
                            &mut type_graph,
                        )?;
                    }
                    Rvalue::RawNull => {
                        if f.value_tys.get(*value as usize) != Some(&Ty::Raw) {
                            return Err(ProducerError::Lowering(
                                "raw null result metadata invalid".to_owned(),
                            ));
                        }
                    }
                    Rvalue::RawPointerLoad { ptr, offset } => {
                        let offset_ty = preflight_operand_ty(f, offset);
                        if f.value_tys.get(*value as usize) != Some(&Ty::Raw)
                            || preflight_operand_ty(f, ptr) != Some(Ty::Raw)
                            || !offset_ty.is_some_and(|ty| matches!(ty, Ty::Int(_)))
                        {
                            return Err(ProducerError::Lowering(
                                "raw pointer load metadata invalid".to_owned(),
                            ));
                        }
                    }
                    Rvalue::StaticDescriptorView { ptr, offset } => {
                        if f.value_tys.get(*value as usize) != Some(&Ty::Str)
                            || preflight_operand_ty(f, ptr) != Some(Ty::Raw)
                            || !matches!(offset, 16 | 32 | 48)
                        {
                            return Err(ProducerError::Lowering(
                                "static descriptor view metadata invalid".to_owned(),
                            ));
                        }
                    }
                    Rvalue::RawCall {
                        callee,
                        args,
                        param_tys,
                        ret_ty,
                        signature,
                    } => {
                        let argument_types = args
                            .iter()
                            .map(|operand| preflight_operand_ty(f, operand))
                            .collect::<Option<Vec<_>>>();
                        let types_match = match argument_types.as_deref() {
                            Some(actual) => source_tys_match(actual, param_tys, program)?,
                            None => false,
                        };
                        let result_matches = match f.value_tys.get(*value as usize).copied() {
                            Some(actual) => source_ty_matches(actual, *ret_ty, program)?,
                            None => false,
                        };
                        if preflight_operand_ty(f, callee) != Some(Ty::Raw)
                            || !types_match
                            || !result_matches
                            // A raw-call signature is an externally supplied bare-pointer ABI;
                            // it cannot reinterpret a typed borrowed-place operand as a by-value
                            // argument. Ordinary checked program calls may load a Copy projection,
                            // but raw calls must retain their explicit borrow mode.
                            || args.iter().zip(&signature.param_modes).any(|(operand, mode)| {
                                matches!(
                                    (operand, mode),
                                    (Operand::BorrowedPlace(_), align_ast::ParamMode::ByValue)
                                )
                            })
                            // Raw calls are not an admitted target for call-only indexed borrows.
                            // Reject the descriptor itself before LLVM call construction, even if
                            // a forged signature labels the operand as a shared borrow.
                            || args
                                .iter()
                                .any(|operand| matches!(operand, Operand::BorrowedElementPlace(_)))
                            || !operands_match_modes(
                                args,
                                &signature.param_modes,
                                param_tys,
                                program,
                            )
                            || signature.return_cleanup != hir::ReturnCleanupAbi::None
                        {
                            return Err(callable_metadata_error());
                        }
                        check_signature_facts(
                            SignatureFacts {
                                owner: "raw indirect call",
                                modes: &signature.param_modes,
                                param_types: param_tys,
                                ret: *ret_ty,
                                borrow: &signature.return_borrow,
                                region: &signature.return_region,
                                cleanup: signature.return_cleanup,
                                allow_out: false,
                                allow_return_roots: true,
                            },
                            program,
                            &mut type_graph,
                        )?;
                    }
                    _ => {}
                }
            }
        }
    }
    for ext in &program.externs {
        if ext
            .param_modes
            .iter()
            .any(|mode| *mode != align_ast::ParamMode::ByValue)
        {
            return Err(ProducerError::Lowering(format!(
                "extern function `{}` uses a non-by-value parameter mode at the C boundary",
                ext.name
            )));
        }
        check_signature_facts(
            SignatureFacts {
                owner: &format!("extern function `{}`", ext.name),
                modes: &ext.param_modes,
                param_types: &ext.params,
                ret: ext.ret,
                borrow: &ext.return_borrow,
                region: &ext.return_region,
                cleanup: ext.return_cleanup,
                allow_out: false,
                allow_return_roots: false,
            },
            program,
            &mut type_graph,
        )?;
        check_mode_types(&format!("extern function `{}`", ext.name), &ext.param_modes, &ext.params)?;
        check_ty(ext.ret, &mut type_graph)?;
        for &ty in &ext.params {
            check_ty(ty, &mut type_graph)?;
        }
    }
    for import in &program.imported_fns {
        check_signature_facts(
            SignatureFacts {
                owner: &format!("imported function `{}`", import.name),
                modes: &import.param_modes,
                param_types: &import.params,
                ret: import.ret,
                borrow: &import.return_borrow,
                region: &import.return_region,
                cleanup: import.return_cleanup,
                allow_out: true,
                allow_return_roots: true,
            },
            program,
            &mut type_graph,
        )?;
        check_mode_types(
            &format!("imported function `{}`", import.name),
            &import.param_modes,
            &import.params,
        )?;
        check_ty(import.ret, &mut type_graph)?;
        for &ty in &import.params {
            check_ty(ty, &mut type_graph)?;
        }
    }
    if require_compact_tables && !crate::tagged_types_are_canonical(program) {
        return Err(ProducerError::Lowering(
            "nested tagged type table is not compact, unique, and canonical".to_string(),
        ));
    }
    if require_compact_tables && !crate::function_types_are_canonical(program) {
        return Err(ProducerError::Lowering(
            "function type table is not compact, unique, and canonical".to_string(),
        ));
    }
    Ok(())
}

// Type correlation is required even for an unused constructor: provenance's demand-driven
// walk need not visit it, and union storage can hide a wrong operand type from LLVM's verifier.
// Whole programs and partitions (including peer bodies) share this pre-emission check.
fn aggregate_constructor_matches(
    program: &Program,
    function: &Function,
    value: ValueId,
    rvalue: &Rvalue,
) -> bool {
    let result = function.value_tys.get(value as usize).copied();
    let operand_matches = |operand: &Operand, expected: Ty| {
        preflight_operand_ty(function, operand)
            .is_some_and(|actual| xml_value_flow_matches(program, actual, expected))
    };
    let payload_matches = |operands: &[Operand], expected: &[Scalar]| {
        operands.len() == expected.len()
            && operands.iter().zip(expected)
                .all(|(operand, expected)| operand_matches(operand, scalar_to_ty(*expected)))
    };
    match rvalue {
        Rvalue::OptionSome(operand) => result
            .and_then(|ty| xml_option_payload(program, ty))
            .is_some_and(|payload| operand_matches(operand, payload)),
        Rvalue::OptionNone => result
            .and_then(|ty| xml_option_payload(program, ty)).is_some(),
        Rvalue::ResultOk(operand) | Rvalue::ResultErr(operand) => result
            .and_then(|ty| xml_result_payload(program, ty, matches!(rvalue, Rvalue::ResultOk(_))))
            .is_some_and(|payload| operand_matches(operand, payload)),
        Rvalue::MakeTuple { tuple_id, elems } => result == Some(Ty::Tuple(*tuple_id))
            && program.tuples.get(*tuple_id as usize)
                .is_some_and(|tuple| payload_matches(elems, &tuple.elems)),
        Rvalue::MakeEnum { enum_id, variant, payload } => result == Some(Ty::Enum(*enum_id))
            && program.enums.get(*enum_id as usize)
                .and_then(|definition| definition.variants.get(*variant as usize))
                .is_some_and(|variant| payload_matches(payload, &variant.payload)),
        _ => true,
    }
}

pub fn callable_hex(name: &ProgramCall) -> String {
    lowercase_hex(name.as_bytes())
}

pub fn callable_target_error(name: &ProgramCall) -> ProducerError {
    ProducerError::Lowering(format!("callable target invalid:{}", callable_hex(name)))
}

pub fn canonical_metadata<T>(result: Result<T, crate::CanonicalCodecError>) -> Result<T, ProducerError> {
    result.map_err(|error| ProducerError::Lowering(format!("callable metadata invalid:{error:?}")))
}

pub fn canonical_ty(ty: Ty, program: &Program) -> Result<CanonicalTy, ProducerError> {
    canonical_metadata(CanonicalTy::from_program(ty, program))
}

pub fn source_ty_matches(actual: Ty, expected: Ty, program: &Program) -> Result<bool, ProducerError> {
    if actual == expected {
        return Ok(true);
    }
    Ok(canonical_ty(actual, program)? == canonical_ty(expected, program)?)
}

fn source_tys_match(
    actual: &[Ty],
    expected: &[Ty],
    program: &Program,
) -> Result<bool, ProducerError> {
    if actual.len() != expected.len() {
        return Ok(false);
    }
    for (&actual, &expected) in actual.iter().zip(expected) {
        if !source_ty_matches(actual, expected, program)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn callable_metadata_error() -> ProducerError {
    ProducerError::Lowering("callable metadata invalid:InvalidGraph".to_owned())
}

pub fn preflight_operand_ty(function: &Function, operand: &Operand) -> Option<Ty> {
    match operand {
        Operand::Const(Const::Int(_, ty)) | Operand::Const(Const::Float(_, ty)) => Some(*ty),
        Operand::Const(Const::Char(_)) => Some(Ty::Char),
        Operand::Const(Const::Bool(_)) => Some(Ty::Bool),
        Operand::Const(Const::Unit) => Some(Ty::Unit),
        Operand::Value(value) => function.value_tys.get(*value as usize).copied(),
        Operand::Arg(index) => function
            .params
            .get(*index as usize)
            .and_then(|slot| function.slots.get(*slot as usize))
            .copied(),
        Operand::BorrowedPlace(place) => function
            .slots
            .get(place.slot as usize)
            .map(|_| place.ty),
        Operand::BorrowedElementPlace(place) => function
            .slots
            .get(place.base.slot as usize)
            .map(|_| place.element_ty),
        Operand::BorrowedFixedElementPlace(place) => {
            function.slots.get(place.base as usize).map(|_| place.ty)
        }
        Operand::BorrowedCleanupArg(_) => Some(Ty::Bool),
    }
}

/// Recover the physical element addressed by a pointer-backed MIR collection. This is deliberately
/// derived from the source operand rather than the result value: `array<string>[i]` is the one
/// legal case where the buffer physically stores `string` while the logical result is `str`.
pub fn slice_index_physical_element(source: Ty) -> Option<Ty> {
    let u8_ty = Ty::Int(IntTy {
        bits: 8,
        signed: false,
    });
    match source {
        Ty::Str => Some(u8_ty),
        Ty::Slice(element) | Ty::DynArray(element) => Some(scalar_to_ty(element)),
        Ty::DynSliceArray(element) => Some(Ty::Slice(align_sema::prim_to_scalar(element))),
        Ty::DynStructArray(id, Layout::Aos) => Some(Ty::Struct(id)),
        Ty::DynResponseArray => Some(Ty::HttpResponse),
        ty @ (Ty::DynVecArray(..)
        | Ty::DynMaskArray(..)
        | Ty::DynFixedArray(..)
        | Ty::DynFixedStructArray(..)) => ty.dyn_aggregate_array_element().map(|element| element.ty()),
        _ => None,
    }
}

fn slice_index_value_type_matches(program: &Program, physical: Ty, result: Ty) -> bool {
    // Collection scalar descriptors intern Option/Result, while a value expression carries
    // their expanded type. Compare the same validated payload identity on both sides.
    let physical = align_sema::expand_tagged_ty(physical, &program.tagged_types);
    let result = align_sema::expand_tagged_ty(result, &program.tagged_types);
    physical != Ty::Error && result != Ty::Error && physical == result
}

pub fn slice_index_result_matches(program: &Program, source: Ty, result: Ty, noalias: bool) -> bool {
    let Some(physical) = slice_index_physical_element(source) else {
        return false;
    };
    if matches!(source, Ty::DynArray(Scalar::String) | Ty::Slice(Scalar::String)) {
        return !noalias && result == Ty::Str;
    }
    if source == Ty::DynResponseArray {
        return !noalias && result == Ty::HttpResponse;
    }
    slice_index_value_type_matches(program, physical, result)
        && align_sema::collection_element_read_ok(
            physical,
            &program.structs,
            &program.tuples,
            &program.enums,
            &program.tagged_types,
        )
}

/// Reject malformed or cached MIR before LLVM constructs a GEP/load. Existing `SliceIndex`
/// producers require their exact physical result type; the sole representation-compatible
/// projection is ordinary `DynArray(String) -> Str` indexing. The vectorizer-only noalias form
/// remains exact. Collection `Field` projections authenticate their physical path and exact
/// header type even when no returned owner demands their producer graph. Transient buffer
/// allocations likewise retain their exact element pointer and count/arena operand types.
pub fn validate_slice_index_rvalues(program: &Program) -> Result<(), ProducerError> {
    let i64_ty = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    for function in &program.fns {
        for block in &function.blocks {
            for statement in &block.stmts {
                let Stmt::Let(value, rvalue) = statement else {
                    continue;
                };
                // Scratch allocations can be dropped locally without entering a returned
                // owner's graph. Their type equation is still required before any native use.
                let allocation = match rvalue {
                    Rvalue::HeapAllocBuf { count, elem } => Some((count, *elem, None)),
                    Rvalue::ArenaAlloc { handle, count, elem } => Some((count, *elem, Some(handle))),
                    _ => None,
                };
                if let Some((count, elem, handle)) = allocation {
                    let expected = align_sema::ty_to_scalar(elem).map(Ty::Box);
                    if expected.is_none() || function.value_tys.get(*value as usize).copied() != expected
                        || preflight_operand_ty(function, count) != Some(i64_ty)
                        || handle.is_some_and(|handle| preflight_operand_ty(function, handle) != Some(Ty::ArenaHandle))
                    {
                        return Err(ProducerError::Lowering(format!(
                            "buffer allocation MIR in function '{}' has an invalid element pointer, count or arena type",
                            function.name
                        )));
                    }
                }
                if let Rvalue::MakeDynArray { ptr, len } = rvalue {
                    let result = function.value_tys.get(*value as usize).copied();
                    let pointer = preflight_operand_ty(function, ptr);
                    let valid = match (result, pointer) {
                        (Some(Ty::DynStructArray(id, Layout::Aos)), Some(Ty::Box(Scalar::Struct(element)))) => id == element,
                        (Some(Ty::DynArray(element)), Some(Ty::Box(pointer))) =>
                            !matches!(element, Scalar::Struct(_)) && element == pointer,
                        // SoA's existing layout producer additionally authenticates its columns;
                        // the raw allocation pointer carries the first column's scalar type.
                        (Some(Ty::Soa(id)), Some(Ty::Box(element))) => program.structs.get(id as usize)
                            .and_then(|record| record.fields.first())
                            .is_some_and(|field| align_sema::ty_to_scalar(field.ty) == Some(element)),
                        _ => false,
                    };
                    if !valid || preflight_operand_ty(function, len) != Some(i64_ty) {
                        return Err(ProducerError::Lowering(format!(
                            "collection header MIR in function '{}' has an invalid physical element or length type",
                            function.name
                        )));
                    }
                }
                if let Rvalue::Field(slot, path) = rvalue {
                    let selected = match function.slots.get(*slot as usize) {
                        Some(Ty::Struct(id)) => inline_struct_path_ty(program, *id, path),
                        _ => None,
                    };
                    let result = function.value_tys.get(*value as usize).copied();
                    let collection = |ty| matches!(ty,
                        Ty::Array(..) | Ty::StructArray(..) | Ty::DynArray(..)
                        | Ty::DynStructArray(..) | Ty::Slice(..));
                    // Field headers can feed a store without entering a returned owner's graph.
                    // Equal-layout headers still require the exact selected collection type.
                    if (selected.is_some_and(collection) || result.is_some_and(collection))
                        && (selected.is_none() || selected != result)
                    {
                        return Err(ProducerError::Lowering(format!(
                            "collection field MIR in function '{}' has an invalid inline path or result type",
                            function.name
                        )));
                    }
                }
                // Plain scalar leaves do not necessarily enter the ownership graph. Certify
                // physical inline paths here for every result, before any LLVM GEP construction.
                let field_access = match rvalue {
                    Rvalue::IndexFieldPtr { base, index, path, struct_id } => {
                        let root_matches = matches!(preflight_operand_ty(function, base),
                            Some(Ty::DynStructArray(id, Layout::Aos) | Ty::Slice(Scalar::Struct(id))) if id == *struct_id);
                        Some((root_matches.then_some(*struct_id), index, path, false))
                    }
                    Rvalue::IndexField(slot, index, path) => {
                        let root = match function.slots.get(*slot as usize) {
                            Some(Ty::StructArray(id, _)) => Some(*id),
                            _ => None,
                        };
                        Some((root, index, path, true))
                    }
                    _ => None,
                };
                if let Some((root, index, path, fixed)) = field_access {
                    let leaf = root.and_then(|id| inline_struct_path_ty(program, id, path));
                    let result = function.value_tys.get(*value as usize).copied();
                    let valid_leaf = leaf.is_some_and(|leaf| {
                        if leaf == Ty::String { result == Some(Ty::Str) }
                        else {
                            result == Some(leaf) && ((fixed && matches!(leaf, Ty::Resource(_)))
                                || !align_sema::ty_is_move(leaf, &program.structs, &program.tuples,
                                    &program.enums, &program.tagged_types))
                        }
                    });
                    if !valid_leaf || preflight_operand_ty(function, index) != Some(i64_ty) {
                        return Err(ProducerError::Lowering(format!(
                            "indexed field MIR in function '{}' has an invalid inline path or leaf type: {:?}, {:?}, {:?}, {:?}",
                            function.name, root, leaf, result, preflight_operand_ty(function, index)
                        )));
                    }
                    continue;
                }
                let (source, index, noalias) = match rvalue {
                    Rvalue::SliceIndex(source, index) => (source, index, false),
                    Rvalue::SliceIndexNoalias { slice, index, .. } => (slice, index, true),
                    _ => continue,
                };
                let source_ty = preflight_operand_ty(function, source);
                let index_ty = preflight_operand_ty(function, index);
                let result_ty = function.value_tys.get(*value as usize).copied();
                if source_ty.is_none_or(|source_ty| {
                    result_ty.is_none_or(|result_ty| {
                        !slice_index_result_matches(program, source_ty, result_ty, noalias)
                    })
                }) || index_ty != Some(i64_ty)
                {
                    return Err(ProducerError::Lowering(format!(
                        "slice-index MIR in function '{}' has a physical source/result contract mismatch",
                        function.name
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Reject malformed exact-string dispatch before LLVM builds target blocks or reads a text header.
/// The semantic record is intentionally closed: one live text operand, at least one unique decoded
/// literal, and only in-range block targets including the required wildcard target.
pub fn validate_str_match_terminators(program: &Program) -> Result<(), ProducerError> {
    for function in &program.fns {
        let block_count = function.blocks.len();
        for block in &function.blocks {
            let Term::StrMatch { scrutinee, cases, otherwise } = &block.term else {
                continue;
            };
            if !matches!(preflight_operand_ty(function, scrutinee), Some(Ty::Str | Ty::String)) {
                return Err(ProducerError::Lowering(format!(
                    "string match in function '{}' has a non-text scrutinee",
                    function.name
                )));
            }
            if !str_match_operand_dominates(function, scrutinee, block.id) {
                return Err(ProducerError::Lowering(format!(
                    "string match in function '{}' has a non-dominating scrutinee",
                    function.name
                )));
            }
            if cases.is_empty()
                || usize::try_from(*otherwise).ok().is_none_or(|target| target >= block_count)
            {
                return Err(ProducerError::Lowering(format!(
                    "string match in function '{}' has no cases or an invalid wildcard target",
                    function.name
                )));
            }
            let mut seen = HashSet::default();
            for (value, target) in cases {
                if !seen.insert(value)
                    || usize::try_from(*target).ok().is_none_or(|target| target >= block_count)
                {
                    return Err(ProducerError::Lowering(format!(
                        "string match in function '{}' has a duplicate literal or invalid target",
                        function.name
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Check the SSA dependencies of vector constructions, blends and selected native calls at their
/// statement positions. Cache dominance per pair of blocks and visit shared producers once.
fn validate_operand_availability(function: &Function) -> Result<(), ProducerError> {
    use crate::operand_inputs::OperandInputs;

    // A packed descriptor can reach a load through a slot, a selected field, or a
    // branch predecessor. Check store inputs as well as the immediate SSA expression.
    // A stored region may be tested and unwrapped in a different block from
    // its constructor. Cover the stores and guards as well as the action.
    let check_all = function.blocks.iter().any(|block| block.stmts.iter()
        .any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::Bitset { .. }))
            || matches!(stmt, Stmt::Let(_, Rvalue::ProcessLive { kind, .. }) if kind.module() == "std.shm")));
    // A Borrow or BorrowMut argument carries the caller's slot address.
    // Only the matching prologue binding may name it directly. Check uses
    // before provenance analysis so Use, stores and aggregates cannot hide
    // an address behind a well-typed SSA value. Out has the value ABI.
    let borrowed = function.param_modes.iter().any(|mode| matches!(
        mode, align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut
    ));
    let mut value_input = |operand: &Operand| match operand {
        Operand::Arg(i) => direct_value_form(function, operand)
            || function.param_modes.get(*i as usize) == Some(&align_ast::ParamMode::Out),
        _ => true,
    };
    let raw_borrow = || ProducerError::Lowering(format!(
        "borrowed argument address used as a value in '{}'", function.name
    ));
    let mut pending = Vec::new();
    for block in &function.blocks {
        if borrowed && !block.term.operands_satisfy(&mut value_input) {
            return Err(raw_borrow());
        }
        for (index, stmt) in block.stmts.iter().enumerate() {
            if borrowed && !stmt.operands_satisfy(&mut value_input)
                && !matches!(stmt, Stmt::Store(slot, Operand::Arg(arg))
                    if block.id == function.entry && function.params.get(*arg as usize) == Some(slot))
            {
                return Err(raw_borrow());
            }
            if check_all {
                pending.push((block.id, index));
                continue;
            }
            if let Stmt::Let(id, rv) = stmt
                && (matches!(rv, Rvalue::MakeVec { .. } | Rvalue::UnixSocket { .. } | Rvalue::SocketObserve { .. } | Rvalue::HttpTlsClient { .. })
                    || matches!(rv, Rvalue::FsTree {
                        kind: align_sema::fs_tree::FsTreeKind::Watch | align_sema::fs_tree::FsTreeKind::WatcherNext,
                        ..
                    })
                    || matches!(rv, Rvalue::Select { cond, .. }
                        if matches!(function.value_tys.get(*id as usize), Some(Ty::Vec(..)))
                        || matches!(xml_operand_base_ty(function, cond), Some(Ty::Mask(..)))))
            {
                pending.push((block.id, index));
            }
        }
    }
    if pending.is_empty() {
        return Ok(());
    }
    let fail = || ProducerError::Lowering(format!(
        "operand has no dominating definition in '{}'", function.name
    ));
    let mut definitions = vec![None; function.value_tys.len()];
    for block in &function.blocks {
        for (index, stmt) in block.stmts.iter().enumerate() {
            if let Stmt::Let(value, rv) = stmt {
                for id in std::iter::once(*value).chain(rv.auxiliary_result()) {
                    let definition = definitions.get_mut(id as usize).ok_or_else(&fail)?;
                    if definition.replace((block.id, index)).is_some() {
                        return Err(fail());
                    }
                }
            }
        }
    }
    let mut visited = HashSet::default();
    let mut dominance = HashMap::default();
    while let Some((block, index)) = pending.pop() {
        if !visited.insert((block, index)) {
            continue;
        }
        let stmt = function.blocks.get(block as usize).filter(|b| b.id == block)
            .and_then(|b| b.stmts.get(index)).ok_or_else(&fail)?;
        if !stmt.operands_satisfy(&mut |operand| {
            let Operand::Value(value) = operand else { return true };
            let Some(&Some((source, position))) = definitions.get(*value as usize) else { return false };
            let available = if source == block {
                position < index
            } else {
                *dominance.entry((source, block)).or_insert_with(|| {
                    mir_block_reachable_avoiding(function, block, None) == Some(true)
                        && mir_block_reachable_avoiding(function, block, Some(source)) == Some(false)
                })
            };
            if available {
                pending.push((source, position));
            }
            available
        }) {
            return Err(fail());
        }
    }
    Ok(())
}

/// A string dispatch may read only an argument or one exactly-once SSA definition that dominates
/// the terminator. This is intentionally independent of LLVM's verifier: cached or handcrafted MIR
/// must fail before backend construction rather than publish an invalid cross-block SSA use.
pub(crate) fn str_match_operand_dominates(function: &Function, operand: &Operand, use_block: BlockId) -> bool {
    let definition = match operand {
        Operand::Arg(index) => {
            return usize::try_from(*index)
                .ok()
                .is_some_and(|index| function.params.get(index).is_some());
        }
        Operand::Value(value) => {
            let mut definition = None;
            for block in &function.blocks {
                for statement in &block.stmts {
                    if matches!(statement, Stmt::Let(candidate, _) if candidate == value)
                        && definition.replace(block.id).is_some()
                    {
                        return false;
                    }
                }
            }
            let Some(definition) = definition else { return false };
            definition
        }
        _ => return false,
    };
    if definition == use_block {
        return true;
    }
    let Some(reaches_use) = mir_block_reachable_avoiding(function, use_block, None) else {
        return false;
    };
    let Some(reaches_without_definition) =
        mir_block_reachable_avoiding(function, use_block, Some(definition))
    else {
        return false;
    };
    reaches_use && !reaches_without_definition
}

fn mir_block_reachable_avoiding(
    function: &Function,
    target: BlockId,
    avoided: Option<BlockId>,
) -> Option<bool> {
    mir_block_reachable_without(function, target, |block| avoided == Some(block))
}

fn mir_block_reachable_without(
    function: &Function,
    target: BlockId,
    avoided: impl Fn(BlockId) -> bool,
) -> Option<bool> {
    reachable_from(function, target, vec![function.entry], avoided)
}

pub(crate) fn on_cycle(function: &Function, block: &Block) -> Option<bool> {
    let successors = crate::byte_ranges::successors(&block.term);
    reachable_from(function, block.id, successors, |_| false)
}

fn reachable_from(
    function: &Function,
    target: BlockId,
    mut pending: Vec<BlockId>,
    avoided: impl Fn(BlockId) -> bool,
) -> Option<bool> {
    let mut seen = vec![false; function.blocks.len()];
    while let Some(block) = pending.pop() {
        if avoided(block) {
            continue;
        }
        let index = usize::try_from(block).ok()?;
        if std::mem::replace(seen.get_mut(index)?, true) {
            continue;
        }
        let record = function.blocks.get(index)?;
        if record.id != block {
            return None;
        }
        if block == target {
            return Some(true);
        }
        pending.extend(crate::byte_ranges::successors(&record.term));
    }
    Some(false)
}

/// Reject a malformed fixed-record resource nulling statement before LLVM indexes a slot, record,
/// or field table. This statement is emitted only after moving a canonical `pkg.template`
/// resource leaf out of a source-formed fixed record array.
pub fn validate_fixed_element_nulling(program: &Program) -> Result<(), ProducerError> {
    for function in &program.fns {
        for block in &function.blocks {
            for statement in &block.stmts {
                let Stmt::NullElemField(slot, index, path) = statement else {
                    continue;
                };
                let Some(Ty::StructArray(mut struct_id, len)) =
                    function.slots.get(*slot as usize).copied()
                else {
                    return Err(ProducerError::Lowering(format!(
                        "fixed element nulling in function '{}' has an invalid root slot",
                        function.name
                    )));
                };
                let Operand::Const(Const::Int(index, index_ty)) = index else {
                    return Err(ProducerError::Lowering(format!(
                        "fixed element nulling in function '{}' has a non-constant index",
                        function.name
                    )));
                };
                if !matches!(index_ty, Ty::Int(_))
                    || *index < 0
                    || u32::try_from(*index).ok().is_none_or(|index| index >= len)
                    || path.is_empty()
                {
                    return Err(ProducerError::Lowering(format!(
                        "fixed element nulling in function '{}' has an invalid index or path",
                        function.name
                    )));
                }
                let mut leaf = None;
                for (depth, field) in path.iter().copied().enumerate() {
                    let Some(ty) = program
                        .structs
                        .get(struct_id as usize)
                        .and_then(|record| record.fields.get(field as usize))
                        .map(|field| field.ty)
                    else {
                        return Err(ProducerError::Lowering(format!(
                            "fixed element nulling in function '{}' has an invalid field path",
                            function.name
                        )));
                    };
                    if depth + 1 == path.len() {
                        leaf = Some(ty);
                    } else if let Ty::Struct(next) = ty {
                        struct_id = next;
                    } else {
                        return Err(ProducerError::Lowering(format!(
                            "fixed element nulling in function '{}' crosses a non-record field",
                            function.name
                        )));
                    }
                }
                if !matches!(leaf, Some(Ty::Resource(resource)) if template_html_callable_resource_matches(program, resource))
                {
                    return Err(ProducerError::Lowering(format!(
                        "fixed element nulling in function '{}' does not select the canonical template resource",
                        function.name
                    )));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn struct_field_nulling_type_is_valid(
    ty: Ty,
    structs: &[StructDef],
    tuples: &[hir::TupleDef],
    enums: &[hir::EnumDef],
    tagged_types: &[hir::TaggedType],
) -> bool {
    align_sema::owned_field_extraction_is_valid(ty, structs, tuples, enums, tagged_types)
}

/// Authenticate partial source nulling before publication or LLVM construction.
/// Eligibility follows the source lowering's existing Move scalar/field rules;
/// the backend derives the zero's width from that exact selected field type.
pub fn validate_partial_field_nulling(program: &Program) -> Result<(), ProducerError> {
    for function in &program.fns {
        for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
            let valid = match statement {
                Stmt::NullTupleField(slot, field) => {
                    let Some(Ty::Tuple(id)) = function.slots.get(*slot as usize).copied() else {
                        return Err(ProducerError::Lowering(format!(
                            "partial tuple field nulling in function '{}' has an invalid root slot",
                            function.name,
                        )));
                    };
                    program.tuples.get(id as usize)
                        .and_then(|tuple| tuple.elems.get(*field as usize))
                        .is_some_and(|scalar| scalar.is_move())
                }
                Stmt::NullStructField(slot, field) => {
                    let Some(Ty::Struct(id)) = function.slots.get(*slot as usize).copied() else {
                        return Err(ProducerError::Lowering(format!(
                            "partial struct field nulling in function '{}' has an invalid root slot",
                            function.name,
                        )));
                    };
                    program.structs.get(id as usize)
                        .and_then(|record| record.fields.get(*field as usize))
                        .is_some_and(|field| struct_field_nulling_type_is_valid(field.ty, &program.structs, &program.tuples, &program.enums, &program.tagged_types))
                }
                _ => continue,
            };
            if !valid {
                return Err(ProducerError::Lowering(format!(
                    "partial field nulling in function '{}' has an invalid field definition or type",
                    function.name,
                )));
            }
        }
    }
    Ok(())
}

pub fn template_piece_is_type_safe(
    program: &Program,
    function: &Function,
    piece: &crate::TemplatePiece,
) -> bool {
    let operand_ty = |operand| preflight_operand_ty(function, operand);
    match piece {
        crate::TemplatePiece::Static(_) | crate::TemplatePiece::PopComma => true,
        crate::TemplatePiece::IntHole(operand) => {
            matches!(operand_ty(operand), Some(Ty::Int(_)))
        }
        crate::TemplatePiece::StrHole(operand) => operand_ty(operand) == Some(Ty::Str),
        crate::TemplatePiece::CharHole(operand) => operand_ty(operand) == Some(Ty::Char),
        crate::TemplatePiece::JsonStrHole(operand) => operand_ty(operand) == Some(Ty::Str),
        crate::TemplatePiece::JsonDoc(operand) => operand_ty(operand) == Some(Ty::JsonDoc),
        crate::TemplatePiece::OwnedJsonRecords { value, plan } => {
            (match operand_ty(value) {
                Some(Ty::Struct(id)) => id == plan.root && matches!(value, Operand::BorrowedPlace(_)),
                Some(Ty::DynStructArray(id, align_sema::Layout::Aos)) => id == plan.root,
                _ => false,
            })
                && plan.owns_text()
                && align_sema::owned_json_graph_plan_v4(&program.structs, plan.root)
                    .is_ok_and(|rebuilt| rebuilt == *plan)
        }
        crate::TemplatePiece::BoolHole(operand) => operand_ty(operand) == Some(Ty::Bool),

        crate::TemplatePiece::FloatHole(operand) => {
            matches!(operand_ty(operand), Some(Ty::Float(_)))
        }
        crate::TemplatePiece::OptionField { opt, .. } => matches!(
            operand_ty(opt),
            Some(Ty::Option(payload))
                if matches!(
                    align_sema::scalar_to_ty(payload),
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Str
                )
        ),
        crate::TemplatePiece::OptionStructField { opt, struct_id, .. } => {
            program.structs.get(*struct_id as usize).is_some()
                && operand_ty(opt) == Some(Ty::Option(Scalar::Struct(*struct_id)))
        }
        crate::TemplatePiece::StructArrayField { array, struct_id } => {
            program.structs.get(*struct_id as usize).is_some()
                && operand_ty(array) == Some(Ty::DynStructArray(*struct_id, align_sema::Layout::Aos))
        }
        crate::TemplatePiece::ScalarArrayField { array, elem } => {
            operand_ty(array) == Some(Ty::DynArray(*elem))
                && align_sema::json_encode_array_element(*elem)
        }
        crate::TemplatePiece::UnionValue { value, enum_id } => {
            program.enums.get(*enum_id as usize).is_some()
                && operand_ty(value) == Some(Ty::Enum(*enum_id))
        }
    }
}

fn operands_match_modes(
    args: &[Operand],
    modes: &[align_ast::ParamMode],
    types: &[Ty],
    program: &Program,
) -> bool {
    args.len() == modes.len()
        && modes.len() == types.len()
        && args
            .iter()
            .zip(modes)
            .zip(types)
            .all(|((argument, mode), ty)| match (argument, mode) {
                (Operand::BorrowedPlace(place), align_ast::ParamMode::Borrow) => {
                    place.cleanup.is_none()
                }
                (Operand::BorrowedElementPlace(place), align_ast::ParamMode::Borrow) => {
                    // Caller-side element type versus callee-side parameter type: one source
                    // type can spell them with different monomorph ids.
                    // A boolean element is a byte, not a scalar borrow slot.
                    // A projected record field retains ordinary scalar storage.
                    place.base.cleanup.is_none()
                        && (place.element_ty != Ty::Bool || !place.field_path.is_empty())
                        && xml_source_ty_matches(program, place.element_ty, *ty)
                }
                (Operand::BorrowedFixedElementPlace(place), align_ast::ParamMode::Borrow) => {
                    place.cleanup.is_none() && xml_source_ty_matches(program, place.ty, *ty)
                }
                (Operand::BorrowedPlace(place), align_ast::ParamMode::BorrowMut) => {
                    let move_pointee = align_sema::needs_drop_flag(
                        *ty,
                        &program.structs,
                        &program.tuples,
                        &program.enums,
                        &program.tagged_types,
                    );
                    place.cleanup.is_some() == move_pointee
                        && (!move_pointee || place.path.is_empty())
                }
                (Operand::BorrowedPlace(place), align_ast::ParamMode::ByValue)
                    if place.cleanup.is_none()
                        && !align_sema::needs_drop_flag(
                            *ty,
                            &program.structs,
                            &program.tuples,
                            &program.enums,
                            &program.tagged_types,
                        ) =>
                {
                    true
                }
                (
                    Operand::BorrowedPlace(_)
                    | Operand::BorrowedElementPlace(_)
                    | Operand::BorrowedFixedElementPlace(_),
                    _,
                ) => false,
                (_, align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut) => false,
                _ => true,
            })
}

pub fn direct_operands_match_modes(
    target: &ProgramCall,
    args: &[Operand],
    modes: &[align_ast::ParamMode],
    types: &[Ty],
    program: &Program,
) -> bool {
    if operands_match_modes(args, modes, types, program) {
        return true;
    }
    if !matches!(target.as_str(), "pkg.template$write" | "pkg.template$raw")
        || args.len() != 2
        || modes
            != [
                align_ast::ParamMode::BorrowMut,
                align_ast::ParamMode::ByValue,
            ]
    {
        return false;
    }
    let Some(Ty::Resource(resource)) = types.first().copied() else {
        return false;
    };
    let projected = match &args[0] {
        Operand::BorrowedPlace(place) => !place.path.is_empty() && place.cleanup.is_some(),
        Operand::BorrowedFixedElementPlace(place) => {
            !place.path.is_empty() && place.cleanup.is_some()
        }
        _ => false,
    };
    projected
        && template_html_callable_resource_matches(program, resource)
        && operands_match_modes(&args[1..], &modes[1..], &types[1..], program)
}

fn math_operation_result(
    function: &Function,
    operation: hir::MathFn,
    input: Ty,
    operands: &[Operand],
) -> Option<Ty> {
    let types = operands
        .iter()
        .map(|operand| xml_operand_base_ty(function, operand))
        .collect::<Option<Vec<_>>>()?;
    if types.first() != Some(&input) {
        return None;
    }
    operation.result_type(&types)
}

pub fn direct_runtime_key_is_valid(key: RuntimeKey, args: &[Ty], ret: Ty, program: &Program) -> bool {
    let i64_ty = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    match key {
        RuntimeKey::Print => args.len() == 1 && matches!(args[0], Ty::Int(IntTy { signed: true, .. })) && ret == Ty::Unit,
        RuntimeKey::PrintU64 => args.len() == 1 && matches!(args[0], Ty::Int(IntTy { signed: false, .. })) && ret == Ty::Unit,
        RuntimeKey::PrintStr => args == [Ty::Str] && ret == Ty::Unit,
        RuntimeKey::PrintBool => args == [Ty::Bool] && ret == Ty::Unit,
        RuntimeKey::PrintChar => args == [Ty::Char] && ret == Ty::Unit,
        RuntimeKey::PrintF32 => {
            args == [Ty::Float(FloatTy { bits: 32 })] && ret == Ty::Unit
        }
        RuntimeKey::PrintF64 => {
            args == [Ty::Float(FloatTy { bits: 64 })] && ret == Ty::Unit
        }
        RuntimeKey::Hash64 => {
            args.len() == 1
                && matches!(args[0], Ty::Str | Ty::Slice(_))
                && ret
                    == Ty::Int(IntTy {
                        bits: 64,
                        signed: false,
                    })
        }
        RuntimeKey::Crc32 => {
            let u32_ty = Ty::Int(IntTy { bits: 32, signed: false });
            matches!(args, [Ty::Str | Ty::Slice(Scalar::Int(IntTy { bits: 8, signed: false })), previous] if *previous == u32_ty)
                && ret == u32_ty
        }
        RuntimeKey::Hash128 => args.len() == 1
            && matches!(args[0], Ty::Str | Ty::Slice(_))
            && matches!(ret, Ty::Tuple(id)
                if program.tuples.get(id as usize).is_some_and(|tuple| {
                    let u64_scalar = Scalar::Int(IntTy { bits: 64, signed: false });
                    tuple.elems.as_slice() == [u64_scalar, u64_scalar]
                })),
        RuntimeKey::ProcessExit => args == [i64_ty] && ret == Ty::Unit,
        RuntimeKey::ProcessAbort | RuntimeKey::DivFail => args.is_empty() && ret == Ty::Unit,
        RuntimeKey::BoundsFail | RuntimeKey::Utf8BoundaryFail | RuntimeKey::LenMismatchFail => {
            args == [i64_ty, i64_ty] && ret == Ty::Unit
        }
        RuntimeKey::RangeFail => args == [i64_ty, i64_ty, i64_ty] && ret == Ty::Unit,
        // The elements, and a column of what they are sorted by.
        RuntimeKey::SortByFloat | RuntimeKey::SortByInt | RuntimeKey::SortByText => {
            matches!(args, [Ty::DynArray(_) | Ty::DynStructArray(_, align_sema::Layout::Aos), Ty::DynArray(column)]
                if crate::runtime_sort_by(align_sema::scalar_to_ty(*column)) == Some((key, align_sema::scalar_to_ty(*column))))
                && ret == Ty::Unit
        }
        // Where the kept bytes go and from which place on, a block of them, which ones are kept, and how many it has.
        RuntimeKey::KeepBytes => {
            matches!(args, [Ty::Box(out), at, Ty::Box(values), Ty::Box(kept), count]
                if out == values && crate::keep::is_byte(align_sema::scalar_to_ty(*out)) && align_sema::scalar_to_ty(*kept) == crate::keep::KEPT
                    && *at == i64_ty && *count == i64_ty)
                && ret == i64_ty
        }
        RuntimeKey::SortF32 | RuntimeKey::SortF64
        | RuntimeKey::SortI16 | RuntimeKey::SortI32 | RuntimeKey::SortI64 | RuntimeKey::SortI8 | RuntimeKey::SortStr
        | RuntimeKey::SortU16 | RuntimeKey::SortU32 | RuntimeKey::SortU64 | RuntimeKey::SortU8 => {
            matches!(args, [Ty::Box(element), len] if *len == i64_ty && crate::runtime_sort(*element) == Some(key))
                && ret == Ty::Unit
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "producer_borrow_call_tests.rs"]
mod borrow_call_tests;

#[cfg(test)]
#[path = "producer_codec_tests.rs"]
mod codec_tests;

#[cfg(test)]
#[path = "producer_copy_tests.rs"]
mod copy_tests;

#[cfg(test)]
#[path = "producer_subslice_tests.rs"]
mod subslice_tests;

#[cfg(test)]
mod tests {
    use super::*;

    type NodeStates = (HashMap<XmlAccessNode, XmlProducerState>, HashSet<XmlAccessNode>);

    fn solve_by_node(equations: &HashMap<XmlAccessNode, XmlAccessEquation>) -> NodeStates {
        let states = solve_xml_access_states(equations);
        let values = states.iter().filter_map(|(node, state, _)| Some(((*node).clone(), (*state)?))).collect();
        (values, states.into_iter().filter(|(_, _, invalid)| *invalid).map(|(node, ..)| node.clone()).collect())
    }

    #[test]
    fn producer_query_cache_preserves_complete_results() -> Result<(), Box<dyn std::error::Error>> {
        let source = "fn conditional(flag: bool) -> Option<string> { mut value: Option<string> := None; if flag { value = Some(\"x\".clone()) }; return value }\nPair { left: string, right: string }\nfn joined(flag: bool, first: Pair, second: Pair) -> Pair { mut value := first; mut i := 0; loop { if i == 3 { break }; if flag { value = Pair { left: \"x\".clone(), right: \"y\".clone() } }; i = i + 1 }; if flag { value = second }; return value }\nfn guarded(flag: bool) -> i64 { match conditional(flag) { Some(item) => item.len(), None => 0 } }\nfn main() -> i32 = 0\n";
        let mut diagnostics = align_diag::Diagnostics::new();
        let ast = align_parser::parse_file(align_lexer::tokenize(0, source, &mut diagnostics), &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let program = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
        let contracts = program.fns.iter().map(|function| function.name.clone()).collect();
        let mut observed = Vec::new();
        for name in ["conditional", "guarded", "joined"] {
          for corruption in 0..3 {
            let mut function = program.fns.iter().find(|function| function.name.as_str() == name).ok_or("query fixture")?.clone();
            let target = function.value_tys.iter().position(|ty| *ty == Ty::String).ok_or("owned string")?;
            for statement in function.blocks.iter_mut().flat_map(|block| &mut block.stmts) {
                if let Stmt::Let(id, value) = statement
                    && usize::try_from(*id)? == target && corruption == 1 {
                    *value = Rvalue::Use(Operand::Value(*id)); // An uninitialized self-cycle.
                }
            }
            if corruption == 2 {
                for block in &mut function.blocks {
                    block.stmts.retain(|statement| !matches!(statement, Stmt::Let(id, _) if *id as usize == target));
                }
            }
            let mut definitions = vec![None; function.value_tys.len()];
            let mut counts = vec![0; function.value_tys.len()];
            let mut stores = XmlSlotStores {
                roots: vec![Vec::new(); function.slots.len()], fields: vec![Vec::new(); function.slots.len()],
                elements: vec![Vec::new(); function.slots.len()], element_fields: vec![Vec::new(); function.slots.len()],
                constant_elements: vec![Vec::new(); function.slots.len()], producers: vec![Vec::new(); function.slots.len()],
            };
            for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
                match statement {
                    Stmt::Let(id, value) => { definitions[*id as usize] = Some(value); counts[*id as usize] += 1; }
                    Stmt::Store(slot, value) => stores.roots[*slot as usize].push(value),
                    _ => {}
                }
            }
            let graph = ValidatedProducerGraph {
                access_cache: std::cell::RefCell::new(XmlAccessCache::default()),
                leaf_paths: std::cell::RefCell::default(),
                function: &function, program: &program, local_contracts: &contracts, value_definitions: &definitions,
                auxiliary_value_definitions: &vec![None; counts.len()], duplicate_values: &vec![false; counts.len()],
                slot_stores: &stores, primary_definitions: &counts, auxiliary_definitions: &vec![0; counts.len()],
            };
            let mut queries = Vec::new();
            for (id, ty) in function.value_tys.iter().enumerate() {
                let operand = Operand::Value(u32::try_from(id)?);
                queries.push((operand.clone(), *ty, Vec::new()));
                for (selected, path) in xml_owned_leaf_paths(&program, *ty).ok_or("leaf paths")? {
                    queries.push((operand.clone(), selected, path));
                }
            }
            for reverse in [false, true] {
                if reverse { queries.reverse(); }
                graph.access_cache.replace(XmlAccessCache::default());
                for (operand, selected, path) in &queries {
                    let mut cold = XmlAccessAnalyzer::new(&graph);
                    cold.expands_whole_checks = true;
                    let root = cold.source(operand, *selected, path.clone());
                    let expected = cold.build(root, None);
                    observed.push(expected);
                    assert_eq!(xml_operand_path_access(&graph, operand, *selected, path.clone()), expected,
                        "{name}/{corruption}/{reverse}: {operand:?} {path:?}");
                }
                let completed = graph.access_cache.borrow().solved_nodes;
                assert!(completed > 0);
                for _ in 0..4 {
                    for (operand, selected, path) in queries.iter().rev() {
                        let state = xml_operand_path_access(&graph, operand, *selected, path.clone());
                        let mut cold = XmlAccessAnalyzer::new(&graph);
                    cold.expands_whole_checks = true;
                        let root = cold.source(operand, *selected, path.clone());
                        assert_eq!(state, cold.build(root, None));
                        // A warm exact node must not bypass the query's selected type or path.
                        let wrong = if *selected == Ty::Raw { Ty::Bool } else { Ty::Raw };
                        assert_eq!(xml_operand_path_access(&graph, operand, wrong, path.clone()), XmlProducerState::Invalid);
                        assert_eq!(xml_operand_path_access(&graph, operand, *selected,
                            vec![XmlAccessPathSegment::StructField(u32::MAX)]), XmlProducerState::Invalid);
                    }
                }
                assert_eq!(graph.access_cache.borrow().solved_nodes, completed, "warm queries rebuilt an equation graph");
                // Node kind is semantic identity. A cached Value/Slot never answers a Capture/Buffer query.
                for node in [XmlAccessNode::Value(u32::try_from(target)?, vec![]),
                    XmlAccessNode::CaptureValue(u32::try_from(target)?, vec![]),
                    XmlAccessNode::BufferValue(u32::try_from(target)?, vec![])] {
                    let mut cold = XmlAccessAnalyzer::new(&graph);
                    cold.expands_whole_checks = true;
                    let root = cold.queue(node.clone());
                    let expected = cold.build(root, None);
                    let mut warm = XmlAccessAnalyzer::new(&graph);
                    let root = warm.queue(node);
                    assert_eq!(warm.build(root, Some(&graph.access_cache)), expected);
                }
            }
          }
        }
        assert!(observed.contains(&XmlProducerState::Absent));
        assert!(observed.iter().any(|state| matches!(state, XmlProducerState::MaybeAbsent(_))));
        assert!(observed.contains(&XmlProducerState::Invalid));
        Ok(())
    }

    /// Every equation of one slot needs the whole check of every store. More queried
    /// fields must not build those checks again, nor hide one operand that fails.
    #[test]
    fn whole_checks_are_built_once_per_stored_operand() -> Result<(), Box<dyn std::error::Error>> {
        let fields = |of: &dyn Fn(u32) -> String| (0..24).map(of).collect::<Vec<_>>().join(", ");
        let source = format!(
            "Wide {{ {} }}\nfn pick(flag: bool, first: Wide, second: Wide) -> Wide {{ mut value := first; if flag {{ value = second }} else {{ value = Wide {{ {} }} }}; return value }}\nfn main() -> i32 = 0\n",
            fields(&|field| format!("f{field}: string")), fields(&|field| format!("f{field}: \"x\".clone()")));
        let mut diagnostics = align_diag::Diagnostics::new();
        let ast = align_parser::parse_file(align_lexer::tokenize(0, &source, &mut diagnostics), &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let program = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
        for corruption in ["none", "unreadable argument", "missing field"] {
            let mut function = program.fns.iter().find(|function| function.name.as_str() == "pick").ok_or("pick")?.clone();
            if corruption == "unreadable argument" { function.param_modes[2] = align_ast::ParamMode::Out; }
            let mut definitions = vec![None; function.value_tys.len()];
            let mut counts = vec![0; function.value_tys.len()];
            let mut stores = XmlSlotStores {
                roots: vec![Vec::new(); function.slots.len()], fields: vec![Vec::new(); function.slots.len()],
                elements: vec![Vec::new(); function.slots.len()], element_fields: vec![Vec::new(); function.slots.len()],
                constant_elements: vec![Vec::new(); function.slots.len()], producers: vec![Vec::new(); function.slots.len()],
            };
            for statement in function.blocks.iter().flat_map(|block| &block.stmts) {
                match statement {
                    Stmt::Let(id, value) => { definitions[*id as usize] = Some(value); counts[*id as usize] += 1; }
                    Stmt::Store(slot, value) => stores.roots[*slot as usize].push(value),
                    Stmt::StoreField(_, path, _) if corruption == "missing field" && path == &[23] => {}
                    Stmt::StoreField(slot, path, value) => stores.fields[*slot as usize].push((path, value)),
                    _ => {}
                }
            }
            let contracts = HashSet::default();
            let graph = ValidatedProducerGraph {
                access_cache: std::cell::RefCell::default(), leaf_paths: std::cell::RefCell::default(),
                function: &function, program: &program, local_contracts: &contracts, value_definitions: &definitions,
                auxiliary_value_definitions: &vec![None; counts.len()], duplicate_values: &vec![false; counts.len()],
                slot_stores: &stores, primary_definitions: &counts, auxiliary_definitions: &vec![0; counts.len()],
            };
            let joined = (0..function.slots.len()).find(|slot| stores.roots[*slot].len() == 3).ok_or("joined slot")?;
            let (mut valid, mut largest) = (0, 0);
            for slot in (0..function.slots.len()).filter(|slot| function.slots[*slot] == function.slots[joined]) {
                let slot = u32::try_from(slot)?;
                // One analysis builds the check of each stored operand once, not once per leaf.
                graph.access_cache.replace(XmlAccessCache::default());
                let mut single = XmlAccessAnalyzer::new(&graph);
                let root = single.queue(XmlAccessNode::Slot(slot, vec![XmlAccessPathSegment::StructField(0)]));
                single.build(root, None);
                let work = graph.access_cache.take();
                largest = largest.max(work.distinct_whole_checks);
                assert_eq!(work.whole_builds, work.distinct_whole_checks, "{corruption}: slot {slot}");
                let mut built = Vec::new();
                for field in 0..24 {
                    let path = vec![XmlAccessPathSegment::StructField(field)];
                    let state = xml_slot_path_access(&graph, slot, Ty::String, path.clone());
                    built.push(graph.access_cache.borrow().whole_builds);
                    let mut reference = XmlAccessAnalyzer::new(&graph);
                    reference.expands_whole_checks = true;
                    let root = reference.queue(XmlAccessNode::Slot(slot, path));
                    assert_eq!(state, reference.build(root, None), "{corruption}: slot {slot} field {field}");
                    graph.access_cache.borrow_mut().whole_builds = built.last().copied().unwrap_or(0);
                    if slot as usize == joined { valid += usize::from(state != XmlProducerState::Invalid); }
                }
                if corruption == "none" { assert_eq!(built.first(), built.last(), "slot {slot}: {built:?}"); }
            }
            assert!(largest >= 24, "{largest}");
            assert_eq!(valid, if corruption == "none" { 24 } else { 0 }, "{corruption}");
        }
        Ok(())
    }

    /// Shared whole checks and the same checks repeated input by input have one solution.
    #[test]
    fn shared_whole_checks_solve_like_repeated_checks() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = |limit: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            u32::try_from(state >> 33).unwrap_or(0) % limit
        };
        let accesses = [XmlAccessProvenance::Owned, XmlAccessProvenance::Shared, XmlAccessProvenance::Exclusive,
            XmlAccessProvenance::Owned, XmlAccessProvenance::Shared, XmlAccessProvenance::Exclusive,
            XmlAccessProvenance::Mixed, XmlAccessProvenance::Unreadable];
        let (mut valid, mut rejected) = (0, 0);
        for _ in 0..20_000 {
            let count = 4 + below(8);
            // An unreadable value behind a read-only edge is not monotone, so an artificial cycle
            // of them has no unique solution to compare. Only acyclic graphs contain them.
            let acyclic = below(2) == 0;
            let grouped = if acyclic { count / 2 } else { count };
            let node = |id: u32| XmlAccessNode::Value(id, Vec::new());
            let groups = (0..1 + below(3))
                .map(|_| (0..below(5)).map(|_| node(below(grouped))).collect::<Rc<[_]>>())
                .collect::<Vec<_>>();
            let mut shared = HashMap::default();
            let mut repeated = HashMap::default();
            for id in 0..count {
                // An input past `count` or before the first node has no equation.
                let inputs = if acyclic { id } else { count };
                let mut input = || node(if inputs == 0 || below(40) == 0 { count } else { below(inputs) });
                let edges = [0, 1].map(|_| [input(), input()]);
                let checked = input();
                let build = |checks, whole_checks, facts: &[u32; 7], dependencies: &[Vec<XmlAccessNode>; 2], seed_inputs| XmlAccessEquation {
                    requires_inputs: facts[0] < 3,
                    seed_inputs,
                    copied_bits: facts[1] == 0,
                    seed: accesses.get(facts[2] as usize).copied(),
                    dependencies: dependencies[0].clone(),
                    read_dependencies: dependencies[1].clone(),
                    checks,
                    whole_checks,
                    invalid: facts[3] == 0,
                    absent: facts[4] == 0,
                    require_present: facts[5] == 0,
                    guarded_absence: facts[6] == 0,
                };
                let facts = [below(6), below(6), below(if acyclic { 10 } else { 9 }), below(60), below(9), below(6), below(2)];
                let facts = if !acyclic && facts[2] == 7 { [facts[0], facts[1], 8, facts[3], facts[4], facts[5], facts[6]] } else { facts };
                let dependencies = edges.map(|edge| edge.into_iter().take(below(3) as usize).collect::<Vec<_>>());
                let checks = (0..below(2)).map(|_| (checked.clone(), OperandRequirement::READ)).collect::<Vec<_>>();
                let whole = groups.iter().filter(|_| (!acyclic || id >= grouped) && below(3) == 0).cloned().collect::<Vec<_>>();
                let seed_inputs = (below(4) == 0).then(|| {
                    // Alternatives of a slot each cover a part of its checks, but only whole groups.
                    (0..1 + below(3)).map(|_| {
                        let mut part = build(checks.clone(), whole.clone(), &facts, &dependencies, None);
                        part.checks.retain(|_| below(3) != 0);
                        part.whole_checks.retain(|_| below(3) != 0);
                        part.checked_inputs(0, 0)
                    }).collect()
                });
                let mut expanded = checks.clone();
                expanded.extend(whole.iter().flat_map(|group| group.iter()).map(|input| (input.clone(), OperandRequirement::READ)));
                shared.insert(node(id), build(checks, whole, &facts, &dependencies, seed_inputs.clone()));
                repeated.insert(node(id), build(expanded, Vec::new(), &facts, &dependencies, seed_inputs));
            }
            let expected = solve_by_node(&repeated);
            assert_eq!(solve_by_node(&shared), expected, "{shared:?}");
            rejected += expected.1.len();
            valid += repeated.len() - expected.1.len();
        }
        assert!(valid > 10_000 && rejected > 10_000, "{valid} valid, {rejected} rejected");
    }

    #[test]
    fn builder_reservation_live_boolean_edges() -> Result<(), Box<dyn std::error::Error>> {
        fn lower(source: &str) -> Result<Program, Box<dyn std::error::Error>> {
            let mut diagnostics = align_diag::Diagnostics::new();
            let ast = align_parser::parse_file(align_lexer::tokenize(0, source, &mut diagnostics), &mut diagnostics);
            let hir = align_sema::check_file(&ast, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
            Ok(crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?)
        }
        for (setup, getter) in [
            ("b := builder(); b.write(\"x\")", "b.bytes().len()"),
            ("mut b: array_builder<i64> := array_builder(); b.push(7)", "b[0]"),
        ] {
            for backedge in [false, true] {
                let body = if backedge {
                    format!("{setup}; mut active := true; mut result := 0; loop {{ if active {{ result = {getter}; active = false }} else {{ break }} }}; result")
                } else { format!("{setup}; {getter}") };
                let program = lower(&format!("fn query() -> i64 {{ {body} }}\nfn main() {{ value := query() }}"))?;
                let contracts = program.fns.iter().map(|function| function.name.clone()).collect();
                let base = program.fns.iter().find(|function| function.name.as_str() == "query").ok_or("query")?;
                for frozen in [false, true] {
                    let mut function = base.clone();
                    let (block_index, index, snapshot) = function.blocks.iter().enumerate().find_map(|(bi, block)|
                        block.stmts.iter().enumerate().find_map(|(si, statement)| match statement {
                            Stmt::Let(_, Rvalue::BuilderBytes(Operand::Value(owner)))
                            | Stmt::Let(_, Rvalue::ArrayBuilderRead { builder: Operand::Value(owner), .. }) => Some((bi, si, *owner)),
                            _ => None,
                        })).ok_or("getter")?;
                    let owner_slot = function.blocks.iter().flat_map(|block| &block.stmts).find_map(|statement| match statement {
                        Stmt::Let(id, Rvalue::Load(slot)) if *id == snapshot => Some(*slot), _ => None,
                    }).ok_or("owner")?;
                    if backedge {
                        // The Boolean slot must survive the backedge so this retired owner is
                        // never read on a second iteration. Remove its later redundant cleanup.
                        for block in &mut function.blocks {
                            block.stmts.retain(|statement| !matches!(statement, Stmt::Drop(slot) if *slot == owner_slot));
                        }
                        function.blocks[block_index].stmts.insert(index + 1, Stmt::Drop(owner_slot));
                    } else {
                        let source_slot = u32::try_from(function.slots.len())?;
                        let saved_slot = source_slot + 1;
                        function.slots.extend([Ty::Bool; 2]);
                        function.slot_align.extend([None; 2]);
                        let saved_value = u32::try_from(function.value_tys.len())?;
                        let condition = saved_value + 1;
                        function.value_tys.extend([Ty::Bool; 2]);
                        let entry = u32::try_from(function.blocks.len())?;
                        let drop_block = entry + 1;
                        let continuation = entry + 2;
                        let tail = function.blocks[block_index].stmts.split_off(index);
                        let term = function.blocks[block_index].term.clone();
                        function.blocks[block_index].stmts.extend([
                            Stmt::Store(saved_slot, Operand::Value(saved_value)),
                            Stmt::Let(condition, Rvalue::Load(saved_slot)),
                        ]);
                        function.blocks[block_index].term = Term::Branch(Operand::Value(condition), drop_block, continuation);
                        function.blocks.extend([
                            Block { id: entry, stmt_lines: Vec::new(), stmts: vec![
                                Stmt::Store(source_slot, Operand::Const(Const::Bool(frozen))),
                                Stmt::Let(saved_value, Rvalue::Load(source_slot)),
                                Stmt::Store(source_slot, Operand::Const(Const::Bool(!frozen))),
                            ], term: Term::Goto(function.entry) },
                            Block { id: drop_block, stmt_lines: Vec::new(), stmts: vec![Stmt::Drop(owner_slot)], term: Term::Goto(continuation) },
                            Block { id: continuation, stmt_lines: Vec::new(), stmts: tail, term },
                        ]);
                        function.entry = entry;
                    }
                    for project in [false, true] {
                        assert_eq!(validate_builder_read_reservations(&program, &function, &contracts, project).is_ok(), backedge || !frozen,
                            "backedge={backedge} frozen={frozen} project={project}");
                    }
                    if backedge { break; }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn builder_reservation_live_state_work() -> Result<(), Box<dyn std::error::Error>> {
        for text in [false, true] {
          for dead_slots in [false, true] {
            for branches in [0, 3, 6, 9] {
                let noise = if dead_slots {
                    (0..branches).map(|id| format!("mut choice{id} := false; if flag {{ choice{id} = true }}; print(choice{id});\n")).collect::<String>()
                } else { "if flag { choice = true }; print(choice); choice = false;\n".repeat(branches) };
                let body = if text {
                    format!("b := builder(); b.write(\"x\"); mut choice := false; {noise} b.bytes().len()")
                } else {
                    // The getter's owner SSA must survive all index-expression branches.
                    format!("mut b: array_builder<i64> := array_builder(); b.push(7); b[{{ mut choice := false; {noise} 0 }}]")
                };
                let source = format!("fn run(flag: bool) -> i64 {{ {body} }}\nfn main() {{ value := run(true) }}\n");
                let mut diagnostics = align_diag::Diagnostics::new();
                let ast = align_parser::parse_file(align_lexer::tokenize(0, &source, &mut diagnostics), &mut diagnostics);
                let hir = align_sema::check_file(&ast, &mut diagnostics);
                assert!(!diagnostics.has_errors(), "{source}\n{:?}", diagnostics.iter().collect::<Vec<_>>());
                let program = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
                let contracts = program.fns.iter().map(|function| function.name.clone()).collect();
                let function = program.fns.iter().find(|function| function.name.as_str() == "run").ok_or("run fixture")?;
                let projected = validate_builder_read_reservations(&program, function, &contracts, true)?;
                let historical = validate_builder_read_reservations(&program, function, &contracts, false)?;
                assert!(projected <= function.blocks.len() * 4, "{text}/{branches}: {projected} visits for {} blocks", function.blocks.len());
                if branches == 9 { assert!(historical > projected * 8, "dead histories must distinguish the old work: {historical} vs {projected}"); }

                // Retiring a live snapshot between its Load and getter must fail with either
                // inventory. Forgetting historical booleans must not forget this live alias.
                let mut stale = function.clone();
                let mut changed = false;
                for block in &mut stale.blocks {
                    if let Some(index) = block.stmts.iter().position(|statement| matches!(statement,
                        Stmt::Let(_, Rvalue::ArrayBuilderRead { .. } | Rvalue::BuilderBytes(_)))) {
                        let Stmt::Let(_, value) = &block.stmts[index] else { return Err("getter statement".into()); };
                        let (_, owner) = builder_read_action(value).ok_or("getter action")?;
                        block.stmts.insert(index, Stmt::DropValue(owner.clone()));
                        changed = true;
                        break;
                    }
                }
                assert!(changed);
                for project in [false, true] {
                    assert!(validate_builder_read_reservations(&program, &stale, &contracts, project).is_err());
                }
            }
          }
        }
        Ok(())
    }

    #[test]
    fn producer_json_owned_root_output() -> Result<(), Box<dyn std::error::Error>> {
        for mixed in [false, true] {
        for root in ["Owned", "array<Owned>"] {
            let source = format!("import core.json\nOwned {{text:string}}\nfn decode(input:str)->Result<{root},Error> = json.decode(input)\n");
            let source = if mixed { source.replace("text:string", "text:string,borrowed:str,tags:array<str>") } else { source };
            let mut diagnostics = align_diag::Diagnostics::new();
            let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
            let ast = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&ast, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
            let base = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
            let defined = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
            validate_mir_producers(&base)?;
            validate_partition_resource_rvalues(&base, &defined)?;
            if mixed {
                // Query exact selected storage from a real lowered decoder. Aggregate ownership
                // must not promote a direct or indexed Str; array spines still own their buffer.
                let function = base.fns.iter().find(|f| f.name.as_str() == "decode").ok_or("decode fixture")?;
                let mut definitions = vec![None; function.value_tys.len()];
                let mut counts = vec![0; function.value_tys.len()];
                let mut stores = XmlSlotStores {
                    roots: vec![Vec::new(); function.slots.len()], fields: vec![Vec::new(); function.slots.len()],
                    elements: vec![Vec::new(); function.slots.len()], element_fields: vec![Vec::new(); function.slots.len()],
                    constant_elements: vec![Vec::new(); function.slots.len()], producers: vec![Vec::new(); function.slots.len()],
                };
                let mut output = None;
                for stmt in function.blocks.iter().flat_map(|block| &block.stmts) {
                    match stmt {
                        Stmt::Let(value, rvalue) => {
                            definitions[*value as usize] = Some(rvalue);
                            counts[*value as usize] += 1;
                            if let Rvalue::JsonOwnedDecode { out, .. } = rvalue {
                                output = Some(*out);
                                stores.producers[*out as usize].push((*value, rvalue));
                            }
                        }
                        Stmt::Store(slot, value) => stores.roots[*slot as usize].push(value),
                        _ => {}
                    }
                }
                let graph = ValidatedProducerGraph {
                access_cache: std::cell::RefCell::new(XmlAccessCache::default()),
            leaf_paths: std::cell::RefCell::default(),
                    function, program: &base, local_contracts: &HashSet::default(), value_definitions: &definitions,
                    auxiliary_value_definitions: &vec![None; counts.len()], duplicate_values: &vec![false; counts.len()],
                    slot_stores: &stores, primary_definitions: &counts, auxiliary_definitions: &vec![0; counts.len()],
                };
                for (ty, mut path, access) in [
                    (Ty::String, vec![XmlAccessPathSegment::StructField(0)], XmlAccessProvenance::Owned),
                    (Ty::Str, vec![XmlAccessPathSegment::StructField(1)], XmlAccessProvenance::Shared),
                    (Ty::DynArray(Scalar::Str), vec![XmlAccessPathSegment::StructField(2)], XmlAccessProvenance::Owned),
                    (Ty::Str, vec![XmlAccessPathSegment::StructField(2), XmlAccessPathSegment::Element], XmlAccessProvenance::Shared),
                ] {
                    if root.starts_with("array") { path.insert(0, XmlAccessPathSegment::Element); }
                    assert_eq!(xml_slot_path_access(&graph, output.ok_or("output")?, ty, path), XmlProducerState::Present(access));
                }
            }
            for mutation in 0..10 {
                let mut malformed = base.clone();
                let function = malformed.fns.iter_mut().find(|f| f.name.as_str() == "decode").ok_or("decode fixture")?;
                let operation = function.blocks.iter_mut().flat_map(|b| &mut b.stmts).find_map(|s| {
                    if let Stmt::Let(_, r @ Rvalue::JsonOwnedDecode { .. }) = s { Some(r) } else { None }
                }).ok_or("owned operation")?;
                let Rvalue::JsonOwnedDecode { root_kind, plan, input, out, arena } = operation else { return Err("owned fixture".into()); };
                match mutation {
                    0 => *root_kind = match root_kind {
                        hir::JsonOwnedRoot::Record => hir::JsonOwnedRoot::Array,
                        hir::JsonOwnedRoot::Array => hir::JsonOwnedRoot::Record,
                    },
                    1 => plan.root = u32::MAX,
                    2 => plan.records.clear(),
                    3 => *out = u32::MAX,
                    4 => *input = Operand::Const(Const::Bool(true)),
                    5 => *function.slots.get_mut(usize::try_from(*out)?).ok_or("output slot")? = Ty::DynArray(Scalar::Bool),
                    7 => *arena = Some(Operand::Const(Const::Bool(true))),
                    8 => *arena = Some(Operand::Value(u32::MAX)),
                    9 => {
                        // Canonical layout alone cannot select the owning route without string.
                        malformed.structs.get_mut(usize::try_from(plan.root)?).ok_or("root")?
                            .fields.get_mut(0).ok_or("field")?.ty = Ty::Str;
                        plan.records.get_mut(0).ok_or("graph record")?.fields.get_mut(0).ok_or("graph field")?.ty = Ty::Str;
                    }
                    _ => plan.records.get_mut(0).ok_or("graph record")?.fields.get_mut(0).ok_or("graph field")?.ty = Ty::Str,
                }
                assert!(validate_mir_producers(&malformed).is_err(), "{root}: mutation {mutation}");
                assert!(validate_partition_resource_rvalues(&malformed, &defined).is_err(), "{root}: partition mutation {mutation}");
            }
        }
        }
        Ok(())
    }

    #[test]
    fn producer_mixed_json_arena_is_current_on_every_cfg_path() -> Result<(), Box<dyn std::error::Error>> {
        for root in ["Mixed", "array<Mixed>", "array<str>"] {
            let source = format!("import core.json\nMixed {{owned:string,text:str}}\nfn probe(input:str)->Result<string,Error> {{ arena outer {{ arena inner {{ value:{root}:=json.decode(input)?;return json.encode(value) }} }} }}\nfn main()->i32=0\n");
            let mut diagnostics = align_diag::Diagnostics::new();
            let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
            let ast = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&ast, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
            let base = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
            let defined = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
            let peer_only = base.fns.iter().filter(|f| f.name.as_str() == "main").map(|f| f.name.clone()).collect::<BTreeSet<_>>();
            for mutation in 0..6 {
                let mut malformed = base.clone();
                let function = malformed.fns.iter_mut().find(|f| f.name.as_str() == "probe").ok_or("probe fixture")?;
                let arenas = function.blocks.iter().flat_map(|b| &b.stmts).filter_map(|stmt|
                    if let Stmt::Let(value, Rvalue::ArenaBegin) = stmt { Some(*value) } else { None }
                ).collect::<Vec<_>>();
                assert_eq!(arenas.len(), 2);
                let (block, statement) = function.blocks.iter().enumerate().find_map(|(b, block)|
                    block.stmts.iter().position(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::JsonOwnedDecode { .. } | Rvalue::JsonDecodeArray { .. }))).map(|s| (b, s))
                ).ok_or("decode fixture")?;
                if mutation == 5 {
                    function.blocks[block].stmts.insert(statement, Stmt::ArenaEnd(Operand::Value(arenas[1])));
                } else {
                    let Stmt::Let(_, Rvalue::JsonOwnedDecode { arena, .. } | Rvalue::JsonDecodeArray { arena, .. }) = &mut function.blocks[block].stmts[statement] else { return Err("decode shape".into()); };
                    *arena = match mutation {
                        0 => None,
                        1 => Some(Operand::Const(Const::Bool(true))),
                        2 => Some(Operand::Value(u32::MAX)),
                        3 => Some(Operand::Value(arenas[0])),
                        _ => Some(Operand::Arg(0)),
                    };
                }
                assert!(validate_mir_producers(&malformed).is_err(), "{root}/{mutation}");
                for definitions in [&defined, &peer_only] {
                    assert!(validate_partition_resource_rvalues(&malformed, definitions).is_err(), "{root}/{mutation}: partition");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn producer_json_string_output() -> Result<(), Box<dyn std::error::Error>> {
        let source = "import core.json\nfn decode(input:str)->Result<string,Error> = json.decode(input)\n";
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let base = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
        let defined = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
        validate_mir_producers(&base)?;
        validate_partition_resource_rvalues(&base, &defined)?;
        for mutation in 0..5 {
            let mut malformed = base.clone();
            let function = malformed.fns.iter_mut().find(|f| f.name.as_str() == "decode").ok_or("decode fixture")?;
            let operation = function.blocks.iter_mut().flat_map(|b| &mut b.stmts).find_map(|s| {
                if let Stmt::Let(_, r @ Rvalue::JsonDecodeScalar { .. }) = s { Some(r) } else { None }
            }).ok_or("string operation")?;
            let Rvalue::JsonDecodeScalar { scalar: elem, input, out } = operation else { return Err("string fixture".into()); };
            match mutation {
                0 => *elem = Ty::Str,
                1 => *elem = Ty::Bool,
                2 => *out = u32::MAX,
                3 => *input = Operand::Const(Const::Bool(true)),
                _ => *function.slots.get_mut(usize::try_from(*out)?).ok_or("output slot")? = Ty::Bool,
            }
            assert!(validate_mir_producers(&malformed).is_err(), "mutation {mutation}");
            assert!(validate_partition_resource_rvalues(&malformed, &defined).is_err(), "partition mutation {mutation}");
        }
        Ok(())
    }

    #[test]
    fn fused_soa_group_producer_rejects_substituted_metadata_and_outputs() -> Result<(), Box<dyn std::error::Error>> {
        for field in ["name","k"] {
            let source = format!("Row {{ flag:bool, name:str, k:i64, v:i64 }}\nfn group(s:soa<Row>)->i64 {{g:=s.group_by(.{field}).agg(sum(.v),count());return g.1.len()}}\nfn main() {{}}\n");
            let mut diags = align_diag::Diagnostics::new();
            let ast = align_parser::parse_file(align_lexer::tokenize(0, &source, &mut diags), &mut diags);
            let hir = align_sema::check_file(&ast, &mut diags);
            assert!(!diags.has_errors(), "{:?}", diags.iter().collect::<Vec<_>>());
            let base = crate::lower_program_checked(&hir, false, None).map_err(|e| format!("{e:?}"))?;
            let scope = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
            validate_partition_resource_rvalues(&base, &scope)?;
            for mutation in 0..17 {
                let mut program = base.clone();
                let f = program.fns.iter_mut().find(|f| f.name.as_str() == "group").ok_or("missing group")?;
                let (bb, pos) = f.blocks.iter().enumerate().find_map(|(id, b)| b.stmts.iter().position(|s|
                    matches!(s, Stmt::Let(_, Rvalue::GroupAggMultiCols { .. }))).map(|pos| (id,pos))).ok_or("missing fused call")?;
                let Stmt::Let(result, Rvalue::GroupAggMultiCols { base, struct_id, key_field, aggs }) =
                    &mut f.blocks[bb].stmts[pos] else { return Err("operation".into()); };
                let slot = *base;
                match mutation {
                    0 => *struct_id = u32::MAX,
                    1 => *key_field = 0,
                    2 => aggs[0].1 = Some(1),
                    3 => aggs[1].1 = Some(3),
                    4 => aggs.clear(),
                    5 => *base = u32::MAX,
                    6 => f.value_tys[*result as usize] = Ty::Bool,
                    7 => {
                        let duplicate = f.blocks[bb].stmts[pos].clone();
                        f.blocks[bb].stmts.insert(pos, duplicate);
                    }
                    8 => {
                        let store = f.blocks[bb].stmts.iter().position(|s| matches!(s, Stmt::Store(dst, _) if *dst == slot)).ok_or("param init")?;
                        let init = f.blocks[bb].stmts.remove(store);
                        f.blocks[bb].stmts.insert(pos, init);
                    }
                    9 => {
                        let v = u32::try_from(f.value_tys.len())?;
                        f.value_tys.push(f.slots[slot as usize]);
                        let store = f.blocks[bb].stmts.iter_mut().find(|s| matches!(s, Stmt::Store(dst, _) if *dst == slot)).ok_or("param init")?;
                        *store = Stmt::Store(slot, Operand::Value(v));
                        f.blocks[bb].stmts.insert(pos+1, Stmt::Let(v, Rvalue::Use(Operand::Arg(0))));
                    }
                    10 => {
                        // The join has a typed source writer on only one of two incoming paths.
                        let store = f.blocks[bb].stmts.iter().position(|s| matches!(s, Stmt::Store(dst, _) if *dst == slot)).ok_or("param init")?;
                        let init = f.blocks[bb].stmts.remove(store);
                        let yes = u32::try_from(f.blocks.len())?;
                        let join = yes + 1;
                        let tail = f.blocks[bb].stmts.split_off(store);
                        let term = std::mem::replace(&mut f.blocks[bb].term, Term::Branch(Operand::Const(Const::Bool(true)), yes, join));
                        f.blocks.push(crate::Block { id: yes, stmts: vec![init], stmt_lines: vec![], term: Term::Goto(join) });
                        f.blocks.push(crate::Block { id: join, stmts: tail, stmt_lines: vec![], term });
                    }
                    11 => { f.param_modes[0] = align_ast::ParamMode::Out; }
                    16 => {
                        let c = u32::try_from(f.value_tys.len())?;
                        let row = *struct_id;
                        let it = IntTy {bits:64,signed:true};
                        let base_ty = f.slots[slot as usize];
                        f.value_tys.extend([Ty::Slice(Scalar::Int(it)),Ty::Int(it),Ty::Bool,base_ty]);
                        let store = f.blocks[bb].stmts.iter().position(|s| matches!(s,Stmt::Store(dst,_) if *dst == slot)).ok_or("parameter")?;
                        f.blocks[bb].stmts.splice(store..=store, [
                            Stmt::Let(c, Rvalue::SoaColumn {base:slot,struct_id:row,field:2}),
                            Stmt::Let(c+1, Rvalue::SliceLen(Operand::Value(c))),
                            Stmt::Let(c+2, Rvalue::Bin(align_ast::BinOp::Gt,Operand::Value(c+1),Operand::Const(Const::Int(0,Ty::Int(it))))),
                            Stmt::Let(c+3, Rvalue::Select {cond: Operand::Value(c+2),a:Operand::Arg(0),b:Operand::Arg(0)}),
                            Stmt::Store(slot,Operand::Value(c+3)),
                        ]);
                    }
                    15 => {
                        let Ty::Soa(row) = f.slots[slot as usize] else { return Err("source type".into()); };
                        let wrapper = Ty::Option(Scalar::Soa(row));
                        let saved = u32::try_from(f.slots.len())?;
                        f.slots.push(wrapper);
                        let read = u32::try_from(f.value_tys.len())?;
                        f.value_tys.extend([wrapper, Ty::Soa(row), wrapper]);
                        let store = f.blocks[bb].stmts.iter().position(|s| matches!(s, Stmt::Store(dst, _) if *dst == slot)).ok_or("init")?;
                        f.blocks[bb].stmts.splice(store..=store, [
                            Stmt::Let(read, Rvalue::Load(saved)),
                            Stmt::Let(read + 1, Rvalue::OptionUnwrap(Operand::Value(read))),
                            Stmt::Store(slot, Operand::Value(read + 1)),
                        ]);
                        f.blocks[bb].stmts.splice(pos+3..pos+3, [
                            Stmt::Let(read + 2, Rvalue::OptionSome(Operand::Arg(0))),
                            Stmt::Store(saved, Operand::Value(read + 2)),
                        ]);
                    }
                    _ => {
                        let chosen = u32::try_from(f.value_tys.len())?;
                        let later = chosen + 1;
                        let source_ty = f.slots[slot as usize];
                        f.value_tys.extend([source_ty, if mutation == 13 { Ty::Bool } else { source_ty }]);
                        let store = f.blocks[bb].stmts.iter().position(|s| matches!(s, Stmt::Store(dst, _) if *dst == slot)).ok_or("init")?;
                        let selected = if mutation == 13 {
                            Rvalue::Select { cond: Operand::Value(later), a: Operand::Arg(0), b: Operand::Arg(0) }
                        } else {
                            Rvalue::Select { cond: Operand::Const(Const::Bool(true)), a: Operand::Value(later), b: Operand::Arg(0) }
                        };
                        let tail = if mutation == 13 { Operand::Const(Const::Bool(true)) } else { Operand::Arg(0) };
                        f.blocks[bb].stmts.splice(store..=store, [Stmt::Let(chosen, selected), Stmt::Store(slot, Operand::Value(chosen))]);
                        if mutation == 14 {
                            // A definition cycle has no incoming descriptor.
                            f.blocks[bb].stmts.insert(store, Stmt::Let(later, Rvalue::Use(Operand::Value(chosen))));
                        } else {
                            f.blocks[bb].stmts.insert(pos+2, Stmt::Let(later, Rvalue::Use(tail)));
                        }
                    }
                }
                if mutation >= 7 {
                    assert!(crate::group_source::validate(&program, program.fns.iter().find(|f| f.name.as_str() == "group").ok_or("group")?).is_err(),
                        "{field}/{mutation} program-point proof");
                }
                assert!(validate_mir_producers(&program).is_err(), "{field}/{mutation} whole");
                assert!(validate_partition_resource_rvalues(&program, &scope).is_err(), "{field}/{mutation} partition");
            }
        }
        Ok(())
    }

    #[test]
    fn fused_soa_group_backing_lives_at_each_read() -> Result<(), Box<dyn std::error::Error>> {
        let source = "Row { k:i64,v:i64 }\nfn group()->i64 {\n result := arena {\n  s:=[Row{k:1,v:5}].to_soa()\n  col:=s.v\n  g:=s.group_by(.k).agg(sum(.v),count())\n  x:=arena { col.sum() }\n  g.1[0]+x\n }; return result\n}\nfn main(){}\n";
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let base = crate::lower_program_checked(&hir, false, None).map_err(|e| format!("{e:?}"))?;
        let scope = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
        validate_mir_producers(&base)?;
        validate_partition_resource_rvalues(&base,&scope)?;
        for target in 0..4 {
            let mut program = base.clone();
            let f = program.fns.iter_mut().find(|f| f.name.as_str() == "group").ok_or("group")?;
            let outer = f.blocks.iter().flat_map(|b| &b.stmts).find_map(|s| match s {
                Stmt::Let(_, Rvalue::SoaAlloc {handle:Operand::Value(v),..}) => Some(*v), _ => None
            }).ok_or("outer allocation")?;
            let (last,n) = f.blocks.iter().enumerate().find_map(|(b,block)| block.stmts.iter().position(|s|
                matches!(s, Stmt::ArenaEnd(Operand::Value(v)) if *v == outer)).map(|n|(b,n))).ok_or("cleanup")?;
            let end = f.blocks[last].stmts.remove(n);
            let (block,pos) = f.blocks.iter().enumerate().find_map(|(b,block)| block.stmts.iter().position(|s|
                matches!((target,s),
                    (0,Stmt::Let(_,Rvalue::SoaAlloc{..}))
                    | (1,Stmt::Let(_,Rvalue::SoaColumn{..}))
                    | (2,Stmt::Let(_,Rvalue::GroupAggMultiCols{..}))
                    | (3,Stmt::Let(_,Rvalue::ArenaBegin))
                ) && !(target == 3 && matches!(s, Stmt::Let(v,_) if *v == outer))
            ).map(|n|(b,n))).ok_or("target")?;
            f.blocks[block].stmts.insert(pos,end);
            assert!(validate_mir_producers(&program).is_err(), "whole {target}");
            assert!(validate_partition_resource_rvalues(&program,&scope).is_err(), "partition {target}");
        }
        Ok(())
    }

    #[test]
    fn producer_json_string_array_output() -> Result<(), Box<dyn std::error::Error>> {
        let source = "import core.json\nfn decode(input:str)->Result<array<string>,Error> = json.decode(input)\n";
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let base = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
        let defined = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
        validate_mir_producers(&base)?;
        validate_partition_resource_rvalues(&base, &defined)?;
        for mutation in 0..5 {
            let mut malformed = base.clone();
            let function = malformed.fns.iter_mut().find(|f| f.name.as_str() == "decode").ok_or("decode fixture")?;
            let operation = function.blocks.iter_mut().flat_map(|b| &mut b.stmts).find_map(|s| {
                if let Stmt::Let(_, r @ Rvalue::JsonDecodeArray { .. }) = s { Some(r) } else { None }
            }).ok_or("array operation")?;
            let Rvalue::JsonDecodeArray { elem, input, out, .. } = operation else { return Err("array fixture".into()); };
            match mutation {
                0 => *elem = Ty::Str,
                1 => *elem = Ty::Bool,
                2 => *out = u32::MAX,
                3 => *input = Operand::Const(Const::Bool(true)),
                _ => *function.slots.get_mut(usize::try_from(*out)?).ok_or("output slot")? = Ty::DynArray(Scalar::Bool),
            }
            assert!(validate_mir_producers(&malformed).is_err(), "mutation {mutation}");
            assert!(validate_partition_resource_rvalues(&malformed, &defined).is_err(), "partition mutation {mutation}");
        }
        Ok(())
    }

    #[test]
    fn text_byte_retype_producers_preserve_grounding_and_authority()
    -> Result<(), Box<dyn std::error::Error>> {
        let lower = |source: &str| {
            let mut diagnostics = align_diag::Diagnostics::new();
            let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
            let ast = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&ast, &mut diagnostics);
            assert!(
                !diagnostics.has_errors(),
                "{:?}",
                diagnostics.iter().collect::<Vec<_>>()
            );
            crate::lower_program(&hir)
        };
        let bytes = Ty::Slice(Scalar::Int(IntTy {
            bits: 8,
            signed: false,
        }));
        for parameter in ["text: str", "borrow text: string"] {
            let source = format!(
                "fn selected({parameter}) -> str {{ bytes := text.bytes(); return text[bytes[0] as i64..text.len()] }}\n"
            );
            let base = lower(&source);
            let defined = base
                .fns
                .iter()
                .map(|f| f.name.clone())
                .collect::<BTreeSet<_>>();
            validate_mir_producers(&base)?;
            validate_partition_resource_rvalues(&base, &defined)?;
            for mutation in 0..4 {
                let mut bad = base.clone();
                let function = bad
                    .fns
                    .iter_mut()
                    .find(|f| f.name.as_str() == "selected")
                    .ok_or("selected fixture")?;
                let (block, statement, value) = function
                    .blocks
                    .iter()
                    .enumerate()
                    .find_map(|(block, body)| {
                        body.stmts
                            .iter()
                            .enumerate()
                            .find_map(|(statement, node)| match node {
                                Stmt::Let(value, Rvalue::Use(_))
                                    if function.value_tys.get(*value as usize) == Some(&bytes) =>
                                {
                                    Some((block, statement, *value))
                                }
                                _ => None,
                            })
                    })
                    .ok_or("actual text byte retype")?;
                match mutation {
                    0 => {
                        function.blocks[block].stmts[statement] =
                            Stmt::Let(value, Rvalue::Use(Operand::Value(u32::MAX)))
                    }
                    1 => {
                        function.value_tys[value as usize] = Ty::Slice(Scalar::Int(IntTy {
                            bits: 16,
                            signed: false,
                        }))
                    }
                    2 => {
                        let slot = u32::try_from(function.slots.len())?;
                        function.slots.push(Ty::Str);
                        function.slot_align.push(None);
                        let uninitialized = u32::try_from(function.value_tys.len())?;
                        function.value_tys.push(Ty::Str);
                        function.blocks[block].stmts[statement] =
                            Stmt::Let(value, Rvalue::Use(Operand::Value(uninitialized)));
                        function.blocks[block]
                            .stmts
                            .insert(statement, Stmt::Let(uninitialized, Rvalue::Load(slot)));
                    }
                    _ => function.param_modes[0] = align_ast::ParamMode::Out,
                }
                assert!(
                    validate_mir_producers(&bad).is_err(),
                    "{parameter}, mutation {mutation}"
                );
                assert!(
                    validate_partition_resource_rvalues(&bad, &defined).is_err(),
                    "partition {parameter}, mutation {mutation}"
                );
            }
        }

        // Option retypes are already admitted by the MIR contract. Exercise the projected
        // byte leaf through that wrapper even when source lowering constructs it differently.
        let mut wrapped = lower(
            "fn selected(optional: Option<slice<u8>>, text: str) -> str { bytes := optional else { return text }; return text[bytes[0] as i64..text.len()] }\n",
        );
        let function = wrapped
            .fns
            .iter_mut()
            .find(|f| f.name.as_str() == "selected")
            .ok_or("optional fixture")?;
        let parameter = function.params[0];
        function.slots[parameter as usize] = Ty::Option(Scalar::Str);
        let mut changed = 0;
        for block in &mut function.blocks {
            for node in &mut block.stmts {
                if let Stmt::Let(_, value @ Rvalue::Load(_)) = node
                    && matches!(value, Rvalue::Load(slot) if *slot == parameter)
                {
                    *value = Rvalue::Use(Operand::Arg(0));
                    changed += 1;
                }
            }
        }
        assert_eq!(changed, 1);
        validate_mir_producers(&wrapped)?;
        let defined = wrapped
            .fns
            .iter()
            .map(|f| f.name.clone())
            .collect::<BTreeSet<_>>();
        validate_partition_resource_rvalues(&wrapped, &defined)?;

        Ok(())
    }

    #[test]
    fn str_split_mir_rejects_malformed_producers() -> Result<(), Box<dyn std::error::Error>> {
        let mut diagnostics = align_diag::Diagnostics::new();
        let source = "fn parts(text:str, sep:str, wrong:i64)->array<str> = text.split(sep)\nfn discard(text:str, sep:str, wrong:i64) { text.split(sep); return }";
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let base = crate::lower_program(&hir);
        validate_mir_producers(&base)?;
        let defined = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
        for name in ["parts", "discard"] {
            for mutation in 0..3 {
                let mut bad = base.clone();
                let function = bad.fns.iter_mut().find(|f| f.name.as_str() == name).ok_or("split fixture")?;
                let (value, source, separator) = function.blocks.iter_mut().flat_map(|block| &mut block.stmts)
                    .find_map(|s| match s {
                        Stmt::Let(v, Rvalue::StrSplit { source, separator }) => Some((*v, source, separator)),
                        _ => None,
                    }).ok_or("split rvalue")?;
                match mutation {
                    0 => *source = Operand::Arg(2),
                    1 => *separator = Operand::Arg(2),
                    _ => function.value_tys[usize::try_from(value)?] = Ty::Bool,
                }
                assert!(validate_mir_producers(&bad).is_err(), "{name} {mutation}");
                assert!(validate_partition_resource_rvalues(&bad, &defined).is_err(), "{name} {mutation}");
            }
        }
        Ok(())
    }

    #[test]
    fn html_text_mir_rejects_malformed_returned_and_discarded_producers() -> Result<(), Box<dyn std::error::Error>> {
        for discard in [false, true] {
            let mut diagnostics = align_diag::Diagnostics::new();
            let body = if discard {
                "{ encoding.html_escape(text); return 0 }"
            } else { "= encoding.html_escape(text)" };
            let ret = if discard { "i32" } else { "string" };
            let source = format!("import std.encoding\nfn escape(text: str, raw: slice<u8>, owned: string) -> {ret} {body}\n");
            let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
            let ast = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&ast, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
            let base = crate::lower_program(&hir);
            validate_mir_producers(&base)?;
            let defined = base.fns.iter().map(|f| f.name.clone()).collect::<BTreeSet<_>>();
            for mutation in 0..4 {
                let mut bad = base.clone();
                let function = bad.fns.iter_mut().find(|f| f.name.as_str() == "escape").ok_or("escape fixture")?;
                let mut count = 0;
                for block in &mut function.blocks {
                    for statement in &mut block.stmts {
                        if let Stmt::Let(value, Rvalue::EncodingEncode { kind: hir::EncodingKind::Html, data }) = statement {
                            match mutation {
                                0 => *data = Operand::Arg(1),
                                1 => *data = Operand::Arg(2),
                                2 => *data = Operand::Value(u32::MAX),
                                _ => *function.value_tys.get_mut(usize::try_from(*value)?).ok_or("HTML result")? = Ty::Bool,
                            }
                            count += 1;
                        }
                    }
                }
                assert_eq!(count, 1);
                assert!(validate_mir_producers(&bad).is_err(), "discard={discard}, mutation={mutation}");
                assert!(validate_partition_resource_rvalues(&bad, &defined).is_err(), "partition discard={discard}, mutation={mutation}");
            }
        }
        Ok(())
    }

    #[test]
    fn math_producers_share_complete_arity_input_and_result_rules()
    -> Result<(), Box<dyn std::error::Error>> {
        use hir::MathFn::*;
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(
            0,
            "fn calc(a: f64, b: f64, c: f64) -> f64 = fma(a, b, c)\nfn main() -> i32 = 0\n",
            &mut diagnostics,
        );
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors());
        let baseline = crate::lower_program(&hir);
        validate_mir_producers(&baseline)?;
        let function_index = baseline
            .fns
            .iter()
            .position(|function| function.name.as_str() == "calc")
            .ok_or("missing calc fixture")?;
        let (block, statement, value, source_operands) = baseline.fns[function_index]
            .blocks
            .iter()
            .enumerate()
            .find_map(|(block, body)| {
                body.stmts.iter().enumerate().find_map(|(statement, stmt)| {
                    if let Stmt::Let(value, Rvalue::MathOp { operands, .. }) = stmt {
                        Some((block, statement, *value, operands.clone()))
                    } else {
                        None
                    }
                })
            })
            .ok_or("missing MathOp fixture")?;
        let value_index = usize::try_from(value)?;
        let candidate = |operation, ty, operands, ret| {
            let mut program = baseline.clone();
            let function = &mut program.fns[function_index];
            function.blocks[block].stmts[statement] = Stmt::Let(
                value,
                Rvalue::MathOp {
                    fn_: operation,
                    ty,
                    operands,
                },
            );
            function.value_tys[value_index] = ret;
            function.ret = ret;
            program
        };
        let defined = BTreeSet::from([ProgramCall::try_from_logical("calc")
            .map_err(|error| format!("invalid calc fixture: {error:?}"))?]);
        let valid = |program: &Program| {
            let whole = validate_mir_producers(program);
            let partition = validate_partition_resource_rvalues(program, &defined);
            assert_eq!(
                whole.is_ok(),
                partition.is_ok(),
                "whole/partition math validation"
            );
            for error in [whole.as_ref().err(), partition.as_ref().err()]
                .into_iter()
                .flatten()
            {
                let message = error.to_string();
                assert!(message.contains("function 'calc'"), "{message}");
                assert!(
                    message.contains("invalid math operation signature"),
                    "{message}"
                );
            }
            whole.is_ok()
        };
        let f64_ty = Ty::Float(FloatTy { bits: 64 });
        let u64_ty = Ty::Int(IntTy {
            bits: 64,
            signed: false,
        });
        let operations = [
            (Abs, 1),
            (Min, 2),
            (Max, 2),
            (Sqrt, 1),
            (Floor, 1),
            (Ceil, 1),
            (Round, 1),
            (RoundEven, 1),
            (Trunc, 1),
            (Pow, 2),
            (Fma, 3),
            (Exp, 1),
            (Exp2, 1),
            (Log, 1),
            (Log2, 1),
            (Log10, 1),
            (Expm1, 1),
            (Log1p, 1),
            (Sin, 1),
            (Cos, 1),
            (Atan2, 2),
            (ToBits, 1),
            (IsFinite, 1),
            (IsNan, 1),
            (IsInfinite, 1),
        ];
        for (operation, arity) in operations {
            let ret = match operation {
                ToBits => u64_ty,
                IsFinite | IsNan | IsInfinite => Ty::Bool,
                _ => f64_ty,
            };
            let operands = source_operands[..arity].to_vec();
            assert!(
                valid(&candidate(operation, f64_ty, operands.clone(), ret)),
                "{operation:?}"
            );
            for count in 0..=4 {
                if count == arity {
                    continue;
                }
                let wrong = (0..count)
                    .map(|index| source_operands[index % source_operands.len()].clone())
                    .collect();
                assert!(
                    !valid(&candidate(operation, f64_ty, wrong, ret)),
                    "{operation:?} arity {count}"
                );
            }
            for wrong_ret in [
                Ty::Unit,
                Ty::Raw,
                Ty::Float(FloatTy { bits: 32 }),
                Ty::Int(IntTy {
                    bits: 32,
                    signed: false,
                }),
                Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                }),
            ] {
                assert!(
                    !valid(&candidate(operation, f64_ty, operands.clone(), wrong_ret)),
                    "{operation:?} result {wrong_ret:?}"
                );
            }
            let mut wrong = operands.clone();
            wrong[0] = Operand::Const(Const::Int(0, u64_ty));
            assert!(
                !valid(&candidate(operation, f64_ty, wrong, ret)),
                "{operation:?} operand agreement"
            );
            for (ty, operand) in [
                (Ty::Bool, Operand::Const(Const::Bool(false))),
                (Ty::Char, Operand::Const(Const::Char(0))),
                (Ty::Unit, Operand::Const(Const::Unit)),
            ] {
                assert!(
                    !valid(&candidate(operation, ty, vec![operand; arity], ty)),
                    "{operation:?} nonnumeric {ty:?}"
                );
            }
            let i64_ty = Ty::Int(IntTy {
                bits: 64,
                signed: true,
            });
            let integers = vec![Operand::Const(Const::Int(0, i64_ty)); arity];
            assert_eq!(
                valid(&candidate(operation, i64_ty, integers, i64_ty)),
                matches!(operation, Abs | Min | Max),
                "{operation:?} integer grammar"
            );
        }

        for unreachable in [false, true] {
            let mut program = baseline.clone();
            let function = &mut program.fns[function_index];
            let dead_value = u32::try_from(function.value_tys.len())?;
            function.value_tys.push(f64_ty);
            let dead = Stmt::Let(
                dead_value,
                Rvalue::MathOp {
                    fn_: Abs,
                    ty: f64_ty,
                    operands: vec![Operand::Const(Const::Float(crate::FloatValue(0.0), f64_ty))],
                },
            );
            let target_block = if unreachable {
                let id = u32::try_from(function.blocks.len())?;
                function.blocks.push(Block {
                    id,
                    stmts: vec![dead],
                    stmt_lines: vec![],
                    term: Term::Unreachable,
                });
                function.blocks.len() - 1
            } else {
                function.blocks[block].stmts.push(dead);
                block
            };
            assert!(
                valid(&program),
                "valid unused math, unreachable={unreachable}"
            );
            let function = &mut program.fns[function_index];
            let Stmt::Let(_, Rvalue::MathOp { operands, .. }) = function.blocks[target_block]
                .stmts
                .last_mut()
                .ok_or("missing unused MathOp fixture")?
            else {
                panic!("math fixture");
            };
            operands.clear();
            assert!(
                !valid(&program),
                "invalid unused math, unreachable={unreachable}"
            );
        }

        // Sweep the concrete scalar/vector grammar shared by checked HIR and MIR.
        for lanes in [2, 4, 8, 16] {
            for bits in [32, 64] {
                let scalar = Scalar::Float(FloatTy { bits });
                let vector = Ty::Vec(scalar, lanes);
                for operation in [
                    Abs, Sqrt, Floor, Ceil, Round, RoundEven, Trunc, Exp, Exp2, Log, Log2, Log10, Expm1, Log1p, Sin, Cos,
                ] {
                    assert_eq!(operation.result_type(&[vector]), Some(vector));
                }
                assert_eq!(Atan2.result_type(&[vector; 2]), Some(vector));
                assert_eq!(Atan2.result_type(&[vector, Ty::Float(FloatTy { bits })]), None);
                assert_eq!(Atan2.result_type(&[vector, Ty::Vec(scalar, if lanes == 2 { 4 } else { 2 })]), None);
                assert_eq!(Min.result_type(&[vector; 2]), Some(vector));
                assert_eq!(Max.result_type(&[vector; 2]), Some(vector));
                assert_eq!(Fma.result_type(&[vector; 3]), Some(vector));
                assert_eq!(Pow.result_type(&[vector; 2]), None);
                for operation in [ToBits, IsFinite, IsNan, IsInfinite] {
                    assert_eq!(operation.result_type(&[vector]), None);
                }
                for operation in [Abs, Min, Max, Exp, Expm1, Log1p, Sin, Cos, Atan2, Fma] {
                    for invalid in [
                        Ty::Vec(scalar, 3),
                        Ty::Vec(Scalar::Float(FloatTy { bits: 16 }), lanes),
                        Ty::Mask(scalar, lanes),
                    ] {
                        assert_eq!(operation.result_type(&[invalid]), None);
                        assert_eq!(operation.result_type(&[invalid; 2]), None);
                        assert_eq!(operation.result_type(&[invalid; 3]), None);
                    }
                }
            }
            for bits in [8, 16, 32, 64] {
                for signed in [false, true] {
                    let scalar = Scalar::Int(IntTy { bits, signed });
                    for ty in [Ty::Int(IntTy { bits, signed }), Ty::Vec(scalar, lanes)] {
                        assert_eq!(Abs.result_type(&[ty]), Some(ty));
                        assert_eq!(Min.result_type(&[ty; 2]), Some(ty));
                        assert_eq!(Max.result_type(&[ty; 2]), Some(ty));
                        for operation in [Sqrt, Exp, ToBits, IsNan] {
                            assert_eq!(operation.result_type(&[ty]), None);
                        }
                        assert_eq!(Fma.result_type(&[ty; 3]), None);
                    }
                }
            }
        }
        for bits in [32, 64] {
            let ty = Ty::Float(FloatTy { bits });
            assert_eq!(
                ToBits.result_type(&[ty]),
                Some(Ty::Int(IntTy {
                    bits,
                    signed: false
                }))
            );
            for operation in [IsFinite, IsNan, IsInfinite] {
                assert_eq!(operation.result_type(&[ty]), Some(Ty::Bool));
            }
        }
        for invalid in [
            Ty::Int(IntTy {
                bits: 24,
                signed: true,
            }),
            Ty::Float(FloatTy { bits: 16 }),
            Ty::Str,
            Ty::Raw,
            Ty::Fn(0),
        ] {
            for (operation, arity) in operations {
                assert_eq!(
                    operation.result_type(&vec![invalid; arity]),
                    None,
                    "{operation:?} {invalid:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn mir_publication_certifies_bodies_without_a_backend() {
        let mut diagnostics = align_diag::Diagnostics::new();
        let source = "fn identity(value: string) -> string = value\nfn main() -> i32 = 0\n";
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors());
        let program = crate::lower_program(&hir);
        let certified = validate_mir_producers(&program)
            .unwrap_or_else(|error| panic!("valid producer: {error}"));
        assert_eq!(certified, HashSet::from_iter(["identity".to_owned(), "main".to_owned()]));

        let mut malformed = program.clone();
        let identity = malformed.fns.iter_mut().find(|function| function.name.as_str() == "identity")
            .unwrap_or_else(|| panic!("missing identity"));
        identity.ret = Ty::Raw;
        assert!(validate_mir_producers(&malformed).is_err(), "forged return contract");

        let mut duplicate = program.clone();
        duplicate.fns.push(program.fns[0].clone());
        assert!(validate_mir_producers(&duplicate).is_err(), "duplicate producer identity");
        assert_eq!(ProducerError::Lowering("invalid producer".to_owned()).to_string(),
            "lowering failed: invalid producer");
    }

    #[test]
    fn checked_byte_view_mir_relations_fail_closed_before_publication() {
        let mut diagnostics = align_diag::Diagnostics::new();
        let source = "fn view(raw: slice<u8>) -> Option<slice<u32>> = raw.view_le()\n\
                      fn inverse(values: slice<u32>) -> slice<u8> = values.as_bytes()\n\
                      fn main() -> i32 = 0\n";
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors());
        let program = crate::lower_program(&hir);
        validate_mir_producers(&program).unwrap_or_else(|error| panic!("valid views: {error}"));

        let i64_ty = Ty::Int(IntTy { bits: 64, signed: true });
        for mutation in 0..6 {
            let mut malformed = program.clone();
            let name = if mutation < 3 { "view" } else { "inverse" };
            let function = malformed
                .fns
                .iter_mut()
                .find(|function| function.name.as_str() == name)
                .unwrap_or_else(|| panic!("missing {name}"));
            let mut result = None;
            for statement in function.blocks.iter_mut().flat_map(|block| &mut block.stmts) {
                match (mutation, statement) {
                    (0, Stmt::Let(_, Rvalue::BytesView { elem, .. })) => *elem = Ty::Bool,
                    (1, Stmt::Let(id, Rvalue::BytesView { .. })) => result = Some(*id),
                    (2, Stmt::Let(_, Rvalue::BytesView { bytes, .. })) => {
                        *bytes = Operand::Const(Const::Int(0, i64_ty));
                    }
                    (3, Stmt::Let(_, Rvalue::SliceAsBytes { elem, .. })) => *elem = Ty::Bool,
                    (4, Stmt::Let(id, Rvalue::SliceAsBytes { .. })) => result = Some(*id),
                    (5, Stmt::Let(_, Rvalue::SliceAsBytes { slice, .. })) => {
                        *slice = Operand::Const(Const::Int(0, i64_ty));
                    }
                    _ => continue,
                }
                if !matches!(mutation, 1 | 4) {
                    result = Some(u32::MAX);
                }
                break;
            }
            let result = result.unwrap_or_else(|| panic!("mutation {mutation} did not reach {name}"));
            if matches!(mutation, 1 | 4) {
                function.value_tys[result as usize] = Ty::Bool;
            }
            assert!(
                validate_mir_producers(&malformed).is_err(),
                "accepted checked-byte-view mutation {mutation}"
            );
        }
    }

    #[test]
    fn malformed_string_match_terminators_fail_before_codegen() {
        let mut diagnostics = align_diag::Diagnostics::new();
        let source = "fn classify(value: str) -> i32 = match value { \"a\" => 1, \"b\" => 2, _ => 0 }\nfn main() -> i32 = 0\n";
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors());
        let program = crate::lower_program(&hir);
        assert!(validate_str_match_terminators(&program).is_ok(), "valid string match");

        let mutate = |program: &mut Program, edit: fn(&mut Term, usize)| {
            let function = program
                .fns
                .iter_mut()
                .find(|function| function.name.as_str() == "classify")
                .unwrap_or_else(|| panic!("classify function"));
            let block_count = function.blocks.len();
            let term = function
                .blocks
                .iter_mut()
                .map(|block| &mut block.term)
                .find(|term| matches!(term, Term::StrMatch { .. }))
                .unwrap_or_else(|| panic!("string match terminator"));
            edit(term, block_count);
        };

        let edits: [fn(&mut Term, usize); 4] = [
            |term, _| {
                let Term::StrMatch { scrutinee, .. } = term else { panic!("string match") };
                *scrutinee = Operand::Const(Const::Int(0, Ty::Int(align_sema::IntTy { bits: 64, signed: true })));
            },
            |term, _| {
                let Term::StrMatch { cases, .. } = term else { panic!("string match") };
                cases.clear();
            },
            |term, _| {
                let Term::StrMatch { cases, .. } = term else { panic!("string match") };
                cases.push(cases[0].clone());
            },
            |term, block_count| {
                let Term::StrMatch { otherwise, .. } = term else { panic!("string match") };
                *otherwise = u32::try_from(block_count)
                    .unwrap_or_else(|_| panic!("block count"));
            },
        ];
        for edit in edits {
            let mut malformed = program.clone();
            mutate(&mut malformed, edit);
            assert!(validate_str_match_terminators(&malformed).is_err());
            assert!(validate_mir_producers(&malformed).is_err());
        }

        let mut non_dominating = program.clone();
        let function = non_dominating
            .fns
            .iter_mut()
            .find(|function| function.name.as_str() == "classify")
            .unwrap_or_else(|| panic!("classify function"));
        let (scrutinee, target) = function
            .blocks
            .iter()
            .find_map(|block| match &block.term {
                Term::StrMatch { scrutinee, cases, .. } => {
                    cases.first().map(|(_, target)| (scrutinee.clone(), *target))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("string match terminator"));
        let value = u32::try_from(function.value_tys.len())
            .unwrap_or_else(|_| panic!("value count"));
        function.value_tys.push(Ty::Str);
        let target_index = usize::try_from(target).unwrap_or_else(|_| panic!("target block"));
        function.blocks[target_index]
            .stmts
            .push(Stmt::Let(value, Rvalue::Use(scrutinee)));
        let term = function
            .blocks
            .iter_mut()
            .map(|block| &mut block.term)
            .find(|term| matches!(term, Term::StrMatch { .. }))
            .unwrap_or_else(|| panic!("string match terminator"));
        let Term::StrMatch { scrutinee, .. } = term else { panic!("string match") };
        *scrutinee = Operand::Value(value);
        assert!(validate_str_match_terminators(&non_dominating).is_err());
        assert!(validate_mir_producers(&non_dominating).is_err());

        let mut duplicate_definition = program.clone();
        let function = duplicate_definition
            .fns
            .iter_mut()
            .find(|function| function.name.as_str() == "classify")
            .unwrap_or_else(|| panic!("classify function"));
        let (term_block, original, target) = function
            .blocks
            .iter()
            .find_map(|block| match &block.term {
                Term::StrMatch { scrutinee, cases, .. } => cases
                    .first()
                    .map(|(_, target)| (block.id, scrutinee.clone(), *target)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("string match terminator"));
        let value = u32::try_from(function.value_tys.len())
            .unwrap_or_else(|_| panic!("value count"));
        function.value_tys.push(Ty::Str);
        for block in [term_block, target] {
            let index = usize::try_from(block).unwrap_or_else(|_| panic!("block id"));
            function.blocks[index]
                .stmts
                .push(Stmt::Let(value, Rvalue::Use(original.clone())));
        }
        let term = &mut function.blocks[usize::try_from(term_block)
            .unwrap_or_else(|_| panic!("term block"))].term;
        let Term::StrMatch { scrutinee, .. } = term else { panic!("string match") };
        *scrutinee = Operand::Value(value);
        assert!(validate_str_match_terminators(&duplicate_definition).is_err());
        assert!(validate_mir_producers(&duplicate_definition).is_err());
    }

    #[test]
    fn producer_copied_bits_preserves_grounding_and_readability() {
        use XmlAccessProvenance::{Owned, Shared, Exclusive, Unreadable, Mixed};
        for seed in [None, Some(Owned), Some(Shared), Some(Exclusive), Some(Unreadable), Some(Mixed)] {
            for absent in [false, true] {
                let storage = XmlAccessNode::Slot(0, vec![]);
                let copied = XmlAccessNode::Value(0, vec![]);
                let mut equations = HashMap::from_iter([
                    (storage.clone(), XmlAccessEquation { seed, dependencies: vec![copied.clone()],
                        ..XmlAccessEquation::default() }),
                    (copied.clone(), XmlAccessEquation { copied_bits: true, absent,
                        dependencies: vec![storage.clone()], ..XmlAccessEquation::default() }),
                ]);
                let (values, invalid) = solve_by_node(&equations);
                let readable = matches!(seed, Some(Owned | Shared | Exclusive));
                // An explicitly absent alternative is vacuous; an unseeded present cycle is not.
                let valid = readable || (seed.is_none() && absent);
                assert_eq!(invalid.is_empty(), valid, "{seed:?}/{absent}: {invalid:?}");
                if readable {
                    let expected = if absent { XmlProducerState::MaybeAbsent(Owned) }
                        else { XmlProducerState::Present(Owned) };
                    assert_eq!(values.get(&copied), Some(&expected));
                }
                // A malformed validation dependency must poison the copied result and its cycle.
                let bad = XmlAccessNode::Value(1, vec![]);
                equations.insert(bad.clone(), XmlAccessEquation { invalid: true, ..XmlAccessEquation::default() });
                equations.get_mut(&copied).unwrap_or_else(|| panic!("missing copied equation")).checks.push((bad, OperandRequirement::READ));
                let (_, invalid) = solve_by_node(&equations);
                assert!(invalid.contains(&copied) && invalid.contains(&storage));
            }
        }
    }

    #[test]
    fn producer_borrowed_materialization_caps_transfer_authority() {
        let source = XmlAccessNode::Slot(0, Vec::new());
        let materialized = XmlAccessNode::Slot(1, Vec::new());
        let loaded = XmlAccessNode::Value(0, Vec::new());
        let consumed = XmlAccessNode::Value(1, Vec::new());
        let mut equations = HashMap::from_iter([
            (
                source.clone(),
                XmlAccessEquation {
                    seed: Some(XmlAccessProvenance::Owned),
                    ..XmlAccessEquation::default()
                },
            ),
            (
                materialized.clone(),
                XmlAccessEquation {
                    read_dependencies: vec![source],
                    ..XmlAccessEquation::default()
                },
            ),
            (
                loaded.clone(),
                XmlAccessEquation {
                    dependencies: vec![materialized.clone()],
                    ..XmlAccessEquation::default()
                },
            ),
            (
                consumed.clone(),
                XmlAccessEquation {
                    dependencies: vec![loaded.clone()],
                    checks: vec![
                        (
                            loaded.clone(),
                            OperandRequirement {
                                read: true,
                                move_value: true,
                                ..OperandRequirement::default()
                            },
                        ),
                    ],
                    ..XmlAccessEquation::default()
                },
            ),
        ]);
        let (values, invalid) = solve_by_node(&equations);
        assert_eq!(
            values.get(&materialized),
            Some(&XmlProducerState::Present(XmlAccessProvenance::Shared))
        );
        assert_eq!(
            values.get(&loaded),
            Some(&XmlProducerState::Present(XmlAccessProvenance::Shared))
        );
        assert!(invalid.contains(&consumed), "borrowed owner reached a move use");

        // A read-only dependency still needs a founded source. Removing the owner seed must not
        // turn the borrowed Store/Load chain into an unconditional success.
        let source_equation = match equations.get_mut(&XmlAccessNode::Slot(0, Vec::new())) {
            Some(equation) => equation,
            None => panic!("source equation"),
        };
        source_equation.seed = None;
        let (_, invalid) = solve_by_node(&equations);
        assert!(invalid.contains(&XmlAccessNode::Slot(1, Vec::new())));
    }

    #[test]
    fn fixed_record_field_slice_producer_matrix() -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"import core.json
Leaf {value:i64}
Row {leaf:Leaf}
Holder {rows:[Row;2]}
fn encode(borrow input:Holder)->Result<string,Error> = json.encode(input.rows)
fn main() {}
"#;
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let program = crate::lower_program_checked(&hir, false, None).map_err(|error| format!("{error:?}"))?;
        validate_mir_producers(&program)?;
        for mutation in 0..5 {
            let mut bad = program.clone();
            let function = bad.fns.iter_mut().find(|f| f.name.as_str() == "encode").ok_or("encode fixture")?;
            let empty = u32::try_from(function.slots.len())?;
            function.slots.push(function.slots[function.params[0] as usize]);
            function.slot_align.push(None);
            let (value, slot, path, length) = function.blocks.iter_mut()
                .flat_map(|block| &mut block.stmts).find_map(|statement| match statement {
                    Stmt::Let(value, Rvalue::MakeFieldSlice(slot, path, length)) => Some((*value, slot, path, length)),
                    _ => None,
                }).ok_or("fixed field slice")?;
            match mutation {
                0 => *slot = empty,
                1 => path.push(u32::MAX),
                2 => path.clear(),
                3 => *length += 1,
                _ => function.value_tys[value as usize] = Ty::Slice(Scalar::Bool),
            }
            assert!(validate_mir_producers(&bad).is_err(), "mutation {mutation}");
        }
        Ok(())
    }

    #[test]
    fn producer_json_borrowed_root_requires_initialized_exact_place() -> Result<(), &'static str> {
        for array in [false, true] {
        for (field, direct) in [(false, false), (true, false), (false, true)] {
        // The header of an array is passed as a value.
        if array && direct {
            continue;
        }
        let source = r#"import core.json
Record { text: string }
Carrier { record: Option<Record> }
fn encode(borrow input: Carrier) -> Result<string, Error> {
    match input.record { None => Err(Error.Invalid), Some(value) => json.encode(value) }
}
fn main() {}
"#;
        let source = if array { source.replace("Option<Record>", "Option<array<Record>>") } else { source.to_owned() };
        let source = if direct {
            "import core.json\nRecord { text: string }\nfn encode(borrow input: Record) -> Result<string, Error> = json.encode(input)\nfn main() {}\n".to_owned()
        } else if field {
            let ty = if array { "array<Record>" } else { "Record" };
            source.replace(&format!("Option<{ty}>"), "Option<Selected>")
                .replace("Carrier { record:", &format!("Selected {{ selected:{ty} }}\nCarrier {{ record:"))
                .replace("json.encode(value)", "json.encode(value.selected)")
        } else { source };
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.iter().collect::<Vec<_>>());
        let program = crate::lower_program(&hir);
        assert!(!program.fns.is_empty());
        validate_mir_producers(&program).map_err(|_| "valid projected JSON input")?;
        for mutation in 0..3 + usize::from(direct) {
            let mut malformed = program.clone();
            let function = malformed.fns.iter_mut().find(|f| f.name.as_str() == "encode")
                .ok_or("encode function")?;
            let empty_slot = u32::try_from(function.slots.len()).map_err(|_| "slot index")?;
            let root_ty = function.slots[function.params[0] as usize];
            function.slots.push(root_ty);
            function.slot_align.push(None);
            let mut changed = false;
            let copy = function.value_tys.len() as crate::ValueId;
            for block in &mut function.blocks {
                let mut loaded = None;
                for (index, statement) in block.stmts.iter_mut().enumerate() {
                    if let Stmt::Let(_, Rvalue::JsonEncode { pieces, .. }) = statement {
                        for piece in pieces {
                            if let crate::TemplatePiece::OwnedJsonRecords { value, .. } = piece
                                && let Operand::BorrowedPlace(place) = value
                            {
                                match mutation {
                                    0 => place.slot = empty_slot,
                                    1 => place.ty = Ty::Bool,
                                    2 => place.path.push(align_sema::hir::BorrowedPathSegment::StructField(u32::MAX)),
                                    // The record itself, copied out of its place.
                                    _ => {
                                        loaded = Some((index, place.clone()));
                                        *value = Operand::Value(copy);
                                    }
                                }
                                changed = true;
                            }
                        }
                    }
                }
                if let Some((index, place)) = loaded {
                    function.value_tys.push(place.ty);
                    block.stmts.insert(index, Stmt::Let(copy, Rvalue::Load(place.slot)));
                }
            }
            assert!(changed, "owner must mutate the actual JSON projection");
            assert!(validate_mir_producers(&malformed).is_err(), "accepted mutation {mutation}");
        }
        }
        }
        Ok(())
    }

    #[test]
    fn producer_rejects_borrowed_store_load_before_owned_return() {
        let mut diagnostics = align_diag::Diagnostics::new();
        let source = "fn forward(value: string) -> string = value\nfn main() -> i32 = 0\n";
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let ast = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&ast, &mut diagnostics);
        assert!(!diagnostics.has_errors());
        let mut malformed = crate::lower_program(&hir);
        let function = match malformed
            .fns
            .iter_mut()
            .find(|function| function.name.as_str() == "forward")
        {
            Some(function) => function,
            None => panic!("forward MIR"),
        };
        let source_slot = function.params[0];
        let destination_slot = match u32::try_from(function.slots.len()) {
            Ok(slot) => slot,
            Err(_) => panic!("slot id"),
        };
        function.slots.push(Ty::String);
        function.slot_align.push(None);
        let loaded_value = match u32::try_from(function.value_tys.len()) {
            Ok(value) => value,
            Err(_) => panic!("value id"),
        };
        function.value_tys.push(Ty::String);
        let borrowed = Operand::BorrowedPlace(Box::new(crate::BorrowedPlace {
            slot: source_slot,
            path: Vec::new(),
            ty: Ty::String,
            cleanup: None,
        }));
        let entry = match function
            .blocks
            .iter_mut()
            .find(|block| block.id == function.entry)
        {
            Some(block) => block,
            None => panic!("forward entry block"),
        };
        entry.stmts.insert(1, Stmt::Store(destination_slot, borrowed));
        entry
            .stmts
            .insert(2, Stmt::Let(loaded_value, Rvalue::Load(destination_slot)));
        for block in &mut function.blocks {
            if let Term::ReturnWithCleanup(pair) = &mut block.term {
                pair.0 = Operand::Value(loaded_value);
            }
        }

        let error = match validate_mir_producers(&malformed) {
            Ok(_) => panic!("a borrowed Store/Load chain must not certify an owned return"),
            Err(error) => error,
        };
        assert!(
            error.to_string().contains("producer return leaf")
                || error.to_string().contains("producer return does not transfer"),
            "unexpected malformed-store diagnostic: {error}"
        );
    }

    #[test]
    fn producer_fixed_point_preserves_guarded_absence_in_seeded_cycles() {
        let absent = XmlAccessNode::Value(0, Vec::new());
        let present = XmlAccessNode::Value(1, Vec::new());
        let joined = XmlAccessNode::Value(2, Vec::new());
        let guarded = XmlAccessNode::Value(3, Vec::new());
        let slot = XmlAccessNode::Slot(0, Vec::new());
        let loaded = XmlAccessNode::Value(4, Vec::new());
        let loop_join = XmlAccessNode::Value(5, Vec::new());
        let mut equations = HashMap::from_iter([
            (
                absent.clone(),
                XmlAccessEquation {
                    absent: true,
                    ..XmlAccessEquation::default()
                },
            ),
            (
                present.clone(),
                XmlAccessEquation {
                    seed: Some(XmlAccessProvenance::Owned),
                    ..XmlAccessEquation::default()
                },
            ),
            (
                joined.clone(),
                XmlAccessEquation {
                    dependencies: vec![absent, present],
                    ..XmlAccessEquation::default()
                },
            ),
            (
                guarded.clone(),
                XmlAccessEquation {
                    dependencies: vec![joined.clone()],
                    require_present: true,
                    guarded_absence: true,
                    ..XmlAccessEquation::default()
                },
            ),
            (
                slot.clone(),
                XmlAccessEquation {
                    seed: Some(XmlAccessProvenance::Owned),
                    dependencies: vec![loop_join.clone()],
                    ..XmlAccessEquation::default()
                },
            ),
            (
                loaded.clone(),
                XmlAccessEquation {
                    dependencies: vec![slot.clone()],
                    ..XmlAccessEquation::default()
                },
            ),
            (
                loop_join.clone(),
                XmlAccessEquation {
                    dependencies: vec![loaded.clone(), guarded.clone()],
                    ..XmlAccessEquation::default()
                },
            ),
        ]);

        let (values, invalid) = solve_by_node(&equations);
        assert!(invalid.is_empty(), "guarded cycle was rejected: {invalid:?}");
        assert_eq!(
            values.get(&joined),
            Some(&XmlProducerState::MaybeAbsent(XmlAccessProvenance::Owned))
        );
        for node in [&guarded, &slot, &loaded, &loop_join] {
            assert_eq!(
                values.get(node),
                Some(&XmlProducerState::Present(XmlAccessProvenance::Owned)),
                "guarded present fact did not stabilize at {node:?}"
            );
        }

        equations.entry(guarded.clone()).or_default().guarded_absence = false;
        let (_, invalid) = solve_by_node(&equations);
        for node in [&guarded, &slot, &loaded, &loop_join] {
            assert!(
                invalid.contains(node),
                "unguarded absence did not poison {node:?}"
            );
        }
    }

    #[test]
    fn xml_access_join_is_the_capability_intersection() {
        use XmlAccessProvenance::{Exclusive, Mixed, Owned, Shared, Unreadable};

        let cases = [
            (Owned, Shared, Shared),
            (Owned, Exclusive, Exclusive),
            (Owned, Unreadable, Unreadable),
            (Shared, Exclusive, Shared),
            (Shared, Unreadable, Mixed),
            (Exclusive, Unreadable, Unreadable),
            (Owned, Mixed, Mixed),
            (Shared, Mixed, Mixed),
        ];
        for (left, right, expected) in cases {
            assert_eq!(merge_xml_access(Some(left), right), Some(expected));
            assert_eq!(merge_xml_access(Some(right), left), Some(expected));
        }

        let accesses = [Owned, Shared, Exclusive, Unreadable, Mixed];
        let join = |left, right| merge_xml_access(Some(left), right).unwrap_or(Mixed);
        for left in accesses {
            assert_eq!(join(left, left), left, "access join must be idempotent");
            for right in accesses {
                assert_eq!(
                    join(left, right),
                    join(right, left),
                    "access join must be commutative for {left:?} and {right:?}"
                );
                for third in accesses {
                    assert_eq!(
                        join(join(left, right), third),
                        join(left, join(right, third)),
                        "access join must be associative for {left:?}, {right:?}, and {third:?}"
                    );
                }
            }
        }
    }
}
