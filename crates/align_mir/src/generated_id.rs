use std::fmt;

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
}

impl GeneratedId {
    pub fn to_canonical_bytes(&self) -> Result<Box<[u8]>, CanonicalCodecError> {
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

    #[test]
    fn generated_identity_codec() {
        let unit = ty("030000000038");
        let bool_ty = ty("030000000002");
        let i64_ty = ty("0300000000000140");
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
