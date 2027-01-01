//! Canonical, deterministic, dependency-free serialization for [`InterfaceSummary`].
//!
//! Design rules (`docs/impl/10-cache-first-optimization.md` §6.4):
//! * **No process-local ids, no pointers, no HashMap iteration order.** Types are recorded by name;
//!   every collection the encoder writes is either semantically ordered (fields/variants/params) or
//!   pre-sorted by name at build time (fns/structs/enums/consts/capabilities).
//! * **No float formatting ambiguity.** No `f64` is ever encoded — const values ride as source text.
//! * **Versioned.** A leading [`FORMAT_VERSION`] `u32`; an unknown version is a loud, fail-closed
//!   error on read.
//! * **Length-prefixed, little-endian, self-delimiting.** Every read is bounds-checked; a truncated
//!   or malformed buffer returns [`DecodeError`], never a panic.

use crate::{
    Effect, Hash128, IConst, IEnumDef, IFnBody, IFnSig, IInlineExtern, IParam, IResourceDef,
    IStructDef, IType, ITypeParam, InterfaceSummary, OwnedJsonGraphInterfaceEntry, OwnedJsonTarget,
    ParamMode, ReturnBorrowSummary, ReturnRegionSummary,
};

/// The interface-artifact format version. Bump on ANY encoding change; a bump invalidates every
/// cached summary (an old version fails closed on read) and changes `interface_hash` (the version is
/// part of the hashed surface).
pub const FORMAT_VERSION: u32 = 21;

const MAX_TYPE_DEPTH: u32 = 128;

/// Narrow a length to the format's `u32` length-prefix width, or panic loudly. This is
/// producer-side, compiler-internal data (interface surfaces built from the compiler's own source
/// text) — never user input — so a hard panic is the correct fail-loud behavior here, matching the
/// repo convention that panics are for compiler-internal invariants. (The reader stays Err-based:
/// a malformed/truncated buffer from disk is untrusted and must return [`DecodeError`], never panic.)
fn u32_len(n: usize) -> u32 {
    u32::try_from(n)
        .unwrap_or_else(|_| panic!("interface summary field exceeds u32::MAX bytes — the format uses u32 length prefixes"))
}

// ---- writer -------------------------------------------------------------------------------------

pub(crate) struct Writer {
    pub(crate) buf: Vec<u8>,
}

impl Writer {
    pub(crate) fn new() -> Writer {
        Writer { buf: Vec::new() }
    }
    pub(crate) fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn opt_u32(&mut self, v: Option<u32>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.u32(x);
            }
            None => self.u8(0),
        }
    }
    fn str(&mut self, s: &str) {
        self.u32(u32_len(s.len()));
        self.buf.extend_from_slice(s.as_bytes());
    }
    fn opt_str(&mut self, s: &Option<String>) {
        match s {
            Some(x) => {
                self.u8(1);
                self.str(x);
            }
            None => self.u8(0),
        }
    }
    /// Write a length prefix and then invoke `f` once per element.
    fn seq<T>(&mut self, items: &[T], mut f: impl FnMut(&mut Writer, &T)) {
        self.u32(u32_len(items.len()));
        for it in items {
            f(self, it);
        }
    }
}

fn write_type(w: &mut Writer, t: &IType) {
    match t {
        IType::Named { path, args } => {
            w.u8(0);
            w.str(path);
            w.seq(args, write_type);
        }
        IType::Tuple(elems) => {
            w.u8(1);
            w.seq(elems, write_type);
        }
        IType::FixedArray { element, length } => {
            w.u8(3);
            write_type(w, element);
            w.u32(*length);
        }
        IType::Fn {
            params,
            ret,
            return_borrow,
            return_region,
            return_cleanup,
        } => {
            w.u8(2);
            w.seq(params, write_param);
            write_type(w, ret);
            write_return_borrow(w, return_borrow);
            write_return_region(w, return_region);
            write_return_cleanup(w, *return_cleanup);
        }
    }
}

fn write_param(w: &mut Writer, p: &IParam) {
    w.u8(match p.mode {
        ParamMode::ByValue => 0,
        ParamMode::Out => 1,
        ParamMode::Borrow => 2,
        ParamMode::BorrowMut => 3,
    });
    write_type(w, &p.ty);
}

fn write_roots(w: &mut Writer, params: &[u32], captures: &[u32]) {
    w.seq(params, |w, root| w.u32(*root));
    w.seq(captures, |w, root| w.u32(*root));
}

fn write_return_borrow(w: &mut Writer, summary: &ReturnBorrowSummary) {
    match summary {
        ReturnBorrowSummary::None => w.u8(0),
        ReturnBorrowSummary::Roots { params, captures } => {
            w.u8(1);
            write_roots(w, params, captures);
        }
    }
}

fn write_return_region(w: &mut Writer, summary: &ReturnRegionSummary) {
    match summary {
        ReturnRegionSummary::None => w.u8(0),
        ReturnRegionSummary::Roots { params, captures } => {
            w.u8(1);
            write_roots(w, params, captures);
        }
    }
}

fn write_type_params(w: &mut Writer, tps: &[ITypeParam]) {
    w.seq(tps, |w, tp| {
        w.str(&tp.name);
        w.opt_str(&tp.bound);
    });
}

fn write_effect(w: &mut Writer, e: Effect) {
    w.u8(match e {
        Effect::Pure => 0,
        Effect::Impure => 1,
        Effect::Unknown => 2,
    });
}

fn write_return_cleanup(w: &mut Writer, value: align_sema::hir::ReturnCleanupAbi) {
    w.u8(match value {
        align_sema::hir::ReturnCleanupAbi::None => 0,
        align_sema::hir::ReturnCleanupAbi::DynamicBit => 1,
    });
}

fn write_producer_certification(w: &mut Writer, value: crate::ProducerCertification) {
    w.u8(match value {
        crate::ProducerCertification::RevalidateGenericBody => 0,
        crate::ProducerCertification::ValidatedBody => 1,
    });
}

