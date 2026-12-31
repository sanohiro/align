//! Typed LLVM ABI registry for the fixed native runtime surface.

use align_mir::RuntimeKey;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, FunctionType};
use inkwell::values::{CallSiteValue, FunctionValue};
use align_hash::HashSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeType {
    U8,
    I32,
    I64,
    F32,
    F64,
    Ptr,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeReturn {
    Void,
    I32,
    I64,
    F32,
    F64,
    Ptr,
    I64Pair,
    PtrLen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RuntimeAbiShape {
    HttpTlsClient,
    CompressDictionary,
    CompressStream,
    BufferAppendFilled,
    BufferNew,
    BufferFilled,
    BufferTryFilled,
    BufferTryNew,
    RawTryAlloc,
    ArrayBuilderCapacity,
    ArrayBuilderRegionCapacity,
    ArrayBuilderStackCapacity,
    A00,
    A01,
    A02,
    A03,
    A04,
    A05,
    A06,
    A07,
    A08,
    A09,
    A10,
    A12,
    A13,
    A15,
    A16,
    A17,
    A18,
    A19,
    A20,
    A21,
    A22,
    A23,
    A24,
    A25,
    A26,
    A27,
    A28,
    A29,
    A30,
    A31,
    A32,
    A33,
    A34,
    A35,
    A36,
    A37,
    A38,
    A39,
    A40,
    A41,
    A42,
    A43,
    A44,
    A45,
    A46,
    A47,
    A48,
    A49,
    A50,
    A51,
    A52,
    A53,
    A54,
    A55,
    A56,
    A57,
    A58,
    A59,
    A60,
    A61,
    A62,
    A63,
    A64,
    A65,
    A66,
    A68,
    A69,
    A70,
    A71,
    A72,
    A73,
    A74,
    A75,
    A76,
    A77,
    A78,
    A79,
    A80,
    A81,
    A82,
    A83,
    A84,
    A85,
    A86,
    A87,
    A88,
    A89,
    A90,
    A91,
    A92,
    A93,
    A94,
    A95,
    A96,
    A97,
    A98,
    A99,
    A100,
    A101,
    A102,
    A103,
    A104,
    A105,
    A106,
    A107,
    A108,
    A109,
    A110,
    A111,
    A112,
    A113,
    A114,
    A115,
    A116,
    A117,
    A118,
    A119,
    A120,
    A121,
    A122,
    A123,
    A124,
    A125,
    A126,
    A127,
    A128,
    A129,
    A130,
    A131,
    A132,
    A133,
    A134,
    A135,
    A136,
    A137,
    A138,
    A139,
    A140,
    CliFlagF64,
    CliGetF64,
}

#[derive(Clone, Copy)]
struct RuntimeAbiShapeSpec {
    ret: NativeReturn,
    params: &'static [NativeType],
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EffectClass {
    PureScalar,
    PureArgRead,
    ArgRead,
    AllocNew,
    FreeLocal,
    IndirectStorage,
    DispatchCache,
    HostState,
    Callback,
    Foreign,
    FailNoReturn,
    ProcessExit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ArgMem {
    Unstated,
    None,
    Read,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ParamMode {
    Read,
    Write,
    ReadWrite,
    Opaque,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ParamEffect {
    ordinal: u32,
    mode: ParamMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Release {
    None,
    HandleOnly,
    Indirect,
    Region,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RuntimeEffects {
    class: EffectClass,
    argmem: ArgMem,
    params: &'static [ParamEffect],
    escapes: &'static [u32],
    releases: Release,
    returns_fresh: bool,
    diverges: bool,
}

impl RuntimeEffects {
    fn function_attributes(self) -> &'static [&'static str] {
        use EffectClass::{
            AllocNew, DispatchCache, FailNoReturn, PureArgRead, PureScalar,
        };
        match (self.class, self.diverges) {
            (FailNoReturn, true) => &["nounwind", "cold", "noreturn"],
            (_, true) => &["nounwind", "noreturn"],
            (PureScalar | PureArgRead | DispatchCache, false) => {
                &["nounwind", "nofree", "nosync", "willreturn"]
            }
            (AllocNew, false) => &["nounwind", "nofree"],
            _ => &["nounwind"],
        }
    }

    fn memory_attribute(self) -> Option<u64> {
        use EffectClass::{
            AllocNew, ArgRead, FailNoReturn, FreeLocal, ProcessExit, PureArgRead, PureScalar,
        };
        match (self.class, self.argmem) {
            (PureScalar, ArgMem::None) => Some(super::MEM_NONE),
            (PureArgRead, ArgMem::Read) => Some(super::MEM_ARGMEM_READ),
            (ArgRead | AllocNew, ArgMem::None) => Some(super::MEM_INACCESSIBLE_READWRITE),
            (ArgRead | AllocNew, ArgMem::Read) => {
                Some(super::MEM_ARGMEM_READ_INACCESSIBLE_READWRITE)
            }
            (FreeLocal, ArgMem::None) => {
                Some(super::MEM_ARGMEM_READWRITE_INACCESSIBLE_READWRITE)
            }
            (FailNoReturn | ProcessExit, ArgMem::None) => {
                Some(super::MEM_INACCESSIBLE_READWRITE)
            }
            _ => None,
        }
    }
}

/// `AllocFnKind::Free` of LLVM.
const ALLOC_KIND_FREE: u64 = 1 << 2;

#[derive(Clone, Copy)]
pub(super) struct RuntimeAbi {
    pub(super) key: RuntimeAbiId,
    pub(super) symbol: &'static str,
    shape: RuntimeAbiShape,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub(super) enum UnkeyedRuntimeKey {
    ReportError = 0,
    ArgsBuild = 1,
    ArenaReset = 2,
    Realloc = 3,
    HttpSerialize = 4,
    F32ToBits = 5,
    F32FromBits = 6,
    F64ToBits = 7,
    F64FromBits = 8,
    F32TextLen = 9,
    F64TextLen = 10,
    F32TextWrite = 11,
    F64TextWrite = 12,
    TestLaunchRecvV1 = 13,
    TestFdCloexecV1 = 14,
    TestAckV1 = 15,
    TestReportV1 = 16,
    TcpConnSetIoTimeout = 17,
    F32TextRead = 18,
    F64TextRead = 19,
}

pub(super) const UNKEYED_RUNTIME_KEYS: [UnkeyedRuntimeKey; 20] = [
    UnkeyedRuntimeKey::ReportError,
    UnkeyedRuntimeKey::ArgsBuild,
    UnkeyedRuntimeKey::ArenaReset,
    UnkeyedRuntimeKey::Realloc,
    UnkeyedRuntimeKey::HttpSerialize,
    UnkeyedRuntimeKey::F32ToBits,
    UnkeyedRuntimeKey::F32FromBits,
    UnkeyedRuntimeKey::F64ToBits,
    UnkeyedRuntimeKey::F64FromBits,
    UnkeyedRuntimeKey::F32TextLen,
    UnkeyedRuntimeKey::F64TextLen,
    UnkeyedRuntimeKey::F32TextWrite,
    UnkeyedRuntimeKey::F64TextWrite,
    UnkeyedRuntimeKey::TestLaunchRecvV1,
    UnkeyedRuntimeKey::TestFdCloexecV1,
    UnkeyedRuntimeKey::TestAckV1,
    UnkeyedRuntimeKey::TestReportV1,
    UnkeyedRuntimeKey::TcpConnSetIoTimeout,
    UnkeyedRuntimeKey::F32TextRead,
    UnkeyedRuntimeKey::F64TextRead,
];

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum RuntimeAbiId {
    Keyed(RuntimeKey),
    Unkeyed(UnkeyedRuntimeKey),
}

fn runtime_effects(id: RuntimeAbiId) -> RuntimeEffects {
    match id {
        RuntimeAbiId::Keyed(RuntimeKey::RawTryAlloc) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Alloc) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::AllocSizeFail) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::ArenaAlloc) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArenaBegin) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArenaBeginFrame) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArenaEnd) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Region, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderAppend) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderBuild) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderBuildStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderFreeStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderFreeStrings) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderFreeStringsStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderInitStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderAt) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderLen) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderNewIn) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ArrayBuilderPush) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Base64Decode) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Base64Encode) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Base64urlDecode) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Base64urlEncode) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BoundsFail) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::BufferAppend) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferAppendFilled) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferBytes) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderBytes) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferCapacity) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferFilled) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferLen) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferPut) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferTryFilled) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BufferTryNew) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderFinish) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderFinishStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderFreeStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderInitStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderIntoString) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderIntoStringStack) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderLen) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[0], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderPopComma) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWrite) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteBool) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteChar) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteF32) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteF64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteInt) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteJsonStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWritePair) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteStrIntStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BuilderWriteUint) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::BytesAsStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildGroupMembers) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildId) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildKill) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildKillGroup) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildPoll) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildReadStderr) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildReadStdout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildStatus) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildTryWait) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ChildWait) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Chunks) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliCommand) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliCommandFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliFlagBool) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliFlagF64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliFlagI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliFlagStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliGetBool) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliGetF64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliGetI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliOccurrences) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliGetStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliParse) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliParsedFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CliUsage) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderFinishV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderFreeV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderNewV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderPutBoolV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderPutF64V1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderPutI64V1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecEncoderPutStrV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CodecOpenV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandCwd) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandEnv) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandEnvClear) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandImage) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandInheritFile) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandInheritNamespace) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandMaxCapture) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandNew) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandNewSession) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandRun) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandRunBytes) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandStart) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandStartScope) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandStderrTo) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandStdoutTo) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CommandTimeout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressGzipCompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZlibCompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressDeflateRawCompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressGzipDecompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZlibDecompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressDeflateRawDecompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZstdCompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZstdDecompress) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressDeflateRawCompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressDeflateRawDecompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressGzipCompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressGzipDecompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZlibCompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZlibDecompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZstdCompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZstdDecompressTo) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZlibCompressDict) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZlibDecompressDict) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressDeflateRawCompressDict) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressDeflateRawDecompressDict) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZstdCompressDict) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CompressZstdDecompressDict) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoAesGcmOpen) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 6, 8], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoAesGcmSeal) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 6, 8], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoArgon2id) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 8], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoChacha20Poly1305Open) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 6, 8], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoChacha20Poly1305Seal) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 6, 8], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoCtEqual) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoDigestFinish) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoDigestFree) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoDigestNew) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoDigestUpdate) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoHkdfSha256) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 7], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoHmacSha256) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoKeyFree) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoPrivateKeyFromPem) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoPublicKeyFromJwk) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[1, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoPublicKeyFromPem) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoRandom) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoBlake3) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoSha1) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoSha256) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoSha512) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoSign) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[1, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CryptoVerify) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[1, 2, 4, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::CsvDecodeSoaV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 8], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::DictEncodeStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 4, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::DictLookup) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::DivFail) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::DnsResolve) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::EnvGet) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::EnvSet) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FormDecode) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FormEncode) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FrameInnerJoinI64V1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FrameInnerJoinStrV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4, 7], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Free) => RuntimeEffects { class: EffectClass::FreeLocal, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FreeResponseArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FreeStringArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsCreateDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsCreatePrivateTempDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsCursorFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsCursorNext) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryAccess) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryAccessAt) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryCreateDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryCreateNew) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryCreateSymlink) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryCursor) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryAvailableSpace) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryMetadata) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryMetadataAt) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryMetadataFollow) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryOpen | RuntimeKey::UnixConnect | RuntimeKey::UnixListen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryOpenDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryOpenRead) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryOpenReadSingleLink) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryReadLink) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryRemoveDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectoryRemoveFile) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsDirectorySetMode) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsExists) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsFileMetadata) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsFileSetMode) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsIsDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsMemoryFile) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsMemoryFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsMemorySeal) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsMemoryWrite) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsReadBytesView) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsReadDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsReadFile) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsReadFileView) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsReaderMetadata) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsReaderSetMode) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsRemove) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsRemoveEmptyDir) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsRenameNoReplace) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsSealedFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsSealedLen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsSealedReadAt) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWatch) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWatcherFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWatcherNext) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWriteFile) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWriteFileBuilder) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWriterMetadata) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::FsWriterSetMode) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GatherI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupCountI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupCountStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 5, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupCountStrCols) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMaxI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMaxStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 5, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMaxStrCols) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMinI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMinStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 5, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMinStrCols) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMultiCols) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupMultiStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 4, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupSumI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupSumStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 5, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::GroupSumStrCols) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Hash128) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Hash64) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HexDecode) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HexEncode) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HtmlEscape) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Ended) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Free) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Header) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Next) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Open) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Status) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Http2Submit) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpAccept) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpServerMaxRequestBodyBytes) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpBody) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientGet) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientMaxResponseBodyBytes) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientPost) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientRequest) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientRequestHttp2) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientRequestStream) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpClientTimeout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxBody) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxHeader) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxMethod) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxPath) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxUpgradeReady) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpCtxPeerEof) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpGetMany) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpHeader) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpHeadersContainsToken) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpHeadersContainsTokenExact) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpHeadersCount) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpHeadersTokensValid) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpMaxResponseBodyBytes) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpParse) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRbBody) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRbHeader) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpReadStreamFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpReadStreamHeader) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpReadStreamRead) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpReadStreamSse) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpReadStreamStatus) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRequest) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRequestFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespBody) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespHeader) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespStatus) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespond) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespondTimeoutNs) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespondStream) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpRespondUpgrade) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpResponseFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpResponseNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpServe) => RuntimeEffects { class: EffectClass::Callback, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpServeShared) => RuntimeEffects { class: EffectClass::Callback, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpServerAcceptTimeoutNs) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpServerFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpSseStreamLastEventId) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpSseStreamNext) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpSseStreamRetryMs) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpStreamFinish) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpStreamFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpStreamReject) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpStreamSend) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpStreamSendEvent) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpTlsClientNew) => RuntimeEffects { class: EffectClass::Foreign, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 6, 8, 11], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpTimeout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpStreamWriteTimeoutNs) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpUpgradeDeadline) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpUpgradeFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpUpgradeReadExact) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpUpgradeShutdown) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::HttpUpgradeWrite) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoCopy) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileCreate) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileCreateExclusive) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileLen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileSync) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileOpen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileOpenRo) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileOpenRoRegular) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFilePread) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFileReadAt) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFilePreadInto) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoFilePwrite) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderBuffered) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderOpen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderOpenBeneath) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderOpenBeneathSingleLink) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderOpenRegular) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderRead) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderReadLine) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoReaderStdin) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterCreate) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterCreateExclusive) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterCreateExclusiveBeneath) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterFlush) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterSync) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterStd) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterWrite) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::IoWriterWriteBuilder) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonBuilderFinish) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonBuilderInit) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonBuilderWriteF32) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonBuilderWriteF64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecode) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 6, 9], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecodeArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecodeStrArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecodeScalar) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecodeSoa) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4, 5, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecodeStructArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 5, 6, 9], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDecodeUnion) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocAsBool) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocAsF64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocAsI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocAsStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocAt) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocElems) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocKeys) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocGet) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocKey) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocKind) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocLen) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonDocParse) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonEncodeDoc) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonEncodeObject) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 1, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonEncodeScalarArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonEncodeStructArray) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonEncodeUnion) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::JsonScanNext) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 3, 5, 7], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::LenMismatchFail) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::LogEnabled) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::LogFlush) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::LogFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::LogLine) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::LogLineBuilder) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::LogNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[0], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::OsHost) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::OsIdentity) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::OsPhysicalMemory) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::OsAvailableMemory) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ParMap) => RuntimeEffects { class: EffectClass::Callback, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 6], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ParMapFilter) => RuntimeEffects { class: EffectClass::Callback, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 6, 7], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ParMapReduce) => RuntimeEffects { class: EffectClass::Callback, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PathBase) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PathDir) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PathExt) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PathJoin) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PathNormalize) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PercentDecode) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PercentEncode) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PercentEncodePath) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Print) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PrintU64) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PrintBool) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PrintChar) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PrintF32) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PrintF64) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::PrintStr) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessAbort) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessCpuCount) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessCurrentImage) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessExec) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessExecutable) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessExit) => RuntimeEffects { class: EffectClass::ProcessExit, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessImageFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessImageLen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessImageReadAt) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessMemberFinished) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessMemberFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessMemberKill) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessSignalClose) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessSignalFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessSignalNext) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessSignalNumber) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessSignals) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessSpawn) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessTable) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessUserNamespace) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ProcessUserNamespaceFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RangeFail) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::RegexCaptures) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexCapturesFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexCapturesGroup) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexCompile) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexFind) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexFindAll) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexFindLoop) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 4, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexGroupCount) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexGroupIndex) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexIsMatch) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexReplace) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RegexSplit) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RngNext) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RngRange) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RngSample) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RngSeedOs) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RngSeedWith) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RngShuffle) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunBytesFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunBytesStatus) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunBytesStderr) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunBytesStdout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunOutputFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunOutputStatus) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunOutputStderr) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::RunOutputStdout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ScopeChildren) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ScopeFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ScopeOwnerId) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ScopeReap) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ScopeRelease) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmCreate) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmEdit) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmFinish) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmGeneration) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmInspect) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmLen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmOpen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmReadInto) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmUnlink) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::ShmWrite) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3, 5], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortByFloat) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortByInt) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortByText) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortF32) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortF64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortI16) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortI32) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortI8) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortStr) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortU16) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortU32) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortU64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::SortU8) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrClone) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrCmp) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrContains) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrEndsWith) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrEq) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrEqIgnoreCase) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrFind) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrSplit) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrFindAny) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrFinderFind) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 1, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrFinderFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrFinderNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrParseI64) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrRfind) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrStartsWith) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }, ParamEffect { ordinal: 2, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrTrim) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrTrimEnd) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::StrTrimStart) => RuntimeEffects { class: EffectClass::PureArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpConnLocalAddr | RuntimeKey::TcpListenerLocalAddr | RuntimeKey::UdpLocalAddr | RuntimeKey::TcpAccept | RuntimeKey::UnixAccept) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpConnFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpConnReader) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpConnWriter) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpConnect) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 4], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpListen) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpListenerFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpReadTimeout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TcpWriteTimeout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TemplateHtmlFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TemplateHtmlNew) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TemplateHtmlRaw) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TemplateHtmlToString) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TemplateHtmlWrite) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TgAlloc) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TgBegin) => RuntimeEffects { class: EffectClass::AllocNew, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: true, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TgEnd) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Region, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TgRegister) => RuntimeEffects { class: EffectClass::Callback, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2, 3, 4, 5, 6], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TgWait) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TimeFormat) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TimeInstant) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TimeNow) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TimeParse) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::TimeSleep) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::UdpBind) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::UdpRecvFrom) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::UdpSendTo) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1, 3], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::UdpSocketFree) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Utf8BoundaryFail) => RuntimeEffects { class: EffectClass::FailNoReturn, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: true },
        RuntimeAbiId::Keyed(RuntimeKey::Utf8DecodeLossy) => RuntimeEffects { class: EffectClass::ArgRead, argmem: ArgMem::Read, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::UnicodeNfc) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 1, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::Utf8Valid) => RuntimeEffects { class: EffectClass::DispatchCache, argmem: ArgMem::Unstated, params: &[ParamEffect { ordinal: 0, mode: ParamMode::Read }], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlAttributeCount) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlAttributeName) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlAttributeValue) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlFree) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Indirect, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlName) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlNext) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlParse) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Keyed(RuntimeKey::XmlText) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::ReportError) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::ArgsBuild) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::ArenaReset) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::Region, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::Realloc) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::HandleOnly, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::HttpSerialize) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0, 1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F32ToBits) => RuntimeEffects { class: EffectClass::PureScalar, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F32FromBits) => RuntimeEffects { class: EffectClass::PureScalar, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F64ToBits) => RuntimeEffects { class: EffectClass::PureScalar, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F64FromBits) => RuntimeEffects { class: EffectClass::PureScalar, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F32TextLen) => RuntimeEffects { class: EffectClass::PureScalar, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F64TextLen) => RuntimeEffects { class: EffectClass::PureScalar, argmem: ArgMem::None, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F32TextWrite) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F64TextWrite) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::TestLaunchRecvV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[1], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::TestFdCloexecV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::TestAckV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::TestReportV1) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::TcpConnSetIoTimeout) => RuntimeEffects { class: EffectClass::HostState, argmem: ArgMem::Unstated, params: &[], escapes: &[0], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F32TextRead) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[2], releases: Release::None, returns_fresh: false, diverges: false },
        RuntimeAbiId::Unkeyed(UnkeyedRuntimeKey::F64TextRead) => RuntimeEffects { class: EffectClass::IndirectStorage, argmem: ArgMem::Unstated, params: &[], escapes: &[2], releases: Release::None, returns_fresh: false, diverges: false },
    }
}

