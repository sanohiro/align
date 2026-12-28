use std::fmt;

use align_sema::{Scalar, Ty};
use crate::{CanonicalCodecError, CanonicalFnAbi, CanonicalTy, ProgramCall, RuntimeKey};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DirectCall {
    Program(ProgramCall),
    Runtime(RuntimeKey),
}

impl fmt::Display for DirectCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Program(target) => target.fmt(f),
            Self::Runtime(key) => f.write_str(key.logical_name()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum ParallelKernelMode {
    Materialize = 0,
    Reduce = 1,
    FilterCount = 2,
    FilterScatter = 3,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ParallelStageId {
    Map {
        target: ProgramCall,
        abi: CanonicalFnAbi,
        input: CanonicalTy,
        output: CanonicalTy,
        captures: Vec<CanonicalTy>,
    },
    Filter {
        target: ProgramCall,
        abi: CanonicalFnAbi,
        input: CanonicalTy,
        output: CanonicalTy,
        captures: Vec<CanonicalTy>,
    },
    FilterStrContains {
        input: CanonicalTy,
        output: CanonicalTy,
        needle: CanonicalTy,
    },
    Project {
        input: CanonicalTy,
        output: CanonicalTy,
        field: u32,
    },
    FilterField {
        input: CanonicalTy,
        output: CanonicalTy,
        field: u32,
    },
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ParallelGeneratedId {
    pub mode: ParallelKernelMode,
    pub source: CanonicalTy,
    pub terminal_input: CanonicalTy,
    pub terminal_output: CanonicalTy,
    pub terminal: ProgramCall,
    pub terminal_abi: CanonicalFnAbi,
    pub terminal_captures: Vec<CanonicalTy>,
    pub stages: Vec<ParallelStageId>,
    pub work_weight: u8,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum GeneratedId {
    FnValue {
        target: ProgramCall,
        signature: CanonicalFnAbi,
        drop_state_effects: Vec<u8>,
    },
    Closure {
        lifted: ProgramCall,
        explicit_signature: CanonicalFnAbi,
        drop_state_effects: Vec<u8>,
        captures: Vec<CanonicalTy>,
    },
    Task {
        fallible: bool,
        result: CanonicalTy,
    },
    TaskDrop { result: CanonicalTy },
    SqliteScalarCallback {
        target: ProgramCall,
        signature: CanonicalFnAbi,
        effect: u8,
        parallel_transfer_params: Vec<u32>,
        descriptor_version: u32,
        kind: u8,
        family_version: u32,
    },
    Parallel(ParallelGeneratedId),
}

impl GeneratedId {
    pub fn to_canonical_bytes(&self) -> Result<Box<[u8]>, CanonicalCodecError> {
        if let Self::Parallel(value) = self {
            validate_parallel_prefix(value)?;
        }
        validate_generated(self)?;
        let mut out = Vec::new();
        out.push(2);
        match self {
            Self::FnValue { target, signature, drop_state_effects } => {
                out.push(0);
                encode_call(&mut out, target)?;
                out.extend(signature.as_bytes());
                encode_bytes(&mut out, drop_state_effects)?;
            }
            Self::Closure {
                lifted,
                explicit_signature,
                drop_state_effects,
                captures,
            } => {
                out.push(1);
                encode_call(&mut out, lifted)?;
                out.extend(explicit_signature.as_bytes());
                encode_bytes(&mut out, drop_state_effects)?;
                encode_types(&mut out, captures)?;
            }
            Self::Task { fallible, result } => {
                out.push(2);
                out.push(u8::from(*fallible));
                out.extend(result.as_bytes());
            }
            Self::TaskDrop { result } => {
                out.push(5);
                out.extend(result.as_bytes());
            }
            Self::Parallel(parallel) => {
                out.push(3);
                encode_parallel(&mut out, parallel)?;
            }
            Self::SqliteScalarCallback {
                target,
                signature,
                effect,
                parallel_transfer_params,
                descriptor_version,
                kind,
                family_version,
            } => {
                out.push(4);
                encode_call(&mut out, target)?;
                out.extend(signature.as_bytes());
                out.push(*effect);
                out.extend(checked_count(parallel_transfer_params.len())?.to_le_bytes());
                for param in parallel_transfer_params {
                    out.extend(param.to_le_bytes());
                }
                out.extend(descriptor_version.to_le_bytes());
                out.push(*kind);
                out.extend(family_version.to_le_bytes());
            }
        }
        Ok(out.into_boxed_slice())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CanonicalCodecError> {
        let mut cursor = IdentityCursor::new(bytes);
        if cursor.byte()? != 2 {
            return Err(CanonicalCodecError::UnsupportedVersion);
        }
        let value = match cursor.byte()? {
            0 => Self::FnValue {
                target: cursor.call()?,
                signature: cursor.abi()?,
                drop_state_effects: cursor.bytes()?,
            },
            1 => Self::Closure {
                lifted: cursor.call()?,
                explicit_signature: cursor.abi()?,
                drop_state_effects: cursor.bytes()?,
                captures: cursor.types()?,
            },
            2 => Self::Task {
                fallible: cursor.boolean()?,
                result: cursor.ty()?,
            },
            5 => Self::TaskDrop { result: cursor.ty()? },
            3 => Self::Parallel(cursor.parallel()?),
            4 => Self::SqliteScalarCallback {
                target: cursor.call()?,
                signature: cursor.abi()?,
                effect: cursor.byte()?,
                parallel_transfer_params: cursor.u32s()?,
                descriptor_version: cursor.u32()?,
                kind: cursor.byte()?,
                family_version: cursor.u32()?,
            },
            _ => return Err(CanonicalCodecError::UnknownTag),
        };
        validate_generated(&value)?;
        if cursor.offset != bytes.len() {
            return Err(CanonicalCodecError::TrailingBytes);
        }
        Ok(value)
    }
}

fn checked_count(len: usize) -> Result<u32, CanonicalCodecError> {
    u32::try_from(len).map_err(|_| CanonicalCodecError::InvalidCount)
}

fn encode_call(out: &mut Vec<u8>, value: &ProgramCall) -> Result<(), CanonicalCodecError> {
    out.extend(checked_count(value.as_bytes().len())?.to_le_bytes());
    out.extend(value.as_bytes());
    Ok(())
}

fn encode_types(out: &mut Vec<u8>, values: &[CanonicalTy]) -> Result<(), CanonicalCodecError> {
    out.extend(checked_count(values.len())?.to_le_bytes());
    for value in values {
        out.extend(value.as_bytes());
    }
    Ok(())
}

fn encode_parallel(
    out: &mut Vec<u8>,
    value: &ParallelGeneratedId,
) -> Result<(), CanonicalCodecError> {
    out.push(value.mode as u8);
    out.extend(value.source.as_bytes());
    out.extend(value.terminal_input.as_bytes());
    out.extend(value.terminal_output.as_bytes());
    encode_call(out, &value.terminal)?;
    out.extend(value.terminal_abi.as_bytes());
    encode_types(out, &value.terminal_captures)?;
    out.extend(checked_count(value.stages.len())?.to_le_bytes());
    for stage in &value.stages {
        encode_stage(out, stage)?;
    }
    out.push(value.work_weight);
    Ok(())
}

fn encode_stage(out: &mut Vec<u8>, value: &ParallelStageId) -> Result<(), CanonicalCodecError> {
    match value {
        ParallelStageId::Map {
            target,
            abi,
            input,
            output,
            captures,
        }
        | ParallelStageId::Filter {
            target,
            abi,
            input,
            output,
            captures,
        } => {
            out.push(u8::from(matches!(value, ParallelStageId::Filter { .. })));
            encode_call(out, target)?;
            out.extend(abi.as_bytes());
            out.extend(input.as_bytes());
            out.extend(output.as_bytes());
            encode_types(out, captures)?;
        }
        ParallelStageId::FilterStrContains {
            input,
            output,
            needle,
        } => {
            out.push(2);
            out.extend(input.as_bytes());
            out.extend(output.as_bytes());
            out.extend(needle.as_bytes());
        }
        ParallelStageId::Project {
            input,
            output,
            field,
        }
        | ParallelStageId::FilterField {
            input,
            output,
            field,
        } => {
            out.push(if matches!(value, ParallelStageId::Project { .. }) {
                3
            } else {
                4
            });
            out.extend(input.as_bytes());
            out.extend(output.as_bytes());
            out.extend(field.to_le_bytes());
        }
    }
    Ok(())
}

fn validate_generated(value: &GeneratedId) -> Result<(), CanonicalCodecError> {
    match value {
        GeneratedId::FnValue { target, signature, drop_state_effects } => {
            validate_call(target)?;
            validate_drop_state_effects(signature, drop_state_effects)
        }
        GeneratedId::Closure { lifted, drop_state_effects, .. } => {
            validate_call(lifted)?;
            validate_drop_state_tags(drop_state_effects)
        }
        GeneratedId::Task { .. } | GeneratedId::TaskDrop { .. } => Ok(()),
        GeneratedId::SqliteScalarCallback {
            target,
            effect,
            parallel_transfer_params,
            descriptor_version,
            kind,
            family_version,
            ..
        } => {
            validate_call(target)?;
            if *effect <= 1
                && parallel_transfer_params.is_empty()
                && *descriptor_version == 1
                && *kind == 0
                && *family_version == 1
            {
                Ok(())
            } else {
                Err(CanonicalCodecError::InvalidGraph)
            }
        }
        // Both entry points validate the parallel prefix before its final field.
        GeneratedId::Parallel(value) if matches!(value.work_weight, 1 | 2 | 4) => Ok(()),
        GeneratedId::Parallel(_) => Err(CanonicalCodecError::InvalidGraph),
    }
}

fn validate_drop_state_effects(
    signature: &CanonicalFnAbi,
    effects: &[u8],
) -> Result<(), CanonicalCodecError> {
    let bytes = signature.as_bytes();
    let count = bytes
        .get(1..5)
        .and_then(|raw| <[u8; 4]>::try_from(raw).ok())
        .map(u32::from_le_bytes)
        .and_then(|count| usize::try_from(count).ok());
    if count != Some(effects.len()) {
        Err(CanonicalCodecError::InvalidGraph)
    } else {
        validate_drop_state_tags(effects)
    }
}

fn validate_drop_state_tags(effects: &[u8]) -> Result<(), CanonicalCodecError> {
    if effects.iter().all(|effect| *effect <= 2) {
        Ok(())
    } else {
        Err(CanonicalCodecError::InvalidGraph)
    }
}

fn encode_bytes(out: &mut Vec<u8>, values: &[u8]) -> Result<(), CanonicalCodecError> {
    out.extend(checked_count(values.len())?.to_le_bytes());
    out.extend(values);
    Ok(())
}

fn validate_call(value: &ProgramCall) -> Result<(), CanonicalCodecError> {
    if value.as_bytes().is_empty() || value.as_bytes().contains(&0) {
        Err(CanonicalCodecError::InvalidGraph)
    } else if u32::try_from(value.as_bytes().len()).is_err() {
        Err(CanonicalCodecError::InvalidCount)
    } else {
        Ok(())
    }
}

/// Check the record-local element chain in both codec directions. The declaration registry
/// owns callable signatures. Only staged reductions require an integer source and each
/// filter preserves its input type, while maps may change integer width or signedness.
fn valid_reduction_chain(value: &ParallelGeneratedId) -> bool {
    if !matches!(value.terminal_output.definition_free_root(), Some(Ty::Int(_))) {
        return false;
    }
    if value.stages.is_empty() {
        return true;
    }
    let Some(Ty::Slice(Scalar::Int(elem)) | Ty::DynArray(Scalar::Int(elem))) =
        value.source.definition_free_root()
    else {
        return false;
    };
    let mut current = Ty::Int(elem);
    for stage in &value.stages {
        let (input, output) = match stage {
            ParallelStageId::Map { input, output, .. } => (input, output),
            ParallelStageId::Filter { input, output, .. } if input == output => (input, output),
            _ => return false,
        };
        if input.definition_free_root() != Some(current) {
            return false;
        }
        let Some(next @ Ty::Int(_)) = output.definition_free_root() else {
            return false;
        };
        current = next;
    }
    value.terminal_input.definition_free_root() == Some(current)
}

fn validate_parallel_prefix(value: &ParallelGeneratedId) -> Result<(), CanonicalCodecError> {
    validate_call(&value.terminal)?;
    checked_count(value.terminal_captures.len())?;
    checked_count(value.stages.len())?;
    let has_filter = value.stages.iter().any(|stage| {
        matches!(
            stage,
            ParallelStageId::Filter { .. }
                | ParallelStageId::FilterStrContains { .. }
                | ParallelStageId::FilterField { .. }
        )
    });
    let mode_valid = match value.mode {
        ParallelKernelMode::Materialize => !has_filter,
        ParallelKernelMode::Reduce => valid_reduction_chain(value),
        ParallelKernelMode::FilterCount | ParallelKernelMode::FilterScatter => has_filter,
    };
    if !mode_valid {
        return Err(CanonicalCodecError::InvalidGraph);
    }
    for stage in &value.stages {
        match stage {
            ParallelStageId::Map {
                target, captures, ..
            }
            | ParallelStageId::Filter {
                target, captures, ..
            } => {
                validate_call(target)?;
                checked_count(captures.len())?;
            }
            ParallelStageId::FilterStrContains { .. }
            | ParallelStageId::Project { .. }
            | ParallelStageId::FilterField { .. } => {}
        }
    }
    Ok(())
}

struct IdentityCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> IdentityCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn byte(&mut self) -> Result<u8, CanonicalCodecError> {
        let value = self
            .bytes
            .get(self.offset)
            .copied()
            .ok_or(CanonicalCodecError::Truncated)?;
        self.offset += 1;
        Ok(value)
    }

    fn boolean(&mut self) -> Result<bool, CanonicalCodecError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CanonicalCodecError::InvalidBool),
        }
    }

    fn u32(&mut self) -> Result<u32, CanonicalCodecError> {
        let end = self
            .offset
            .checked_add(4)
            .ok_or(CanonicalCodecError::Truncated)?;
        let bytes = self
            .bytes
            .get(self.offset..end)
            .ok_or(CanonicalCodecError::Truncated)?;
        self.offset = end;
        Ok(u32::from_le_bytes(
            bytes
                .try_into()
                .map_err(|_| CanonicalCodecError::Truncated)?,
        ))
    }

    fn count(&mut self, minimum_bytes: usize) -> Result<usize, CanonicalCodecError> {
        let count = self.u32()? as usize;
        if minimum_bytes != 0
            && count > self.bytes.len().saturating_sub(self.offset) / minimum_bytes
        {
            return Err(CanonicalCodecError::Truncated);
        }
        Ok(count)
    }

    fn u32s(&mut self) -> Result<Vec<u32>, CanonicalCodecError> {
        let count = self.count(4)?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.u32()?);
        }
        Ok(values)
    }

    fn bytes(&mut self) -> Result<Vec<u8>, CanonicalCodecError> {
        let count = self.count(1)?;
        let end = self
            .offset
            .checked_add(count)
            .ok_or(CanonicalCodecError::Truncated)?;
        let values = self
            .bytes
            .get(self.offset..end)
            .ok_or(CanonicalCodecError::Truncated)?
            .to_vec();
        self.offset = end;
        Ok(values)
    }

    fn call(&mut self) -> Result<ProgramCall, CanonicalCodecError> {
        let len = self.count(1)?;
        let end = self
            .offset
            .checked_add(len)
            .ok_or(CanonicalCodecError::Truncated)?;
        let bytes = self
            .bytes
            .get(self.offset..end)
            .ok_or(CanonicalCodecError::Truncated)?;
        self.offset = end;
        let value = std::str::from_utf8(bytes).map_err(|_| CanonicalCodecError::InvalidUtf8)?;
        ProgramCall::try_from_logical(value).map_err(|error| match error {
            crate::ProgramCallError::Empty => CanonicalCodecError::InvalidGraph,
            crate::ProgramCallError::EmbeddedNul => CanonicalCodecError::EmbeddedNul,
            crate::ProgramCallError::TooLong => CanonicalCodecError::InvalidCount,
        })
    }

    fn ty(&mut self) -> Result<CanonicalTy, CanonicalCodecError> {
        let bytes = self
            .bytes
            .get(self.offset..)
            .ok_or(CanonicalCodecError::Truncated)?;
        let len = crate::canonical_graph::canonical_type_record_len(bytes)?;
        let end = self
            .offset
            .checked_add(len)
            .ok_or(CanonicalCodecError::Truncated)?;
        let value = CanonicalTy::decode(
            self.bytes
                .get(self.offset..end)
                .ok_or(CanonicalCodecError::Truncated)?,
        )?;
        self.offset = end;
        Ok(value)
    }

    fn abi(&mut self) -> Result<CanonicalFnAbi, CanonicalCodecError> {
        let bytes = self
            .bytes
            .get(self.offset..)
            .ok_or(CanonicalCodecError::Truncated)?;
        let len = crate::canonical_graph::canonical_fn_abi_record_len(bytes)?;
        let end = self
            .offset
            .checked_add(len)
            .ok_or(CanonicalCodecError::Truncated)?;
        let value = CanonicalFnAbi::decode(
            self.bytes
                .get(self.offset..end)
                .ok_or(CanonicalCodecError::Truncated)?,
        )?;
        self.offset = end;
        Ok(value)
    }

    fn types(&mut self) -> Result<Vec<CanonicalTy>, CanonicalCodecError> {
        let count = self.count(6)?;
        let mut values = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            values.push(self.ty()?);
        }
        Ok(values)
    }

    fn parallel(&mut self) -> Result<ParallelGeneratedId, CanonicalCodecError> {
        let mode = match self.byte()? {
            0 => ParallelKernelMode::Materialize,
            1 => ParallelKernelMode::Reduce,
            2 => ParallelKernelMode::FilterCount,
            3 => ParallelKernelMode::FilterScatter,
            _ => return Err(CanonicalCodecError::UnknownTag),
        };
        let source = self.ty()?;
        let terminal_input = self.ty()?;
        let terminal_output = self.ty()?;
        let terminal = self.call()?;
        let terminal_abi = self.abi()?;
        let terminal_captures = self.types()?;
        let count = self.count(1)?;
        let mut stages = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            stages.push(self.stage()?);
        }
        let mut value = ParallelGeneratedId {
            mode,
            source,
            terminal_input,
            terminal_output,
            terminal,
            terminal_abi,
            terminal_captures,
            stages,
            work_weight: 0,
        };
        // A complete invalid stage chain takes precedence over a missing weight.
        validate_parallel_prefix(&value)?;
        value.work_weight = self.byte()?;
        Ok(value)
    }

    fn stage(&mut self) -> Result<ParallelStageId, CanonicalCodecError> {
        let tag = self.byte()?;
        match tag {
            0 | 1 => {
                let target = self.call()?;
                let abi = self.abi()?;
                let input = self.ty()?;
                let output = self.ty()?;
                let captures = self.types()?;
                if tag == 0 {
                    Ok(ParallelStageId::Map {
                        target,
                        abi,
                        input,
                        output,
                        captures,
                    })
                } else {
                    Ok(ParallelStageId::Filter {
                        target,
                        abi,
                        input,
                        output,
                        captures,
                    })
                }
            }
            2 => Ok(ParallelStageId::FilterStrContains {
                input: self.ty()?,
                output: self.ty()?,
                needle: self.ty()?,
            }),
            3 => Ok(ParallelStageId::Project {
                input: self.ty()?,
                output: self.ty()?,
                field: self.u32()?,
            }),
            4 => Ok(ParallelStageId::FilterField {
                input: self.ty()?,
                output: self.ty()?,
                field: self.u32()?,
            }),
            _ => Err(CanonicalCodecError::UnknownTag),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(value: &str) -> Vec<u8> {
        assert_eq!(value.len() % 2, 0);
        value
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| {
                let text = std::str::from_utf8(pair).unwrap();
                u8::from_str_radix(text, 16).unwrap()
            })
            .collect()
    }

    fn ty(value: &str) -> CanonicalTy {
        CanonicalTy::decode(&hex(value)).unwrap()
    }

    fn abi(value: &str) -> CanonicalFnAbi {
        CanonicalFnAbi::decode(&hex(value)).unwrap()
    }

    fn call(value: &str) -> ProgramCall {
        ProgramCall::try_from_logical(value).unwrap()
    }

    fn roundtrip(value: GeneratedId) -> Vec<u8> {
        let bytes = value.to_canonical_bytes().unwrap();
        assert_eq!(GeneratedId::decode(&bytes).unwrap(), value);
        bytes.into()
    }

    fn reject_reduction(value: ParallelGeneratedId) {
        // Bypass the public encoder's semantic check to exercise the decoder independently.
        let mut wire = vec![2, 3];
        assert_eq!(encode_parallel(&mut wire, &value), Ok(()));
        assert_eq!(GeneratedId::decode(&wire), Err(CanonicalCodecError::InvalidGraph));
        // Invalid stages precede a missing weight in canonical field order.
        assert_eq!(wire.pop(), Some(value.work_weight));
        assert_eq!(GeneratedId::decode(&wire), Err(CanonicalCodecError::InvalidGraph));
        assert_eq!(
            GeneratedId::Parallel(value).to_canonical_bytes(),
            Err(CanonicalCodecError::InvalidGraph)
        );
    }

    #[test]
    fn generated_identity_codec() {
        let unit = ty("030000000038");
        let bool_ty = ty("030000000002");
        let i64_ty = ty("0300000000000140");
        let slice_i64 = ty("03000000000d000140");
        let empty_abi = abi("0100000000030000000038000000");
        let i64_abi = abi("01010000000003000000000001400300000000000140000000");

        let goldens = [
            (GeneratedId::TaskDrop { result: i64_ty.clone() }, "02050300000000000140"),
            (
                GeneratedId::FnValue {
                    target: call("f"),
                    signature: i64_abi.clone(),
                    drop_state_effects: vec![0],
                },
                "02000100000066010100000000030000000000014003000000000001400000000100000000",
            ),
            (
                GeneratedId::Closure {
                    lifted: call("l"),
                    explicit_signature: empty_abi.clone(),
                    drop_state_effects: vec![],
                    captures: vec![bool_ty.clone()],
                },
                "0201010000006c01000000000300000000380000000000000001000000030000000002",
            ),
            (
                GeneratedId::Task {
                    fallible: false,
                    result: unit.clone(),
                },
                "020200030000000038",
            ),
            (
                GeneratedId::Task {
                    fallible: true,
                    result: i64_ty.clone(),
                },
                "0202010300000000000140",
            ),
            (
                GeneratedId::SqliteScalarCallback {
                    target: call("cb"),
                    signature: empty_abi.clone(),
                    effect: 0,
                    parallel_transfer_params: vec![],
                    descriptor_version: 1,
                    kind: 0,
                    family_version: 1,
                },
                "020402000000636201000000000300000000380000000000000000010000000001000000",
            ),
        ];
        for (value, expected) in goldens {
            let expected = hex(expected);
            assert_eq!(roundtrip(value.clone()), expected);
            assert_eq!(GeneratedId::decode(&expected).unwrap(), value);
        }

        let parallel = GeneratedId::Parallel(ParallelGeneratedId {
            mode: ParallelKernelMode::Materialize,
            source: slice_i64,
            terminal_input: i64_ty.clone(),
            terminal_output: i64_ty.clone(),
            terminal: call("f"),
            terminal_abi: i64_abi,
            terminal_captures: vec![],
            stages: vec![],
            work_weight: 1,
        });
        let expected = hex(
            "02030003000000000d00014003000000000001400300000000000140010000006601010000000003000000000001400300000000000140000000000000000000000001",
        );
        assert_eq!(roundtrip(parallel.clone()), expected);
        assert_eq!(GeneratedId::decode(&expected).unwrap(), parallel);

        let GeneratedId::Parallel(mut sum) = parallel else {
            panic!("parallel fixture changed variant")
        };
        sum.mode = ParallelKernelMode::Reduce;
        sum.work_weight = 4;
        sum.stages = vec![
            ParallelStageId::Map {
                target: call("m"),
                abi: sum.terminal_abi.clone(),
                input: i64_ty.clone(),
                output: i64_ty.clone(),
                captures: vec![],
            },
            ParallelStageId::Filter {
                target: call("p"),
                abi: abi("0101000000000300000000000140030000000002000000"),
                input: i64_ty.clone(),
                output: i64_ty.clone(),
                captures: vec![],
            },
        ];
        let expected = hex(concat!(
            "02030103000000000d00014003000000000001400300000000000140",
            "0100000066010100000000030000000000014003000000000001400000000000000002000000",
            "00010000006d01010000000003000000000001400300000000000140000000",
            "0300000000000140030000000000014000000000",
            "0101000000700101000000000300000000000140030000000002000000",
            "030000000000014003000000000001400000000004",
        ));
        assert_eq!(roundtrip(GeneratedId::Parallel(sum.clone())), expected);
        assert_eq!(
            GeneratedId::decode(&expected[..expected.len() - 1]),
            Err(CanonicalCodecError::Truncated)
        );

        let stages = vec![
            ParallelStageId::Map {
                target: call("map"),
                abi: empty_abi.clone(),
                input: unit.clone(),
                output: bool_ty.clone(),
                captures: vec![i64_ty.clone()],
            },
            ParallelStageId::Filter {
                target: call("filter"),
                abi: empty_abi,
                input: bool_ty.clone(),
                output: bool_ty.clone(),
                captures: vec![],
            },
            ParallelStageId::FilterStrContains {
                input: bool_ty.clone(),
                output: bool_ty.clone(),
                needle: bool_ty.clone(),
            },
            ParallelStageId::Project {
                input: bool_ty.clone(),
                output: i64_ty.clone(),
                field: 3,
            },
            ParallelStageId::FilterField {
                input: i64_ty.clone(),
                output: i64_ty.clone(),
                field: 4,
            },
        ];
        // Non-integer Map and Filter are just as invalid for Reduce as field/string stages.
        for excluded in &stages {
            reject_reduction(ParallelGeneratedId {
                stages: vec![excluded.clone()],
                ..sum.clone()
            });
        }
        let u8_ty = ty("0300000000000008");
        for invalid in [bool_ty.clone(), u8_ty.clone()] {
            reject_reduction(ParallelGeneratedId {
                terminal_input: invalid.clone(),
                ..sum.clone()
            });
            // Keep all adjacent types consistent while breaking only filter preservation.
            let mut changed = sum.clone();
            let Some(ParallelStageId::Filter { output, .. }) = changed.stages.last_mut() else {
                panic!("missing filter fixture")
            };
            *output = invalid.clone();
            changed.terminal_input = invalid.clone();
            reject_reduction(changed);
            // Keep the filter consistent but disconnect its input from the map.
            let mut disconnected = sum.clone();
            let Some(ParallelStageId::Map { output, .. }) = disconnected.stages.first_mut() else {
                panic!("missing map fixture")
            };
            *output = invalid;
            reject_reduction(disconnected);
        }
        reject_reduction(ParallelGeneratedId {
            source: ty("03000000000d02"),
            ..sum.clone()
        });
        reject_reduction(ParallelGeneratedId {
            terminal_output: bool_ty.clone(),
            ..sum.clone()
        });
        let mut bool_input = ParallelGeneratedId {
            source: ty("03000000000d02"),
            terminal_input: bool_ty.clone(),
            terminal_abi: abi("0101000000000300000000020300000000000140000000"),
            stages: vec![],
            ..sum.clone()
        };
        // Direct reductions may still map non-integer inputs to integers.
        roundtrip(GeneratedId::Parallel(bool_input.clone()));
        bool_input.terminal_output = bool_ty.clone();
        reject_reduction(bool_input);
        let mut narrow = sum.clone();
        narrow.source = ty("030000000010000140");
        narrow.stages = vec![ParallelStageId::Map {
            target: call("narrow"),
            abi: abi("01010000000003000000000001400300000000000008000000"),
            input: i64_ty.clone(),
            output: u8_ty.clone(),
            captures: vec![],
        }];
        narrow.terminal_input = u8_ty;
        narrow.terminal_abi = abi("01010000000003000000000000080300000000000140000000");
        roundtrip(GeneratedId::Parallel(narrow));
        for mode in [
            ParallelKernelMode::FilterCount,
            ParallelKernelMode::FilterScatter,
        ] {
            roundtrip(GeneratedId::Parallel(ParallelGeneratedId {
                mode,
                source: unit.clone(),
                terminal_input: i64_ty.clone(),
                terminal_output: i64_ty.clone(),
                terminal: call("terminal"),
                terminal_abi: abi("0100000000030000000038000000"),
                terminal_captures: vec![bool_ty.clone()],
                stages: stages.clone(),
                work_weight: 4,
            }));
        }
    }

    #[test]
    fn generated_identity_error_precedence() {
        assert_eq!(
            GeneratedId::decode(&[]),
            Err(CanonicalCodecError::Truncated)
        );
        assert_eq!(
            GeneratedId::decode(&[1]),
            Err(CanonicalCodecError::UnsupportedVersion)
        );
        assert_eq!(
            GeneratedId::decode(&[2, 0xff]),
            Err(CanonicalCodecError::UnknownTag)
        );
        assert_eq!(
            GeneratedId::decode(&[2, 2, 2]),
            Err(CanonicalCodecError::InvalidBool)
        );
        assert_eq!(
            GeneratedId::decode(&[2, 0, 0, 0, 0, 0]),
            Err(CanonicalCodecError::InvalidGraph)
        );
        assert_eq!(
            GeneratedId::decode(&[2, 0, 1, 0, 0, 0, 0xff]),
            Err(CanonicalCodecError::InvalidUtf8)
        );
        assert_eq!(
            GeneratedId::decode(&[2, 0, 1, 0, 0, 0, 0]),
            Err(CanonicalCodecError::EmbeddedNul)
        );
        let empty = abi("0100000000030000000038000000");
        for effects in [vec![1], vec![3], vec![4]] {
            assert_eq!(
                GeneratedId::FnValue {
                    target: call("f"),
                    signature: empty.clone(),
                    drop_state_effects: effects,
                }
                .to_canonical_bytes(),
                Err(CanonicalCodecError::InvalidGraph)
            );
        }
        let closure = |effect| GeneratedId::Closure {
            lifted: call("lifted"),
            explicit_signature: empty.clone(),
            drop_state_effects: vec![effect],
            captures: Vec::new(),
        };
        // Test-only invariant: effect tags 1 and 2 are valid, so canonical encoding must succeed.
        assert_ne!(
            closure(1).to_canonical_bytes().unwrap(),
            closure(2).to_canonical_bytes().unwrap(),
            "a lifted ABI effect change must change the closure adapter identity"
        );
        assert_eq!(
            closure(3).to_canonical_bytes(),
            Err(CanonicalCodecError::InvalidGraph)
        );

        let valid = GeneratedId::Task {
            fallible: false,
            result: ty("030000000038"),
        }
        .to_canonical_bytes()
        .unwrap();
        let mut trailing = valid.to_vec();
        trailing.push(0);
        assert_eq!(
            GeneratedId::decode(&trailing),
            Err(CanonicalCodecError::TrailingBytes)
        );

        let invalid_parallel = GeneratedId::Parallel(ParallelGeneratedId {
            mode: ParallelKernelMode::FilterCount,
            source: ty("030000000038"),
            terminal_input: ty("030000000038"),
            terminal_output: ty("030000000038"),
            terminal: call("f"),
            terminal_abi: abi("0100000000030000000038000000"),
            terminal_captures: vec![],
            stages: vec![],
            work_weight: 3,
        });
        assert_eq!(
            invalid_parallel.to_canonical_bytes(),
            Err(CanonicalCodecError::InvalidGraph)
        );

        let valid_callback = GeneratedId::SqliteScalarCallback {
            target: call("cb"),
            signature: abi("0100000000030000000038000000"),
            effect: 0,
            parallel_transfer_params: vec![],
            descriptor_version: 1,
            kind: 0,
            family_version: 1,
        };
        for field in 0..5 {
            let mut invalid_callback = valid_callback.clone();
            let GeneratedId::SqliteScalarCallback {
                effect,
                parallel_transfer_params,
                descriptor_version,
                kind,
                family_version,
                ..
            } = &mut invalid_callback
            else {
                panic!("callback fixture changed variant")
            };
            match field {
                0 => *effect = 2,
                1 => parallel_transfer_params.push(0),
                2 => *descriptor_version = 2,
                3 => *kind = 1,
                4 => *family_version = 2,
                _ => panic!("callback identity mutation index is outside the fixed range"),
            }
            assert_eq!(
                invalid_callback.to_canonical_bytes(),
                Err(CanonicalCodecError::InvalidGraph),
                "SQLite callback identity field {field} must be authenticated",
            );
        }
    }

    #[test]
    fn deep_generated_identity_codec_is_stack_bounded() {
        let value = GeneratedId::Closure {
            lifted: call("deep"),
            explicit_signature: abi("0100000000030000000038000000"),
            drop_state_effects: Vec::new(),
            captures: vec![ty("030000000038"); 4096],
        };
        let bytes = value.to_canonical_bytes().unwrap();
        assert_eq!(GeneratedId::decode(&bytes).unwrap(), value);
        assert_eq!(
            GeneratedId::decode(&bytes[..bytes.len() - 1]),
            Err(CanonicalCodecError::Truncated)
        );
    }
}