fn write_callback_path(w: &mut Writer, path: &[align_sema::hir::CallbackProjection]) {
    use align_sema::hir::CallbackProjection as P;
    w.seq(path, |w, p| match p {
        P::StructField(i) => { w.u8(0); w.u32(*i); }
        P::TupleElement(i) => { w.u8(1); w.u32(*i); }
        P::EnumPayload { variant, index } => { w.u8(2); w.u32(*variant); w.u32(*index); }
        P::OptionSome => w.u8(3), P::ResultOk => w.u8(4), P::ResultErr => w.u8(5),
        P::ArrayElement => w.u8(6),
    });
}
fn read_callback_path(r: &mut Reader<'_>) -> Result<Vec<align_sema::hir::CallbackProjection>, DecodeError> {
    use align_sema::hir::CallbackProjection as P;
    r.seq(|r| Ok(match r.u8()? {
        0 => P::StructField(r.u32()?), 1 => P::TupleElement(r.u32()?),
        2 => P::EnumPayload { variant: r.u32()?, index: r.u32()? },
        3 => P::OptionSome, 4 => P::ResultOk, 5 => P::ResultErr, 6 => P::ArrayElement,
        tag => return Err(DecodeError::BadTag { what: "callback projection", tag }),
    }))
}
fn write_callback_input(w: &mut Writer, input: &align_sema::hir::CallbackInput) {
    w.u32(input.parameter); write_callback_path(w, &input.path);
}
fn read_callback_input(r: &mut Reader<'_>) -> Result<align_sema::hir::CallbackInput, DecodeError> {
    Ok(align_sema::hir::CallbackInput { parameter: r.u32()?, path: read_callback_path(r)? })
}
fn write_callback_requirement(w: &mut Writer, row: &align_sema::hir::CallbackRequirement) {
    write_callback_input(w, &row.input);
    match row.read {
        align_sema::hir::CallbackRead::Environment => w.u8(0),
        align_sema::hir::CallbackRead::Argument(i) => { w.u8(1); w.u32(i); }
    }
}
fn read_callback_requirement(r: &mut Reader<'_>) -> Result<align_sema::hir::CallbackRequirement, DecodeError> {
    let input = read_callback_input(r)?;
    let read = match r.u8()? {
        0 => align_sema::hir::CallbackRead::Environment,
        1 => align_sema::hir::CallbackRead::Argument(r.u32()?),
        tag => return Err(DecodeError::BadTag { what: "callback read", tag }),
    };
    Ok(align_sema::hir::CallbackRequirement { input, read })
}
fn write_callback_source(w: &mut Writer, source: &align_sema::hir::CallbackSource) {
    use align_sema::hir::CallbackSource as S;
    match source {
        S::Parameter(input) => { w.u8(0); write_callback_input(w, input); }
        S::Known(effects) => {
            w.u8(1); w.bool(effects.environment_write);
            w.seq(&effects.argument_writes, |w, i| w.u32(*i));
        }
        S::Unknown => w.u8(2),
    }
}
fn read_callback_source(r: &mut Reader<'_>) -> Result<align_sema::hir::CallbackSource, DecodeError> {
    use align_sema::hir::{CallbackSource as S, CallbackEffects};
    Ok(match r.u8()? {
        0 => S::Parameter(read_callback_input(r)?),
        1 => S::Known(CallbackEffects { environment_write: r.bool()?, argument_writes: r.seq(|r| r.u32())? }),
        2 => S::Unknown,
        tag => return Err(DecodeError::BadTag { what: "callback source", tag }),
    })
}
fn write_callback_contract(w: &mut Writer, contract: &Option<align_sema::hir::CallbackContract>) {
    match contract {
        None => w.u8(0),
        Some(contract) => {
            w.u8(1); w.seq(&contract.requirements, write_callback_requirement);
            w.seq(&contract.returns, |w, row| {
                write_callback_path(w, &row.path); w.seq(&row.sources, write_callback_source);
            });
        }
    }
}
fn read_callback_contract(r: &mut Reader<'_>) -> Result<Option<align_sema::hir::CallbackContract>, DecodeError> {
    Ok(match r.u8()? {
        0 => None,
        1 => Some(align_sema::hir::CallbackContract {
            requirements: r.seq(read_callback_requirement)?,
            returns: r.seq(|r| Ok(align_sema::hir::CallbackReturn {
                path: read_callback_path(r)?, sources: r.seq(read_callback_source)?,
            }))?,
        }),
        tag => return Err(DecodeError::BadTag { what: "callback contract", tag }),
    })
}
fn write_access_root(w: &mut Writer, root: &align_sema::hir::MutableAccessRoot) {
    use align_sema::hir::MutableAccessRoot as R;
    match root { R::Contained(i) => { w.u8(0); w.u32(*i); }, R::Storage(i) => { w.u8(1); w.u32(*i); } }
}
fn read_access_root(r: &mut Reader<'_>) -> Result<align_sema::hir::MutableAccessRoot, DecodeError> {
    use align_sema::hir::MutableAccessRoot as R;
    match r.u8()? {
        0 => Ok(R::Contained(r.u32()?)), 1 => Ok(R::Storage(r.u32()?)),
        tag => Err(DecodeError::BadTag { what: "mutable-access root", tag }),
    }
}
fn write_mutable_access(w: &mut Writer, summary: &align_sema::hir::MutableAccessSummary) {
    match summary {
        None => w.u8(0),
        Some(effects) => {
            w.u8(1); w.seq(&effects.direct, write_access_root);
            w.seq(&effects.conditional, |w, row| {
                write_callback_requirement(w, &row.requirement); w.seq(&row.roots, write_access_root);
            });
        }
    }
}
fn read_mutable_access(r: &mut Reader<'_>, parameter_count: usize, generic: bool)
    -> Result<align_sema::hir::MutableAccessSummary, DecodeError>
{
    let summary = match r.u8()? {
        0 => None,
        1 => Some(align_sema::hir::MutableAccessEffects {
            direct: r.seq(read_access_root)?,
            conditional: r.seq(|r| Ok(align_sema::hir::ConditionalAccess {
                requirement: read_callback_requirement(r)?, roots: r.seq(read_access_root)?,
            }))?,
        }),
        tag => return Err(DecodeError::BadTag { what: "mutable-access option", tag }),
    };
    align_sema::hir::validate_mutable_access(&summary, parameter_count, generic).map_err(DecodeError::InvalidSummary)?;
    Ok(summary)
}

fn write_mutable_retention(w: &mut Writer, summary: &align_sema::hir::MutableRetentionSummary) {
    use align_sema::hir::MutableRetentionRoot;
    match summary {
        None => w.u8(0),
        Some(destinations) => {
            w.u8(1);
            w.seq(destinations, |w, destination| {
                w.bool(destination.may_mutate);
                w.seq(&destination.roots, |w, root| {
                    w.u8(match root {
                        MutableRetentionRoot::Contained(_) => 0,
                        MutableRetentionRoot::Storage(_) => 1,
                    });
                    w.u32(root.index());
                })
            });
        }
    }
}

fn read_mutable_retention(
    r: &mut Reader<'_>,
    params: &[IParam],
    generic: bool,
) -> Result<align_sema::hir::MutableRetentionSummary, DecodeError> {
    use align_sema::hir::MutableRetentionRoot;
    let summary = match r.u8()? {
        0 => None,
        1 => Some(r.seq(|r| {
            let may_mutate = r.bool()?;
            let roots = r.seq(|r| {
                let tag = r.u8()?;
                match tag {
                    0 => Ok(MutableRetentionRoot::Contained(r.u32()?)),
                    1 => Ok(MutableRetentionRoot::Storage(r.u32()?)),
                    tag => Err(DecodeError::BadTag {
                        what: "mutable-retention root",
                        tag,
                    }),
                }
            })?;
            Ok(align_sema::hir::MutableRetentionDestination { may_mutate, roots })
        })?),
        tag => {
            return Err(DecodeError::BadTag {
                what: "mutable-retention option",
                tag,
            });
        }
    };
    align_sema::hir::validate_mutable_retention(
        &summary,
        &params.iter().map(|param| param.mode).collect::<Vec<_>>(),
        generic,
    )
    .map_err(DecodeError::InvalidSummary)?;
    Ok(summary)
}

fn write_mutable_view_effect(w: &mut Writer, summary: &align_sema::hir::MutableViewEffectSummary) {
    use align_sema::hir::MutableRetentionRoot;
    let write_roots = |w: &mut Writer, roots: &[MutableRetentionRoot]| {
        w.seq(roots, |w, root| {
            w.u8(match root {
                MutableRetentionRoot::Contained(_) => 0,
                MutableRetentionRoot::Storage(_) => 1,
            });
            w.u32(root.index());
        });
    };
    match summary {
        None => w.u8(0),
        Some(effects) => {
            w.u8(1);
            w.seq(effects, |w, effect| match effect {
                None => w.u8(0),
                Some(effect) => {
                    w.u8(1);
                    w.u8(u8::from(effect.may_write_original)
                        | (u8::from(effect.must_write_original_element) << 1)
                        | (u8::from(effect.may_rebind) << 2)
                        | (u8::from(effect.must_rebind) << 3));
                    write_roots(w, &effect.write_roots);
                    write_roots(w, &effect.rebind_roots);
                }
            });
        }
    }
}

fn read_mutable_view_effect(
    r: &mut Reader<'_>,
    parameter_count: usize,
    generic: bool,
) -> Result<align_sema::hir::MutableViewEffectSummary, DecodeError> {
    use align_sema::hir::{MutableRetentionRoot, MutableViewEffect};
    let read_roots = |r: &mut Reader<'_>| -> Result<Vec<MutableRetentionRoot>, DecodeError> {
        let count = usize::try_from(r.u32()?)
            .map_err(|_| DecodeError::InvalidSummary("mutable-view-effect count"))?;
        if count > parameter_count.saturating_mul(2) {
            return Err(DecodeError::InvalidSummary("mutable-view-effect count"));
        }
        let mut roots = Vec::with_capacity(count);
        for _ in 0..count {
            let tag = r.u8()?;
            let ordinal = match tag {
                0 | 1 => r.u32()?,
                tag => {
                    return Err(DecodeError::BadTag {
                        what: "mutable-view-effect root",
                        tag,
                    });
                }
            };
            if usize::try_from(ordinal).map_or(true, |ordinal| ordinal >= parameter_count) {
                return Err(DecodeError::InvalidSummary("mutable-view-effect roots"));
            }
            let root = if tag == 0 {
                MutableRetentionRoot::Contained(ordinal)
            } else {
                MutableRetentionRoot::Storage(ordinal)
            };
            if roots.last().is_some_and(|previous| *previous >= root) {
                return Err(DecodeError::InvalidSummary("mutable-view-effect roots"));
            }
            roots.push(root);
        }
        Ok(roots)
    };
    let summary = match r.u8()? {
        0 => return Ok(None),
        1 => {
            let count = usize::try_from(r.u32()?)
                .map_err(|_| DecodeError::InvalidSummary("mutable-view-effect count"))?;
            if generic || count != parameter_count {
                return Err(DecodeError::InvalidSummary("mutable-view-effect count"));
            }
            let mut effects = Vec::with_capacity(count);
            for _ in 0..count {
                let effect = match r.u8()? {
                    0 => None,
                    1 => {
                        let flags = r.u8()?;
                        if flags & 0xf0 != 0
                            || (flags & 0x02 != 0 && flags & 0x01 == 0)
                            || (flags & 0x08 != 0 && flags & 0x04 == 0)
                        {
                            return Err(DecodeError::InvalidSummary("mutable-view-effect flags"));
                        }
                        let write_roots = read_roots(r)?;
                        let rebind_roots = read_roots(r)?;
                        if flags & 0x04 == 0 && !rebind_roots.is_empty() {
                            return Err(DecodeError::InvalidSummary("mutable-view-effect roots"));
                        }
                        Some(MutableViewEffect {
                            may_write_original: flags & 0x01 != 0,
                            must_write_original_element: flags & 0x02 != 0,
                            may_rebind: flags & 0x04 != 0,
                            must_rebind: flags & 0x08 != 0,
                            write_roots,
                            rebind_roots,
                        })
                    }
                    tag => {
                        return Err(DecodeError::BadTag {
                            what: "mutable-view-effect option",
                            tag,
                        });
                    }
                };
                effects.push(effect);
            }
            Some(effects)
        }
        tag => {
            return Err(DecodeError::BadTag {
                what: "mutable-view-effect option",
                tag,
            });
        }
    };
    Ok(summary)
}