/// C unsigned-byte arguments are caller-extended on x86_64 and Apple ARM64.
/// AAPCS64 on Linux instead lets the callee consume the low byte. Keep this separate
/// from Align-owned scalar boundary facts and memory-effect optimization promises.
fn native_u8_zeroext(triple: &str) -> bool {
    let mut fields = triple.split('-');
    matches!(
        (fields.next(), fields.next()),
        (Some("x86_64"), _) | (Some("aarch64" | "arm64"), Some("apple"))
    )
}

const NATIVE_U8_ABI_TARGETS: [&str; 4] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-macosx11.0",
    "aarch64-apple-macosx11.0",
];

impl RuntimeAbi {
    pub(super) fn function_type<'c>(self, ctx: &'c Context) -> FunctionType<'c> {
        let spec = shape_spec(self.shape);
        let params: Vec<BasicMetadataTypeEnum<'c>> = spec
            .params
            .iter()
            .map(|ty| native_type(ctx, *ty).into())
            .collect();
        match spec.ret {
            NativeReturn::Void => ctx.void_type().fn_type(&params, false),
            ret => native_return_type(ctx, ret).fn_type(&params, false),
        }
    }

    pub(super) fn declare<'c>(self, ctx: &'c Context, module: &Module<'c>) -> FunctionValue<'c> {
        module.add_function(self.symbol, self.function_type(ctx), None)
    }

    pub(super) fn apply_attributes<'c>(
        self,
        ctx: &'c Context,
        function: FunctionValue<'c>,
        triple: &str,
    ) {
        if native_u8_zeroext(triple) {
            for (ordinal, ty) in shape_spec(self.shape).params.iter().enumerate() {
                if *ty == NativeType::U8 {
                    super::add_enum_attr(
                        ctx,
                        function,
                        inkwell::attributes::AttributeLoc::Param(ordinal as u32),
                        "zeroext",
                    );
                }
            }
        }
        let effects = runtime_effects(self.key);
        if effects.returns_fresh {
            super::add_enum_attr(
                ctx,
                function,
                inkwell::attributes::AttributeLoc::Return,
                "noalias",
            );
        }
        for attr in effects.function_attributes() {
            super::add_enum_attr(
                ctx,
                function,
                inkwell::attributes::AttributeLoc::Function,
                attr,
            );
        }
        if let Some(memory) = effects.memory_attribute() {
            super::add_valued_enum_attr(
                ctx,
                function,
                inkwell::attributes::AttributeLoc::Function,
                "memory",
                memory,
            );
        }
        if self.is_buffer_free() {
            use inkwell::attributes::AttributeLoc::{Function, Param};
            super::add_valued_enum_attr(ctx, function, Function, "allockind", ALLOC_KIND_FREE);
            super::add_enum_attr(ctx, function, Param(0), "allocptr");
        }
        for param in effects.params {
            let location = inkwell::attributes::AttributeLoc::Param(param.ordinal);
            match param.mode {
                ParamMode::Read => super::add_enum_attr(ctx, function, location, "readonly"),
                ParamMode::Write => super::add_enum_attr(ctx, function, location, "writeonly"),
                ParamMode::ReadWrite | ParamMode::Opaque => {}
            }
        }
        for (ordinal, ty) in shape_spec(self.shape).params.iter().enumerate() {
            if *ty == NativeType::Ptr && !effects.escapes.contains(&(ordinal as u32)) {
                super::add_valued_enum_attr(
                    ctx,
                    function,
                    inkwell::attributes::AttributeLoc::Param(ordinal as u32),
                    "captures",
                    super::CAPTURES_NONE,
                );
            }
        }
    }

    /// The free of one owned buffer, which does nothing for null and never reads the buffer. LLVM is
    /// told so and drops the frees of null and the writes which only a free follows. No allocator
    /// is declared, so it never pairs an allocation with its free or removes one.
    fn is_buffer_free(self) -> bool {
        matches!(self.key, RuntimeAbiId::Keyed(RuntimeKey::Free))
    }

    /// Only ABI facts belong on the call: memory effects remain declaration promises.
    pub(super) fn apply_call_attributes(self, ctx: &Context, call: CallSiteValue<'_>, triple: &str) {
        if native_u8_zeroext(triple) {
            for (ordinal, ty) in shape_spec(self.shape).params.iter().enumerate() {
                if *ty == NativeType::U8 {
                    call.add_attribute(
                        inkwell::attributes::AttributeLoc::Param(ordinal as u32),
                        ctx.create_enum_attribute(super::enum_kind_id("zeroext"), 0),
                    );
                }
            }
        }
    }

    /// Shed this row's curated *enum* contract from a merged `--rt-lto` definition: the attributes
    /// describe the declaration's promise, and LLVM re-derives them from the now-visible body.
    ///
    /// The producing compiler's *string* attributes are shed separately, by
    /// [`shed_string_attributes`] over every definition in the baked artifact — the merge brings in
    /// whatever that artifact defines, not only the guarded rows, so the owner of that half is the
    /// module sweep rather than this per-row call.
    pub(super) fn remove_attributes(self, function: FunctionValue<'_>) {
        use inkwell::attributes::AttributeLoc;
        let effects = runtime_effects(self.key);
        if effects.returns_fresh {
            function.remove_enum_attribute(AttributeLoc::Return, super::enum_kind_id("noalias"));
        }
        for attr in effects.function_attributes() {
            function.remove_enum_attribute(AttributeLoc::Function, super::enum_kind_id(attr));
        }
        if effects.memory_attribute().is_some() {
            function.remove_enum_attribute(AttributeLoc::Function, super::enum_kind_id("memory"));
        }
        for (ordinal, ty) in shape_spec(self.shape).params.iter().enumerate() {
            if *ty != NativeType::Ptr {
                continue;
            }
            let location = AttributeLoc::Param(ordinal as u32);
            function.remove_enum_attribute(
                location,
                super::enum_kind_id("readonly"),
            );
            function.remove_enum_attribute(
                location,
                super::enum_kind_id("writeonly"),
            );
            function.remove_enum_attribute(
                location,
                super::enum_kind_id("captures"),
            );
        }
    }

    pub(super) fn is_rt_lto_guarded(self) -> bool {
        has_rt_lto_measurement(self.key) && effects_admit_rt_lto(runtime_effects(self.key))
    }

    pub(super) fn runtime_key(self) -> Option<RuntimeKey> {
        match self.key {
            RuntimeAbiId::Keyed(key) => Some(key),
            RuntimeAbiId::Unkeyed(_) => None,
        }
    }
}

fn has_rt_lto_measurement(id: RuntimeAbiId) -> bool {
    matches!(
        id,
        RuntimeAbiId::Keyed(
            RuntimeKey::StrEq
                | RuntimeKey::StrStartsWith
                | RuntimeKey::StrEndsWith
                | RuntimeKey::StrEqIgnoreCase
        )
    )
}

fn effects_admit_rt_lto(effects: RuntimeEffects) -> bool {
    matches!(effects.class, EffectClass::PureScalar | EffectClass::PureArgRead)
        && effects.escapes.is_empty()
        && effects.releases == Release::None
}

/// Every attribute location a function can carry attributes at: the function itself, its return,
/// and each parameter. One enumeration shared by [`shed_string_attributes`] and
/// [`super::verify_rt_lto_target_independence`], so the shedder and its check can never disagree
/// about where they look.
pub(super) fn attribute_locations(
    function: FunctionValue<'_>,
) -> impl Iterator<Item = inkwell::attributes::AttributeLoc> + use<> {
    use inkwell::attributes::AttributeLoc;
    [AttributeLoc::Function, AttributeLoc::Return]
        .into_iter()
        .chain((0..function.count_params()).map(AttributeLoc::Param))
}

/// Every string-attribute key `function` carries at `loc`, in LLVM's own order.
///
/// The keys are returned owned because `get_string_kind_id` borrows from the attribute handle it
/// is read from. A key that is not UTF-8 (no LLVM-emitted key is) spells lossily here, so it would
/// fail to be removed and then be reported by [`super::verify_rt_lto_target_independence`], which
/// detects string attributes through `LLVMIsStringAttribute` rather than through the key: the pair
/// fails closed rather than silently keeping such a key.
pub(super) fn string_attribute_keys(
    function: FunctionValue<'_>,
    loc: inkwell::attributes::AttributeLoc,
) -> Vec<String> {
    function
        .attributes(loc)
        .into_iter()
        .filter(|attr| attr.is_string())
        .map(|attr| attr.get_string_kind_id().to_string_lossy().into_owned())
        .collect()
}

/// Shed every string attribute `function` carries, at every attribute location.
///
/// This is the string half of what a `--rt-lto` merged definition must not keep, and it is stated
/// as a closed class rather than a name list. `rustc` bakes its own target selection and codegen
/// policy into `str_prims.bc` (`"target-cpu"="apple-m1"`, `"probe-stack"`, `"frame-pointer"`, and
/// `"target-features"` wherever its default carries features), while a definition merged into the
/// program module must inherit the program's own `TargetMachine`. A surviving `"target-cpu"` makes
/// AArch64's `areInlineCompatible` refuse the inline into the `generic` caller that the settled
/// `--target-cpu baseline` default selects, so the settled default-ON merge silently bought
/// nothing on aarch64; `"probe-stack"` additionally propagates callee-to-caller through the
/// inliner (`adjustCallerStackProbes`), applying a stack-probe requirement to Align code that
/// never asked for one. Naming the baked strings would reopen that the next time `rustc` bakes one
/// more, so the rule is the inverse: no string attribute survives the merge, at any location.
///
/// None is semantic for the guarded rows — they are integer-only leaf predicates whose semantics
/// live in their curated enum contract, and LLVM's own semantic parameter/return attributes
/// (`readonly`, `noalias`, `align`, …) are enum attributes, which this leaves untouched. LLVM does
/// have semantic string attributes (SME state, `"alloc-family"`, `"no-builtins"`), so admitting a
/// row that carries one is a question for the deferred rt-LTO admission criterion, not something
/// this sweep may decide silently.
pub(super) fn shed_string_attributes(function: FunctionValue<'_>) {
    for loc in attribute_locations(function) {
        for key in string_attribute_keys(function, loc) {
            function.remove_string_attribute(loc, &key);
        }
    }
}