pub(crate) fn write_fn(w: &mut Writer, f: &IFnSig) {
    w.str(&f.name);
    write_type_params(w, &f.type_params);
    w.seq(&f.params, write_param);
    write_type(w, &f.ret);
    write_return_borrow(w, &f.return_borrow);
    write_return_region(w, &f.return_region);
    write_return_cleanup(w, f.return_cleanup);
    write_drop_state_effects(w, &f.drop_state_effects);
    write_producer_certification(w, f.producer_certification);
    write_effect(w, f.effect);
    w.seq(&f.parallel_transfer_params, |w, root| w.u32(*root));
    write_mutable_access(w, &f.mutable_access);
    write_callback_contract(w, &f.callback_contract);
    write_mutable_retention(w, &f.mutable_retention);
    write_mutable_view_effect(w, &f.mutable_view_effect);
    w.bool(f.resource_hook_body);
    write_fn_body(w, &f.body);
}

fn write_fn_body(w: &mut Writer, body: &IFnBody) {
    match body {
        IFnBody::Absent => w.u8(0),
        IFnBody::GenericTemplate(source) => {
            w.u8(1);
            w.str(source);
        }
        IFnBody::ConcreteInline {
            policy_version,
            source,
            externs,
        } => {
            w.u8(2);
            w.u32(*policy_version);
            w.str(source);
            w.seq(externs, |w, external| {
                w.opt_str(&external.link);
                w.str(&external.name);
                w.seq(&external.params, write_type);
                write_type(w, &external.ret);
            });
        }
    }
}

fn write_drop_state_effects(w: &mut Writer, effects: &[align_sema::hir::DropStateEffect]) {
    w.seq(effects, |w, effect| w.u8(match effect {
        align_sema::hir::DropStateEffect::NotApplicable => 0,
        align_sema::hir::DropStateEffect::Invariant => 1,
        align_sema::hir::DropStateEffect::MayChange => 2,
        align_sema::hir::DropStateEffect::Deferred => 3,
    }));
}

pub(crate) fn write_struct(w: &mut Writer, s: &IStructDef) {
    w.str(&s.name);
    write_type_params(w, &s.type_params);
    w.seq(&s.fields, |w, (name, ty)| {
        w.str(name);
        write_type(w, ty);
    });
    w.opt_u32(s.align);
    w.bool(s.c_repr);
    w.opt_str(&s.generic_body);
}

pub(crate) fn write_owned_json_entry(w: &mut Writer, entry: &OwnedJsonGraphInterfaceEntry) {
    w.str(&entry.type_name);
    w.u32(u32_len(entry.envelope.len()));
    w.buf.extend_from_slice(&entry.envelope);
}

pub(crate) fn write_enum(w: &mut Writer, e: &IEnumDef) {
    w.str(&e.name);
    write_type_params(w, &e.type_params);
    w.seq(&e.variants, |w, (name, payload)| {
        w.str(name);
        w.seq(payload, write_type);
    });
    w.opt_str(&e.generic_body);
}

pub(crate) fn write_resource(w: &mut Writer, resource: &IResourceDef) {
    w.str(&resource.name);
    write_type_params(w, &resource.type_params);
    w.u32(resource.generic_arity);
    w.u32(resource.representation_version);
    w.str(&resource.drop_thunk);
    w.buf.extend_from_slice(&resource.drop_abi_fingerprint);
}

pub(crate) fn write_const(w: &mut Writer, c: &IConst) {
    w.str(&c.name);
    match &c.ty {
        Some(t) => {
            w.u8(1);
            write_type(w, t);
        }
        None => w.u8(0),
    }
    w.str(&c.value_src);
}

/// Write the interface **surface** (version + unit path + fns + structs + enums + consts). This is
/// exactly the input to `interface_hash` — capabilities (link-summary) and the hashes themselves are
/// excluded.
fn write_surface(w: &mut Writer, s: &InterfaceSummary) {
    w.u32(FORMAT_VERSION);
    w.str(&s.unit);
    w.seq(&s.fns, write_fn);
    w.seq(&s.structs, write_struct);
    w.seq(&s.owned_json_graphs, write_owned_json_entry);
    w.seq(&s.enums, write_enum);
    w.seq(&s.resources, write_resource);
    w.seq(&s.consts, write_const);
}

/// The canonical bytes of the interface surface — the input to `interface_hash`.
pub fn encode_interface_surface(s: &InterfaceSummary) -> Vec<u8> {
    let mut w = Writer::new();
    write_surface(&mut w, s);
    w.buf
}

/// Serialize a complete summary (surface + capabilities + both hashes) into the on-disk artifact
/// byte form. Round-trips through [`deserialize`].
pub fn serialize(s: &InterfaceSummary) -> Vec<u8> {
    let mut w = Writer::new();
    write_surface(&mut w, s);
    w.seq(&s.capabilities, |w, c| w.str(c));
    w.u64(s.interface_hash.lo);
    w.u64(s.interface_hash.hi);
    w.u64(s.impl_hash.lo);
    w.u64(s.impl_hash.hi);
    w.buf
}

// ---- reader -------------------------------------------------------------------------------------

/// A failure decoding an interface artifact. Every variant is a fail-closed rejection (never a
/// partial / guessed value).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The leading format version is not one this build understands (a newer/older/foreign artifact).
    UnknownVersion(u32),
    /// The buffer ended mid-field.
    Truncated,
    /// An enum discriminant tag was out of range.
    BadTag { what: &'static str, tag: u8 },
    /// A length-prefixed string was not valid UTF-8.
    BadUtf8,
    /// Bytes remained after the summary was fully read (a length/format mismatch).
    TrailingBytes,
    /// The decoded public surface does not match the fingerprint stored in the artifact.
    /// This catches a stale or modified effect bit/signature/layout before a consumer can trust it.
    InterfaceHashMismatch,
    /// A provenance summary was not canonical or referenced a root unavailable in an exported
    /// interface.
    InvalidSummary(&'static str),
    /// A target-bound owned-JSON envelope or descriptor was malformed, non-canonical, or belonged
    /// to a different compiler target.
    InvalidOwnedJson(&'static str),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::UnknownVersion(v) => {
                write!(f, "unknown interface format version {v} (this build understands {FORMAT_VERSION})")
            }
            DecodeError::Truncated => write!(f, "interface artifact is truncated"),
            DecodeError::BadTag { what, tag } => write!(f, "invalid {what} tag byte {tag}"),
            DecodeError::BadUtf8 => write!(f, "interface artifact contains invalid UTF-8"),
            DecodeError::TrailingBytes => write!(f, "interface artifact has trailing bytes"),
            DecodeError::InterfaceHashMismatch => write!(f, "interface artifact surface does not match its stored hash"),
            DecodeError::InvalidSummary(reason) => {
                write!(f, "invalid interface provenance summary: {reason}")
            }
            DecodeError::InvalidOwnedJson(reason) => {
                write!(f, "invalid owned JSON interface descriptor: {reason}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(n).ok_or(DecodeError::Truncated)?;
        let s = self.buf.get(self.pos..end).ok_or(DecodeError::Truncated)?;
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(DecodeError::BadTag { what: "bool", tag }),
        }
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn opt_u32(&mut self) -> Result<Option<u32>, DecodeError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.u32()?)),
            tag => Err(DecodeError::BadTag { what: "option", tag }),
        }
    }
    fn str(&mut self) -> Result<String, DecodeError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes).map(|s| s.to_string()).map_err(|_| DecodeError::BadUtf8)
    }
    fn opt_str(&mut self) -> Result<Option<String>, DecodeError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str()?)),
            tag => Err(DecodeError::BadTag { what: "option", tag }),
        }
    }
    /// Read a length prefix, then `f` that many times.
    fn seq<T>(&mut self, mut f: impl FnMut(&mut Reader<'a>) -> Result<T, DecodeError>) -> Result<Vec<T>, DecodeError> {
        let n = self.u32()? as usize;
        let mut out = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            out.push(f(self)?);
        }
        Ok(out)
    }
    fn finish(self) -> Result<(), DecodeError> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(DecodeError::TrailingBytes)
        }
    }
}

fn read_type(r: &mut Reader<'_>) -> Result<IType, DecodeError> {
    read_type_at_depth(r, 1)
}

fn read_type_at_depth(r: &mut Reader<'_>, depth: u32) -> Result<IType, DecodeError> {
    if depth > MAX_TYPE_DEPTH {
        return Err(DecodeError::InvalidSummary(
            "interface type nesting exceeds 128 records",
        ));
    }
    match r.u8()? {
        0 => Ok(IType::Named {
            path: r.str()?,
            args: r.seq(|r| read_type_at_depth(r, depth + 1))?,
        }),
        1 => Ok(IType::Tuple(r.seq(|r| read_type_at_depth(r, depth + 1))?)),
        2 => {
            let params = r.seq(|r| read_param_at_depth(r, depth + 1))?;
            let ret = Box::new(read_type_at_depth(r, depth + 1)?);
            let return_borrow = read_return_borrow(r, params.len())?;
            let return_region = read_return_region(r, params.len())?;
            let return_cleanup = read_return_cleanup(r)?;
            Ok(IType::Fn { params, ret, return_borrow, return_region, return_cleanup })
        }
        3 => Ok(IType::FixedArray {
            element: Box::new(read_type_at_depth(r, depth + 1)?),
            length: r.u32()?,
        }),
        tag => Err(DecodeError::BadTag { what: "type", tag }),
    }
}

fn read_param(r: &mut Reader<'_>) -> Result<IParam, DecodeError> {
    read_param_at_depth(r, 1)
}

fn read_param_at_depth(r: &mut Reader<'_>, depth: u32) -> Result<IParam, DecodeError> {
    let mode = match r.u8()? {
        0 => ParamMode::ByValue,
        1 => ParamMode::Out,
        2 => ParamMode::Borrow,
        3 => ParamMode::BorrowMut,
        tag => return Err(DecodeError::BadTag { what: "parameter mode", tag }),
    };
    Ok(IParam { mode, ty: read_type_at_depth(r, depth)? })
}

fn validate_roots(
    params: &[u32],
    captures: &[u32],
    param_count: usize,
) -> Result<(), DecodeError> {
    if params.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(DecodeError::InvalidSummary(
            "parameter roots must be strictly increasing",
        ));
    }
    if params.iter().any(|root| *root as usize >= param_count) {
        return Err(DecodeError::InvalidSummary(
            "parameter root is outside the signature",
        ));
    }
    if !captures.is_empty() {
        return Err(DecodeError::InvalidSummary(
            "capture roots are forbidden in exported interfaces",
        ));
    }
    if params.is_empty() {
        return Err(DecodeError::InvalidSummary(
            "an empty root set must use the canonical None tag",
        ));
    }
    Ok(())
}

fn validate_transfer_roots(params: &[u32], param_count: usize) -> Result<(), DecodeError> {
    if params.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(DecodeError::InvalidSummary(
            "parallel-transfer roots must be strictly increasing",
        ));
    }
    if params.iter().any(|root| *root as usize >= param_count) {
        return Err(DecodeError::InvalidSummary(
            "parallel-transfer root is outside the signature",
        ));
    }
    Ok(())
}

fn read_roots(
    r: &mut Reader<'_>,
    param_count: usize,
) -> Result<(Vec<u32>, Vec<u32>), DecodeError> {
    let params = r.seq(|r| r.u32())?;
    let captures = r.seq(|r| r.u32())?;
    validate_roots(&params, &captures, param_count)?;
    Ok((params, captures))
}

fn read_return_borrow(
    r: &mut Reader<'_>,
    param_count: usize,
) -> Result<ReturnBorrowSummary, DecodeError> {
    match r.u8()? {
        0 => Ok(ReturnBorrowSummary::None),
        1 => {
            let (params, captures) = read_roots(r, param_count)?;
            Ok(ReturnBorrowSummary::Roots { params, captures })
        }
        tag => Err(DecodeError::BadTag { what: "return-borrow summary", tag }),
    }
}

fn read_return_region(
    r: &mut Reader<'_>,
    param_count: usize,
) -> Result<ReturnRegionSummary, DecodeError> {
    match r.u8()? {
        0 => Ok(ReturnRegionSummary::None),
        1 => {
            let (params, captures) = read_roots(r, param_count)?;
            Ok(ReturnRegionSummary::Roots { params, captures })
        }
        tag => Err(DecodeError::BadTag { what: "return-region summary", tag }),
    }
}

fn read_type_params(r: &mut Reader<'_>) -> Result<Vec<ITypeParam>, DecodeError> {
    r.seq(|r| Ok(ITypeParam { name: r.str()?, bound: r.opt_str()? }))
}

fn read_effect(r: &mut Reader<'_>) -> Result<Effect, DecodeError> {
    match r.u8()? {
        0 => Ok(Effect::Pure),
        1 => Ok(Effect::Impure),
        2 => Ok(Effect::Unknown),
        tag => Err(DecodeError::BadTag { what: "effect", tag }),
    }
}

fn read_return_cleanup(
    r: &mut Reader<'_>,
) -> Result<align_sema::hir::ReturnCleanupAbi, DecodeError> {
    match r.u8()? {
        0 => Ok(align_sema::hir::ReturnCleanupAbi::None),
        1 => Ok(align_sema::hir::ReturnCleanupAbi::DynamicBit),
        tag => Err(DecodeError::BadTag { what: "return cleanup ABI", tag }),
    }
}

fn read_producer_certification(
    r: &mut Reader<'_>,
) -> Result<crate::ProducerCertification, DecodeError> {
    match r.u8()? {
        0 => Ok(crate::ProducerCertification::RevalidateGenericBody),
        1 => Ok(crate::ProducerCertification::ValidatedBody),
        tag => Err(DecodeError::BadTag {
            what: "producer certification",
            tag,
        }),
    }
}

fn read_drop_state_effects(
    r: &mut Reader<'_>,
) -> Result<Vec<align_sema::hir::DropStateEffect>, DecodeError> {
    r.seq(|r| match r.u8()? {
        0 => Ok(align_sema::hir::DropStateEffect::NotApplicable),
        1 => Ok(align_sema::hir::DropStateEffect::Invariant),
        2 => Ok(align_sema::hir::DropStateEffect::MayChange),
        3 => Ok(align_sema::hir::DropStateEffect::Deferred),
        tag => Err(DecodeError::BadTag { what: "drop-state effect", tag }),
    })
}

fn read_fn(r: &mut Reader<'_>) -> Result<IFnSig, DecodeError> {
    let name = r.str()?;
    let type_params = read_type_params(r)?;
    let params = r.seq(read_param)?;
    let ret = read_type(r)?;
    let return_borrow = read_return_borrow(r, params.len())?;
    let return_region = read_return_region(r, params.len())?;
    let return_cleanup = read_return_cleanup(r)?;
    let drop_state_effects = read_drop_state_effects(r)?;
    if drop_state_effects.len() != params.len() {
        return Err(DecodeError::InvalidSummary("drop-state effect arity disagrees with parameters"));
    }
    let generic = !type_params.is_empty();
    for (parameter, drop_state) in params.iter().zip(&drop_state_effects) {
        let valid = if generic {
            (*drop_state == align_sema::hir::DropStateEffect::Deferred)
                == (parameter.mode == ParamMode::BorrowMut)
        } else if parameter.mode == ParamMode::BorrowMut {
            *drop_state != align_sema::hir::DropStateEffect::Deferred
        } else {
            *drop_state == align_sema::hir::DropStateEffect::NotApplicable
        };
        if !valid {
            return Err(DecodeError::InvalidSummary("drop-state effect disagrees with parameter mode or template state"));
        }
    }
    let producer_certification = read_producer_certification(r)?;
    let effect = read_effect(r)?;
    let parallel_transfer_params = r.seq(|r| r.u32())?;
    validate_transfer_roots(&parallel_transfer_params, params.len())?;
    let mutable_access = read_mutable_access(r, params.len(), !type_params.is_empty())?;
    let callback_contract = read_callback_contract(r)?;
    align_sema::hir::validate_callback_record_order(&callback_contract, params.len(), !type_params.is_empty()).map_err(DecodeError::InvalidSummary)?;
    let mutable_retention = read_mutable_retention(r, &params, !type_params.is_empty())?;
    let mutable_view_effect = read_mutable_view_effect(r, params.len(), !type_params.is_empty())?;
    let resource_hook_body = r.bool()?;
    let body = read_fn_body(r)?;
    let certification_matches_body = match producer_certification {
        crate::ProducerCertification::RevalidateGenericBody => {
            !type_params.is_empty() && matches!(body, IFnBody::GenericTemplate(_))
        }
        crate::ProducerCertification::ValidatedBody => {
            type_params.is_empty() && !matches!(body, IFnBody::GenericTemplate(_))
        }
    };
    if !certification_matches_body {
        return Err(DecodeError::InvalidSummary(
            "producer certification disagrees with function body presence",
        ));
    }
    Ok(IFnSig {
        name,
        type_params,
        params,
        ret,
        return_borrow,
        return_region,
        return_cleanup,
        drop_state_effects,
        producer_certification,
        effect,
        parallel_transfer_params,
        mutable_access,
        callback_contract,
        mutable_retention,
        mutable_view_effect,
        resource_hook_body,
        body,
    })
}