pub(super) fn runtime_abi(key: RuntimeKey) -> RuntimeAbi {
    let runtime_key = key;
    let key = RuntimeAbiId::Keyed(key);
    match runtime_key {
        RuntimeKey::RawTryAlloc => RuntimeAbi { key, symbol: "align_rt_raw_try_alloc", shape: RuntimeAbiShape::RawTryAlloc },
        RuntimeKey::Alloc => RuntimeAbi {
            key,
            symbol: "align_rt_alloc",
            shape: RuntimeAbiShape::A43,
        },
        RuntimeKey::AllocSizeFail => RuntimeAbi {
            key,
            symbol: "align_rt_alloc_size_fail",
            shape: RuntimeAbiShape::A54,
        },
        RuntimeKey::ArenaAlloc => RuntimeAbi {
            key,
            symbol: "align_rt_arena_alloc",
            shape: RuntimeAbiShape::A45,
        },
        RuntimeKey::ArenaBegin => RuntimeAbi {
            key,
            symbol: "align_rt_arena_begin",
            shape: RuntimeAbiShape::A42,
        },
        RuntimeKey::ArenaBeginFrame => RuntimeAbi {
            key,
            symbol: "align_rt_arena_begin_frame",
            shape: RuntimeAbiShape::A44,
        },
        RuntimeKey::ArenaEnd => RuntimeAbi {
            key,
            symbol: "align_rt_arena_end",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::ArrayBuilderAppend => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_append",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::ArrayBuilderBuild => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_build",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::ArrayBuilderBuildStack => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_build_stack",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::ArrayBuilderFree => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::ArrayBuilderFreeStack => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_free_stack",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::ArrayBuilderFreeStrings => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_free_strings",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::ArrayBuilderFreeStringsStack => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_free_strings_stack",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::ArrayBuilderInitStack => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_init_stack",
            shape: RuntimeAbiShape::ArrayBuilderStackCapacity,
        },
        RuntimeKey::ArrayBuilderAt => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_at",
            shape: RuntimeAbiShape::A44,
        },
        RuntimeKey::ArrayBuilderLen => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_len",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::ArrayBuilderNew => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_new",
            shape: RuntimeAbiShape::ArrayBuilderCapacity,
        },
        RuntimeKey::ArrayBuilderNewIn => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_new_in",
            shape: RuntimeAbiShape::ArrayBuilderRegionCapacity,
        },
        RuntimeKey::ArrayBuilderPush => RuntimeAbi {
            key,
            symbol: "align_rt_array_builder_push",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::Base64Decode => RuntimeAbi {
            key,
            symbol: "align_rt_base64_decode",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::Base64Encode => RuntimeAbi {
            key,
            symbol: "align_rt_base64_encode",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::Base64urlDecode => RuntimeAbi {
            key,
            symbol: "align_rt_base64url_decode",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::Base64urlEncode => RuntimeAbi {
            key,
            symbol: "align_rt_base64url_encode",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::BoundsFail => RuntimeAbi {
            key,
            symbol: "align_rt_bounds_fail",
            shape: RuntimeAbiShape::A60,
        },
        RuntimeKey::BufferAppend => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_append",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::BufferAppendFilled => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_append_filled",
            shape: RuntimeAbiShape::BufferAppendFilled,
        },
        RuntimeKey::BuilderBytes => RuntimeAbi {
            key, symbol: "align_rt_builder_bytes", shape: RuntimeAbiShape::A72,
        },
        RuntimeKey::BufferBytes => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_bytes",
            shape: RuntimeAbiShape::A72,
        },
        RuntimeKey::BufferCapacity => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_capacity",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::BufferFree => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::BufferLen => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_len",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::BufferFilled => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_filled",
            shape: RuntimeAbiShape::BufferFilled,
        },
        RuntimeKey::BufferNew => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_new",
            shape: RuntimeAbiShape::BufferNew,
        },
        RuntimeKey::BufferPut => RuntimeAbi {
            key,
            symbol: "align_rt_buffer_put",
            shape: RuntimeAbiShape::A51,
        },
        RuntimeKey::BufferTryFilled => RuntimeAbi { key, symbol: "align_rt_buffer_try_filled", shape: RuntimeAbiShape::BufferTryFilled },
        RuntimeKey::BufferTryNew => RuntimeAbi { key, symbol: "align_rt_buffer_try_new", shape: RuntimeAbiShape::BufferTryNew },
        RuntimeKey::BuilderFinish => RuntimeAbi {
            key,
            symbol: "align_rt_builder_finish",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::JsonBuilderFinish => RuntimeAbi {
            key,
            symbol: "align_rt_json_builder_finish",
            shape: RuntimeAbiShape::A128,
        },
        RuntimeKey::BuilderFinishStack => RuntimeAbi {
            key,
            symbol: "align_rt_builder_finish_stack",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::BuilderFree => RuntimeAbi {
            key,
            symbol: "align_rt_builder_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::BuilderFreeStack => RuntimeAbi {
            key,
            symbol: "align_rt_builder_free_stack",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::BuilderInitStack => RuntimeAbi {
            key,
            symbol: "align_rt_builder_init_stack",
            shape: RuntimeAbiShape::A53,
        },
        RuntimeKey::JsonBuilderWriteF32 => RuntimeAbi {
            key,
            symbol: "align_rt_json_builder_write_f32",
            shape: RuntimeAbiShape::A129,
        },
        RuntimeKey::JsonBuilderWriteF64 => RuntimeAbi {
            key,
            symbol: "align_rt_json_builder_write_f64",
            shape: RuntimeAbiShape::A130,
        },
        RuntimeKey::JsonBuilderInit => RuntimeAbi {
            key,
            symbol: "align_rt_json_builder_init",
            shape: RuntimeAbiShape::A127,
        },
        RuntimeKey::BuilderIntoString => RuntimeAbi {
            key,
            symbol: "align_rt_builder_into_string",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::BuilderIntoStringStack => RuntimeAbi {
            key,
            symbol: "align_rt_builder_into_string_stack",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::BuilderLen => RuntimeAbi {
            key,
            symbol: "align_rt_builder_len",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::BuilderNew => RuntimeAbi {
            key,
            symbol: "align_rt_builder_new",
            shape: RuntimeAbiShape::A44,
        },
        RuntimeKey::BuilderPopComma => RuntimeAbi {
            key,
            symbol: "align_rt_builder_pop_comma",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::BuilderWrite => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::BuilderWriteBool => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_bool",
            shape: RuntimeAbiShape::A65,
        },
        RuntimeKey::BuilderWriteChar => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_char",
            shape: RuntimeAbiShape::A65,
        },
        RuntimeKey::BuilderWriteF32 => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_f32",
            shape: RuntimeAbiShape::A64,
        },
        RuntimeKey::BuilderWriteF64 => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_f64",
            shape: RuntimeAbiShape::A63,
        },
        RuntimeKey::BuilderWriteInt => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_int",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::BuilderWriteUint => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_uint",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::BuilderWriteJsonStr => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_json_str",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::BuilderWritePair => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_pair",
            shape: RuntimeAbiShape::A77,
        },
        RuntimeKey::BuilderWriteStrIntStr => RuntimeAbi {
            key,
            symbol: "align_rt_builder_write_str_int_str",
            shape: RuntimeAbiShape::A76,
        },
        RuntimeKey::BytesAsStr => RuntimeAbi {
            key,
            symbol: "align_rt_bytes_as_str",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::ChildFree => RuntimeAbi {
            key,
            symbol: "align_rt_child_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::ChildKill => RuntimeAbi {
            key,
            symbol: "align_rt_child_kill",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::CommandNewSession => RuntimeAbi { key, symbol: "align_rt_command_new_session", shape: RuntimeAbiShape::A131 },
        RuntimeKey::CommandStdoutTo => RuntimeAbi { key, symbol: "align_rt_command_stdout_to", shape: RuntimeAbiShape::A19 },
        RuntimeKey::CommandStderrTo => RuntimeAbi { key, symbol: "align_rt_command_stderr_to", shape: RuntimeAbiShape::A19 },
        RuntimeKey::CommandStart => RuntimeAbi { key, symbol: "align_rt_command_start", shape: RuntimeAbiShape::A19 },
        RuntimeKey::ChildId => RuntimeAbi { key, symbol: "align_rt_child_id", shape: RuntimeAbiShape::A29 },
        RuntimeKey::ChildStatus => RuntimeAbi { key, symbol: "align_rt_child_status", shape: RuntimeAbiShape::A19 },
        RuntimeKey::ChildTryWait => RuntimeAbi { key, symbol: "align_rt_child_try_wait", shape: RuntimeAbiShape::A19 },
        RuntimeKey::ChildReadStdout => RuntimeAbi { key, symbol: "align_rt_child_read_stdout", shape: RuntimeAbiShape::A22 },
        RuntimeKey::ChildReadStderr => RuntimeAbi { key, symbol: "align_rt_child_read_stderr", shape: RuntimeAbiShape::A22 },
        RuntimeKey::ChildPoll => RuntimeAbi { key, symbol: "align_rt_child_poll", shape: RuntimeAbiShape::A132 },
        RuntimeKey::ChildKillGroup => RuntimeAbi { key, symbol: "align_rt_child_kill_group", shape: RuntimeAbiShape::A04 },
        RuntimeKey::ChildGroupMembers => RuntimeAbi { key, symbol: "align_rt_child_group_members", shape: RuntimeAbiShape::A08 },
        RuntimeKey::RunOutputStatus => RuntimeAbi { key, symbol: "align_rt_run_output_status", shape: RuntimeAbiShape::A72 },
        RuntimeKey::RunBytesStatus => RuntimeAbi { key, symbol: "align_rt_run_bytes_status", shape: RuntimeAbiShape::A72 },
        RuntimeKey::ProcessSignalNumber => RuntimeAbi { key, symbol: "align_rt_process_signal_number", shape: RuntimeAbiShape::A133 },
        RuntimeKey::ProcessSignals => RuntimeAbi { key, symbol: "align_rt_process_signals", shape: RuntimeAbiShape::A134 },
        RuntimeKey::ProcessSignalNext => RuntimeAbi { key, symbol: "align_rt_process_signal_next", shape: RuntimeAbiShape::A19 },
        RuntimeKey::ProcessSignalClose => RuntimeAbi { key, symbol: "align_rt_process_signal_close", shape: RuntimeAbiShape::A03 },
        RuntimeKey::ProcessSignalFree => RuntimeAbi { key, symbol: "align_rt_process_signal_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::FsMemoryFile => RuntimeAbi { key, symbol: "align_rt_fs_memory_file", shape: RuntimeAbiShape::A135 },
        RuntimeKey::FsMemoryWrite => RuntimeAbi { key, symbol: "align_rt_fs_memory_write", shape: RuntimeAbiShape::A20 },
        RuntimeKey::FsMemorySeal => RuntimeAbi { key, symbol: "align_rt_fs_memory_seal", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsMemoryFree => RuntimeAbi { key, symbol: "align_rt_fs_memory_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::FsSealedLen => RuntimeAbi { key, symbol: "align_rt_fs_sealed_len", shape: RuntimeAbiShape::A29 },
        RuntimeKey::FsSealedReadAt => RuntimeAbi { key, symbol: "align_rt_fs_sealed_read_at", shape: RuntimeAbiShape::A12 },
        RuntimeKey::FsSealedFree => RuntimeAbi { key, symbol: "align_rt_fs_sealed_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::ProcessExecutable => RuntimeAbi { key, symbol: "align_rt_process_executable", shape: RuntimeAbiShape::A19 },
        RuntimeKey::ProcessImageLen => RuntimeAbi { key, symbol: "align_rt_process_image_len", shape: RuntimeAbiShape::A29 },
        RuntimeKey::ProcessImageReadAt => RuntimeAbi { key, symbol: "align_rt_process_image_read_at", shape: RuntimeAbiShape::A12 },
        RuntimeKey::ProcessImageFree => RuntimeAbi { key, symbol: "align_rt_process_image_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::CommandImage => RuntimeAbi { key, symbol: "align_rt_command_image", shape: RuntimeAbiShape::A22 },
        RuntimeKey::ProcessCurrentImage => RuntimeAbi { key, symbol: "align_rt_process_current_image", shape: RuntimeAbiShape::A03 },
        RuntimeKey::ProcessUserNamespace => RuntimeAbi { key, symbol: "align_rt_process_user_namespace", shape: RuntimeAbiShape::A08 },
        RuntimeKey::ProcessUserNamespaceFree => RuntimeAbi { key, symbol: "align_rt_process_user_namespace_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::CommandInheritFile => RuntimeAbi { key, symbol: "align_rt_command_inherit_file", shape: RuntimeAbiShape::A20 },
        RuntimeKey::CommandInheritNamespace => RuntimeAbi { key, symbol: "align_rt_command_inherit_namespace", shape: RuntimeAbiShape::A20 },
        RuntimeKey::CommandStartScope => RuntimeAbi { key, symbol:"align_rt_command_start_scope", shape:RuntimeAbiShape::A19 },
        RuntimeKey::ScopeOwnerId => RuntimeAbi { key, symbol:"align_rt_scope_owner_id", shape:RuntimeAbiShape::A29 },
        RuntimeKey::ScopeChildren => RuntimeAbi { key, symbol:"align_rt_scope_children", shape:RuntimeAbiShape::A08 },
        RuntimeKey::ProcessMemberKill => RuntimeAbi { key, symbol:"align_rt_process_member_kill", shape:RuntimeAbiShape::A04 },
        RuntimeKey::ProcessMemberFinished => RuntimeAbi { key, symbol:"align_rt_process_member_finished", shape:RuntimeAbiShape::A19 },
        RuntimeKey::ProcessMemberFree => RuntimeAbi { key, symbol:"align_rt_process_member_free", shape:RuntimeAbiShape::A62 },
        RuntimeKey::ScopeReap => RuntimeAbi { key, symbol:"align_rt_scope_reap", shape:RuntimeAbiShape::A08 },
        RuntimeKey::ScopeRelease => RuntimeAbi { key, symbol:"align_rt_scope_release", shape:RuntimeAbiShape::A19 },
        RuntimeKey::ShmCreate => RuntimeAbi { key, symbol: "align_rt_shm_create", shape: RuntimeAbiShape::A07 },
        RuntimeKey::ShmEdit => RuntimeAbi { key, symbol: "align_rt_shm_edit", shape: RuntimeAbiShape::A06 },
        RuntimeKey::ShmFinish => RuntimeAbi { key, symbol: "align_rt_shm_finish", shape: RuntimeAbiShape::A66 },
        RuntimeKey::ShmFree => RuntimeAbi { key, symbol: "align_rt_shm_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::ShmGeneration => RuntimeAbi { key, symbol: "align_rt_shm_generation", shape: RuntimeAbiShape::A19 },
        RuntimeKey::ShmInspect => RuntimeAbi { key, symbol: "align_rt_shm_inspect", shape: RuntimeAbiShape::A07 },
        RuntimeKey::ShmLen => RuntimeAbi { key, symbol: "align_rt_shm_len", shape: RuntimeAbiShape::A29 },
        RuntimeKey::ShmOpen => RuntimeAbi { key, symbol: "align_rt_shm_open", shape: RuntimeAbiShape::A08 },
        RuntimeKey::ShmReadInto => RuntimeAbi { key, symbol: "align_rt_shm_read_into", shape: RuntimeAbiShape::A12 },
        RuntimeKey::ShmUnlink => RuntimeAbi { key, symbol: "align_rt_shm_unlink", shape: RuntimeAbiShape::A03 },
        RuntimeKey::ShmWrite => RuntimeAbi { key, symbol: "align_rt_shm_write", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::ScopeFree => RuntimeAbi { key, symbol:"align_rt_scope_free", shape:RuntimeAbiShape::A62 },
        RuntimeKey::ProcessTable => RuntimeAbi { key, symbol: "align_rt_process_table", shape: RuntimeAbiShape::A119 },
        RuntimeKey::ChildWait => RuntimeAbi {
            key,
            symbol: "align_rt_child_wait",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::Chunks => RuntimeAbi {
            key,
            symbol: "align_rt_chunks",
            shape: RuntimeAbiShape::A85,
        },
        RuntimeKey::CodecEncoderFinishV1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_finish_v1",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::CodecEncoderFreeV1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_free_v1",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CodecEncoderNewV1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_new_v1",
            shape: RuntimeAbiShape::A119,
        },
        RuntimeKey::CodecEncoderPutBoolV1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_put_bool_v1",
            shape: RuntimeAbiShape::A120,
        },
        RuntimeKey::CodecEncoderPutF64V1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_put_f64_v1",
            shape: RuntimeAbiShape::A120,
        },
        RuntimeKey::CodecEncoderPutI64V1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_put_i64_v1",
            shape: RuntimeAbiShape::A120,
        },
        RuntimeKey::CodecEncoderPutStrV1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_encoder_put_str_v1",
            shape: RuntimeAbiShape::A120,
        },
        RuntimeKey::CodecOpenV1 => RuntimeAbi {
            key,
            symbol: "align_rt_codec_open_v1",
            shape: RuntimeAbiShape::A118,
        },
        RuntimeKey::FrameInnerJoinI64V1 => RuntimeAbi {
            key,
            symbol: "align_rt_frame_inner_join_i64_v1",
            shape: RuntimeAbiShape::A121,
        },
        RuntimeKey::FrameInnerJoinStrV1 => RuntimeAbi {
            key,
            symbol: "align_rt_frame_inner_join_str_v1",
            shape: RuntimeAbiShape::A122,
        },
        RuntimeKey::CsvDecodeSoaV1 => RuntimeAbi {
            key,
            symbol: "align_rt_csv_decode_soa_v1",
            shape: RuntimeAbiShape::A123,
        },
        RuntimeKey::CliCommand => RuntimeAbi {
            key,
            symbol: "align_rt_cli_command_new",
            shape: RuntimeAbiShape::A51,
        },
        RuntimeKey::CliCommandFree => RuntimeAbi {
            key,
            symbol: "align_rt_cli_command_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CliFlagBool => RuntimeAbi {
            key,
            symbol: "align_rt_cli_flag_bool",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::CliFlagI64 => RuntimeAbi {
            key,
            symbol: "align_rt_cli_flag_i64",
            shape: RuntimeAbiShape::A75,
        },
        RuntimeKey::CliFlagF64 => RuntimeAbi {
            key,
            symbol: "align_rt_cli_flag_f64",
            shape: RuntimeAbiShape::CliFlagF64,
        },
        RuntimeKey::CliFlagStr => RuntimeAbi {
            key,
            symbol: "align_rt_cli_flag_str",
            shape: RuntimeAbiShape::A77,
        },
        RuntimeKey::CliGetBool => RuntimeAbi {
            key,
            symbol: "align_rt_cli_get_bool",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::CliGetI64 => RuntimeAbi {
            key,
            symbol: "align_rt_cli_get_i64",
            shape: RuntimeAbiShape::A37,
        },
        RuntimeKey::CliOccurrences => RuntimeAbi {
            key,
            symbol: "align_rt_cli_occurrences",
            shape: RuntimeAbiShape::A37,
        },
        RuntimeKey::CliGetF64 => RuntimeAbi {
            key,
            symbol: "align_rt_cli_get_f64",
            shape: RuntimeAbiShape::CliGetF64,
        },
        RuntimeKey::CliGetStr => RuntimeAbi {
            key,
            symbol: "align_rt_cli_get_str",
            shape: RuntimeAbiShape::A87,
        },
        RuntimeKey::CliParse => RuntimeAbi {
            key,
            symbol: "align_rt_cli_parse",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::CliParsedFree => RuntimeAbi {
            key,
            symbol: "align_rt_cli_parsed_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CliUsage => RuntimeAbi {
            key,
            symbol: "align_rt_cli_usage",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::CommandCwd => RuntimeAbi {
            key,
            symbol: "align_rt_command_cwd",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::CommandEnv => RuntimeAbi {
            key,
            symbol: "align_rt_command_env",
            shape: RuntimeAbiShape::A77,
        },
        RuntimeKey::CommandEnvClear => RuntimeAbi {
            key,
            symbol: "align_rt_command_env_clear",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CommandFree => RuntimeAbi {
            key,
            symbol: "align_rt_command_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CommandMaxCapture => RuntimeAbi {
            key,
            symbol: "align_rt_command_max_capture",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::CommandNew => RuntimeAbi {
            key,
            symbol: "align_rt_command_new",
            shape: RuntimeAbiShape::A52,
        },
        RuntimeKey::CommandRun => RuntimeAbi {
            key,
            symbol: "align_rt_command_run",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::CommandRunBytes => RuntimeAbi {
            key,
            symbol: "align_rt_command_run_bytes",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::CommandTimeout => RuntimeAbi {
            key,
            symbol: "align_rt_command_timeout",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::CompressGzipCompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_gzip_compress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressZlibCompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_zlib_compress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressDeflateRawCompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_deflate_raw_compress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressGzipDecompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_gzip_decompress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressZlibDecompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_zlib_decompress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressDeflateRawDecompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_deflate_raw_decompress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressZstdCompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_zstd_compress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CompressDeflateRawCompressTo => RuntimeAbi { key, symbol: "align_rt_compress_deflate_raw_compress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressDeflateRawDecompressTo => RuntimeAbi { key, symbol: "align_rt_compress_deflate_raw_decompress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressGzipCompressTo => RuntimeAbi { key, symbol: "align_rt_compress_gzip_compress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressGzipDecompressTo => RuntimeAbi { key, symbol: "align_rt_compress_gzip_decompress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressZlibCompressTo => RuntimeAbi { key, symbol: "align_rt_compress_zlib_compress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressZlibDecompressTo => RuntimeAbi { key, symbol: "align_rt_compress_zlib_decompress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressZstdCompressTo => RuntimeAbi { key, symbol: "align_rt_compress_zstd_compress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressZstdDecompressTo => RuntimeAbi { key, symbol: "align_rt_compress_zstd_decompress_to", shape: RuntimeAbiShape::CompressStream },
        RuntimeKey::CompressZlibCompressDict => RuntimeAbi { key, symbol: "align_rt_compress_zlib_compress_dict", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::CompressZlibDecompressDict => RuntimeAbi { key, symbol: "align_rt_compress_zlib_decompress_dict", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::CompressDeflateRawCompressDict => RuntimeAbi { key, symbol: "align_rt_compress_deflate_raw_compress_dict", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::CompressDeflateRawDecompressDict => RuntimeAbi { key, symbol: "align_rt_compress_deflate_raw_decompress_dict", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::CompressZstdCompressDict => RuntimeAbi { key, symbol: "align_rt_compress_zstd_compress_dict", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::CompressZstdDecompressDict => RuntimeAbi { key, symbol: "align_rt_compress_zstd_decompress_dict", shape: RuntimeAbiShape::CompressDictionary },
        RuntimeKey::CompressZstdDecompress => RuntimeAbi {
            key,
            symbol: "align_rt_compress_zstd_decompress",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::CryptoAesGcmOpen => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_aes_gcm_open",
            shape: RuntimeAbiShape::A15,
        },
        RuntimeKey::CryptoAesGcmSeal => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_aes_gcm_seal",
            shape: RuntimeAbiShape::A15,
        },
        RuntimeKey::CryptoArgon2id => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_argon2id",
            shape: RuntimeAbiShape::A10,
        },
        RuntimeKey::CryptoChacha20Poly1305Open => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_chacha20_poly1305_open",
            shape: RuntimeAbiShape::A15,
        },
        RuntimeKey::CryptoChacha20Poly1305Seal => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_chacha20_poly1305_seal",
            shape: RuntimeAbiShape::A15,
        },
        RuntimeKey::CryptoCtEqual => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_ct_equal",
            shape: RuntimeAbiShape::A09,
        },
        RuntimeKey::CryptoHkdfSha256 => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_hkdf_sha256",
            shape: RuntimeAbiShape::A13,
        },
        RuntimeKey::CryptoHmacSha256 => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_hmac_sha256",
            shape: RuntimeAbiShape::A86,
        },
        RuntimeKey::CryptoKeyFree => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_key_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CryptoPrivateKeyFromPem => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_private_key_from_pem",
            shape: RuntimeAbiShape::A106,
        },
        RuntimeKey::CryptoPublicKeyFromJwk => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_public_key_from_jwk",
            shape: RuntimeAbiShape::A107,
        },
        RuntimeKey::CryptoPublicKeyFromPem => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_public_key_from_pem",
            shape: RuntimeAbiShape::A106,
        },
        RuntimeKey::CryptoRandom => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_random",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::CryptoDigestNew => RuntimeAbi { key, symbol: "align_rt_crypto_digest_new", shape: RuntimeAbiShape::A47 },
        RuntimeKey::CryptoDigestUpdate => RuntimeAbi { key, symbol: "align_rt_crypto_digest_update", shape: RuntimeAbiShape::A73 },
        RuntimeKey::CryptoDigestFinish => RuntimeAbi { key, symbol: "align_rt_crypto_digest_finish", shape: RuntimeAbiShape::A83 },
        RuntimeKey::FsDirectoryOpen => RuntimeAbi { key, symbol: "align_rt_fs_directory_open", shape: RuntimeAbiShape::A08 },
        RuntimeKey::FsDirectoryCursor => RuntimeAbi { key, symbol: "align_rt_fs_directory_cursor", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsWatch => RuntimeAbi { key, symbol: "align_rt_fs_watch", shape: RuntimeAbiShape::A08 },
        RuntimeKey::FsWatcherFree => RuntimeAbi { key, symbol: "align_rt_fs_watcher_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::FsWatcherNext => RuntimeAbi { key, symbol: "align_rt_fs_watcher_next", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsCursorNext => RuntimeAbi { key, symbol: "align_rt_fs_cursor_next", shape: RuntimeAbiShape::A24 },
        RuntimeKey::FsDirectoryAvailableSpace => RuntimeAbi { key, symbol: "align_rt_fs_directory_available_space", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsDirectoryMetadata => RuntimeAbi { key, symbol: "align_rt_fs_directory_metadata", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsDirectoryReadLink => RuntimeAbi { key, symbol: "align_rt_fs_directory_read_link", shape: RuntimeAbiShape::A21 },
        RuntimeKey::FsDirectoryMetadataFollow => RuntimeAbi { key, symbol: "align_rt_fs_directory_metadata_follow", shape: RuntimeAbiShape::A22 },
        RuntimeKey::FsDirectoryAccess => RuntimeAbi { key, symbol: "align_rt_fs_directory_access", shape: RuntimeAbiShape::A136 },
        RuntimeKey::FsDirectoryAccessAt => RuntimeAbi { key, symbol: "align_rt_fs_directory_access_at", shape: RuntimeAbiShape::A137 },
        RuntimeKey::FsDirectoryCreateSymlink => RuntimeAbi { key, symbol: "align_rt_fs_directory_create_symlink", shape: RuntimeAbiShape::A120 },
        RuntimeKey::OsIdentity => RuntimeAbi { key, symbol: "align_rt_os_identity", shape: RuntimeAbiShape::A03 },
        RuntimeKey::OsPhysicalMemory => RuntimeAbi { key, symbol: "align_rt_os_physical_memory", shape: RuntimeAbiShape::A03 },
        RuntimeKey::OsAvailableMemory => RuntimeAbi { key, symbol: "align_rt_os_available_memory", shape: RuntimeAbiShape::A03 },

        RuntimeKey::FsDirectoryMetadataAt => RuntimeAbi { key, symbol: "align_rt_fs_directory_metadata_at", shape: RuntimeAbiShape::A22 },
        RuntimeKey::FsDirectoryOpenDir => RuntimeAbi { key, symbol: "align_rt_fs_directory_open_dir", shape: RuntimeAbiShape::A22 },
        RuntimeKey::FsDirectoryOpenRead => RuntimeAbi { key, symbol: "align_rt_fs_directory_open_read", shape: RuntimeAbiShape::A22 },
        RuntimeKey::FsDirectoryOpenReadSingleLink => RuntimeAbi { key, symbol: "align_rt_fs_directory_open_read_single_link", shape: RuntimeAbiShape::A22 },
        RuntimeKey::FsDirectoryCreateNew => RuntimeAbi { key, symbol: "align_rt_fs_directory_create_new", shape: RuntimeAbiShape::A22 },
        RuntimeKey::FsDirectoryCreateDir => RuntimeAbi { key, symbol: "align_rt_fs_directory_create_dir", shape: RuntimeAbiShape::A126 },
        RuntimeKey::FsDirectoryRemoveFile => RuntimeAbi { key, symbol: "align_rt_fs_directory_remove_file", shape: RuntimeAbiShape::A20 },
        RuntimeKey::FsDirectoryRemoveDir => RuntimeAbi { key, symbol: "align_rt_fs_directory_remove_dir", shape: RuntimeAbiShape::A20 },
        RuntimeKey::FsDirectorySetMode => RuntimeAbi { key, symbol: "align_rt_fs_directory_set_mode", shape: RuntimeAbiShape::A115 },
        RuntimeKey::FsReaderMetadata => RuntimeAbi { key, symbol: "align_rt_fs_reader_metadata", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsWriterMetadata => RuntimeAbi { key, symbol: "align_rt_fs_writer_metadata", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsFileMetadata => RuntimeAbi { key, symbol: "align_rt_fs_file_metadata", shape: RuntimeAbiShape::A19 },
        RuntimeKey::FsReaderSetMode => RuntimeAbi { key, symbol: "align_rt_fs_reader_set_mode", shape: RuntimeAbiShape::A115 },
        RuntimeKey::FsWriterSetMode => RuntimeAbi { key, symbol: "align_rt_fs_writer_set_mode", shape: RuntimeAbiShape::A115 },
        RuntimeKey::FsFileSetMode => RuntimeAbi { key, symbol: "align_rt_fs_file_set_mode", shape: RuntimeAbiShape::A115 },
        RuntimeKey::FsDirectoryFree => RuntimeAbi { key, symbol: "align_rt_fs_directory_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::FsCursorFree => RuntimeAbi { key, symbol: "align_rt_fs_cursor_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::CryptoDigestFree => RuntimeAbi { key, symbol: "align_rt_crypto_digest_free", shape: RuntimeAbiShape::A62 },
        RuntimeKey::CryptoBlake3 => RuntimeAbi { key, symbol: "align_rt_crypto_blake3", shape: RuntimeAbiShape::A84 },
        RuntimeKey::CryptoSha1 => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_sha1",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::CryptoSha256 => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_sha256",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::CryptoSha512 => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_sha512",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::CryptoSign => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_sign",
            shape: RuntimeAbiShape::A108,
        },
        RuntimeKey::CryptoVerify => RuntimeAbi {
            key,
            symbol: "align_rt_crypto_verify",
            shape: RuntimeAbiShape::A109,
        },
        RuntimeKey::DictEncodeStr => RuntimeAbi {
            key,
            symbol: "align_rt_dict_encode_str",
            shape: RuntimeAbiShape::A34,
        },
        RuntimeKey::DictLookup => RuntimeAbi {
            key,
            symbol: "align_rt_dict_lookup",
            shape: RuntimeAbiShape::A70,
        },
        RuntimeKey::DivFail => RuntimeAbi {
            key,
            symbol: "align_rt_div_fail",
            shape: RuntimeAbiShape::A54,
        },
        RuntimeKey::DnsResolve => RuntimeAbi {
            key,
            symbol: "align_rt_dns_resolve",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::EnvGet => RuntimeAbi {
            key,
            symbol: "align_rt_env_get",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::EnvSet => RuntimeAbi {
            key,
            symbol: "align_rt_env_set",
            shape: RuntimeAbiShape::A09,
        },
        RuntimeKey::FormDecode => RuntimeAbi {
            key,
            symbol: "align_rt_form_decode",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::FormEncode => RuntimeAbi {
            key,
            symbol: "align_rt_form_encode",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::Free => RuntimeAbi {
            key,
            symbol: "align_rt_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::FreeResponseArray => RuntimeAbi {
            key,
            symbol: "align_rt_free_response_array",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::FreeStringArray => RuntimeAbi {
            key,
            symbol: "align_rt_free_string_array",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::FsCreatePrivateTempDir => RuntimeAbi {
            key,
            symbol: "align_rt_fs_create_private_temp_dir",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::FsExists => RuntimeAbi {
            key,
            symbol: "align_rt_fs_exists",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::FsReadBytesView => RuntimeAbi {
            key,
            symbol: "align_rt_fs_read_bytes_view",
            shape: RuntimeAbiShape::A17,
        },
        RuntimeKey::FsReadDir => RuntimeAbi {
            key,
            symbol: "align_rt_fs_read_dir",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::FsReadFile => RuntimeAbi {
            key,
            symbol: "align_rt_fs_read_file",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::FsReadFileView => RuntimeAbi {
            key,
            symbol: "align_rt_fs_read_file_view",
            shape: RuntimeAbiShape::A17,
        },
        RuntimeKey::FsRemove => RuntimeAbi {
            key,
            symbol: "align_rt_fs_remove",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::FsCreateDir => RuntimeAbi { key, symbol: "align_rt_fs_create_dir", shape: RuntimeAbiShape::A04 },
        RuntimeKey::FsIsDir => RuntimeAbi { key, symbol: "align_rt_fs_is_dir", shape: RuntimeAbiShape::A08 },
        RuntimeKey::FsRemoveEmptyDir => RuntimeAbi {
            key,
            symbol: "align_rt_fs_remove_empty_dir",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::FsRenameNoReplace => RuntimeAbi {
            key,
            symbol: "align_rt_fs_rename_no_replace",
            shape: RuntimeAbiShape::A09,
        },
        RuntimeKey::FsWriteFile => RuntimeAbi {
            key,
            symbol: "align_rt_fs_write_file",
            shape: RuntimeAbiShape::A09,
        },
        RuntimeKey::FsWriteFileBuilder => RuntimeAbi {
            key,
            symbol: "align_rt_fs_write_file_builder",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::GatherI64 => RuntimeAbi {
            key,
            symbol: "align_rt_gather_i64",
            shape: RuntimeAbiShape::A68,
        },
        RuntimeKey::GroupCountI64 => RuntimeAbi {
            key,
            symbol: "align_rt_group_count_i64",
            shape: RuntimeAbiShape::A35,
        },
        RuntimeKey::GroupCountStr => RuntimeAbi {
            key,
            symbol: "align_rt_group_count_str",
            shape: RuntimeAbiShape::A32,
        },
        RuntimeKey::GroupCountStrCols => RuntimeAbi {
            key,
            symbol: "align_rt_group_count_str_cols",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::GroupMaxI64 => RuntimeAbi {
            key,
            symbol: "align_rt_group_max_i64",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::GroupMaxStr => RuntimeAbi {
            key,
            symbol: "align_rt_group_max_str",
            shape: RuntimeAbiShape::A32,
        },
        RuntimeKey::GroupMaxStrCols => RuntimeAbi {
            key,
            symbol: "align_rt_group_max_str_cols",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::GroupMinI64 => RuntimeAbi {
            key,
            symbol: "align_rt_group_min_i64",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::GroupMinStr => RuntimeAbi {
            key,
            symbol: "align_rt_group_min_str",
            shape: RuntimeAbiShape::A32,
        },
        RuntimeKey::GroupMinStrCols => RuntimeAbi {
            key,
            symbol: "align_rt_group_min_str_cols",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::GroupMultiCols => RuntimeAbi { key, symbol: "align_rt_group_multi_cols", shape: RuntimeAbiShape::A40 },
        RuntimeKey::GroupMultiStr => RuntimeAbi {
            key,
            symbol: "align_rt_group_multi_str",
            shape: RuntimeAbiShape::A33,
        },
        RuntimeKey::GroupSumI64 => RuntimeAbi {
            key,
            symbol: "align_rt_group_sum_i64",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::GroupSumStr => RuntimeAbi {
            key,
            symbol: "align_rt_group_sum_str",
            shape: RuntimeAbiShape::A32,
        },
        RuntimeKey::GroupSumStrCols => RuntimeAbi {
            key,
            symbol: "align_rt_group_sum_str_cols",
            shape: RuntimeAbiShape::A41,
        },
        RuntimeKey::Hash128 => RuntimeAbi {
            key,
            symbol: "align_rt_hash128",
            shape: RuntimeAbiShape::A82,
        },
        RuntimeKey::Hash64 => RuntimeAbi {
            key,
            symbol: "align_rt_hash64",
            shape: RuntimeAbiShape::A26,
        },
        RuntimeKey::HexDecode => RuntimeAbi {
            key,
            symbol: "align_rt_hex_decode",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::Utf8DecodeLossy => RuntimeAbi {
            key,
            symbol: "align_rt_utf8_decode_lossy",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::HexEncode => RuntimeAbi {
            key,
            symbol: "align_rt_hex_encode",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::HtmlEscape => RuntimeAbi {
            key,
            symbol: "align_rt_html_escape",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::Http2Ended => RuntimeAbi {
            key,
            symbol: "align_rt_http2_ended",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::Http2Free => RuntimeAbi {
            key,
            symbol: "align_rt_http2_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::Http2Header => RuntimeAbi {
            key,
            symbol: "align_rt_http2_header",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::Http2Next => RuntimeAbi {
            key,
            symbol: "align_rt_http2_next",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::Http2Open => RuntimeAbi {
            key,
            symbol: "align_rt_http2_open",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::Http2Status => RuntimeAbi {
            key,
            symbol: "align_rt_http2_status",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::Http2Submit => RuntimeAbi {
            key,
            symbol: "align_rt_http2_submit",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpAccept => RuntimeAbi {
            key,
            symbol: "align_rt_http_accept",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::HttpServerMaxRequestBodyBytes => RuntimeAbi {
            key,
            symbol: "align_rt_http_server_max_request_body_bytes",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::HttpBody => RuntimeAbi {
            key,
            symbol: "align_rt_http_body",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::HttpClientFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpClientGet => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_get",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::HttpClientMaxResponseBodyBytes => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_max_response_body_bytes",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::HttpClientNew => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_new",
            shape: RuntimeAbiShape::A47,
        },
        RuntimeKey::HttpClientPost => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_post",
            shape: RuntimeAbiShape::A23,
        },
        RuntimeKey::HttpClientRequest => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_request",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpClientRequestHttp2 => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_request_http2",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpClientRequestStream => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_request_stream",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpClientTimeout => RuntimeAbi {
            key,
            symbol: "align_rt_http_client_timeout",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::HttpCtxBody => RuntimeAbi {
            key,
            symbol: "align_rt_http_ctx_body",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::HttpCtxFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_ctx_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpCtxHeader => RuntimeAbi {
            key,
            symbol: "align_rt_http_ctx_header",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::HttpCtxMethod => RuntimeAbi {
            key,
            symbol: "align_rt_http_ctx_method",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::HttpCtxPath => RuntimeAbi {
            key,
            symbol: "align_rt_http_ctx_path",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::HttpCtxPeerEof => RuntimeAbi { key, symbol: "align_rt_http_ctx_peer_eof", shape: RuntimeAbiShape::A19 },
        RuntimeKey::HttpCtxUpgradeReady => RuntimeAbi {
            key,
            symbol: "align_rt_http_ctx_upgrade_ready",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::HttpHeadersContainsToken => RuntimeAbi {
            key,
            symbol: "align_rt_http_headers_contains_token",
            shape: RuntimeAbiShape::A120,
        },
        RuntimeKey::HttpHeadersContainsTokenExact => RuntimeAbi {
            key,
            symbol: "align_rt_http_headers_contains_token_exact",
            shape: RuntimeAbiShape::A120,
        },
        RuntimeKey::HttpHeadersCount => RuntimeAbi {
            key,
            symbol: "align_rt_http_headers_count",
            shape: RuntimeAbiShape::A37,
        },
        RuntimeKey::HttpHeadersTokensValid => RuntimeAbi {
            key,
            symbol: "align_rt_http_headers_tokens_valid",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::HttpGetMany => RuntimeAbi {
            key,
            symbol: "align_rt_http_get_many",
            shape: RuntimeAbiShape::A21,
        },
        RuntimeKey::HttpHeader => RuntimeAbi {
            key,
            symbol: "align_rt_http_header",
            shape: RuntimeAbiShape::A77,
        },
        RuntimeKey::HttpMaxResponseBodyBytes => RuntimeAbi {
            key,
            symbol: "align_rt_http_max_response_body_bytes",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::HttpParse => RuntimeAbi {
            key,
            symbol: "align_rt_http_parse",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::HttpRbBody => RuntimeAbi {
            key,
            symbol: "align_rt_http_rb_body",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::HttpRbHeader => RuntimeAbi {
            key,
            symbol: "align_rt_http_rb_header",
            shape: RuntimeAbiShape::A77,
        },
        RuntimeKey::HttpRequest => RuntimeAbi {
            key,
            symbol: "align_rt_http_request_new",
            shape: RuntimeAbiShape::A52,
        },
        RuntimeKey::HttpRequestFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_request_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpReadStreamFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_read_stream_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpReadStreamHeader => RuntimeAbi {
            key,
            symbol: "align_rt_http_read_stream_header",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::HttpReadStreamRead => RuntimeAbi {
            key,
            symbol: "align_rt_http_read_stream_read",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpReadStreamSse => RuntimeAbi {
            key,
            symbol: "align_rt_http_read_stream_sse",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::HttpReadStreamStatus => RuntimeAbi {
            key,
            symbol: "align_rt_http_read_stream_status",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::HttpSseStreamLastEventId => RuntimeAbi {
            key,
            symbol: "align_rt_http_sse_stream_last_event_id",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::HttpSseStreamNext => RuntimeAbi {
            key,
            symbol: "align_rt_http_sse_stream_next",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpSseStreamRetryMs => RuntimeAbi {
            key,
            symbol: "align_rt_http_sse_stream_retry_ms",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::HttpRespBody => RuntimeAbi {
            key,
            symbol: "align_rt_http_resp_body",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::HttpRespFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_resp_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpRespHeader => RuntimeAbi {
            key,
            symbol: "align_rt_http_resp_header",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::HttpRespStatus => RuntimeAbi {
            key,
            symbol: "align_rt_http_resp_status",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::HttpRespondTimeoutNs => RuntimeAbi {
            key, symbol: "align_rt_http_respond_timeout_ns", shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::HttpRespond => RuntimeAbi {
            key,
            symbol: "align_rt_http_respond",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::HttpRespondStream => RuntimeAbi {
            key,
            symbol: "align_rt_http_respond_stream",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpRespondUpgrade => RuntimeAbi {
            key,
            symbol: "align_rt_http_respond_upgrade",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::HttpResponseFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_response_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpResponseNew => RuntimeAbi {
            key,
            symbol: "align_rt_http_response_new",
            shape: RuntimeAbiShape::A49,
        },
        RuntimeKey::HttpServe => RuntimeAbi {
            key,
            symbol: "align_rt_http_serve",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::HttpServeShared => RuntimeAbi {
            key,
            symbol: "align_rt_http_serve_shared",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::HttpServerAcceptTimeoutNs => RuntimeAbi { key, symbol: "align_rt_http_server_accept_timeout_ns", shape: RuntimeAbiShape::A04 },
        RuntimeKey::HttpServerFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_server_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpStreamFinish => RuntimeAbi {
            key,
            symbol: "align_rt_http_stream_finish",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::HttpStreamFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_stream_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpStreamReject => RuntimeAbi {
            key,
            symbol: "align_rt_http_stream_reject",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::HttpStreamSend => RuntimeAbi {
            key,
            symbol: "align_rt_http_stream_send",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::HttpStreamSendEvent => RuntimeAbi {
            key,
            symbol: "align_rt_http_stream_send_event",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::HttpTlsClientNew => RuntimeAbi { key, symbol: "align_rt_http_tls_client_new", shape: RuntimeAbiShape::HttpTlsClient },
        RuntimeKey::HttpTimeout => RuntimeAbi {
            key,
            symbol: "align_rt_http_timeout",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::HttpStreamWriteTimeoutNs => RuntimeAbi {
            key,
            symbol: "align_rt_http_stream_write_timeout_ns",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::HttpUpgradeDeadline => RuntimeAbi {
            key,
            symbol: "align_rt_http_upgrade_deadline",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::HttpUpgradeFree => RuntimeAbi {
            key,
            symbol: "align_rt_http_upgrade_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::HttpUpgradeReadExact => RuntimeAbi {
            key,
            symbol: "align_rt_http_upgrade_read_exact",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::HttpUpgradeShutdown => RuntimeAbi {
            key,
            symbol: "align_rt_http_upgrade_shutdown",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::HttpUpgradeWrite => RuntimeAbi {
            key,
            symbol: "align_rt_http_upgrade_write",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::IoCopy => RuntimeAbi {
            key,
            symbol: "align_rt_io_copy",
            shape: RuntimeAbiShape::A36,
        },
        RuntimeKey::IoFileCreate => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_create",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoFileCreateExclusive => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_create_exclusive",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoFileFree => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::IoFileLen => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_len",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::IoFileOpen => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_open",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoFileOpenRo => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_open_ro",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoFileOpenRoRegular => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_open_ro_regular",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoFileReadAt => RuntimeAbi { key, symbol: "align_rt_io_file_read_at", shape: RuntimeAbiShape::A139 },
        RuntimeKey::IoFilePreadInto => RuntimeAbi { key, symbol: "align_rt_io_file_pread_into", shape: RuntimeAbiShape::A138 },
        RuntimeKey::IoFilePread => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_pread",
            shape: RuntimeAbiShape::A37,
        },
        RuntimeKey::IoFilePwrite => RuntimeAbi {
            key,
            symbol: "align_rt_io_file_pwrite",
            shape: RuntimeAbiShape::A38,
        },
        RuntimeKey::IoFileSync => RuntimeAbi { key, symbol: "align_rt_io_file_sync", shape: RuntimeAbiShape::A03 },
        RuntimeKey::IoReaderBuffered => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_buffered",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::IoReaderFree => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::IoReaderOpen => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_open",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoReaderOpenRegular => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_open_regular",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoReaderOpenBeneath => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_open_beneath",
            shape: RuntimeAbiShape::A12,
        },
        RuntimeKey::IoReaderOpenBeneathSingleLink => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_open_beneath_single_link",
            shape: RuntimeAbiShape::A12,
        },
        RuntimeKey::IoReaderRead => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_read",
            shape: RuntimeAbiShape::A36,
        },
        RuntimeKey::IoReaderReadLine => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_read_line",
            shape: RuntimeAbiShape::A36,
        },
        RuntimeKey::IoReaderStdin => RuntimeAbi {
            key,
            symbol: "align_rt_io_reader_stdin",
            shape: RuntimeAbiShape::A47,
        },
        RuntimeKey::IoWriterCreate => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_create",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoWriterCreateExclusive => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_create_exclusive",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::IoWriterCreateExclusiveBeneath => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_create_exclusive_beneath",
            shape: RuntimeAbiShape::A12,
        },
        RuntimeKey::IoWriterFlush => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_flush",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::IoWriterFree => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::IoWriterStd => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_std",
            shape: RuntimeAbiShape::A48,
        },
        RuntimeKey::IoWriterSync => RuntimeAbi { key, symbol: "align_rt_io_writer_sync", shape: RuntimeAbiShape::A03 },
        RuntimeKey::IoWriterWrite => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_write",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::IoWriterWriteBuilder => RuntimeAbi {
            key,
            symbol: "align_rt_io_writer_write_builder",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::LogEnabled => RuntimeAbi {
            key,
            symbol: "align_rt_log_enabled",
            shape: RuntimeAbiShape::A115,
        },
        RuntimeKey::LogFlush => RuntimeAbi {
            key,
            symbol: "align_rt_log_flush",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::LogFree => RuntimeAbi {
            key,
            symbol: "align_rt_log_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::LogLine => RuntimeAbi {
            key,
            symbol: "align_rt_log_line",
            shape: RuntimeAbiShape::A116,
        },
        RuntimeKey::LogLineBuilder => RuntimeAbi {
            key,
            symbol: "align_rt_log_line_builder",
            shape: RuntimeAbiShape::A117,
        },
        RuntimeKey::LogNew => RuntimeAbi {
            key,
            symbol: "align_rt_log_new",
            shape: RuntimeAbiShape::A114,
        },
        RuntimeKey::XmlAttributeCount => RuntimeAbi {
            key,
            symbol: "align_rt_xml_attribute_count",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::XmlAttributeName => RuntimeAbi {
            key,
            symbol: "align_rt_xml_attribute_name",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::XmlAttributeValue => RuntimeAbi {
            key,
            symbol: "align_rt_xml_attribute_value",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::XmlFree => RuntimeAbi {
            key,
            symbol: "align_rt_xml_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::XmlName => RuntimeAbi {
            key,
            symbol: "align_rt_xml_name",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::XmlNext => RuntimeAbi {
            key,
            symbol: "align_rt_xml_next",
            shape: RuntimeAbiShape::A03,
        },
        RuntimeKey::XmlParse => RuntimeAbi {
            key,
            symbol: "align_rt_xml_parse",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::XmlText => RuntimeAbi {
            key,
            symbol: "align_rt_xml_text",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::JsonDecode => RuntimeAbi {
            key,
            symbol: "align_rt_json_decode",
            shape: RuntimeAbiShape::A103,
        },
        RuntimeKey::JsonDecodeArray => RuntimeAbi {
            key,
            symbol: "align_rt_json_decode_array",
            shape: RuntimeAbiShape::A05,
        },
        RuntimeKey::JsonDecodeStrArray => RuntimeAbi { key, symbol: "align_rt_json_decode_str_array", shape: RuntimeAbiShape::A17 },
        RuntimeKey::JsonDecodeScalar => RuntimeAbi {
            key,
            symbol: "align_rt_json_decode_scalar",
            shape: RuntimeAbiShape::A05,
        },
        RuntimeKey::JsonDecodeSoa => RuntimeAbi {
            key,
            symbol: "align_rt_json_decode_soa",
            shape: RuntimeAbiShape::A16,
        },
        RuntimeKey::JsonDecodeStructArray => RuntimeAbi {
            key,
            symbol: "align_rt_json_decode_struct_array",
            shape: RuntimeAbiShape::A104,
        },
        RuntimeKey::JsonDecodeUnion => RuntimeAbi {
            key,
            symbol: "align_rt_json_decode_union",
            shape: RuntimeAbiShape::A105,
        },
        RuntimeKey::JsonDocAsBool => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_as_bool",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::JsonDocAsF64 => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_as_f64",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::JsonDocAsI64 => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_as_i64",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::JsonDocAsStr => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_as_str",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::JsonDocAt => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_at",
            shape: RuntimeAbiShape::A69,
        },
        RuntimeKey::JsonDocElems => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_elems",
            shape: RuntimeAbiShape::A71,
        },
        RuntimeKey::JsonDocKeys => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_keys",
            shape: RuntimeAbiShape::A71,
        },
        RuntimeKey::JsonDocGet => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_get",
            shape: RuntimeAbiShape::A70,
        },
        RuntimeKey::JsonDocKey => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_key",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::JsonDocKind => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_kind",
            shape: RuntimeAbiShape::A04,
        },
        RuntimeKey::JsonDocLen => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_len",
            shape: RuntimeAbiShape::A30,
        },
        RuntimeKey::JsonDocParse => RuntimeAbi {
            key,
            symbol: "align_rt_json_doc_parse",
            shape: RuntimeAbiShape::A17,
        },
        RuntimeKey::JsonEncodeDoc => RuntimeAbi {
            key,
            symbol: "align_rt_json_encode_doc",
            shape: RuntimeAbiShape::A74,
        },
        RuntimeKey::JsonEncodeObject => RuntimeAbi {
            key,
            symbol: "align_rt_json_encode_object",
            shape: RuntimeAbiShape::A80,
        },
        RuntimeKey::JsonEncodeScalarArray => RuntimeAbi {
            key,
            symbol: "align_rt_json_encode_scalar_array",
            shape: RuntimeAbiShape::A74,
        },
        RuntimeKey::JsonEncodeStructArray => RuntimeAbi {
            key,
            symbol: "align_rt_json_encode_struct_array",
            shape: RuntimeAbiShape::A78,
        },
        RuntimeKey::JsonEncodeUnion => RuntimeAbi {
            key,
            symbol: "align_rt_json_encode_union",
            shape: RuntimeAbiShape::A79,
        },
        RuntimeKey::JsonScanNext => RuntimeAbi {
            key,
            symbol: "align_rt_json_scan_next",
            shape: RuntimeAbiShape::A18,
        },
        RuntimeKey::LenMismatchFail => RuntimeAbi {
            key,
            symbol: "align_rt_len_mismatch_fail",
            shape: RuntimeAbiShape::A60,
        },
        RuntimeKey::ParMap => RuntimeAbi {
            key,
            symbol: "align_rt_par_map",
            shape: RuntimeAbiShape::A46,
        },
        RuntimeKey::ParMapFilter => RuntimeAbi {
            key,
            symbol: "align_rt_par_map_filter",
            shape: RuntimeAbiShape::A89,
        },
        RuntimeKey::ParMapReduce => RuntimeAbi {
            key,
            symbol: "align_rt_par_map_reduce",
            shape: RuntimeAbiShape::A39,
        },
        RuntimeKey::PathBase => RuntimeAbi {
            key,
            symbol: "align_rt_path_base",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::PathDir => RuntimeAbi {
            key,
            symbol: "align_rt_path_dir",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::PathExt => RuntimeAbi {
            key,
            symbol: "align_rt_path_ext",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::PathJoin => RuntimeAbi {
            key,
            symbol: "align_rt_path_join",
            shape: RuntimeAbiShape::A86,
        },
        RuntimeKey::PathNormalize => RuntimeAbi {
            key,
            symbol: "align_rt_path_normalize",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::PercentDecode => RuntimeAbi {
            key,
            symbol: "align_rt_percent_decode",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::PercentEncode => RuntimeAbi {
            key,
            symbol: "align_rt_percent_encode",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::Print => RuntimeAbi {
            key,
            symbol: "align_rt_print_i64",
            shape: RuntimeAbiShape::A58,
        },
        RuntimeKey::PrintU64 => RuntimeAbi {
            key,
            symbol: "align_rt_print_u64",
            shape: RuntimeAbiShape::A58,
        },
        RuntimeKey::PrintBool => RuntimeAbi {
            key,
            symbol: "align_rt_print_bool",
            shape: RuntimeAbiShape::A57,
        },
        RuntimeKey::PrintChar => RuntimeAbi {
            key,
            symbol: "align_rt_print_char",
            shape: RuntimeAbiShape::A57,
        },
        RuntimeKey::PrintF32 => RuntimeAbi {
            key,
            symbol: "align_rt_print_f32",
            shape: RuntimeAbiShape::A56,
        },
        RuntimeKey::PrintF64 => RuntimeAbi {
            key,
            symbol: "align_rt_print_f64",
            shape: RuntimeAbiShape::A55,
        },
        RuntimeKey::PrintStr => RuntimeAbi {
            key,
            symbol: "align_rt_print_str",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::ProcessAbort => RuntimeAbi {
            key,
            symbol: "align_rt_process_abort",
            shape: RuntimeAbiShape::A54,
        },
        RuntimeKey::OsHost => RuntimeAbi { key, symbol: "align_rt_os_host", shape: RuntimeAbiShape::A03 },
        RuntimeKey::ProcessCpuCount => RuntimeAbi {
            key,
            symbol: "align_rt_process_cpu_count",
            shape: RuntimeAbiShape::A25,
        },
        RuntimeKey::ProcessExec => RuntimeAbi {
            key,
            symbol: "align_rt_process_exec",
            shape: RuntimeAbiShape::A09,
        },
        RuntimeKey::ProcessExit => RuntimeAbi {
            key,
            symbol: "align_rt_process_exit",
            shape: RuntimeAbiShape::A59,
        },
        RuntimeKey::ProcessSpawn => RuntimeAbi {
            key,
            symbol: "align_rt_process_spawn",
            shape: RuntimeAbiShape::A12,
        },
        RuntimeKey::RangeFail => RuntimeAbi {
            key,
            symbol: "align_rt_range_fail",
            shape: RuntimeAbiShape::A61,
        },
        RuntimeKey::RegexCaptures => RuntimeAbi {
            key,
            symbol: "align_rt_regex_captures",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::RegexCapturesFree => RuntimeAbi {
            key,
            symbol: "align_rt_regex_captures_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::RegexCapturesGroup => RuntimeAbi {
            key,
            symbol: "align_rt_regex_captures_group",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::RegexCompile => RuntimeAbi {
            key,
            symbol: "align_rt_regex_compile",
            shape: RuntimeAbiShape::A08,
        },
        RuntimeKey::RegexFind => RuntimeAbi {
            key,
            symbol: "align_rt_regex_find",
            shape: RuntimeAbiShape::A21,
        },
        RuntimeKey::RegexFindAll => RuntimeAbi {
            key,
            symbol: "align_rt_regex_find_all",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::RegexFindLoop => RuntimeAbi {
            key,
            symbol: "align_rt_regex_find_loop",
            shape: RuntimeAbiShape::A140,
        },
        RuntimeKey::RegexFree => RuntimeAbi {
            key,
            symbol: "align_rt_regex_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::RegexGroupCount => RuntimeAbi {
            key,
            symbol: "align_rt_regex_group_count",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::RegexGroupIndex => RuntimeAbi {
            key,
            symbol: "align_rt_regex_group_index",
            shape: RuntimeAbiShape::A37,
        },
        RuntimeKey::RegexIsMatch => RuntimeAbi {
            key,
            symbol: "align_rt_regex_is_match",
            shape: RuntimeAbiShape::A20,
        },
        RuntimeKey::RegexReplace => RuntimeAbi {
            key,
            symbol: "align_rt_regex_replace",
            shape: RuntimeAbiShape::A90,
        },
        RuntimeKey::RegexSplit => RuntimeAbi {
            key,
            symbol: "align_rt_regex_split",
            shape: RuntimeAbiShape::A22,
        },
        RuntimeKey::RngNext => RuntimeAbi {
            key,
            symbol: "align_rt_rng_next",
            shape: RuntimeAbiShape::A29,
        },
        RuntimeKey::RngRange => RuntimeAbi {
            key,
            symbol: "align_rt_rng_range",
            shape: RuntimeAbiShape::A31,
        },
        RuntimeKey::RngSample => RuntimeAbi {
            key,
            symbol: "align_rt_rng_sample",
            shape: RuntimeAbiShape::A88,
        },
        RuntimeKey::RngSeedOs => RuntimeAbi {
            key,
            symbol: "align_rt_rng_seed_os",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::RngSeedWith => RuntimeAbi {
            key,
            symbol: "align_rt_rng_seed_with",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::RngShuffle => RuntimeAbi {
            key,
            symbol: "align_rt_rng_shuffle",
            shape: RuntimeAbiShape::A75,
        },
        RuntimeKey::RunBytesFree => RuntimeAbi {
            key,
            symbol: "align_rt_run_bytes_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::RunBytesStderr => RuntimeAbi {
            key,
            symbol: "align_rt_run_bytes_stderr",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::RunBytesStdout => RuntimeAbi {
            key,
            symbol: "align_rt_run_bytes_stdout",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::RunOutputFree => RuntimeAbi {
            key,
            symbol: "align_rt_run_output_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::RunOutputStderr => RuntimeAbi {
            key,
            symbol: "align_rt_run_output_stderr",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::RunOutputStdout => RuntimeAbi {
            key,
            symbol: "align_rt_run_output_stdout",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::SortByFloat => RuntimeAbi { key, symbol: "align_rt_sort_by_float", shape: RuntimeAbiShape::A75 },
        RuntimeKey::SortByInt => RuntimeAbi { key, symbol: "align_rt_sort_by_int", shape: RuntimeAbiShape::A75 },
        RuntimeKey::SortByText => RuntimeAbi { key, symbol: "align_rt_sort_by_text", shape: RuntimeAbiShape::A75 },
        RuntimeKey::SortF32 => RuntimeAbi { key, symbol: "align_rt_sort_f32", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortF64 => RuntimeAbi { key, symbol: "align_rt_sort_f64", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortI16 => RuntimeAbi { key, symbol: "align_rt_sort_i16", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortI32 => RuntimeAbi { key, symbol: "align_rt_sort_i32", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortI64 => RuntimeAbi { key, symbol: "align_rt_sort_i64", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortI8 => RuntimeAbi { key, symbol: "align_rt_sort_i8", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortStr => RuntimeAbi { key, symbol: "align_rt_sort_str", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortU16 => RuntimeAbi { key, symbol: "align_rt_sort_u16", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortU32 => RuntimeAbi { key, symbol: "align_rt_sort_u32", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortU64 => RuntimeAbi { key, symbol: "align_rt_sort_u64", shape: RuntimeAbiShape::A66 },
        RuntimeKey::SortU8 => RuntimeAbi { key, symbol: "align_rt_sort_u8", shape: RuntimeAbiShape::A66 },
        RuntimeKey::StrClone => RuntimeAbi {
            key,
            symbol: "align_rt_str_clone",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::StrCmp => RuntimeAbi {
            key,
            symbol: "align_rt_str_cmp",
            shape: RuntimeAbiShape::A01,
        },
        RuntimeKey::StrContains => RuntimeAbi {
            key,
            symbol: "align_rt_str_contains",
            shape: RuntimeAbiShape::A02,
        },
        RuntimeKey::StrEndsWith => RuntimeAbi {
            key,
            symbol: "align_rt_str_ends_with",
            shape: RuntimeAbiShape::A01,
        },
        RuntimeKey::StrEq => RuntimeAbi {
            key,
            symbol: "align_rt_str_eq",
            shape: RuntimeAbiShape::A01,
        },
        RuntimeKey::StrEqIgnoreCase => RuntimeAbi {
            key,
            symbol: "align_rt_str_eq_ignore_case",
            shape: RuntimeAbiShape::A01,
        },
        RuntimeKey::StrFind => RuntimeAbi {
            key,
            symbol: "align_rt_str_find",
            shape: RuntimeAbiShape::A27,
        },
        RuntimeKey::StrSplit => RuntimeAbi { key, symbol: "align_rt_str_split", shape: RuntimeAbiShape::A86 },
        RuntimeKey::StrFindAny => RuntimeAbi {
            key,
            symbol: "align_rt_str_find_any",
            shape: RuntimeAbiShape::A27,
        },
        RuntimeKey::StrFinderFind => RuntimeAbi {
            key,
            symbol: "align_rt_str_finder_find",
            shape: RuntimeAbiShape::A28,
        },
        RuntimeKey::StrFinderFree => RuntimeAbi {
            key,
            symbol: "align_rt_str_finder_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::StrFinderNew => RuntimeAbi {
            key,
            symbol: "align_rt_str_finder_new",
            shape: RuntimeAbiShape::A44,
        },
        RuntimeKey::StrParseI64 => RuntimeAbi { key, symbol: "align_rt_str_parse_i64", shape: RuntimeAbiShape::A08 },
        RuntimeKey::StrRfind => RuntimeAbi {
            key,
            symbol: "align_rt_str_rfind",
            shape: RuntimeAbiShape::A27,
        },
        RuntimeKey::StrStartsWith => RuntimeAbi {
            key,
            symbol: "align_rt_str_starts_with",
            shape: RuntimeAbiShape::A01,
        },
        RuntimeKey::StrTrim => RuntimeAbi {
            key,
            symbol: "align_rt_str_trim",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::StrTrimEnd => RuntimeAbi {
            key,
            symbol: "align_rt_str_trim_end",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::StrTrimStart => RuntimeAbi {
            key,
            symbol: "align_rt_str_trim_start",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::TcpAccept => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_accept",
            shape: RuntimeAbiShape::A19,
        },
        RuntimeKey::TcpConnLocalAddr => RuntimeAbi { key, symbol: "align_rt_tcp_conn_local_addr", shape: RuntimeAbiShape::A19 },
        RuntimeKey::TcpConnFree => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_conn_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::TcpConnReader => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_conn_reader",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::TcpConnWriter => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_conn_writer",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::TcpConnect => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_connect",
            shape: RuntimeAbiShape::A06,
        },
        RuntimeKey::TcpListen => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_listen",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::TcpListenerLocalAddr => RuntimeAbi { key, symbol: "align_rt_tcp_listener_local_addr", shape: RuntimeAbiShape::A19 },
        RuntimeKey::TcpListenerFree => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_listener_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::TcpReadTimeout => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_read_timeout",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::TcpWriteTimeout => RuntimeAbi {
            key,
            symbol: "align_rt_tcp_write_timeout",
            shape: RuntimeAbiShape::A66,
        },
        RuntimeKey::TemplateHtmlFree => RuntimeAbi {
            key,
            symbol: "align_rt_template_html_free_v1",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::TemplateHtmlNew => RuntimeAbi {
            key,
            symbol: "align_rt_template_html_new_v1",
            shape: RuntimeAbiShape::A47,
        },
        RuntimeKey::TemplateHtmlRaw => RuntimeAbi {
            key,
            symbol: "align_rt_template_html_raw_v1",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::TemplateHtmlToString => RuntimeAbi {
            key,
            symbol: "align_rt_template_html_into_string_v1",
            shape: RuntimeAbiShape::A83,
        },
        RuntimeKey::TemplateHtmlWrite => RuntimeAbi {
            key,
            symbol: "align_rt_template_html_write_v1",
            shape: RuntimeAbiShape::A73,
        },
        RuntimeKey::TgAlloc => RuntimeAbi {
            key,
            symbol: "align_rt_tg_alloc",
            shape: RuntimeAbiShape::A45,
        },
        RuntimeKey::TgBegin => RuntimeAbi {
            key,
            symbol: "align_rt_tg_begin",
            shape: RuntimeAbiShape::A42,
        },
        RuntimeKey::TgEnd => RuntimeAbi {
            key,
            symbol: "align_rt_tg_end",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::TgRegister => RuntimeAbi {
            key,
            symbol: "align_rt_tg_register",
            shape: RuntimeAbiShape::A81,
        },
        RuntimeKey::TgWait => RuntimeAbi {
            key,
            symbol: "align_rt_tg_wait",
            shape: RuntimeAbiShape::A50,
        },
        RuntimeKey::TimeInstant => RuntimeAbi {
            key,
            symbol: "align_rt_time_instant",
            shape: RuntimeAbiShape::A25,
        },
        RuntimeKey::TimeFormat => RuntimeAbi {
            key,
            symbol: "align_rt_time_format",
            shape: RuntimeAbiShape::A124,
        },
        RuntimeKey::UnicodeNfc => RuntimeAbi { key, symbol: "align_rt_unicode_nfc", shape: RuntimeAbiShape::A20 },
        RuntimeKey::UnixAccept => RuntimeAbi { key, symbol: "align_rt_unix_accept", shape: RuntimeAbiShape::A19 },
        RuntimeKey::UnixConnect => RuntimeAbi { key, symbol: "align_rt_unix_connect", shape: RuntimeAbiShape::A08 },
        RuntimeKey::UnixListen => RuntimeAbi { key, symbol: "align_rt_unix_listen", shape: RuntimeAbiShape::A08 },
        RuntimeKey::TimeParse => RuntimeAbi {
            key,
            symbol: "align_rt_time_parse",
            shape: RuntimeAbiShape::A125,
        },
        RuntimeKey::PercentEncodePath => RuntimeAbi {
            key,
            symbol: "align_rt_percent_encode_path",
            shape: RuntimeAbiShape::A84,
        },
        RuntimeKey::TimeNow => RuntimeAbi {
            key,
            symbol: "align_rt_time_now",
            shape: RuntimeAbiShape::A25,
        },
        RuntimeKey::TimeSleep => RuntimeAbi {
            key,
            symbol: "align_rt_time_sleep",
            shape: RuntimeAbiShape::A58,
        },
        RuntimeKey::UdpLocalAddr => RuntimeAbi { key, symbol: "align_rt_udp_local_addr", shape: RuntimeAbiShape::A19 },
        RuntimeKey::UdpBind => RuntimeAbi {
            key,
            symbol: "align_rt_udp_bind",
            shape: RuntimeAbiShape::A07,
        },
        RuntimeKey::UdpRecvFrom => RuntimeAbi {
            key,
            symbol: "align_rt_udp_recv_datagram",
            shape: RuntimeAbiShape::A24,
        },
        RuntimeKey::UdpSendTo => RuntimeAbi {
            key,
            symbol: "align_rt_udp_send_to",
            shape: RuntimeAbiShape::A40,
        },
        RuntimeKey::UdpSocketFree => RuntimeAbi {
            key,
            symbol: "align_rt_udp_socket_free",
            shape: RuntimeAbiShape::A62,
        },
        RuntimeKey::Utf8BoundaryFail => RuntimeAbi {
            key,
            symbol: "align_rt_utf8_boundary_fail",
            shape: RuntimeAbiShape::A60,
        },
        RuntimeKey::Utf8Valid => RuntimeAbi {
            key,
            symbol: "align_rt_utf8_valid",
            shape: RuntimeAbiShape::A00,
        },
    }
}

pub(super) fn keyed_runtime_abis() -> impl ExactSizeIterator<Item = RuntimeAbi> {
    RuntimeKey::ALL.into_iter().map(runtime_abi)
}

pub(super) fn runtime_abis() -> impl Iterator<Item = RuntimeAbi> {
    keyed_runtime_abis().chain(UNKEYED_RUNTIME_KEYS.into_iter().map(unkeyed_runtime_abi))
}

fn validate_effects(abi: RuntimeAbi, effects: RuntimeEffects) -> Result<(), String> {
    let spec = shape_spec(abi.shape);
    let fail = |rule: &str| {
        Err(format!(
            "runtime ABI effects {rule}:{}",
            super::lowercase_hex(abi.symbol.as_bytes()),
        ))
    };

    let mut params = HashSet::with_capacity_and_hasher(effects.params.len(), Default::default());
    for param in effects.params {
        if !matches!(spec.params.get(param.ordinal as usize), Some(NativeType::Ptr))
            || !params.insert(param.ordinal)
        {
            return fail("V2");
        }
    }
    let mut escapes = HashSet::with_capacity_and_hasher(effects.escapes.len(), Default::default());
    for ordinal in effects.escapes {
        if !matches!(spec.params.get(*ordinal as usize), Some(NativeType::Ptr))
            || !escapes.insert(*ordinal)
        {
            return fail("V3");
        }
    }
    let params_valid = effects.params.iter().all(|param| param.mode == ParamMode::Read)
        && (effects.params.is_empty()
            || matches!(
                effects.class,
                EffectClass::PureArgRead
                    | EffectClass::ArgRead
                    | EffectClass::AllocNew
                    | EffectClass::IndirectStorage
                    | EffectClass::DispatchCache
                    | EffectClass::HostState
            ));
    if !params_valid {
        return fail("V4");
    }

    let argmem_valid = match effects.class {
        EffectClass::PureScalar
        | EffectClass::FreeLocal
        | EffectClass::FailNoReturn
        | EffectClass::ProcessExit => effects.argmem == ArgMem::None,
        EffectClass::PureArgRead => effects.argmem == ArgMem::Read,
        EffectClass::ArgRead | EffectClass::AllocNew => {
            matches!(effects.argmem, ArgMem::None | ArgMem::Read)
        }
        EffectClass::IndirectStorage
        | EffectClass::DispatchCache
        | EffectClass::HostState
        | EffectClass::Callback
        | EffectClass::Foreign => effects.argmem == ArgMem::Unstated,
    };
    if !argmem_valid {
        return fail(if matches!(
            effects.class,
            EffectClass::IndirectStorage
                | EffectClass::DispatchCache
                | EffectClass::HostState
                | EffectClass::Callback
                | EffectClass::Foreign
        ) {
            "V6"
        } else {
            "V5"
        });
    }

    if effects.returns_fresh
        && (spec.ret != NativeReturn::Ptr
            || matches!(
                effects.class,
                EffectClass::FreeLocal | EffectClass::FailNoReturn | EffectClass::ProcessExit
            ))
    {
        return fail("V7");
    }
    if effects.diverges
        != matches!(
            effects.class,
            EffectClass::FailNoReturn | EffectClass::ProcessExit
        )
    {
        return fail("V8");
    }

    let release_valid = match effects.releases {
        Release::None => !matches!(effects.class, EffectClass::FreeLocal),
        Release::HandleOnly => matches!(
            effects.class,
            EffectClass::FreeLocal | EffectClass::IndirectStorage | EffectClass::HostState
        ),
        Release::Indirect => effects.class == EffectClass::IndirectStorage,
        Release::Region => effects.class == EffectClass::HostState,
    };
    if !release_valid {
        return fail("V9");
    }

    let has_pointer = spec.params.contains(&NativeType::Ptr);
    if (!has_pointer && (!effects.params.is_empty() || !effects.escapes.is_empty()))
        || (effects.class == EffectClass::PureScalar && has_pointer)
    {
        return fail("V10");
    }
    Ok(())
}

pub(super) fn validate_registry() -> Result<(), String> {
    if RuntimeKey::ALL.len() != 543 || keyed_runtime_abis().len() != 543 {
        return Err("runtime ABI registry invariant: key-count".to_string());
    }
    if runtime_abis().count() != 563 {
        return Err("runtime ABI registry invariant: base-count".to_string());
    }

    let mut keys = HashSet::with_capacity_and_hasher(RuntimeKey::ALL.len(), Default::default());
    let mut symbols = HashSet::with_capacity_and_hasher(563, Default::default());
    for abi in keyed_runtime_abis() {
        validate_effects(abi, runtime_effects(abi.key))?;
        let key = abi
            .runtime_key()
            .expect("keyed runtime iterator yielded an unkeyed row");
        if !keys.insert(key) {
            return Err(format!(
                "runtime ABI registry invariant: duplicate-key:{}",
                super::lowercase_hex(key.logical_name().as_bytes()),
            ));
        }
        if !symbols.insert(abi.symbol) {
            return Err(format!(
                "runtime ABI registry invariant: duplicate-symbol:{}",
                super::lowercase_hex(abi.symbol.as_bytes()),
            ));
        }
    }
    for abi in UNKEYED_RUNTIME_KEYS.into_iter().map(unkeyed_runtime_abi) {
        validate_effects(abi, runtime_effects(abi.key))?;
        if !symbols.insert(abi.symbol) {
            return Err(format!(
                "runtime ABI registry invariant: duplicate-symbol:{}",
                super::lowercase_hex(abi.symbol.as_bytes()),
            ));
        }
    }
    for (key, symbol) in [
        (RuntimeKey::Print, "align_rt_print_i64"),
        (RuntimeKey::PrintU64, "align_rt_print_u64"),
        (RuntimeKey::CliCommand, "align_rt_cli_command_new"),
        (RuntimeKey::HttpRequest, "align_rt_http_request_new"),
    ] {
        if runtime_abi(key).symbol != symbol {
            return Err(format!(
                "runtime ABI registry invariant: key-symbol:{}",
                super::lowercase_hex(key.logical_name().as_bytes()),
            ));
        }
    }
    for abi in runtime_abis().filter(|abi| has_rt_lto_measurement(abi.key)) {
        let effects = runtime_effects(abi.key);
        if !effects_admit_rt_lto(effects) {
            return Err(format!(
                "runtime ABI effects V12:{}",
                super::lowercase_hex(abi.symbol.as_bytes()),
            ));
        }
    }
    Ok(())
}

pub(super) fn unkeyed_function_type<'c>(
    key: UnkeyedRuntimeKey,
    ctx: &'c Context,
) -> FunctionType<'c> {
    unkeyed_runtime_abi(key).function_type(ctx)
}

pub(super) fn unkeyed_runtime_abi(key: UnkeyedRuntimeKey) -> RuntimeAbi {
    let id = RuntimeAbiId::Unkeyed(key);
    match key {
        UnkeyedRuntimeKey::ReportError => RuntimeAbi {
            key: id,
            symbol: "align_rt_report_error",
            shape: RuntimeAbiShape::A91,
        },
        UnkeyedRuntimeKey::ArgsBuild => RuntimeAbi {
            key: id,
            symbol: "align_rt_args_build",
            shape: RuntimeAbiShape::A92,
        },
        UnkeyedRuntimeKey::ArenaReset => RuntimeAbi {
            key: id,
            symbol: "align_rt_arena_reset",
            shape: RuntimeAbiShape::A93,
        },
        UnkeyedRuntimeKey::Realloc => RuntimeAbi {
            key: id,
            symbol: "align_rt_realloc",
            shape: RuntimeAbiShape::A94,
        },
        UnkeyedRuntimeKey::HttpSerialize => RuntimeAbi {
            key: id,
            symbol: "align_rt_http_serialize",
            shape: RuntimeAbiShape::A95,
        },
        UnkeyedRuntimeKey::F32ToBits => RuntimeAbi {
            key: id,
            symbol: "align_rt_f32_to_bits",
            shape: RuntimeAbiShape::A96,
        },
        UnkeyedRuntimeKey::F32FromBits => RuntimeAbi {
            key: id,
            symbol: "align_rt_f32_from_bits",
            shape: RuntimeAbiShape::A97,
        },
        UnkeyedRuntimeKey::F64ToBits => RuntimeAbi {
            key: id,
            symbol: "align_rt_f64_to_bits",
            shape: RuntimeAbiShape::A98,
        },
        UnkeyedRuntimeKey::F64FromBits => RuntimeAbi {
            key: id,
            symbol: "align_rt_f64_from_bits",
            shape: RuntimeAbiShape::A99,
        },
        UnkeyedRuntimeKey::F32TextLen => RuntimeAbi {
            key: id,
            symbol: "align_rt_f32_text_len",
            shape: RuntimeAbiShape::A100,
        },
        UnkeyedRuntimeKey::F64TextLen => RuntimeAbi {
            key: id,
            symbol: "align_rt_f64_text_len",
            shape: RuntimeAbiShape::A98,
        },
        UnkeyedRuntimeKey::F32TextWrite => RuntimeAbi {
            key: id,
            symbol: "align_rt_f32_text_write",
            shape: RuntimeAbiShape::A101,
        },
        UnkeyedRuntimeKey::F64TextWrite => RuntimeAbi {
            key: id,
            symbol: "align_rt_f64_text_write",
            shape: RuntimeAbiShape::A102,
        },
        UnkeyedRuntimeKey::TestLaunchRecvV1 => RuntimeAbi {
            key: id,
            symbol: "align_rt_test_launch_recv_v1",
            shape: RuntimeAbiShape::A110,
        },
        UnkeyedRuntimeKey::TestFdCloexecV1 => RuntimeAbi {
            key: id,
            symbol: "align_rt_test_fd_cloexec_v1",
            shape: RuntimeAbiShape::A111,
        },
        UnkeyedRuntimeKey::TestAckV1 => RuntimeAbi {
            key: id,
            symbol: "align_rt_test_ack_v1",
            shape: RuntimeAbiShape::A112,
        },
        UnkeyedRuntimeKey::TestReportV1 => RuntimeAbi {
            key: id,
            symbol: "align_rt_test_report_v1",
            shape: RuntimeAbiShape::A113,
        },
        UnkeyedRuntimeKey::TcpConnSetIoTimeout => RuntimeAbi {
            key: id,
            symbol: "align_rt_tcp_conn_set_io_timeout",
            shape: RuntimeAbiShape::A04,
        },
        UnkeyedRuntimeKey::F32TextRead => RuntimeAbi {
            key: id,
            symbol: "align_rt_f32_text_read",
            shape: RuntimeAbiShape::A08,
        },
        UnkeyedRuntimeKey::F64TextRead => RuntimeAbi {
            key: id,
            symbol: "align_rt_f64_text_read",
            shape: RuntimeAbiShape::A08,
        },
    }
}

/// Canonical cache identity for the complete compiler-private child-control ABI. Keep this beside
/// the typed rows so a signature, attribute, symbol, or ordinal change cannot leave a hand-written
/// test cache marker stale.
pub(super) fn test_control_fingerprint() -> Vec<u8> {
    fn native_type_tag(value: NativeType) -> u8 {
        match value {
            NativeType::U8 => 6,
            NativeType::I32 => 1,
            NativeType::I64 => 2,
            NativeType::F32 => 3,
            NativeType::F64 => 4,
            NativeType::Ptr => 5,
        }
    }

    fn native_return_tag(value: NativeReturn) -> u8 {
        match value {
            NativeReturn::Void => 0,
            NativeReturn::I32 => 1,
            NativeReturn::I64 => 2,
            NativeReturn::F32 => 3,
            NativeReturn::F64 => 4,
            NativeReturn::Ptr => 5,
            NativeReturn::I64Pair => 6,
            NativeReturn::PtrLen => 7,
        }
    }

    fn effect_class_tag(value: EffectClass) -> u8 {
        match value {
            EffectClass::PureScalar => 0,
            EffectClass::PureArgRead => 1,
            EffectClass::ArgRead => 2,
            EffectClass::AllocNew => 3,
            EffectClass::FreeLocal => 4,
            EffectClass::IndirectStorage => 5,
            EffectClass::DispatchCache => 6,
            EffectClass::HostState => 7,
            EffectClass::Callback => 8,
            EffectClass::Foreign => 9,
            EffectClass::FailNoReturn => 10,
            EffectClass::ProcessExit => 11,
        }
    }

    fn argmem_tag(value: ArgMem) -> u8 {
        match value {
            ArgMem::Unstated => 0,
            ArgMem::None => 1,
            ArgMem::Read => 2,
        }
    }

    fn param_mode_tag(value: ParamMode) -> u8 {
        match value {
            ParamMode::Read => 0,
            ParamMode::Write => 1,
            ParamMode::ReadWrite => 2,
            ParamMode::Opaque => 3,
        }
    }

    fn release_tag(value: Release) -> u8 {
        match value {
            Release::None => 0,
            Release::HandleOnly => 1,
            Release::Indirect => 2,
            Release::Region => 3,
        }
    }

    let mut bytes = b"align-test-control-runtime-abi-v3\0".to_vec();
    bytes.extend_from_slice(b"declaration-and-call-u8-extension\0");
    for triple in NATIVE_U8_ABI_TARGETS {
        bytes.extend_from_slice(&(triple.len() as u32).to_le_bytes());
        bytes.extend_from_slice(triple.as_bytes());
        bytes.push(u8::from(native_u8_zeroext(triple)));
    }
    for key in [
        UnkeyedRuntimeKey::TestLaunchRecvV1,
        UnkeyedRuntimeKey::TestFdCloexecV1,
        UnkeyedRuntimeKey::TestAckV1,
        UnkeyedRuntimeKey::TestReportV1,
    ] {
        let abi = unkeyed_runtime_abi(key);
        let spec = shape_spec(abi.shape);
        let effects = runtime_effects(abi.key);
        bytes.push(key as u8);
        bytes.extend_from_slice(&(abi.symbol.len() as u32).to_le_bytes());
        bytes.extend_from_slice(abi.symbol.as_bytes());
        bytes.push(native_return_tag(spec.ret));
        bytes.extend_from_slice(&(spec.params.len() as u32).to_le_bytes());
        bytes.extend(spec.params.iter().copied().map(native_type_tag));
        bytes.push(effect_class_tag(effects.class));
        bytes.push(argmem_tag(effects.argmem));
        bytes.extend_from_slice(&(effects.params.len() as u32).to_le_bytes());
        for param in effects.params {
            bytes.extend_from_slice(&param.ordinal.to_le_bytes());
            bytes.push(param_mode_tag(param.mode));
        }
        bytes.extend_from_slice(&(effects.escapes.len() as u32).to_le_bytes());
        for ordinal in effects.escapes {
            bytes.extend_from_slice(&ordinal.to_le_bytes());
        }
        bytes.push(release_tag(effects.releases));
        bytes.push(u8::from(effects.returns_fresh));
        bytes.push(u8::from(effects.diverges));
    }
    bytes
}

pub(super) fn unkeyed_symbol(key: UnkeyedRuntimeKey) -> &'static str {
    unkeyed_runtime_abi(key).symbol
}

pub(super) fn runtime_abi_for_symbol(symbol: &str) -> Option<RuntimeAbiId> {
    runtime_abis()
        .find(|abi| abi.symbol == symbol)
        .map(|abi| abi.key)
}

pub(super) fn function_type<'c>(id: RuntimeAbiId, ctx: &'c Context) -> FunctionType<'c> {
    runtime_abi_by_id(id).function_type(ctx)
}

pub(super) fn runtime_abi_by_id(id: RuntimeAbiId) -> RuntimeAbi {
    match id {
        RuntimeAbiId::Keyed(key) => runtime_abi(key),
        RuntimeAbiId::Unkeyed(key) => unkeyed_runtime_abi(key),
    }
}

fn is_test_control_key(key: UnkeyedRuntimeKey) -> bool {
    matches!(
        key,
        UnkeyedRuntimeKey::TestLaunchRecvV1
            | UnkeyedRuntimeKey::TestFdCloexecV1
            | UnkeyedRuntimeKey::TestAckV1
            | UnkeyedRuntimeKey::TestReportV1
    )
}

/// Whether a source-derived extern type is compatible with the fixed native row of the same
/// physical name. Unknown names are ordinary user externs and therefore have no fixed row to
/// compare. Fixed names compare the complete LLVM function type, including the return and every
/// parameter ordinal.
pub(super) fn native_extern_abi_matches<'c>(
    symbol: &str,
    actual: FunctionType<'c>,
    ctx: &'c Context,
) -> bool {
    match runtime_abi_for_symbol(symbol) {
        Some(RuntimeAbiId::Keyed(RuntimeKey::UnicodeNfc)) => false,
        Some(RuntimeAbiId::Unkeyed(key))
            if is_test_control_key(key) || key == UnkeyedRuntimeKey::ArgsBuild => false,
        Some(id) => actual == function_type(id, ctx),
        None => true,
    }
}

fn native_type<'c>(ctx: &'c Context, ty: NativeType) -> BasicTypeEnum<'c> {
    match ty {
        NativeType::U8 => ctx.i8_type().into(),
        NativeType::I32 => ctx.i32_type().into(),
        NativeType::I64 => ctx.i64_type().into(),
        NativeType::F32 => ctx.f32_type().into(),
        NativeType::F64 => ctx.f64_type().into(),
        NativeType::Ptr => ctx.ptr_type(inkwell::AddressSpace::default()).into(),
    }
}

fn native_return_type<'c>(ctx: &'c Context, ret: NativeReturn) -> BasicTypeEnum<'c> {
    match ret {
        NativeReturn::Void => unreachable!("void has no BasicTypeEnum"),
        NativeReturn::I32 => ctx.i32_type().into(),
        NativeReturn::I64 => ctx.i64_type().into(),
        NativeReturn::F32 => ctx.f32_type().into(),
        NativeReturn::F64 => ctx.f64_type().into(),
        NativeReturn::Ptr => ctx.ptr_type(inkwell::AddressSpace::default()).into(),
        NativeReturn::I64Pair => ctx
            .struct_type(&[ctx.i64_type().into(), ctx.i64_type().into()], false)
            .into(),
        NativeReturn::PtrLen => ctx
            .struct_type(
                &[
                    ctx.ptr_type(inkwell::AddressSpace::default()).into(),
                    ctx.i64_type().into(),
                ],
                false,
            )
            .into(),
    }
}

fn shape_spec(shape: RuntimeAbiShape) -> RuntimeAbiShapeSpec {
    match shape {
        RuntimeAbiShape::CliFlagF64 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::F64],
        },
        RuntimeAbiShape::CliGetF64 => RuntimeAbiShapeSpec {
            ret: NativeReturn::F64,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A00 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A01 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A02 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A03 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr],
        },
        RuntimeAbiShape::A04 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A05 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I32,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A06 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A07 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A08 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::Ptr],
        },
        RuntimeAbiShape::A09 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A10 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A12 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A13 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A15 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A16 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A17 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A18 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A19 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A20 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A21 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A22 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A23 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A24 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A25 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[],
        },
        RuntimeAbiShape::A26 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A27 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A28 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A29 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr],
        },
        RuntimeAbiShape::A30 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A31 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::A32 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A33 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A34 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A35 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A36 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A37 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A38 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A39 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A40 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A41 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A42 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[],
        },
        RuntimeAbiShape::A43 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::I64],
        },
        RuntimeAbiShape::A44 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A45 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::A46 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A47 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[],
        },
        RuntimeAbiShape::A48 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::I32, NativeType::I32],
        },
        RuntimeAbiShape::ArrayBuilderCapacity => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::ArrayBuilderRegionCapacity => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::ArrayBuilderStackCapacity => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::HttpTlsClient => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::Ptr, NativeType::I64, NativeType::Ptr,
                NativeType::I64, NativeType::Ptr, NativeType::I64, NativeType::Ptr, NativeType::I64, NativeType::I32, NativeType::Ptr],
        },
        RuntimeAbiShape::CompressStream => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::CompressDictionary => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::I64, NativeType::Ptr, NativeType::I64, NativeType::Ptr],
        },
        RuntimeAbiShape::BufferAppendFilled => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::U8],
        },
        RuntimeAbiShape::BufferNew => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr, params: &[NativeType::I64, NativeType::I64, NativeType::I32],
        },
        RuntimeAbiShape::BufferTryFilled => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::I64, NativeType::U8, NativeType::I64, NativeType::I32, NativeType::Ptr],
        },
        RuntimeAbiShape::RawTryAlloc => RuntimeAbiShapeSpec { ret: NativeReturn::I32, params: &[NativeType::I64, NativeType::Ptr] },
        RuntimeAbiShape::BufferTryNew => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::I64, NativeType::I64, NativeType::I32, NativeType::Ptr],
        },
        RuntimeAbiShape::BufferFilled => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::I64, NativeType::U8, NativeType::I64, NativeType::I32],
        },
        RuntimeAbiShape::A49 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::I64],
        },
        RuntimeAbiShape::A50 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr],
        },
        RuntimeAbiShape::A51 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A52 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A53 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::A54 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[],
        },
        RuntimeAbiShape::A55 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::F64],
        },
        RuntimeAbiShape::A56 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::F32],
        },
        RuntimeAbiShape::A57 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::I32],
        },
        RuntimeAbiShape::A58 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::I64],
        },
        RuntimeAbiShape::A59 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::I64],
        },
        RuntimeAbiShape::A60 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::A61 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::I64, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::A62 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr],
        },
        RuntimeAbiShape::A63 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::F64],
        },
        RuntimeAbiShape::A64 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::F32],
        },
        RuntimeAbiShape::A65 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::I32],
        },
        RuntimeAbiShape::A66 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A68 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A69 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A70 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A71 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A72 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A73 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A74 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I32,
            ],
        },
        RuntimeAbiShape::A75 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A76 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A77 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A78 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A79 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A80 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A81 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A82 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64Pair,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A83 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[NativeType::Ptr],
        },
        RuntimeAbiShape::A84 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A85 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A86 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A87 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A88 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A89 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A90 => RuntimeAbiShapeSpec {
            ret: NativeReturn::PtrLen,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I32,
            ],
        },
        RuntimeAbiShape::A91 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I32],
        },
        RuntimeAbiShape::A92 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I32, NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A93 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void,
            params: &[NativeType::Ptr],
        },
        RuntimeAbiShape::A94 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A95 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A96 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::F32],
        },
        RuntimeAbiShape::A97 => RuntimeAbiShapeSpec {
            ret: NativeReturn::F32,
            params: &[NativeType::I32],
        },
        RuntimeAbiShape::A98 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::F64],
        },
        RuntimeAbiShape::A99 => RuntimeAbiShapeSpec {
            ret: NativeReturn::F64,
            params: &[NativeType::I64],
        },
        RuntimeAbiShape::A100 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::F32],
        },
        RuntimeAbiShape::A101 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::F32, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A102 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64,
            params: &[NativeType::F64, NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A103 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A104 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A105 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::Ptr, NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A106 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I32, NativeType::Ptr, NativeType::I64, NativeType::Ptr],
        },
        RuntimeAbiShape::A107 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::I32,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A108 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::I32,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A109 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::I32,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A110 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I32, NativeType::Ptr],
        },
        RuntimeAbiShape::A111 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I32],
        },
        RuntimeAbiShape::A112 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I32, NativeType::I32],
        },
        RuntimeAbiShape::A113 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::I32,
                NativeType::U8,
                NativeType::U8,
                NativeType::I32,
                NativeType::I32,
            ],
        },
        RuntimeAbiShape::A114 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr,
            params: &[NativeType::Ptr, NativeType::I32],
        },
        RuntimeAbiShape::A115 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I32],
        },
        RuntimeAbiShape::A116 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I32,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A117 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I32, NativeType::Ptr],
        },
        RuntimeAbiShape::A118 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64],
        },
        RuntimeAbiShape::A119 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::I64, NativeType::Ptr],
        },
        RuntimeAbiShape::A120 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
            ],
        },
        RuntimeAbiShape::A121 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A122 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
        RuntimeAbiShape::A124 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::I64, NativeType::I32],
        },
        RuntimeAbiShape::A127 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Ptr, params: &[NativeType::Ptr, NativeType::I32, NativeType::I64, NativeType::I64],
        },
        RuntimeAbiShape::A131 => RuntimeAbiShapeSpec {
            ret: NativeReturn::Void, params: &[NativeType::Ptr, NativeType::U8],
        },
        RuntimeAbiShape::A132 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::Ptr, NativeType::I32, NativeType::I64, NativeType::Ptr],
        },
        RuntimeAbiShape::A136 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::Ptr, NativeType::U8, NativeType::U8, NativeType::U8, NativeType::Ptr],
        },
        RuntimeAbiShape::A140 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::I64, NativeType::Ptr, NativeType::Ptr],
        },
        RuntimeAbiShape::A139 => RuntimeAbiShapeSpec { ret: NativeReturn::I64, params: &[NativeType::Ptr, NativeType::I64, NativeType::Ptr, NativeType::I64] },
        RuntimeAbiShape::A138 => RuntimeAbiShapeSpec { ret: NativeReturn::I64, params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::I64, NativeType::I64] },
        RuntimeAbiShape::A137 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::U8, NativeType::U8, NativeType::U8, NativeType::Ptr],
        },
        RuntimeAbiShape::A135 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::I32,NativeType::I64,NativeType::Ptr],
        },
        RuntimeAbiShape::A134 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32, params: &[NativeType::I32, NativeType::Ptr],
        },
        RuntimeAbiShape::A133 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I64, params: &[NativeType::I32],
        },
        RuntimeAbiShape::A128 | RuntimeAbiShape::A129 | RuntimeAbiShape::A130 => {
            let base = match shape {
                RuntimeAbiShape::A128 => RuntimeAbiShape::A19,
                RuntimeAbiShape::A129 => RuntimeAbiShape::A64,
                _ => RuntimeAbiShape::A63,
            };
            RuntimeAbiShapeSpec { ..shape_spec(base) }
        },
        RuntimeAbiShape::A126 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::I32],
        },
        RuntimeAbiShape::A125 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[NativeType::Ptr, NativeType::Ptr, NativeType::I64, NativeType::I32],
        },
        RuntimeAbiShape::A123 => RuntimeAbiShapeSpec {
            ret: NativeReturn::I32,
            params: &[
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I64,
                NativeType::Ptr,
                NativeType::I32,
                NativeType::I32,
                NativeType::I64,
                NativeType::Ptr,
            ],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ArgMem, EffectClass, ParamEffect, ParamMode, Release, RuntimeAbiId, UNKEYED_RUNTIME_KEYS,
        effects_admit_rt_lto, has_rt_lto_measurement, is_test_control_key, keyed_runtime_abis,
        native_extern_abi_matches, runtime_abi,
        runtime_abi_by_id, runtime_abi_for_symbol, runtime_abis, runtime_effects, unkeyed_symbol,
        validate_effects, validate_registry,
    };
    use align_mir::RuntimeKey;
    use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, FunctionType};
    use align_hash::HashSet;
    use std::fmt::Write;

    fn golden_prefix(kind: &str, id: &str, logical: Option<&str>, class: EffectClass) -> String {
        match logical {
            Some(logical) => format!("{kind}|{id}|{logical}|{class:?}"),
            None => format!("{kind}|{id}|{class:?}"),
        }
    }

    fn rebuilt_function_type<'c>(
        ctx: &'c inkwell::context::Context,
        ret: Option<BasicTypeEnum<'c>>,
        params: &[BasicMetadataTypeEnum<'c>],
    ) -> FunctionType<'c> {
        match ret {
            Some(ret) => ret.fn_type(params, false),
            None => ctx.void_type().fn_type(params, false),
        }
    }

    #[test]
    fn runtime_abi_registry_is_complete_and_unique() -> Result<(), Box<dyn std::error::Error>> {
        fn assert_ord<T: Ord>() {}

        assert_ord::<RuntimeAbiId>();
        assert_eq!(
            UNKEYED_RUNTIME_KEYS.map(|key| key as u8),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]
        );
        validate_registry().unwrap_or_else(|error| panic!("valid runtime registry: {error}"));
        let rows: Vec<_> = runtime_abis().collect();
        assert_eq!(rows.len(), 563);
        assert_eq!(
            rows.iter().map(|row| row.key).collect::<HashSet<_>>().len(),
            563
        );
        assert_eq!(
            rows.iter()
                .map(|row| row.symbol)
                .collect::<HashSet<_>>()
                .len(),
            563
        );
        for (key, row) in RuntimeKey::ALL.into_iter().zip(keyed_runtime_abis()) {
            assert_eq!(row.key, RuntimeAbiId::Keyed(key));
            assert_eq!(runtime_abi(key).symbol, row.symbol);
        }
        assert_eq!(runtime_abi(RuntimeKey::Print).symbol, "align_rt_print_i64");
        assert_eq!(
            runtime_abi(RuntimeKey::CliCommand).symbol,
            "align_rt_cli_command_new"
        );
        assert_eq!(
            runtime_abi(RuntimeKey::HttpRequest).symbol,
            "align_rt_http_request_new"
        );

        for key in UNKEYED_RUNTIME_KEYS {
            let symbol = unkeyed_symbol(key);
            let id = RuntimeAbiId::Unkeyed(key);
            assert_eq!(runtime_abi_by_id(id).key, id);
            assert_eq!(runtime_abi_by_id(id).symbol, symbol);
            assert_eq!(runtime_abi_for_symbol(symbol), Some(id));
        }
        assert!(runtime_abi_for_symbol("align_rt_not_a_fixed_row").is_none());

        // Identity rows name one symbol each; shared ABI shapes do not share identities.
        let ledger = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"), "/../../docs/impl/20-runtime-abi-ledger.md"
        ))?;
        let table = ledger.split_once("| Registry row | Physical symbol | `EffectClass` |\n")
            .ok_or("missing runtime identity ledger header")?.1;
        let documented: Vec<_> = table.lines().skip(1)
            .take_while(|line| line.starts_with('|')).collect();
        let expected: HashSet<_> = rows.iter().map(|row| {
            let id = match row.key {
                RuntimeAbiId::Keyed(key) => format!("{key:?}"),
                RuntimeAbiId::Unkeyed(key) => format!("Unkeyed::{key:?}"),
            };
            format!("| `{id}` | `{}` | `{:?}` |", row.symbol, runtime_effects(row.key).class)
        }).collect();
        assert_eq!(documented.len(), expected.len(), "runtime identity ledger cardinality");
        assert_eq!(documented.into_iter().collect::<HashSet<_>>(),
            expected.iter().map(String::as_str).collect::<HashSet<_>>(),
            "runtime identity ledger must match every key, symbol and effect class");
        Ok(())
    }

    #[test]
    fn runtime_effects_registry_is_total_and_structurally_valid() {
        validate_registry().unwrap();
        assert_eq!(runtime_abis().map(|abi| runtime_effects(abi.key)).count(), 563);

        let expect_rule = |abi, effects, rule: &str| {
            let error = validate_effects(abi, effects).unwrap_err();
            assert!(error.contains(rule), "expected {rule}, got {error}");
        };
        let hash = runtime_abi(RuntimeKey::Hash64);
        let base = runtime_effects(hash.key);

        expect_rule(
            hash,
            super::RuntimeEffects {
                params: &[ParamEffect { ordinal: 1, mode: ParamMode::Read }],
                ..base
            },
            "V2",
        );
        expect_rule(hash, super::RuntimeEffects { escapes: &[1], ..base }, "V3");
        expect_rule(
            hash,
            super::RuntimeEffects {
                params: &[ParamEffect { ordinal: 0, mode: ParamMode::Write }],
                ..base
            },
            "V4",
        );
        expect_rule(
            hash,
            super::RuntimeEffects {
                params: &[ParamEffect { ordinal: 0, mode: ParamMode::Opaque }],
                ..base
            },
            "V4",
        );
        expect_rule(
            hash,
            super::RuntimeEffects {
                class: EffectClass::Callback,
                argmem: ArgMem::Unstated,
                ..base
            },
            "V4",
        );
        expect_rule(hash, super::RuntimeEffects { argmem: ArgMem::None, ..base }, "V5");

        let dispatch = runtime_abi(RuntimeKey::Utf8Valid);
        expect_rule(
            dispatch,
            super::RuntimeEffects {
                argmem: ArgMem::Read,
                ..runtime_effects(dispatch.key)
            },
            "V6",
        );
        expect_rule(hash, super::RuntimeEffects { returns_fresh: true, ..base }, "V7");
        expect_rule(hash, super::RuntimeEffects { diverges: true, ..base }, "V8");
        expect_rule(
            hash,
            super::RuntimeEffects {
                releases: Release::HandleOnly,
                ..base
            },
            "V9",
        );
        expect_rule(
            hash,
            super::RuntimeEffects {
                class: EffectClass::PureScalar,
                argmem: ArgMem::None,
                params: &[],
                ..base
            },
            "V10",
        );
    }

    #[test]
    fn runtime_effects_class_mutation_changes_the_golden() {
        let effects = runtime_effects(RuntimeAbiId::Keyed(RuntimeKey::Hash64));
        let actual = golden_prefix("key", "Hash64", Some("hash64"), effects.class);
        let mutated = golden_prefix("key", "Hash64", Some("hash64"), EffectClass::HostState);
        assert_ne!(actual, mutated);
        assert_eq!(actual, "key|Hash64|hash64|PureArgRead");
    }

    #[test]
    fn rt_lto_admission_predicate_matches_the_guarded_set() {
        let measured: Vec<_> = runtime_abis()
            .filter(|abi| has_rt_lto_measurement(abi.key))
            .map(|abi| abi.symbol)
            .collect();
        assert_eq!(
            measured,
            [
                "align_rt_str_ends_with",
                "align_rt_str_eq",
                "align_rt_str_eq_ignore_case",
                "align_rt_str_starts_with",
            ],
        );
        for abi in runtime_abis() {
            assert_eq!(
                abi.is_rt_lto_guarded(),
                has_rt_lto_measurement(abi.key) && effects_admit_rt_lto(runtime_effects(abi.key)),
            );
        }

        let base = runtime_effects(RuntimeAbiId::Keyed(RuntimeKey::StrEq));
        assert!(!effects_admit_rt_lto(super::RuntimeEffects {
            class: EffectClass::HostState,
            argmem: ArgMem::Unstated,
            ..base
        }));
        assert!(!effects_admit_rt_lto(super::RuntimeEffects {
            escapes: &[0],
            ..base
        }));
        assert!(!effects_admit_rt_lto(super::RuntimeEffects {
            releases: Release::HandleOnly,
            ..base
        }));
    }

    #[test]
    fn runtime_abi_extern_type_matrix_is_exact_for_every_row_and_ordinal() {
        let ctx = inkwell::context::Context::create();
        let rows: Vec<_> = runtime_abis().collect();
        assert_eq!(rows.len(), 563);

        for row in rows {
            let symbol = row.symbol;
            let expected = row.function_type(&ctx);
            let compiler_private = matches!(row.key, RuntimeAbiId::Unkeyed(key)
                if is_test_control_key(key) || key == super::UnkeyedRuntimeKey::ArgsBuild)
                || row.key == RuntimeAbiId::Keyed(RuntimeKey::UnicodeNfc);
            assert_eq!(
                native_extern_abi_matches(symbol, expected, &ctx),
                !compiler_private,
                "source-extern admission drifted for {symbol}",
            );

            let params = expected.get_param_types();
            let wrong_return = match expected.get_return_type() {
                Some(_) => rebuilt_function_type(&ctx, None, &params),
                None => rebuilt_function_type(&ctx, Some(ctx.i32_type().into()), &params),
            };
            assert!(
                !native_extern_abi_matches(symbol, wrong_return, &ctx),
                "accepted mutated native extern return for {symbol}",
            );

            for ordinal in 0..params.len() {
                let mut wrong_params = params.clone();
                wrong_params[ordinal] = if wrong_params[ordinal] == ctx.i32_type().into() {
                    ctx.i64_type().into()
                } else {
                    ctx.i32_type().into()
                };
                let wrong_param =
                    rebuilt_function_type(&ctx, expected.get_return_type(), &wrong_params);
                assert!(
                    !native_extern_abi_matches(symbol, wrong_param, &ctx),
                    "accepted mutated native extern parameter {ordinal} for {symbol}",
                );
            }
        }

        let ordinary = ctx.void_type().fn_type(&[], false);
        assert!(native_extern_abi_matches(
            "align_rt_not_a_fixed_row",
            ordinary,
            &ctx,
        ));
    }

    #[test]
    fn native_unsigned_byte_abi_matches_declarations_calls_and_cache_policy()
    -> Result<(), Box<dyn std::error::Error>> {
        use inkwell::attributes::AttributeLoc;
        use inkwell::values::BasicMetadataValueEnum;
        let rows = [
            ("align_rt_buffer_append_filled", vec![2]),
            ("align_rt_buffer_filled", vec![1]),
            ("align_rt_buffer_try_filled", vec![1]),
            ("align_rt_command_new_session", vec![1]),
            ("align_rt_fs_directory_access", vec![1, 2, 3]),
            ("align_rt_fs_directory_access_at", vec![3, 4, 5]),
            ("align_rt_test_report_v1", vec![1, 2]),
        ];
        let actual: Vec<_> = runtime_abis()
            .filter_map(|abi| {
                let ordinals: Vec<_> = super::shape_spec(abi.shape)
                    .params
                    .iter()
                    .enumerate()
                    .filter_map(|(i, ty)| (*ty == super::NativeType::U8).then_some(i))
                    .collect();
                (!ordinals.is_empty()).then_some((abi.symbol, ordinals))
            })
            .collect();
        assert_eq!(actual, rows);
        for (triple, extends) in [
            ("x86_64-unknown-linux-gnu", true),
            ("aarch64-unknown-linux-gnu", false),
            ("x86_64-apple-macosx11.0", true),
            ("aarch64-apple-macosx11.0", true),
            ("arm64-apple-macosx26.0", true),
        ] {
            let ctx = inkwell::context::Context::create();
            let module = ctx.create_module("native_unsigned_bytes");
            module.set_triple(&inkwell::targets::TargetTriple::create(triple));
            let caller = module.add_function("caller", ctx.void_type().fn_type(&[], false), None);
            let builder = ctx.create_builder();
            builder.position_at_end(ctx.append_basic_block(caller, "entry"));
            for abi in runtime_abis() {
                let function = abi.declare(&ctx, &module);
                abi.apply_attributes(&ctx, function, triple);
                let args: Vec<BasicMetadataValueEnum<'_>> = function
                    .get_type()
                    .get_param_types()
                    .iter()
                    .map(|ty| match ty {
                        BasicMetadataTypeEnum::IntType(ty) => ty.const_all_ones().into(),
                        BasicMetadataTypeEnum::FloatType(ty) => ty.const_zero().into(),
                        BasicMetadataTypeEnum::PointerType(ty) => ty.const_null().into(),
                        _ => panic!("unexpected native parameter type: {ty:?}"),
                    })
                    .collect();
                let call = builder.build_call(function, &args, "")?;
                abi.apply_call_attributes(&ctx, call, triple);
                let expected = rows
                    .iter()
                    .find(|(symbol, _)| *symbol == abi.symbol)
                    .map(|(_, ordinals)| ordinals.as_slice())
                    .unwrap_or(&[]);
                for ordinal in 0..function.count_params() {
                    let location = AttributeLoc::Param(ordinal);
                    let want = extends && expected.contains(&(ordinal as usize));
                    for name in ["zeroext", "signext"] {
                        let kind = crate::enum_kind_id(name);
                        let want = want && name == "zeroext";
                        assert_eq!(
                            function.get_enum_attribute(location, kind).is_some(),
                            want,
                            "declaration {triple} {} parameter {ordinal} {name}",
                            abi.symbol
                        );
                        assert_eq!(
                            call.get_enum_attribute(location, kind).is_some(),
                            want,
                            "call {triple} {} parameter {ordinal} {name}",
                            abi.symbol
                        );
                    }
                    assert_eq!(
                        call.count_attributes(location),
                        u32::from(want),
                        "native call acquired optimization facts: {}",
                        abi.symbol
                    );
                }
                assert_eq!(call.count_attributes(AttributeLoc::Return), 0);
                assert_eq!(call.count_attributes(AttributeLoc::Function), 0);
                if !expected.is_empty() {
                    assert!(!abi.is_rt_lto_guarded());
                }
            }
            builder.build_return(None)?;
            module.verify().map_err(|error| error.to_string())?;
        }
        let bytes = super::test_control_fingerprint();
        let mut prefix =
            b"align-test-control-runtime-abi-v3\0declaration-and-call-u8-extension\0".to_vec();
        for (triple, extends) in [
            ("x86_64-unknown-linux-gnu", 1),
            ("aarch64-unknown-linux-gnu", 0),
            ("x86_64-apple-macosx11.0", 1),
            ("aarch64-apple-macosx11.0", 1),
        ] {
            prefix.extend_from_slice(&(triple.len() as u32).to_le_bytes());
            prefix.extend_from_slice(triple.as_bytes());
            prefix.push(extends);
        }
        assert!(
            bytes.starts_with(&prefix),
            "private cache ABI policy drifted"
        );
        let symbol = b"align_rt_test_report_v1";
        let row = bytes
            .windows(symbol.len())
            .position(|candidate| candidate == symbol)
            .ok_or("report ABI symbol missing from fingerprint")?
            + symbol.len();
        assert_eq!(
            &bytes[row..row + 10],
            &[1, 5, 0, 0, 0, 1, 6, 6, 1, 1],
            "report fingerprint must retain both unsigned-byte parameters"
        );
        Ok(())
    }

    #[test]
    fn runtime_abi_registry_matches_checked_in_declaration_golden() {
        let ctx = inkwell::context::Context::create();
        let module = ctx.create_module("runtime_abi_golden");
        let triple = "x86_64-unknown-linux-gnu";
        module.set_triple(&inkwell::targets::TargetTriple::create(triple));
        for abi in runtime_abis() {
            let function = abi.declare(&ctx, &module);
            abi.apply_attributes(&ctx, function, triple);
        }

        let ir = module.print_to_string().to_string();
        let declaration = |symbol: &str| {
            let needle = format!("@{symbol}(");
            ir.lines()
                .find(|line| line.starts_with("declare ") && line.contains(&needle))
                .unwrap_or_else(|| panic!("missing golden declaration for {symbol}"))
        };
        let mut actual = String::new();
        for key in RuntimeKey::ALL {
            let abi = runtime_abi(key);
            writeln!(
                actual,
                "{}|{}",
                golden_prefix(
                    "key",
                    &format!("{key:?}"),
                    Some(key.logical_name()),
                    runtime_effects(abi.key).class,
                ),
                declaration(abi.symbol),
            )
            .unwrap();
        }
        for key in UNKEYED_RUNTIME_KEYS {
            writeln!(
                actual,
                "{}|{}",
                golden_prefix(
                    "unkeyed",
                    &format!("{key:?}"),
                    None,
                    runtime_effects(RuntimeAbiId::Unkeyed(key)).class,
                ),
                declaration(unkeyed_symbol(key)),
            )
            .unwrap();
        }
        let guarded: Vec<_> = runtime_abis()
            .filter(|abi| abi.is_rt_lto_guarded())
            .map(|abi| abi.symbol)
            .collect();
        writeln!(actual, "rt-lto-guarded|{}", guarded.join(",")).unwrap();
        for line in ir.lines().filter(|line| line.starts_with("attributes #")) {
            writeln!(actual, "{line}").unwrap();
        }

        let golden_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/runtime_abi_declarations.txt"
        );
        if std::env::var_os("ALIGN_UPDATE_RUNTIME_ABI_GOLDEN").is_some() {
            std::fs::write(golden_path, &actual).unwrap();
            return;
        }
        assert_eq!(
            actual,
            include_str!("../tests/golden/runtime_abi_declarations.txt"),
            "runtime ABI declarations changed; compare the ledger before updating the golden",
        );
    }
}