fn read_fn_body(r: &mut Reader<'_>) -> Result<IFnBody, DecodeError> {
    match r.u8()? {
        0 => Ok(IFnBody::Absent),
        1 => Ok(IFnBody::GenericTemplate(r.str()?)),
        2 => {
            let policy_version = r.u32()?;
            if policy_version != crate::INLINE_BODY_POLICY_VERSION {
                return Err(DecodeError::InvalidSummary(
                    "unsupported concrete-inline policy version",
                ));
            }
            let source = r.str()?;
            let externs = r.seq(|r| {
                Ok(IInlineExtern {
                    link: r.opt_str()?,
                    name: r.str()?,
                    params: r.seq(read_type)?,
                    ret: read_type(r)?,
                })
            })?;
            if externs.windows(2).any(|pair| {
                (pair[0].link.as_deref(), pair[0].name.as_str())
                    >= (pair[1].link.as_deref(), pair[1].name.as_str())
            }) || {
                let mut symbols = align_hash::HashSet::default();
                externs
                    .iter()
                    .any(|external| !symbols.insert(external.name.as_str()))
            } {
                return Err(DecodeError::InvalidSummary(
                    "concrete-inline externs are not canonical",
                ));
            }
            Ok(IFnBody::ConcreteInline {
                policy_version,
                source,
                externs,
            })
        }
        tag => Err(DecodeError::BadTag {
            what: "function body",
            tag,
        }),
    }
}

fn read_struct(r: &mut Reader<'_>) -> Result<IStructDef, DecodeError> {
    Ok(IStructDef {
        name: r.str()?,
        type_params: read_type_params(r)?,
        fields: r.seq(|r| Ok((r.str()?, read_type(r)?)))?,
        align: r.opt_u32()?,
        c_repr: r.bool()?,
        generic_body: r.opt_str()?,
    })
}

fn read_enum(r: &mut Reader<'_>) -> Result<IEnumDef, DecodeError> {
    Ok(IEnumDef {
        name: r.str()?,
        type_params: read_type_params(r)?,
        variants: r.seq(|r| Ok((r.str()?, r.seq(read_type)?)))?,
        generic_body: r.opt_str()?,
    })
}

fn read_resource(r: &mut Reader<'_>) -> Result<IResourceDef, DecodeError> {
    let name = r.str()?;
    let type_params = read_type_params(r)?;
    let generic_arity = r.u32()?;
    let representation_version = r.u32()?;
    let drop_thunk = r.str()?;
    let fingerprint = r.take(16)?;
    let mut drop_abi_fingerprint = [0u8; 16];
    drop_abi_fingerprint.copy_from_slice(fingerprint);
    Ok(IResourceDef {
        name,
        type_params,
        generic_arity,
        representation_version,
        drop_thunk,
        drop_abi_fingerprint,
    })
}

fn read_const(r: &mut Reader<'_>) -> Result<IConst, DecodeError> {
    let name = r.str()?;
    let ty = match r.u8()? {
        0 => None,
        1 => Some(read_type(r)?),
        tag => return Err(DecodeError::BadTag { what: "option", tag }),
    };
    Ok(IConst { name, ty, value_src: r.str()? })
}

fn read_owned_json_entry(r: &mut Reader<'_>) -> Result<OwnedJsonGraphInterfaceEntry, DecodeError> {
    let type_name = r.str()?;
    let len = usize::try_from(r.u32()?)
        .map_err(|_| DecodeError::InvalidOwnedJson("owned JSON envelope length"))?;
    let envelope = r.take(len)?.to_vec();
    Ok(OwnedJsonGraphInterfaceEntry {
        type_name,
        envelope,
    })
}

/// Deserialize a complete summary from its artifact byte form. Fail-closed: an unknown format
/// version, a truncated buffer, a bad tag, invalid UTF-8, trailing bytes, or a stale/mismatched
/// surface hash all return an error.
pub fn deserialize(bytes: &[u8]) -> Result<InterfaceSummary, DecodeError> {
    deserialize_impl(bytes, None)
}

/// Decode and additionally bind every owned-JSON descriptor envelope to `target` before returning
/// the summary to an interface consumer or cache lookup.
pub fn deserialize_for_target(
    bytes: &[u8],
    target: &OwnedJsonTarget,
) -> Result<InterfaceSummary, DecodeError> {
    deserialize_impl(bytes, Some(target))
}

fn deserialize_impl(
    bytes: &[u8],
    target: Option<&OwnedJsonTarget>,
) -> Result<InterfaceSummary, DecodeError> {
    let mut r = Reader::new(bytes);
    let version = r.u32()?;
    if version != FORMAT_VERSION {
        return Err(DecodeError::UnknownVersion(version));
    }
    let unit = r.str()?;
    let fns = r.seq(read_fn)?;
    let structs = r.seq(read_struct)?;
    let owned_json_graphs = r.seq(read_owned_json_entry)?;
    let enums = r.seq(read_enum)?;
    let resources = r.seq(read_resource)?;
    let consts = r.seq(read_const)?;
    let surface_len = r.pos;
    let capabilities = r.seq(|r| r.str())?;
    let interface_hash = Hash128 { lo: r.u64()?, hi: r.u64()? };
    let impl_hash = Hash128 { lo: r.u64()?, hi: r.u64()? };
    r.finish()?;
    let summary = InterfaceSummary {
        unit,
        fns,
        structs,
        owned_json_graphs,
        enums,
        resources,
        consts,
        capabilities,
        interface_hash,
        impl_hash,
    };
    if !crate::decoded_parallel_transfer_roots_are_borrow_capable(&summary) {
        return Err(DecodeError::InvalidSummary(
            "parallel-transfer root is not borrow-capable",
        ));
    }
    crate::owned_json::validate_entries(&summary.structs, &summary.owned_json_graphs, target)
        .map_err(DecodeError::InvalidOwnedJson)?;
    if Hash128::of(&bytes[..surface_len]) != summary.interface_hash {
        return Err(DecodeError::InterfaceHashMismatch);
    }
    crate::validate_mutable_view_effects(&summary).map_err(DecodeError::InvalidSummary)?;
    if matches!(
        crate::validate_for_import(&summary),
        Err(crate::ImportCompatibilityError::DropStateEffectMismatch)
    ) {
        return Err(DecodeError::InvalidSummary(
            "drop-state effect disagrees with resolved parameter ownership",
        ));
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    #[test]
    fn packed_bits_use_the_named_interface_leaf() {
        let leaf = IType::Named { path: "bitset".into(), args: Vec::new() };
        let bytes = [0, 6, 0, 0, 0, b'b', b'i', b't', b's', b'e', b't', 0, 0, 0, 0];
        let mut writer = Writer::new();
        write_type(&mut writer, &leaf);
        assert_eq!(writer.buf, bytes);
        assert_eq!(read_type(&mut Reader::new(&bytes)), Ok(leaf));
        for end in 0..bytes.len() {
            assert!(read_type(&mut Reader::new(&bytes[..end])).is_err());
        }
    }

    use super::*;
    #[test]
    fn tuple_carrier_interface_round_trip() {
        let named = |name: &str, args| IType::Named {
            path: name.into(),
            args,
        };
        let tuple = IType::Tuple(vec![named("i64", vec![]), named("bool", vec![])]);
        let ty = named("Result", vec![tuple.clone(), named("Error", vec![])]);
        // Existing structural IType codec: Named=0, Tuple=1; every count is u32 LE.
        let expected = vec![
            0, 6, 0, 0, 0, b'R', b'e', b's', b'u', b'l', b't', 2, 0, 0, 0, 1, 2, 0, 0, 0, 0, 3, 0,
            0, 0, b'i', b'6', b'4', 0, 0, 0, 0, 0, 4, 0, 0, 0, b'b', b'o', b'o', b'l', 0, 0, 0, 0,
            0, 5, 0, 0, 0, b'E', b'r', b'r', b'o', b'r', 0, 0, 0, 0,
        ];
        let mut writer = Writer::new();
        write_type(&mut writer, &ty);
        assert_eq!(writer.buf, expected);
        let mut reader = Reader::new(&expected);
        assert_eq!(read_type(&mut reader), Ok(ty));
        assert_eq!(reader.finish(), Ok(()));
        for end in 0..expected.len() {
            assert!(read_type(&mut Reader::new(&expected[..end])).is_err());
        }
        let changed = named(
            "Result",
            vec![
                IType::Tuple(vec![named("i64", vec![]), named("i64", vec![])]),
                named("Error", vec![]),
            ],
        );
        let mut writer = Writer::new();
        write_type(&mut writer, &changed);
        assert_ne!(writer.buf, expected);
        for ty in [
            named("Option", vec![tuple.clone()]),
            named("Choice", vec![tuple]),
        ] {
            let mut writer = Writer::new();
            write_type(&mut writer, &ty);
            let mut reader = Reader::new(&writer.buf);
            assert_eq!(read_type(&mut reader), Ok(ty));
            assert_eq!(reader.finish(), Ok(()));
        }
    }

    #[test]
    fn function_body_kinds_have_independent_v16_byte_goldens() {
        let i64_type = IType::Named {
            path: "i64".to_string(),
            args: Vec::new(),
        };
        let cases = [
            (IFnBody::Absent, vec![0]),
            (IFnBody::GenericTemplate(String::new()), vec![1, 0, 0, 0, 0]),
            (
                IFnBody::ConcreteInline {
                    policy_version: crate::INLINE_BODY_POLICY_VERSION,
                    source: String::new(),
                    externs: Vec::new(),
                },
                vec![2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
            (
                IFnBody::ConcreteInline {
                    policy_version: crate::INLINE_BODY_POLICY_VERSION,
                    source: String::new(),
                    externs: vec![IInlineExtern {
                        link: None,
                        name: "f".to_string(),
                        params: vec![i64_type.clone()],
                        ret: i64_type,
                    }],
                },
                vec![
                    2, 3, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, b'f', 1, 0, 0, 0, 0, 3,
                    0, 0, 0, b'i', b'6', b'4', 0, 0, 0, 0, 0, 3, 0, 0, 0, b'i', b'6', b'4', 0, 0,
                    0, 0,
                ],
            ),
        ];
        for (body, expected) in cases {
            let mut writer = Writer::new();
            write_fn_body(&mut writer, &body);
            assert_eq!(writer.buf, expected);
            let mut reader = Reader::new(&expected);
            assert_eq!(read_fn_body(&mut reader), Ok(body));
            assert_eq!(reader.finish(), Ok(()));
        }
    }

    #[test]
    fn concrete_inline_body_decode_rejects_tag_policy_and_duplicate_symbols() {
        assert_eq!(
            read_fn_body(&mut Reader::new(&[0xff])),
            Err(DecodeError::BadTag {
                what: "function body",
                tag: 0xff,
            })
        );
        for version in [0u32, 1, 2, 4] {
            let mut bytes = vec![2];
            bytes.extend_from_slice(&version.to_le_bytes());
            assert_eq!(
                read_fn_body(&mut Reader::new(&bytes)),
                Err(DecodeError::InvalidSummary(
                    "unsupported concrete-inline policy version"
                ))
            );
        }

        let duplicate = IFnBody::ConcreteInline {
            policy_version: crate::INLINE_BODY_POLICY_VERSION,
            source: String::new(),
            externs: vec![
                IInlineExtern {
                    link: None,
                    name: "same".to_string(),
                    params: Vec::new(),
                    ret: IType::Named {
                        path: "i64".to_string(),
                        args: Vec::new(),
                    },
                },
                IInlineExtern {
                    link: Some("m".to_string()),
                    name: "same".to_string(),
                    params: Vec::new(),
                    ret: IType::Named {
                        path: "i64".to_string(),
                        args: Vec::new(),
                    },
                },
            ],
        };
        let mut writer = Writer::new();
        write_fn_body(&mut writer, &duplicate);
        assert_eq!(
            read_fn_body(&mut Reader::new(&writer.buf)),
            Err(DecodeError::InvalidSummary(
                "concrete-inline externs are not canonical"
            ))
        );
    }

    #[test]
    fn drop_state_effect_tags_have_an_independent_v16_byte_golden() {
        use align_sema::hir::DropStateEffect::{Deferred, Invariant, MayChange, NotApplicable};
        let effects = vec![NotApplicable, Invariant, MayChange, Deferred];
        let expected = [4, 0, 0, 0, 0, 1, 2, 3];
        let mut writer = Writer::new();
        write_drop_state_effects(&mut writer, &effects);
        assert_eq!(writer.buf, expected);
        let mut reader = Reader::new(&expected);
        assert_eq!(read_drop_state_effects(&mut reader), Ok(effects));
        assert_eq!(reader.finish(), Ok(()));
        for end in 0..expected.len() {
            assert!(read_drop_state_effects(&mut Reader::new(&expected[..end])).is_err());
        }
        let mut bad_tag = expected;
        bad_tag[7] = 4;
        assert_eq!(
            read_drop_state_effects(&mut Reader::new(&bad_tag)),
            Err(DecodeError::BadTag { what: "drop-state effect", tag: 4 })
        );
    }

    #[test]
    fn mutable_retention_has_independent_byte_goldens_and_rejects_malformed_records() {
        use align_sema::hir::{MutableRetentionDestination as Destination, MutableRetentionRoot::{Contained, Storage}};
        let row = |may_mutate, roots| Destination { may_mutate, roots };
        let mutable = IParam { mode: ParamMode::BorrowMut, ty: IType::Named { path: "str".into(), args: Vec::new() } };
        let value = IParam { mode: ParamMode::ByValue, ty: mutable.ty.clone() };
        let params = vec![mutable, value];
        let cases = [
            (None, vec![0], params.clone()),
            (Some(vec![]), vec![1, 0, 0, 0, 0], vec![]),
            (Some(vec![row(false, vec![]), row(false, vec![])]), vec![1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], params.clone()),
            (Some(vec![row(true, vec![Contained(1)]), row(false, vec![])]), vec![1, 2, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0], params.clone()),
            (Some(vec![row(true, vec![Storage(1)]), row(false, vec![])]), vec![1, 2, 0, 0, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0], params.clone()),
        ];
        for (record, literal, parameters) in cases {
            let mut writer = Writer::new();
            write_mutable_retention(&mut writer, &record);
            assert_eq!(writer.buf, literal);
            let mut reader = Reader::new(&literal);
            assert_eq!(read_mutable_retention(&mut reader, &parameters, false), Ok(record));
            assert_eq!(reader.finish(), Ok(()));
            for end in 0..literal.len() {
                assert!(read_mutable_retention(&mut Reader::new(&literal[..end]), &parameters, false).is_err());
            }
        }
        for record in [
            Some(vec![]),
            Some(vec![row(true, vec![Contained(2)]), row(false, vec![])]),
            Some(vec![row(true, vec![Contained(1), Contained(1)]), row(false, vec![])]),
            Some(vec![row(true, vec![Storage(1), Contained(0)]), row(false, vec![])]),
            Some(vec![row(false, vec![]), row(false, vec![Contained(0)])]),
            Some(vec![row(false, vec![]), row(true, vec![])]),
        ] {
            let mut writer = Writer::new();
            write_mutable_retention(&mut writer, &record);
            let modes = params.iter().map(|p| p.mode).collect::<Vec<_>>();
            let expected = align_sema::hir::validate_mutable_retention(&record, &modes, false).map_err(DecodeError::InvalidSummary);
            assert!(expected.is_err());
            assert_eq!(read_mutable_retention(&mut Reader::new(&writer.buf), &params, false).map(|_| ()), expected);
        }
        assert!(matches!(read_mutable_retention(&mut Reader::new(&[2]), &params, false), Err(DecodeError::BadTag { what: "mutable-retention option", tag: 2 })));
        let bad_root = [1, 2, 0, 0, 0, 1, 1, 0, 0, 0, 2];
        assert!(matches!(read_mutable_retention(&mut Reader::new(&bad_root), &params, false), Err(DecodeError::BadTag { what: "mutable-retention root", tag: 2 })));
        assert!(read_mutable_retention(&mut Reader::new(&[1, 2, 0, 0, 0, 2]), &params, false).is_err());
        assert!(read_mutable_retention(&mut Reader::new(&[1, 0, 0, 0, 0]), &[], true).is_err());
        for mode in [ParamMode::ByValue, ParamMode::Borrow, ParamMode::Out] {
            assert!(align_sema::hir::validate_mutable_retention(&Some(vec![row(true, vec![])]), &[mode], false).is_err());
        }
    }

    #[test]
    fn mutable_access_has_independent_bytes_and_malformed_controls() {
        use align_sema::hir::MutableAccessRoot::{Contained, Storage};
        use align_sema::hir::{CallbackInput, CallbackProjection, CallbackRead,
            CallbackRequirement, ConditionalAccess, MutableAccessEffects};
        let vectors = [
            (None, vec![0]),
            (Some(Default::default()), vec![1, 0, 0, 0, 0, 0, 0, 0, 0]),
            (Some(align_sema::hir::MutableAccessEffects { direct: vec![Contained(2), Storage(0)], conditional: vec![] }), vec![1, 2, 0, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
            (Some(MutableAccessEffects {
                direct: vec![Contained(0)],
                conditional: vec![ConditionalAccess {
                    requirement: CallbackRequirement {
                        input: CallbackInput { parameter: 2, path: vec![CallbackProjection::StructField(1)] },
                        read: CallbackRead::Argument(0),
                    }, roots: vec![Storage(1)],
                }],
            }), vec![
                1, 1, 0, 0, 0, 0, 0, 0, 0, 0, // present, one direct Contained(0)
                1, 0, 0, 0, // one conditional
                2, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, // parameter 2, field 1
                1, 0, 0, 0, 0, // Argument(0)
                1, 0, 0, 0, 1, 1, 0, 0, 0, // one Storage(1)
            ]),
        ];
        for (record, bytes) in vectors {
            let mut writer = Writer::new();
            write_mutable_access(&mut writer, &record);
            assert_eq!(writer.buf, bytes);
            let mut reader = Reader::new(&bytes);
            assert_eq!(read_mutable_access(&mut reader, 3, false), Ok(record));
            assert!(reader.finish().is_ok());
            for end in 0..bytes.len() {
                assert!(read_mutable_access(&mut Reader::new(&bytes[..end]), 3, false).is_err());
            }
        }
        for bytes in [
            vec![2],
            vec![1, 1, 0, 0, 0, 2, 0, 0, 0, 0],
            vec![1, 1, 0, 0, 0, 0, 3, 0, 0, 0],
            vec![1, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 0, 0],
            vec![1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert!(read_mutable_access(&mut Reader::new(&bytes), 3, false).is_err(), "{bytes:?}");
        }
        assert!(read_mutable_access(&mut Reader::new(&[1, 0, 0, 0, 0]), 0, true).is_err());
        assert_eq!(read_mutable_access(&mut Reader::new(&[0]), 0, true), Ok(None));
    }

    #[test]
    fn callback_contract_has_independent_bytes_and_canonical_controls() {
        use align_sema::hir::{CallbackContract, CallbackEffects, CallbackInput, CallbackProjection as P,
            CallbackRead, CallbackRequirement, CallbackReturn, CallbackSource as S};
        let record = Some(CallbackContract {
            requirements: vec![CallbackRequirement { input: CallbackInput {
                parameter: 2, path: vec![P::ArrayElement, P::StructField(1)],
            }, read: CallbackRead::Environment }],
            returns: vec![CallbackReturn { path: vec![P::StructField(1)], sources: vec![
                S::Parameter(CallbackInput { parameter: 1, path: vec![] }),
                S::Known(CallbackEffects { environment_write: false, argument_writes: vec![0] }), S::Unknown,
            ] }],
        });
        let bytes = vec![
            1, // present
            1, 0, 0, 0, // requirements
            2, 0, 0, 0, 2, 0, 0, 0, // input ordinal and path count
            6, 0, 1, 0, 0, 0, 0, // array element, field 1, environment
            1, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, // return count, path, field 1
            3, 0, 0, 0, // sources
            0, 1, 0, 0, 0, 0, 0, 0, 0, // parameter 1, root path
            1, 0, 1, 0, 0, 0, 0, 0, 0, 0, // Known false, argument 0
            2, // Unknown must survive the known join
        ];
        for (record, bytes) in [(None, vec![0]), (Some(CallbackContract::default()), vec![1,0,0,0,0,0,0,0,0]), (record, bytes)] {
            let mut writer = Writer::new(); write_callback_contract(&mut writer, &record);
            assert_eq!(writer.buf, bytes);
            let mut reader = Reader::new(&bytes);
            assert_eq!(read_callback_contract(&mut reader), Ok(record.clone()));
            assert!(reader.finish().is_ok());
            assert!(align_sema::hir::validate_callback_record_order(&record, 3, false).is_ok());
            for end in 0..bytes.len() { assert!(read_callback_contract(&mut Reader::new(&bytes[..end])).is_err()); }
            if let Some(mut changed) = record.filter(|r| !r.requirements.is_empty()) {
                changed.requirements.push(changed.requirements[0].clone());
                assert!(align_sema::hir::validate_callback_record_order(&Some(changed), 3, false).is_err());
            }
        }
        for bytes in [vec![3], vec![1,2,0,0,0,0], vec![1,0,1,0,0,0,0,0,0]] {
            assert!(read_callback_source(&mut Reader::new(&bytes)).is_err());
        }
        assert!(align_sema::hir::validate_callback_record_order(&Some(CallbackContract::default()), 0, true).is_err());
    }

    #[test]
    fn function_record_pins_mutable_access_field_placement() {
        let function = IFnSig {
            name: "x".to_owned(), type_params: vec![], params: vec![],
            ret: IType::Tuple(vec![]),
            return_borrow: ReturnBorrowSummary::None,
            return_region: ReturnRegionSummary::None,
            return_cleanup: align_sema::hir::ReturnCleanupAbi::None,
            drop_state_effects: vec![],
            producer_certification: crate::ProducerCertification::ValidatedBody,
            effect: Effect::Pure, parallel_transfer_params: vec![],
            mutable_access: Some(Default::default()),
            callback_contract: None, mutable_retention: None, mutable_view_effect: None,
            resource_hook_body: false, body: IFnBody::Absent,
        };
        // Transcribed independently from the format-21 function table, including both neighbors.
        let bytes = [
            1, 0, 0, 0, b'x', // name
            0, 0, 0, 0, // type parameters
            0, 0, 0, 0, // parameters
            1, 0, 0, 0, 0, // empty tuple result
            0, 0, 0, // return borrow, region and cleanup
            0, 0, 0, 0, // drop effects
            1, 0, // validated producer, pure
            0, 0, 0, 0, // parallel transfer
            1, 0, 0, 0, 0, 0, 0, 0, 0, // present empty direct and conditional access
            0, // unavailable callback contract
            0, 0, // unavailable retention and view effects
            0, 0, // resource hook and absent body
        ];
        let mut writer = Writer::new();
        write_fn(&mut writer, &function);
        assert_eq!(writer.buf, bytes);
        let mut reader = Reader::new(&bytes);
        assert_eq!(read_fn(&mut reader), Ok(function));
        assert!(reader.finish().is_ok());
    }

    #[test]
    fn mutable_view_effect_has_independent_byte_goldens_and_rejects_malformed_records() {
        use align_sema::hir::{MutableRetentionRoot::Contained, MutableViewEffect};
        let effect = |flags: u8, rebind_roots| MutableViewEffect {
            may_write_original: flags & 1 != 0,
            must_write_original_element: flags & 2 != 0,
            may_rebind: flags & 4 != 0,
            must_rebind: flags & 8 != 0,
            write_roots: Vec::new(),
            rebind_roots,
        };
        let cases = [
            (None, vec![0], 0),
            (Some(vec![None]), vec![1, 1, 0, 0, 0, 0], 1),
            (
                Some(vec![Some(effect(0, vec![]))]),
                vec![1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                1,
            ),
            (
                Some(vec![Some(effect(3, vec![]))]),
                vec![1, 1, 0, 0, 0, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0],
                1,
            ),
            (
                Some(vec![Some(effect(12, vec![Contained(1)])), None]),
                vec![
                    1, 2, 0, 0, 0, 1, 12, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0,
                ],
                2,
            ),
        ];
        for (record, literal, parameter_count) in cases {
            let mut writer = Writer::new();
            write_mutable_view_effect(&mut writer, &record);
            assert_eq!(writer.buf, literal, "semantic-to-byte vector");
            let mut reader = Reader::new(&literal);
            assert_eq!(
                read_mutable_view_effect(&mut reader, parameter_count, false),
                Ok(record),
                "byte-to-semantic vector"
            );
            assert_eq!(reader.finish(), Ok(()));
            for end in 0..literal.len() {
                assert!(
                    read_mutable_view_effect(
                        &mut Reader::new(&literal[..end]),
                        parameter_count,
                        false
                    )
                    .is_err()
                );
            }
        }
        assert_eq!(
            read_mutable_view_effect(&mut Reader::new(&[2]), 0, false),
            Err(DecodeError::BadTag {
                what: "mutable-view-effect option",
                tag: 2
            })
        );
        assert_eq!(
            read_mutable_view_effect(&mut Reader::new(&[1, 2, 0, 0, 0]), 1, false),
            Err(DecodeError::InvalidSummary("mutable-view-effect count"))
        );
        assert_eq!(
            read_mutable_view_effect(&mut Reader::new(&[1, 1, 0, 0, 0, 1, 0x10]), 1, false),
            Err(DecodeError::InvalidSummary("mutable-view-effect flags"))
        );
        assert_eq!(
            read_mutable_view_effect(&mut Reader::new(&[1, 1, 0, 0, 0, 1, 2]), 1, false),
            Err(DecodeError::InvalidSummary("mutable-view-effect flags"))
        );
        let malformed = |flags: u8, write_roots: &[(u8, u32)], rebind_roots: &[(u8, u32)]| {
            let mut bytes = vec![1, 2, 0, 0, 0, 1, flags];
            bytes.extend_from_slice(&(write_roots.len() as u32).to_le_bytes());
            for &(tag, ordinal) in write_roots {
                bytes.push(tag);
                bytes.extend_from_slice(&ordinal.to_le_bytes());
            }
            bytes.extend_from_slice(&(rebind_roots.len() as u32).to_le_bytes());
            for &(tag, ordinal) in rebind_roots {
                bytes.push(tag);
                bytes.extend_from_slice(&ordinal.to_le_bytes());
            }
            bytes.push(0);
            bytes
        };
        for (bytes, expected) in [
            (
                malformed(4, &[(2, 0)], &[]),
                DecodeError::BadTag {
                    what: "mutable-view-effect root",
                    tag: 2,
                },
            ),
            (
                malformed(4, &[(0, 2)], &[]),
                DecodeError::InvalidSummary("mutable-view-effect roots"),
            ),
            (
                malformed(4, &[(0, 1), (0, 1)], &[]),
                DecodeError::InvalidSummary("mutable-view-effect roots"),
            ),
            (
                malformed(4, &[(1, 0), (0, 1)], &[]),
                DecodeError::InvalidSummary("mutable-view-effect roots"),
            ),
            (
                malformed(0, &[], &[(0, 1)]),
                DecodeError::InvalidSummary("mutable-view-effect roots"),
            ),
            (
                malformed(0x10, &[(2, 0)], &[]),
                DecodeError::InvalidSummary("mutable-view-effect flags"),
            ),
            (
                malformed(8, &[], &[(2, 0)]),
                DecodeError::InvalidSummary("mutable-view-effect flags"),
            ),
        ] {
            assert_eq!(
                read_mutable_view_effect(&mut Reader::new(&bytes), 2, false),
                Err(expected)
            );
        }
        let mut oversized = malformed(4, &[], &[]);
        oversized[7..11].copy_from_slice(&5_u32.to_le_bytes());
        assert_eq!(
            read_mutable_view_effect(&mut Reader::new(&oversized), 2, false),
            Err(DecodeError::InvalidSummary("mutable-view-effect count"))
        );
        assert_eq!(
            read_mutable_view_effect(&mut Reader::new(&[1, 0, 0, 0, 0]), 0, true),
            Err(DecodeError::InvalidSummary("mutable-view-effect count"))
        );
    }

    #[test]
    fn mutable_view_effect_semantic_rejection_follows_trailing_and_hash_checks() {
        use crate::ProducerCertification;
        use align_sema::hir::{MutableViewEffect, ReturnCleanupAbi};
        let named = |path: &str, args: Vec<IType>| IType::Named {
            path: path.to_owned(),
            args,
        };
        let mut summary = InterfaceSummary {
            unit: "views".to_owned(),
            fns: vec![IFnSig {
                name: "update".to_owned(),
                type_params: Vec::new(),
                params: vec![IParam {
                    mode: ParamMode::BorrowMut,
                    ty: named("slice", vec![named("str", Vec::new())]),
                }],
                ret: named("()", Vec::new()),
                return_borrow: ReturnBorrowSummary::None,
                return_region: ReturnRegionSummary::None,
                return_cleanup: ReturnCleanupAbi::None,
                drop_state_effects: vec![align_sema::hir::DropStateEffect::NotApplicable],
                producer_certification: ProducerCertification::ValidatedBody,
                effect: Effect::Impure,
                parallel_transfer_params: Vec::new(),
                mutable_access: None,
                callback_contract: None,
                mutable_retention: Some(vec![align_sema::hir::MutableRetentionDestination::default()]),
                mutable_view_effect: Some(vec![Some(MutableViewEffect::default())]),
                resource_hook_body: false,
                body: IFnBody::Absent,
            }],
            structs: Vec::new(),
            owned_json_graphs: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            consts: Vec::new(),
            capabilities: Vec::new(),
            interface_hash: Hash128 { lo: 0, hi: 0 },
            impl_hash: Hash128 { lo: 0, hi: 0 },
        };
        summary.interface_hash = Hash128::of(&encode_interface_surface(&summary));
        let valid = serialize(&summary);
        assert_eq!(deserialize(&valid), Ok(summary.clone()));
        let original_hash = summary.interface_hash;
        summary.fns[0].mutable_view_effect.as_mut().unwrap()[0]
            .as_mut()
            .unwrap()
            .may_write_original = true;
        assert_ne!(
            Hash128::of(&encode_interface_surface(&summary)),
            original_hash
        );
        summary.fns[0].mutable_view_effect.as_mut().unwrap()[0]
            .as_mut()
            .unwrap()
            .may_write_original = false;
        assert_eq!(
            Hash128::of(&encode_interface_surface(&summary)),
            original_hash
        );
        let mut trailing = valid.clone();
        trailing.push(0xff);
        assert_eq!(deserialize(&trailing), Err(DecodeError::TrailingBytes));
        let mut old_version = valid.clone();
        old_version[..4].copy_from_slice(&16_u32.to_le_bytes());
        assert_eq!(
            deserialize(&old_version),
            Err(DecodeError::UnknownVersion(16))
        );

        summary.fns[0].params[0].mode = ParamMode::ByValue;
        assert_eq!(
            deserialize(&serialize(&summary)),
            Err(DecodeError::InterfaceHashMismatch)
        );
        summary.interface_hash = Hash128::of(&encode_interface_surface(&summary));
        assert_eq!(
            deserialize(&serialize(&summary)),
            Err(DecodeError::InvalidSummary(
                "mutable-view-effect eligibility"
            ))
        );
        summary.fns[0].params[0].mode = ParamMode::BorrowMut;
        summary.fns[0].producer_certification = ProducerCertification::RevalidateGenericBody;
        summary.interface_hash = Hash128::of(&encode_interface_surface(&summary));
        assert_eq!(
            deserialize(&serialize(&summary)),
            Err(DecodeError::InvalidSummary(
                "producer certification disagrees with function body presence"
            ))
        );
    }

    #[test]
    fn invalid_effect_tag_is_rejected_before_sema() {
        let mut reader = Reader::new(&[3]);
        assert_eq!(
            read_effect(&mut reader),
            Err(DecodeError::BadTag {
                what: "effect",
                tag: 3,
            })
        );
    }

    #[test]
    fn run_bytes_named_type_has_the_exact_format_8_field_encoding() {
        let ty = IType::Named {
            path: "run_bytes".to_string(),
            args: Vec::new(),
        };
        let mut writer = Writer { buf: Vec::new() };
        write_type(&mut writer, &ty);
        let expected = [
            0, 9, 0, 0, 0, b'r', b'u', b'n', b'_', b'b', b'y', b't', b'e', b's',
            0, 0, 0, 0,
        ];
        assert_eq!(writer.buf, expected);

        let mut reader = Reader::new(&expected);
        assert_eq!(read_type(&mut reader), Ok(ty));
        assert_eq!(reader.finish(), Ok(()));

        let mut unknown = Reader::new(&[4]);
        assert_eq!(
            read_type(&mut unknown),
            Err(DecodeError::BadTag { what: "type", tag: 4 })
        );
        for malformed in [
            &expected[..4],
            &[0, 1, 0, 0, 0, 0xff, 0, 0, 0, 0][..],
            &[expected.as_slice(), &[0]].concat()[..],
        ] {
            let mut reader = Reader::new(malformed);
            assert!(read_type(&mut reader).and_then(|_| reader.finish()).is_err());
        }
    }

    #[test]
    fn fixed_array_has_independent_format_15_goldens_and_bounded_decode() {
        let ty = IType::FixedArray {
            element: Box::new(IType::Named {
                path: "i64".to_string(),
                args: Vec::new(),
            }),
            length: 32,
        };
        let expected = [3, 0, 3, 0, 0, 0, b'i', b'6', b'4', 0, 0, 0, 0, 32, 0, 0, 0];
        let mut writer = Writer::new();
        write_type(&mut writer, &ty);
        assert_eq!(writer.buf, expected);

        let mut reader = Reader::new(&expected);
        assert_eq!(read_type(&mut reader), Ok(ty.clone()));
        assert_eq!(reader.finish(), Ok(()));

        for end in 0..expected.len() {
            assert!(read_type(&mut Reader::new(&expected[..end])).is_err());
        }
        let mut trailing = expected.to_vec();
        trailing.push(0);
        let mut reader = Reader::new(&trailing);
        assert_eq!(read_type(&mut reader), Ok(ty));
        assert_eq!(reader.finish(), Err(DecodeError::TrailingBytes));

        let named = IType::Named {
            path: "i64".into(),
            args: Vec::new(),
        };
        let at_limit = (0..127).fold(named.clone(), |element, _| IType::FixedArray {
            element: Box::new(element),
            length: 1,
        });
        let over_limit = IType::FixedArray {
            element: Box::new(at_limit.clone()),
            length: 1,
        };
        let mut bytes = Writer::new();
        write_type(&mut bytes, &at_limit);
        assert!(read_type(&mut Reader::new(&bytes.buf)).is_ok());
        let mut bytes = Writer::new();
        write_type(&mut bytes, &over_limit);
        assert!(matches!(
            read_type(&mut Reader::new(&bytes.buf)),
            Err(DecodeError::InvalidSummary(
                "interface type nesting exceeds 128 records"
            ))
        ));
    }
}
