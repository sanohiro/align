// Mechanical exposure of LLVM's target-selected aggregate transport. The
// module is fully built and verified before entry, and no Rust FunctionValue
// is used afterward.
#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineModuleInfo.h"
#include "llvm/CodeGen/Analysis.h"
#include "llvm/CodeGen/FunctionLoweringInfo.h"
#include "llvm/CodeGen/SelectionDAG.h"
#include "llvm/CodeGen/TargetLowering.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/Analysis/OptimizationRemarkEmitter.h"
#include "llvm/Analysis/AliasAnalysis.h"
#include "llvm/Analysis/CFG.h"
#include "llvm/Analysis/CaptureTracking.h"
#include "llvm/Analysis/MemorySSA.h"
#include "llvm/Analysis/TargetLibraryInfo.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Attributes.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Transforms/Utils/Local.h"
#include <mutex>
#include <string>
#include <vector>

using namespace llvm;

namespace {
constexpr StringLiteral OwnedCall = "align.program.return";
constexpr StringLiteral NativeCall = "align.native.return";
constexpr StringLiteral CleanupCall = "align.program.cleanup";
constexpr StringLiteral ParameterOwner = "align.program.parameters";

struct ResultLayout {
  Type *Ty;
  uint64_t Size;
  Align Alignment;
  unsigned AddressSpace;
};

std::optional<ResultLayout> storageLayout(Type *Ty, const DataLayout &DL,
                                          std::string &Error) {
  if (!Ty->isSized()) { Error = "unsized transport type"; return std::nullopt; }
  TypeSize Size = DL.getTypeAllocSize(Ty);
  if (Size.isScalable()) { Error = "scalable transport storage"; return std::nullopt; }
  return ResultLayout{Ty, Size.getFixedValue(), DL.getPrefTypeAlign(Ty),
                      DL.getAllocaAddrSpace()};
}
struct FunctionPlan {
  Function *Old;
  ResultLayout Layout;
  Function *Replacement = nullptr;
};
struct CallPlan {
  CallInst *Old;
  ResultLayout Layout;
  StoreInst *Materialize;
  bool ProgramOwned;
};
struct CleanupFunctionPlan {
  Function *Old;
  StructType *PairTy;
  ResultLayout PairLayout;
  ResultLayout ValueLayout;
  bool ValueIndirect;
  Function *Replacement = nullptr;
};
struct CleanupCallPlan {
  CallInst *Old;
  StructType *PairTy;
  ResultLayout PairLayout;
  ResultLayout ValueLayout;
  bool ValueIndirect;
  bool ProgramOwned;
  StoreInst *Materialize;
};
struct ParamPlan {
  unsigned Index;
  ResultLayout Layout;
};

struct FreshReturnPlan {
  AllocaInst *Slot;
  LoadInst *Load;
  StoreInst *Zero;
  SmallVector<IntrinsicInst *, 2> Lifetimes;
};

StructType *cleanupPair(FunctionType *FT, AttributeList Attrs) {
  if (!Attrs.hasFnAttr(CleanupCall)) return nullptr;
  auto *Pair = dyn_cast<StructType>(FT->getReturnType());
  if (!Pair || Pair->getNumElements() != 2 ||
      !Pair->getElementType(1)->isIntegerTy(1))
    return nullptr;
  return Pair;
}

// Describes a signature by its structure alone. Modules live in separate contexts, where one
// type name can stand for different layouts, so names are left out.
class SignatureKey {
  SmallString<256> Text;
  raw_svector_ostream Out{Text};
  bool Complete = true;

  void type(Type *Ty) {
    if (auto *Struct = dyn_cast<StructType>(Ty); Struct && !Struct->isOpaque()) {
      Out << (Struct->isPacked() ? "<{" : "{");
      for (Type *Field : Struct->elements()) type(Field);
      Out << '}';
    } else if (auto *Array = dyn_cast<ArrayType>(Ty)) {
      Out << '[' << Array->getNumElements() << 'x';
      type(Array->getElementType());
      Out << ']';
    } else if (Ty->isIntegerTy() || Ty->isFloatingPointTy() || Ty->isPointerTy() ||
               isa<FixedVectorType>(Ty) || Ty->isVoidTy()) {
      Out << *Ty << ',';
    } else {
      Complete = false;
    }
  }
public:
  SignatureKey(StringRef Target, char Question) { Out << Target << Question; }
  void add(Type *Ty, AttributeSet Attrs) {
    type(Ty);
    for (Attribute Attr : Attrs) {
      if (Attr.isTypeAttribute() && Attr.getValueAsType()) {
        Out << '#' << unsigned(Attr.getKindAsEnum()) << ' ';
        type(Attr.getValueAsType());
      } else {
        Out << '#' << Attr.getAsString();
      }
    }
    Out << ';';
  }
  void add(unsigned Convention, bool VarArg, AttributeSet Function) {
    Out << Convention << (VarArg ? "v" : "f");
    for (Attribute Attr : Function) Out << '#' << Attr.getAsString(true);
    Out << ';';
  }
  // Empty when a type has no structural description.
  StringRef text() const { return Complete ? Text.str() : StringRef(); }
};

// Answers of the target, shared by the modules which one process compiles, also in parallel.
class SharedAnswers {
  std::mutex Lock;
  StringMap<SmallVector<unsigned, 4>> Known;
public:
  static SharedAnswers &get() { static SharedAnswers Answers; return Answers; }
  std::optional<SmallVector<unsigned, 4>> find(const SignatureKey &Key) {
    if (Key.text().empty()) return std::nullopt;
    std::lock_guard<std::mutex> Guard(Lock);
    auto It = Known.find(Key.text());
    if (It == Known.end()) return std::nullopt;
    return It->second;
  }
  void insert(const SignatureKey &Key, ArrayRef<unsigned> Answer) {
    if (Key.text().empty()) return;
    std::lock_guard<std::mutex> Guard(Lock);
    Known[Key.text()].assign(Answer.begin(), Answer.end());
  }
};

// Match SelectionDAG's decision, including the actual function type and return
// attributes. Scratch functions/MachineFunctions never mutate the input module
// or outlive classification. No hand-maintained size/register threshold exists.
class Classifier {
  TargetMachine &TM;
  Module Scratch;
  MachineModuleInfo Machines;
  using Key = std::pair<FunctionType *, std::pair<unsigned, AttributeList>>;
  DenseMap<Key, std::optional<ResultLayout>> Results;
  DenseMap<Key, SmallVector<ParamPlan, 4>> ParameterResults;
  std::string Target;

  bool returnsDirectly(FunctionType *FT, CallingConv::ID CC, AttributeList Attrs,
                       bool &Direct, std::string &Error) {
    Type *Ty = FT->getReturnType();
    SignatureKey Question(Target, 'R');
    Question.add(CC, FT->isVarArg(), Attrs.getFnAttrs());
    Question.add(Ty, Attrs.getRetAttrs());
    if (auto Known = SharedAnswers::get().find(Question)) {
      Direct = Known->empty();
      return true;
    }
    Function *Probe = Function::Create(FT, GlobalValue::ExternalLinkage,
                                      "probe", Scratch);
    Probe->setCallingConv(CC);
    Probe->setAttributes(Attrs);
    auto &MF = Machines.getOrCreateMachineFunction(*Probe);
    const auto *TL = MF.getSubtarget().getTargetLowering();
    if (!TL) { Error = "missing target return classifier"; return false; }
    SmallVector<ISD::OutputArg, 8> Outs;
    GetReturnInfo(CC, Ty, Attrs, Outs, *TL, Scratch.getDataLayout());
    Direct = TL->CanLowerReturn(CC, MF, FT->isVarArg(), Outs,
                                Scratch.getContext(), Ty);
    SharedAnswers::get().insert(Question, Direct ? ArrayRef<unsigned>() : ArrayRef<unsigned>(0u));
    return true;
  }
public:
  Classifier(TargetMachine &TM, Module &Input)
      : TM(TM), Scratch("return.classification", Input.getContext()),
        Machines(&TM) {
    Scratch.setDataLayout(Input.getDataLayout());
    Scratch.setTargetTriple(Input.getTargetTriple());
    raw_string_ostream(Target)
        << TM.getTargetTriple().str() << '|' << TM.getTargetCPU() << '|'
        << TM.getTargetFeatureString() << '|' << Scratch.getDataLayoutStr() << '|'
        << TM.Options.MCOptions.ABIName << '|' << unsigned(TM.Options.FloatABIType) << '|'
        << unsigned(TM.getRelocationModel()) << unsigned(TM.getCodeModel()) << '|';
  }
  bool classify(FunctionType *FT, CallingConv::ID CC, AttributeList Attrs,
                Function &Context, std::optional<ResultLayout> &Result,
                std::string &Error) {
    Result.reset();
    Type *Ty = FT->getReturnType();
    if (Ty->isVoidTy()) return true;
    if (!Ty->isSized()) { Error = "unsized return type"; return false; }
    TypeSize Size = Scratch.getDataLayout().getTypeAllocSize(Ty);
    if (Size.isScalable()) { Error = "scalable return storage"; return false; }
    // Include the caller's effective subtarget attributes in the cache key.
    for (StringRef Name : {"target-cpu", "target-features", "tune-cpu"}) {
      if (Context.hasFnAttribute(Name))
        Attrs = Attrs.addFnAttribute(Scratch.getContext(),
                                     Context.getFnAttribute(Name));
    }
    Key K{FT, {CC, Attrs}};
    if (auto It = Results.find(K); It != Results.end()) {
      Result = It->second;
      return true;
    }
    bool Direct = false;
    if (!returnsDirectly(FT, CC, Attrs, Direct, Error)) return false;
    if (Direct) {
      Results[K] = std::nullopt;
      return true;
    }
    if (FT->isVarArg() || Attrs.hasFnAttr(Attribute::AllocSize) ||
        Attrs.hasFnAttr(Attribute::Naked)) {
      Error = "unsupported indirect return attributes"; return false;
    }
    for (unsigned I = 0; I < FT->getNumParams(); ++I) {
      if (Attrs.hasParamAttr(I, Attribute::InAlloca) ||
          Attrs.hasParamAttr(I, Attribute::Returned)) {
        Error = "incompatible indirect return parameter"; return false;
      }
    }
    Result = ResultLayout{Ty, Size.getFixedValue(),
                          Scratch.getDataLayout().getPrefTypeAlign(Ty),
                          Scratch.getDataLayout().getAllocaAddrSpace()};
    Results[K] = Result;
    return true;
  }
  // The attributes which callFrameSize passes on to the target.
  AttributeSet transportAttributes(AttributeSet Param) {
    AttrBuilder Kept(Scratch.getContext());
    for (auto Kind : {Attribute::SExt, Attribute::ZExt, Attribute::NoExt,
                      Attribute::InReg, Attribute::StructRet, Attribute::Nest,
                      Attribute::ByVal, Attribute::ByRef, Attribute::InAlloca,
                      Attribute::Preallocated, Attribute::Returned,
                      Attribute::SwiftSelf, Attribute::SwiftAsync,
                      Attribute::SwiftError, Attribute::Alignment})
      if (Param.hasAttribute(Kind)) Kept.addAttribute(Param.getAttribute(Kind));
    return AttributeSet::get(Scratch.getContext(), Kept);
  }

  bool callFrameSize(FunctionType *FT, CallingConv::ID CC,
                     AttributeList Attrs, uint64_t &Bytes,
                     std::string &Error) {
    if (FT->isVarArg()) { Error = "variadic parameter transport"; return false; }
    auto *CallerTy = FunctionType::get(Type::getVoidTy(Scratch.getContext()),
                                       false);
    Function *Caller = Function::Create(CallerTy, GlobalValue::InternalLinkage,
                                        "argument.probe", Scratch);
    Caller->setCallingConv(CC);
    Caller->setAttributes(AttributeList::get(
        Scratch.getContext(), Attrs.getFnAttrs(), AttributeSet(), {}));
    BasicBlock *IRBlock = BasicBlock::Create(Scratch.getContext(), "entry", Caller);
    ReturnInst::Create(Scratch.getContext(), IRBlock);
    auto &MF = Machines.getOrCreateMachineFunction(*Caller);
    MachineBasicBlock *MBB = MF.CreateMachineBasicBlock(IRBlock);
    MF.push_back(MBB);
    OptimizationRemarkEmitter ORE(Caller);
    TargetLibraryInfoImpl LibImpl(Triple(Scratch.getTargetTriple()));
    TargetLibraryInfo LibInfo(LibImpl);
    const TargetLowering *TL = MF.getSubtarget().getTargetLowering();
    if (!TL) { Error = "missing target parameter classifier"; return false; }
    SelectionDAG DAG(TM, CodeGenOptLevel::Default);
    DAG.init(MF, ORE, nullptr, &LibInfo, &TL->getLibcallLoweringInfo(), nullptr,
             nullptr, nullptr, Machines, nullptr);
    FunctionLoweringInfo FLI;
    FLI.set(*Caller, MF, &DAG);
    DAG.setFunctionLoweringInfo(&FLI);
    TargetLowering::ArgListTy Args;
    for (unsigned I = 0; I < FT->getNumParams(); ++I) {
      Type *Ty = FT->getParamType(I);
      SmallVector<EVT, 8> VTs;
      ComputeValueVTs(*TL, Scratch.getDataLayout(), Ty, VTs);
      if (VTs.empty()) continue;
      SmallVector<SDValue, 8> Values;
      for (EVT VT : VTs) Values.push_back(DAG.getUNDEF(VT));
      SDValue Node = Values.size() == 1
                         ? Values.front()
                         : DAG.getNode(ISD::MERGE_VALUES, SDLoc(),
                                       DAG.getVTList(VTs), Values);
      TargetLowering::ArgListEntry Entry(Node, Ty);
      AttributeSet Param = Attrs.getParamAttrs(I);
      Entry.IsSExt = Param.hasAttribute(Attribute::SExt);
      Entry.IsZExt = Param.hasAttribute(Attribute::ZExt);
      Entry.IsNoExt = Param.hasAttribute(Attribute::NoExt);
      Entry.IsInReg = Param.hasAttribute(Attribute::InReg);
      Entry.IsSRet = Param.hasAttribute(Attribute::StructRet);
      Entry.IsNest = Param.hasAttribute(Attribute::Nest);
      Entry.IsByVal = Param.hasAttribute(Attribute::ByVal);
      Entry.IsByRef = Param.hasAttribute(Attribute::ByRef);
      Entry.IsInAlloca = Param.hasAttribute(Attribute::InAlloca);
      Entry.IsPreallocated = Param.hasAttribute(Attribute::Preallocated);
      Entry.IsReturned = Param.hasAttribute(Attribute::Returned);
      Entry.IsSwiftSelf = Param.hasAttribute(Attribute::SwiftSelf);
      Entry.IsSwiftAsync = Param.hasAttribute(Attribute::SwiftAsync);
      Entry.IsSwiftError = Param.hasAttribute(Attribute::SwiftError);
      Entry.Alignment = Param.getAlignment();
      if (Entry.IsByVal)
        Entry.IndirectType = Param.getByValType();
      else if (Entry.IsSRet)
        Entry.IndirectType = Param.getStructRetType();
      else if (Entry.IsByRef)
        Entry.IndirectType = Param.getByRefType();
      else if (Entry.IsPreallocated)
        Entry.IndirectType = Param.getPreallocatedType();
      Args.push_back(Entry);
    }
    auto PtrVT = TL->getPointerTy(Scratch.getDataLayout());
    TargetLowering::CallLoweringInfo CLI(DAG);
    CLI.setDebugLoc(SDLoc())
        .setChain(DAG.getEntryNode())
        .setCallee(CC, Type::getVoidTy(Scratch.getContext()),
                   DAG.getExternalSymbol("argument.target", PtrVT),
                   std::move(Args));
    TL->LowerCallTo(CLI);
    std::optional<uint64_t> Found;
    for (SDNode &Node : DAG.allnodes()) {
      if (Node.getOpcode() != ISD::CALLSEQ_START || Node.getNumOperands() < 2)
        continue;
      auto *Amount = dyn_cast<ConstantSDNode>(Node.getOperand(1));
      if (!Amount) { Error = "nonconstant target call frame"; return false; }
      if (Found) { Error = "multiple target call frames"; return false; }
      Found = Amount->getZExtValue();
    }
    if (!Found) { Error = "target call lowering omitted its frame"; return false; }
    Bytes = *Found;
    FLI.clear();
    DAG.clear();
    return true;
  }

  bool classifyParams(FunctionType *FT, CallingConv::ID CC,
                      AttributeList Attrs, Function &Context,
                      SmallVectorImpl<ParamPlan> &Plans,
                      std::string &Error) {
    Plans.clear();
    for (StringRef Name : {"target-cpu", "target-features", "tune-cpu"})
      if (Context.hasFnAttribute(Name))
        Attrs = Attrs.addFnAttribute(Scratch.getContext(),
                                     Context.getFnAttribute(Name));
    if (none_of(FT->params(), [](Type *Ty) { return Ty->isAggregateType(); }))
      return true;
    // Call sites differ in facts about pointers and results which no convention reads.
    SmallVector<AttributeSet, 8> Transport;
    for (unsigned I = 0; I < FT->getNumParams(); ++I)
      Transport.push_back(transportAttributes(Attrs.getParamAttrs(I)));
    Attrs = AttributeList::get(Scratch.getContext(), Attrs.getFnAttrs(),
                               AttributeSet(), Transport);
    Key K{FT, {CC, Attrs}};
    if (auto It = ParameterResults.find(K); It != ParameterResults.end()) {
      Plans.append(It->second.begin(), It->second.end());
      return true;
    }
    auto InMemory = [&](unsigned I) {
      auto Layout = storageLayout(FT->getParamType(I), Scratch.getDataLayout(), Error);
      if (Layout && Layout->Size != 0) Plans.push_back(ParamPlan{I, *Layout});
      return Layout.has_value();
    };
    SignatureKey Question(Target, 'P');
    Question.add(CC, FT->isVarArg(), Attrs.getFnAttrs());
    for (unsigned I = 0; I < FT->getNumParams(); ++I)
      Question.add(FT->getParamType(I), Attrs.getParamAttrs(I));
    if (auto Known = SharedAnswers::get().find(Question)) {
      if (!all_of(*Known, InMemory)) return false;
      ParameterResults[K].append(Plans.begin(), Plans.end());
      return true;
    }
    // An aggregate which adds to the call frame goes to memory. The frame of the first Count
    // parameters is needed only on both sides of an aggregate.
    auto *Void = Type::getVoidTy(Scratch.getContext());
    std::pair<unsigned, uint64_t> Last{0, 0};
    auto Frame = [&](unsigned Count, uint64_t &Bytes) {
      if (Last.first != Count) {
        auto *Prefix = FunctionType::get(Void, FT->params().take_front(Count), false);
        if (!callFrameSize(Prefix, CC, Attrs, Bytes, Error)) return false;
        Last = {Count, Bytes};
      }
      Bytes = Last.second;
      return true;
    };
    // Parameters never shrink the frame, so an empty frame settles all of them.
    uint64_t All = 0;
    if (!Frame(FT->getNumParams(), All)) return false;
    SmallVector<unsigned, 4> Memory;
    for (unsigned I = 0; All != 0 && I < FT->getNumParams(); ++I) {
      Type *Ty = FT->getParamType(I);
      if (!Ty->isAggregateType()) continue;
      uint64_t Before = 0, After = 0;
      if (!Frame(I, Before) || !Frame(I + 1, After)) return false;
      if (After <= Before) continue;
      Memory.push_back(I);
      if (!InMemory(I)) return false;
    }
    SharedAnswers::get().insert(Question, Memory);
    ParameterResults[K].append(Plans.begin(), Plans.end());
    return true;
  }
};

FunctionType *indirectType(FunctionType *FT, const ResultLayout &L) {
  SmallVector<Type *, 8> Params{PointerType::get(FT->getContext(), L.AddressSpace)};
  Params.append(FT->param_begin(), FT->param_end());
  return FunctionType::get(Type::getVoidTy(FT->getContext()), Params, false);
}

FunctionType *cleanupType(FunctionType *FT, const ResultLayout &Value,
                          bool ValueIndirect) {
  SmallVector<Type *, 8> Params;
  if (ValueIndirect)
    Params.push_back(PointerType::get(FT->getContext(), Value.AddressSpace));
  Params.push_back(PointerType::get(FT->getContext(),
                                   Value.AddressSpace));
  Params.append(FT->param_begin(), FT->param_end());
  Type *Return = ValueIndirect ? Type::getVoidTy(FT->getContext()) : Value.Ty;
  return FunctionType::get(Return, Params, false);
}

AttributeList indirectAttributes(LLVMContext &C, AttributeList Old,
                                 unsigned ParamCount, const ResultLayout &L,
                                 bool ProgramOwned = true) {
  AttrBuilder Out(C);
  Out.addStructRetAttr(L.Ty);
  Out.addAlignmentAttr(L.Alignment);
  if (ProgramOwned) Out.addCapturesAttr(CaptureInfo::none());
  SmallVector<AttributeSet, 8> Params{AttributeSet::get(C, Out)};
  for (unsigned I = 0; I < ParamCount; ++I)
    Params.push_back(Old.getParamAttrs(I));
  AttrBuilder Fn(C, Old.getFnAttrs());
  // The new destination write is real even when the original function had no
  // memory effects. It does not change effects of any existing parameter.
  Fn.addMemoryAttr(Old.getMemoryEffects() |
                   MemoryEffects::argMemOnly(ModRefInfo::Mod));
  Fn.removeAttribute(Attribute::Speculatable);
  return AttributeList::get(C, AttributeSet::get(C, Fn), AttributeSet(), Params);
}

AttributeList cleanupAttributes(LLVMContext &C, AttributeList Old,
                                unsigned ParamCount,
                                const ResultLayout &Value,
                                bool ValueIndirect,
                                bool ProgramOwned = true) {
  SmallVector<AttributeSet, 8> Params;
  if (ValueIndirect) {
    AttrBuilder Result(C);
    Result.addStructRetAttr(Value.Ty);
    Result.addAlignmentAttr(Value.Alignment);
    if (ProgramOwned) Result.addCapturesAttr(CaptureInfo::none());
    Params.push_back(AttributeSet::get(C, Result));
  }
  AttrBuilder Cleanup(C);
  Cleanup.addAlignmentAttr(Align(1));
  if (ProgramOwned) Cleanup.addCapturesAttr(CaptureInfo::none());
  Params.push_back(AttributeSet::get(C, Cleanup));
  for (unsigned I = 0; I < ParamCount; ++I)
    Params.push_back(Old.getParamAttrs(I));
  AttrBuilder Fn(C, Old.getFnAttrs());
  Fn.addMemoryAttr(Old.getMemoryEffects() |
                   MemoryEffects::argMemOnly(ModRefInfo::Mod));
  Fn.removeAttribute(Attribute::Speculatable);
  return AttributeList::get(C, AttributeSet::get(C, Fn), AttributeSet(), Params);
}

StoreInst *materializingStore(CallInst &Call, const ResultLayout &L) {
  if (!Call.hasOneUse()) return nullptr;
  auto *Store = dyn_cast<StoreInst>(*Call.user_begin());
  if (!Store || Store != Call.getNextNode() || !Store->isSimple() ||
      Store->getValueOperand() != &Call) return nullptr;
  // Only a complete local object, not a field, borrowed parameter or an
  // undersized destination. LLVM later decides whether old contents are
  // observable; memcpy here does not perform destination forwarding itself.
  auto *Slot = dyn_cast<AllocaInst>(Store->getPointerOperand());
  auto *Count = Slot ? dyn_cast<ConstantInt>(Slot->getArraySize()) : nullptr;
  if (!Slot || !Count || !Count->isOne() || Slot->getAllocatedType() != L.Ty ||
      Slot->getAddressSpace() != L.AddressSpace) return nullptr;
  return Store;
}

bool collectCompletedValueReads(Value *Pointer, StoreInst &Commit,
                                CallInst &Call, DominatorTree &Dominators,
                                bool Root, SmallPtrSetImpl<Value *> &Seen,
                                SmallVectorImpl<LoadInst *> &Reads,
                                SmallVectorImpl<StoreInst *> &LaterWrites) {
  if (!Seen.insert(Pointer).second) return true;
  for (User *User : Pointer->users()) {
    auto *Use = dyn_cast<Instruction>(User);
    if (!Use) return false;
    if (Root && Use == &Commit) continue;
    if (Use->isLifetimeStartOrEnd()) continue;
    if (auto *Store = dyn_cast<StoreInst>(Use)) {
      if (!Root || !Store->isSimple() ||
          !isa<ConstantAggregateZero>(Store->getValueOperand()))
        return false;
      if (Store->getParent() == Call.getParent() &&
          Store->comesBefore(&Call))
        continue;
      if (!Dominators.dominates(&Commit, Store)) return false;
      LaterWrites.push_back(Store);
      continue;
    }
    if (auto *Load = dyn_cast<LoadInst>(Use)) {
      if (!Load->isSimple() || !Dominators.dominates(&Commit, Load))
        return false;
      Reads.push_back(Load);
      continue;
    }
    if ((isa<GetElementPtrInst>(Use) || isa<BitCastInst>(Use) ||
         isa<AddrSpaceCastInst>(Use)) && Dominators.dominates(&Commit, Use)) {
      if (!collectCompletedValueReads(Use, Commit, Call, Dominators, false,
                                      Seen, Reads, LaterWrites))
        return false;
      continue;
    }
    return false;
  }
  return true;
}

StoreInst *cleanupMaterializingStore(CallInst &Call,
                                     const ResultLayout &Value) {
  ExtractValueInst *Extract = nullptr;
  for (User *User : Call.users()) {
    auto *Candidate = dyn_cast<ExtractValueInst>(User);
    if (!Candidate || Candidate->getNumIndices() != 1) return nullptr;
    if (*Candidate->idx_begin() != 0) continue;
    if (Extract) return nullptr;
    Extract = Candidate;
  }
  if (!Extract) return nullptr;
  StoreInst *Store = nullptr;
  for (User *User : Extract->users()) {
    auto *Candidate = dyn_cast<StoreInst>(User);
    if (!Candidate || !Candidate->isSimple() ||
        Candidate->getValueOperand() != Extract)
      continue;
    if (Store) return nullptr;
    Store = Candidate;
  }
  if (!Store) return nullptr;
  auto *Slot = dyn_cast<AllocaInst>(Store->getPointerOperand());
  auto *Count = Slot ? dyn_cast<ConstantInt>(Slot->getArraySize()) : nullptr;
  if (!Slot || !Count || !Count->isOne() ||
      Slot->getAllocatedType() != Value.Ty ||
      Slot->getAddressSpace() != Value.AddressSpace)
    return nullptr;
  if (Store->getParent() != Call.getParent() || !Call.comesBefore(Store))
    return nullptr;
  DominatorTree Dominators(*Call.getFunction());
  SmallPtrSet<llvm::Value *, 8> Seen;
  SmallVector<LoadInst *, 8> Reads;
  SmallVector<StoreInst *, 4> LaterWrites;
  if (!collectCompletedValueReads(Slot, *Store, Call, Dominators, true, Seen,
                                  Reads, LaterWrites))
    return nullptr;
  for (StoreInst *Write : LaterWrites)
    for (LoadInst *Read : Reads)
      if (isPotentiallyReachable(Write, Read, nullptr, &Dominators))
        return nullptr;
  for (StoreInst *Write : LaterWrites)
    for (User *User : Extract->users()) {
      auto *Use = dyn_cast<Instruction>(User);
      if (Use != Store &&
          (!Use || isPotentiallyReachable(Write, Use, nullptr, &Dominators)))
        return nullptr;
    }
  return Store;
}

bool collectFreshReturnWrites(Value *Pointer, Type *Ty, LoadInst &FinalLoad,
                              DominatorTree &Dominators, bool Root,
                              StoreInst *&Zero,
                              SmallVectorImpl<StoreInst *> &Writes,
                              SmallVectorImpl<IntrinsicInst *> &Lifetimes) {
  StoreInst *WholeWrite = nullptr;
  DenseMap<unsigned, GetElementPtrInst *> Children;
  for (User *User : Pointer->users()) {
    auto *Use = dyn_cast<Instruction>(User);
    if (!Use) return false;
    if (Root && Use == &FinalLoad) continue;
    if (auto *Intrinsic = dyn_cast<IntrinsicInst>(Use);
        Intrinsic && Intrinsic->isLifetimeStartOrEnd()) {
      Lifetimes.push_back(Intrinsic);
      continue;
    }
    if (auto *Store = dyn_cast<StoreInst>(Use)) {
      if (!Store->isSimple() || Store->getPointerOperand() != Pointer ||
          Store->getValueOperand()->getType() != Ty ||
          !Dominators.dominates(Store, &FinalLoad))
        return false;
      if (Root && isa<ConstantAggregateZero>(Store->getValueOperand())) {
        if (Zero) return false;
        Zero = Store;
        continue;
      }
      if (Root || WholeWrite) return false;
      WholeWrite = Store;
      Writes.push_back(Store);
      continue;
    }
    auto *GEP = dyn_cast<GetElementPtrInst>(Use);
    auto *Struct = dyn_cast<StructType>(Ty);
    if (!GEP || !Struct || GEP->getPointerOperand() != Pointer ||
        GEP->getSourceElementType() != Ty || GEP->getNumIndices() != 2 ||
        !GEP->isInBounds() || !Dominators.dominates(GEP, &FinalLoad))
      return false;
    auto Index = GEP->idx_begin();
    auto *Base = dyn_cast<ConstantInt>(Index->get());
    auto *Field = dyn_cast<ConstantInt>((++Index)->get());
    if (!Base || !Base->isZero() || !Field ||
        Field->getValue().getActiveBits() > 32)
      return false;
    unsigned FieldIndex = Field->getZExtValue();
    if (FieldIndex >= Struct->getNumElements() ||
        !Children.try_emplace(FieldIndex, GEP).second)
      return false;
  }
  if (WholeWrite) return Children.empty();
  auto *Struct = dyn_cast<StructType>(Ty);
  if (!Struct || (Root && !Zero) || Children.size() != Struct->getNumElements())
    return false;
  for (unsigned I = 0; I < Struct->getNumElements(); ++I) {
    auto It = Children.find(I);
    if (It == Children.end() ||
        !collectFreshReturnWrites(It->second, Struct->getElementType(I),
                                  FinalLoad, Dominators, false, Zero,
                                  Writes, Lifetimes))
      return false;
  }
  return true;
}

std::optional<FreshReturnPlan> freshCleanupReturn(Value *Pair,
                                                  const ResultLayout &Layout) {
  auto *WithCleanup = dyn_cast<InsertValueInst>(Pair);
  if (!WithCleanup || WithCleanup->getNumIndices() != 1 ||
      *WithCleanup->idx_begin() != 1 || !WithCleanup->hasOneUse() ||
      !isa<ReturnInst>(*WithCleanup->user_begin()))
    return std::nullopt;
  auto *WithValue = dyn_cast<InsertValueInst>(WithCleanup->getAggregateOperand());
  if (!WithValue || WithValue->getNumIndices() != 1 ||
      *WithValue->idx_begin() != 0 || !WithValue->hasOneUse())
    return std::nullopt;
  auto *Load = dyn_cast<LoadInst>(WithValue->getInsertedValueOperand());
  auto *Slot = Load ? dyn_cast<AllocaInst>(Load->getPointerOperand()) : nullptr;
  auto *Count = Slot ? dyn_cast<ConstantInt>(Slot->getArraySize()) : nullptr;
  if (!Load || !Load->hasOneUse() || !Load->isSimple() ||
      Load->getType() != Layout.Ty ||
      Load->getAlign() < Layout.Alignment || !Slot || !Count ||
      !Count->isOne() || Slot->getAllocatedType() != Layout.Ty ||
      Slot->getAddressSpace() != Layout.AddressSpace ||
      Slot->getAlign() < Layout.Alignment ||
      Slot->getParent() != &Slot->getFunction()->getEntryBlock())
    return std::nullopt;
  DominatorTree Dominators(*Slot->getFunction());
  StoreInst *Zero = nullptr;
  SmallVector<StoreInst *, 8> Writes;
  SmallVector<IntrinsicInst *, 2> Lifetimes;
  if (!collectFreshReturnWrites(Slot, Layout.Ty, *Load, Dominators, true,
                                Zero, Writes, Lifetimes))
    return std::nullopt;
  for (StoreInst *Write : Writes)
    if (!Dominators.dominates(Zero, Write)) return std::nullopt;
  return FreshReturnPlan{Slot, Load, Zero, std::move(Lifetimes)};
}

void forwardFreshReturn(FreshReturnPlan &Plan, Value *Destination) {
  for (IntrinsicInst *Lifetime : Plan.Lifetimes) Lifetime->eraseFromParent();
  Plan.Zero->eraseFromParent();
  Plan.Load->replaceAllUsesWith(PoisonValue::get(Plan.Load->getType()));
  Plan.Load->eraseFromParent();
  Plan.Slot->replaceAllUsesWith(Destination);
  Plan.Slot->eraseFromParent();
}

const ParamPlan *findParam(ArrayRef<ParamPlan> Plans, unsigned Index) {
  auto It = llvm::find_if(Plans, [Index](const ParamPlan &P) {
    return P.Index == Index;
  });
  return It == Plans.end() ? nullptr : &*It;
}

FunctionType *parameterType(FunctionType *FT, ArrayRef<ParamPlan> Plans) {
  SmallVector<Type *, 8> Params;
  for (unsigned I = 0; I < FT->getNumParams(); ++I) {
    if (const ParamPlan *P = findParam(Plans, I))
      Params.push_back(PointerType::get(FT->getContext(), P->Layout.AddressSpace));
    else
      Params.push_back(FT->getParamType(I));
  }
  return FunctionType::get(FT->getReturnType(), Params, false);
}

AttributeList parameterAttributes(LLVMContext &C, AttributeList Old,
                                  unsigned ParamCount,
                                  ArrayRef<ParamPlan> Plans) {
  SmallVector<AttributeSet, 8> Params;
  for (unsigned I = 0; I < ParamCount; ++I) {
    if (const ParamPlan *P = findParam(Plans, I)) {
      AttrBuilder Param(C, Old.getParamAttrs(I));
      Param.addByValAttr(P->Layout.Ty);
      Param.addAlignmentAttr(P->Layout.Alignment);
      Param.addCapturesAttr(CaptureInfo::none());
      Params.push_back(AttributeSet::get(C, Param));
    } else {
      Params.push_back(Old.getParamAttrs(I));
    }
  }
  AttrBuilder Fn(C, Old.getFnAttrs());
  // The former entry alloca is now the callee-private byval copy. Even though
  // ordinary immutable parameters only read it, retaining ModRef is required
  // for a body that mutates its private copy before optimization refines it.
  Fn.addMemoryAttr(Old.getMemoryEffects() |
                   MemoryEffects::argMemOnly(ModRefInfo::ModRef));
  Fn.removeAttribute(Attribute::Speculatable);
  return AttributeList::get(C, AttributeSet::get(C, Fn), Old.getRetAttrs(),
                            Params);
}

bool sameParams(ArrayRef<ParamPlan> A, ArrayRef<ParamPlan> B) {
  if (A.size() != B.size()) return false;
  for (unsigned I = 0; I < A.size(); ++I)
    if (A[I].Index != B[I].Index || A[I].Layout.Ty != B[I].Layout.Ty ||
        A[I].Layout.Size != B[I].Layout.Size ||
        A[I].Layout.Alignment != B[I].Layout.Alignment ||
        A[I].Layout.AddressSpace != B[I].Layout.AddressSpace)
      return false;
  return true;
}

struct ParameterFunctionPlan {
  Function *Old;
  SmallVector<ParamPlan, 4> Params;
  SmallVector<AllocaInst *, 4> EntrySlots;
  Function *Replacement = nullptr;
};
struct ParameterCallPlan {
  CallInst *Old;
  SmallVector<ParamPlan, 4> Params;
  bool ProgramOwned;
};

LoadInst *underlyingAggregateLoad(Value *ValueArg, CallInst &Call,
                                  const ResultLayout &Layout) {
  auto *Load = dyn_cast<LoadInst>(ValueArg);
  if (Load && Load->isSimple() &&
      Load->getPointerAddressSpace() == Layout.AddressSpace) {
    // Already found the direct aggregate load.
  } else {
    auto *Extract = dyn_cast<ExtractValueInst>(ValueArg);
    if (!Extract || Extract->getNumIndices() != 1 || *Extract->idx_begin() != 0)
      return nullptr;
    auto *WithCleanup =
        dyn_cast<InsertValueInst>(Extract->getAggregateOperand());
    if (!WithCleanup || WithCleanup->getNumIndices() != 1 ||
        *WithCleanup->idx_begin() != 1)
      return nullptr;
    auto *WithValue =
        dyn_cast<InsertValueInst>(WithCleanup->getAggregateOperand());
    if (!WithValue || WithValue->getNumIndices() != 1 ||
        *WithValue->idx_begin() != 0)
      return nullptr;
    Load = dyn_cast<LoadInst>(WithValue->getInsertedValueOperand());
    if (!Load || !Load->isSimple() ||
        Load->getPointerAddressSpace() != Layout.AddressSpace)
      return nullptr;
  }
  auto *Slot = dyn_cast<AllocaInst>(Load->getPointerOperand()->stripPointerCasts());
  if (!Slot || Slot->getAllocatedType() != Layout.Ty ||
      Slot->getAlign() < Layout.Alignment || Load->getParent() != Call.getParent())
    return nullptr;
  for (Instruction *I = Load->getNextNode(); I && I != &Call;
       I = I->getNextNode())
    if (I->mayWriteToMemory()) return nullptr;
  return Load->comesBefore(&Call) ? Load : nullptr;
}

bool normalizeParameters(Module &M, Classifier &Classify,
                         ArrayRef<Function *> Selected,
                         std::string &Error) {
  SmallPtrSet<Function *, 32> Owners(Selected.begin(), Selected.end());
  std::vector<ParameterFunctionPlan> Functions;
  std::vector<ParameterCallPlan> Calls;
  DenseMap<Function *, size_t> Index;
  {
    for (Function *F : Selected) {
      SmallVector<ParamPlan, 4> Plans;
      if (!Classify.classifyParams(F->getFunctionType(), F->getCallingConv(),
                                   F->getAttributes(), *F, Plans, Error))
        return false;
      if (Plans.empty()) continue;
      SmallVector<AllocaInst *, 4> EntrySlots;
      for (const ParamPlan &P : Plans) {
        Argument *Arg = F->getArg(P.Index);
        auto *Store = !F->isDeclaration() && Arg->hasOneUse()
                          ? dyn_cast<StoreInst>(*Arg->user_begin())
                          : nullptr;
        auto *Slot = Store ? dyn_cast<AllocaInst>(Store->getPointerOperand()) : nullptr;
        auto *Count = Slot ? dyn_cast<ConstantInt>(Slot->getArraySize()) : nullptr;
        bool Canonical = Store && Store->isSimple() &&
            Store->getValueOperand() == Arg && Slot && Slot->getFunction() == F &&
            Slot->getParent() == &F->getEntryBlock() &&
            Store->getParent() == &F->getEntryBlock() && Count && Count->isOne() &&
            Slot->comesBefore(Store) && Slot->getAllocatedType() == P.Layout.Ty &&
            Slot->getAddressSpace() == P.Layout.AddressSpace &&
            Slot->getAlign() >= P.Layout.Alignment &&
            Store->getAlign() >= P.Layout.Alignment;
        EntrySlots.push_back(Canonical ? Slot : nullptr);
      }
      Index[F] = Functions.size();
      Functions.push_back(ParameterFunctionPlan{
          F, std::move(Plans), std::move(EntrySlots)});
    }
    for (Function &F : M) for (BasicBlock &B : F) for (Instruction &I : B) {
      auto *CB = dyn_cast<CallBase>(&I);
      if (!CB || CB->hasFnAttr(NativeCall)) continue;
      Function *Callee = CB->getCalledFunction();
      if (!(Callee && Owners.contains(Callee)) && !CB->hasFnAttr(OwnedCall))
        continue;
      SmallVector<ParamPlan, 4> Plans;
      if (!Classify.classifyParams(CB->getFunctionType(), CB->getCallingConv(),
                                   CB->getAttributes(), F, Plans, Error))
        return false;
      if (Callee && Index.contains(Callee) &&
          !sameParams(Plans, Functions[Index[Callee]].Params)) {
        Error = "caller and callee disagree on parameter transport";
        return false;
      }
      if (Callee && Owners.contains(Callee) &&
          (Plans.empty() != !Index.contains(Callee))) {
        Error = "caller and callee disagree on direct parameter transport";
        return false;
      }
      if (Plans.empty()) continue;
      auto *Call = dyn_cast<CallInst>(CB);
      if (!Call || Call->isMustTailCall() || Call->hasOperandBundles()) {
        Error = "unsupported target-indirect parameter call edge";
        return false;
      }
      Calls.push_back(ParameterCallPlan{Call, std::move(Plans), true});
    }
  }
  for (auto &P : Functions) {
    Function &Old = *P.Old;
    bool WasDeclaration = Old.isDeclaration();
    Function *New = Function::Create(parameterType(Old.getFunctionType(), P.Params),
                                     Old.getLinkage(), Old.getAddressSpace(), "", &M);
    New->copyAttributesFrom(&Old);
    New->setAttributes(parameterAttributes(M.getContext(), Old.getAttributes(),
                                           Old.arg_size(), P.Params));
    New->copyMetadata(&Old, 0);
    New->takeName(&Old);
    New->splice(New->end(), &Old);
    auto NewArg = New->arg_begin();
    for (unsigned I = 0; I < Old.arg_size(); ++I, ++NewArg) {
      Argument *OldArg = Old.getArg(I);
      NewArg->takeName(OldArg);
      auto Plan = llvm::find_if(P.Params, [I](const ParamPlan &Candidate) {
        return Candidate.Index == I;
      });
      if (Plan == P.Params.end()) {
        OldArg->replaceAllUsesWith(&*NewArg);
        continue;
      }
      if (WasDeclaration) continue;
      unsigned PlanIndex = std::distance(P.Params.begin(), Plan);
      auto *Slot = P.EntrySlots[PlanIndex];
      if (!Slot) {
        IRBuilder<> Entry(&*New->getEntryBlock().getFirstInsertionPt());
        Value *Loaded = Entry.CreateAlignedLoad(
            Plan->Layout.Ty, &*NewArg, Plan->Layout.Alignment,
            "parameter.value");
        OldArg->replaceAllUsesWith(Loaded);
        continue;
      }
      auto *Store = cast<StoreInst>(*OldArg->user_begin());
      SmallVector<Instruction *, 2> Lifetimes;
      for (User *User : Slot->users())
        if (auto *Use = dyn_cast<Instruction>(User);
            Use && Use->isLifetimeStartOrEnd())
          Lifetimes.push_back(Use);
      for (Instruction *Lifetime : Lifetimes) Lifetime->eraseFromParent();
      Slot->replaceAllUsesWith(&*NewArg);
      Store->eraseFromParent();
      Slot->eraseFromParent();
    }
    P.Replacement = New;
  }
  for (auto &P : Calls) {
    CallInst &Old = *P.Old;
    IRBuilder<> Entry(&*Old.getFunction()->getEntryBlock().getFirstInsertionPt());
    IRBuilder<> Builder(&Old);
    Builder.SetCurrentDebugLocation(Old.getDebugLoc());
    SmallVector<Value *, 8> Args;
    SmallVector<AllocaInst *, 4> Scratch;
    for (unsigned I = 0; I < Old.arg_size(); ++I) {
      Value *ValueArg = Old.getArgOperand(I);
      const ParamPlan *Plan = findParam(P.Params, I);
      if (!Plan) { Args.push_back(ValueArg); continue; }
      if (auto *Load = underlyingAggregateLoad(ValueArg, Old, Plan->Layout);
          Load &&
          Load->getType() == Plan->Layout.Ty &&
          Load->getPointerAddressSpace() == Plan->Layout.AddressSpace) {
        Args.push_back(Load->getPointerOperand());
      } else {
        auto *Slot = Entry.CreateAlloca(Plan->Layout.Ty,
                                        Plan->Layout.AddressSpace, nullptr,
                                        "call.byval.storage");
        Slot->setAlignment(Plan->Layout.Alignment);
        Builder.CreateLifetimeStart(Slot);
        Builder.CreateAlignedStore(ValueArg, Slot, Plan->Layout.Alignment);
        Scratch.push_back(Slot);
        Args.push_back(Slot);
      }
    }
    Value *Target = Old.getCalledOperand();
    if (auto It = Index.find(Old.getCalledFunction()); It != Index.end())
      Target = Functions[It->second].Replacement;
    auto *Call = Builder.CreateCall(parameterType(Old.getFunctionType(), P.Params),
                                    Target, Args);
    Call->setCallingConv(Old.getCallingConv());
    Call->setAttributes(parameterAttributes(M.getContext(), Old.getAttributes(),
                                            Old.arg_size(), P.Params));
    Call->setDebugLoc(Old.getDebugLoc());
    if (!Old.getType()->isVoidTy()) Old.replaceAllUsesWith(Call);
    for (AllocaInst *Slot : llvm::reverse(Scratch)) Builder.CreateLifetimeEnd(Slot);
    Old.eraseFromParent();
  }
  for (auto &P : Functions) {
    P.Old->replaceAllUsesWith(P.Replacement);
    P.Old->eraseFromParent();
  }
  return true;
}

bool splitTaggedResultLoads(Module &M, std::string &Error) {
  SmallVector<LoadInst *, 16> Loads;
  for (Function &F : M) for (BasicBlock &B : F) for (Instruction &I : B) {
    auto *Load = dyn_cast<LoadInst>(&I);
    auto *Struct = Load ? dyn_cast<StructType>(Load->getType()) : nullptr;
    if (!Load || !Load->isSimple() || !Struct || Struct->getNumElements() < 1 ||
        !(Struct->getElementType(0)->isIntegerTy(8) ||
          Struct->getElementType(0)->isIntegerTy(32)))
      continue;
    Value *Pointer = Load->getPointerOperand();
    SmallVector<CallBase *, 2> Producers;
    for (User *User : Pointer->users()) {
      auto *Call = dyn_cast<CallBase>(User);
      if (!Call) continue;
      bool ThisSRet = false;
      for (unsigned A = 0; A < Call->arg_size(); ++A)
        if (Call->getArgOperand(A) == Pointer &&
            Call->paramHasAttr(A, Attribute::StructRet) &&
            Call->getParamStructRetType(A) == Struct &&
            Call->getParent() == Load->getParent() &&
            Call->comesBefore(Load))
          ThisSRet = true;
      if (ThisSRet)
        Producers.push_back(Call);
    }
    if (Producers.size() != 1) continue;
    CallBase *Producer = Producers.front();
    SmallVector<StoreInst *, 4> LaterWrites;
    bool UnsupportedPointerUse = false;
    for (User *User : Pointer->users()) {
      if (User == Load || User == Producer) continue;
      auto *Use = dyn_cast<Instruction>(User);
      if (Use && Use->isLifetimeStartOrEnd()) continue;
      auto *Store = dyn_cast<StoreInst>(Use);
      if (!Store || !Store->isSimple() ||
          !isa<ConstantAggregateZero>(Store->getValueOperand())) {
        UnsupportedPointerUse = true;
        continue;
      }
      if (Store->getParent() == Producer->getParent() &&
          Store->comesBefore(Producer))
        continue;
      LaterWrites.push_back(Store);
    }
    DominatorTree Dominators(*Load->getFunction());
    for (User *User : Load->users()) {
      auto *Use = dyn_cast<Instruction>(User);
      if (!Use) {
        UnsupportedPointerUse = true;
        continue;
      }
      for (StoreInst *Write : LaterWrites)
        if (isPotentiallyReachable(Write, Use, nullptr, &Dominators))
          UnsupportedPointerUse = true;
    }
    // Moving payload reloads to selected arms is valid only while the result
    // slot has no alias or write other than its one producer call.
    if (UnsupportedPointerUse) continue;
    bool HasTag = llvm::any_of(Load->users(), [](User *User) {
      auto *Extract = dyn_cast<ExtractValueInst>(User);
      return Extract && Extract->getNumIndices() == 1 &&
             *Extract->idx_begin() == 0;
    });
    if (HasTag) Loads.push_back(Load);
  }
  for (LoadInst *Load : Loads) {
    auto *Struct = cast<StructType>(Load->getType());
    Value *Pointer = Load->getPointerOperand();
    SmallVector<User *, 8> Users(Load->user_begin(), Load->user_end());
    for (User *User : Users) {
      auto *InstructionUser = dyn_cast<Instruction>(User);
      if (!InstructionUser || isa<PHINode>(InstructionUser)) {
        Error = "tagged indirect result has a nonlocal SSA user";
        return false;
      }
      if (auto *Extract = dyn_cast<ExtractValueInst>(InstructionUser);
          Extract && Extract->getNumIndices() == 1 &&
          *Extract->idx_begin() == 0) {
        IRBuilder<> Builder(Extract);
        Value *TagPointer = Builder.CreateStructGEP(Struct, Pointer, 0,
                                                    "call.tag.pointer");
        Type *TagTy = Struct->getElementType(0);
        Value *Tag = Builder.CreateAlignedLoad(
            TagTy, TagPointer, M.getDataLayout().getABITypeAlign(TagTy),
            "call.tag");
        Extract->replaceAllUsesWith(Tag);
        Extract->eraseFromParent();
      } else {
        IRBuilder<> Builder(InstructionUser);
        Value *Reload = Builder.CreateAlignedLoad(
            Struct, Pointer, Load->getAlign(), "call.payload");
        InstructionUser->replaceUsesOfWith(Load, Reload);
      }
    }
    if (!Load->use_empty()) {
      Error = "tagged indirect result retained a pre-branch aggregate use";
      return false;
    }
    SmallVector<Instruction *, 2> LifetimeEnds;
    for (User *User : Pointer->users())
      if (auto *Intrinsic = dyn_cast<IntrinsicInst>(User);
          Intrinsic && Intrinsic->getIntrinsicID() == Intrinsic::lifetime_end)
        LifetimeEnds.push_back(Intrinsic);
    // The selected-arm reloads can live in distinct successor blocks, so no
    // single earlier lifetime.end is valid. Omitting the hint leaves the
    // entry alloca live to function exit and preserves the original SSA value.
    for (Instruction *End : LifetimeEnds) End->eraseFromParent();
    Load->eraseFromParent();
  }
  return true;
}

// LLVM splits a load and store of an aggregate into its scalars. Long inline
// arrays then cost a lot of compile time and code, and returns that share an
// exit join every scalar. Replace a large load by copies of its memory.
class AggregateCopies {
  const DataLayout &DL;
  FunctionAnalysisManager &Analyses;

  struct Plan {
    LoadInst *Load;
    SmallVector<StoreInst *, 2> Stores;
    SmallVector<ExtractValueInst *, 2> Fields;
    // Behind each of these stores the lifetime of the loaded slot ends.
    SmallVector<StoreInst *, 2> Ends;
    IntrinsicInst *End = nullptr;
    // The owner is cleared between the load and the only store.
    StoreInst *Clear = nullptr;
    // These stores write memory which the load does not read.
    SmallPtrSet<StoreInst *, 2> Apart;
  };

  // Every use of the slot of a call result, but the load and one lifetime end,
  // comes before the load in its block. A path to another use then passes the
  // load again, so the slot keeps its value for every store. Uses are followed
  // through field addresses only: any other pointer made from the slot could
  // write to it later.
  static IntrinsicInst *singleResultEnd(LoadInst &Load) {
    auto *Slot = dyn_cast<AllocaInst>(Load.getPointerOperand());
    if (!Slot) return nullptr;
    IntrinsicInst *End = nullptr;
    SmallVector<Value *, 4> Pointers{Slot};
    while (!Pointers.empty())
      for (User *User : Pointers.pop_back_val()->users()) {
        auto *Use = cast<Instruction>(User);
        if (Use == &Load) continue;
        if (Use->getParent() != Load.getParent()) return nullptr;
        if (Use->comesBefore(&Load)) {
          if (isa<GetElementPtrInst>(Use)) Pointers.push_back(Use);
          else if (Use->getType()->isPtrOrPtrVectorTy()) return nullptr;
          continue;
        }
        auto *Marker = dyn_cast<IntrinsicInst>(Use);
        if (End || !Marker || Marker->getIntrinsicID() != Intrinsic::lifetime_end)
          return nullptr;
        End = Marker;
      }
    return End && !PointerMayBeCaptured(Slot, /*ReturnCaptures=*/true) ? End : nullptr;
  }

  // LLVM assumes that a call cannot reach fresh memory which was not passed to
  // it. The end of an arena or a task group releases such memory all the same.
  static bool regionMayEnd(Value *Pointer, Instruction &From, Instruction &To) {
    if (!isNoAliasCall(getUnderlyingObject(Pointer))) return false;
    if (From.getParent() != To.getParent() || !From.comesBefore(&To)) return true;
    return any_of(make_range(From.getIterator(), To.getIterator()), [](Instruction &I) {
      return isa<CallBase>(I) && !isa<IntrinsicInst>(I);
    });
  }

  // Whether the loaded memory still holds the value at the store. Clear
  // receives a store of zero over that memory which must move behind the copy.
  static bool holdsLoadedValue(LoadInst &Load, StoreInst &Store, MemorySSA &Memory,
                               BatchAAResults &Alias, StoreInst *&Clear) {
    if (regionMayEnd(Load.getPointerOperand(), Load, Store)) return false;
    MemoryLocation Source = MemoryLocation::get(&Load);
    MemoryAccess *Write = Memory.getWalker()->getClobberingMemoryAccess(
        Memory.getMemoryAccess(&Store)->getDefiningAccess(), Source, Alias);
    if (Memory.dominates(Write, Memory.getMemoryAccess(&Load))) return true;
    auto *Definition = dyn_cast<MemoryDef>(Write);
    Clear = Definition ? dyn_cast_or_null<StoreInst>(Definition->getMemoryInst()) : nullptr;
    if (!Clear || !Clear->isSimple() || Clear->getParent() != Load.getParent() ||
        Clear->getParent() != Store.getParent() || Clear->comesBefore(&Load) ||
        !isa<ConstantAggregateZero>(Clear->getValueOperand()) ||
        Clear->getValueOperand()->getType() != Load.getType() ||
        Clear->getPointerOperand() != Load.getPointerOperand())
      return false;
    // No write to the owner between the load and the clear, and no use of it
    // between the clear and the store.
    MemoryAccess *Before = Memory.getWalker()->getClobberingMemoryAccess(
        Definition->getDefiningAccess(), Source, Alias);
    if (!Memory.dominates(Before, Memory.getMemoryAccess(&Load))) return false;
    for (Instruction *Next = Clear->getNextNode(); Next != &Store; Next = Next->getNextNode())
      if (!Next->willReturn() || isModOrRefSet(Alias.getModRefInfo(Next, Source)))
        return false;
    return !isModOrRefSet(Alias.getModRefInfo(&Store, Source));
  }

  static void findEnds(Plan &P) {
    SmallPtrSet<BasicBlock *, 1> Again{P.Load->getParent()};
    for (StoreInst *Store : P.Stores) {
      bool Last = none_of(P.Stores, [&](StoreInst *Other) {
        if (Store->getParent() == Other->getParent() && Store->comesBefore(Other))
          return true;
        return any_of(successors(Store->getParent()), [&](BasicBlock *Next) {
          return !Again.contains(Next) &&
                 isPotentiallyReachable(&Next->front(), Other, &Again);
        });
      });
      if (Last) P.Ends.push_back(Store);
    }
  }

  bool plan(LoadInst &Load, Plan &P) {
    P.Load = &Load;
    for (User *User : Load.users()) {
      if (auto *Store = dyn_cast<StoreInst>(User); Store && Store->isSimple())
        P.Stores.push_back(Store);
      else if (auto *Field = dyn_cast<ExtractValueInst>(User);
               Field && !isLarge(Field->getType()))
        P.Fields.push_back(Field);
      else
        return false;
    }
    if (P.Stores.empty()) return false;
    if ((P.End = singleResultEnd(Load))) {
      findEnds(P);
      return true;
    }
    Function &F = *Load.getFunction();
    MemorySSA &Memory = Analyses.getResult<MemorySSAAnalysis>(F).getMSSA();
    BatchAAResults Alias(Analyses.getResult<AAManager>(F));
    return all_of(P.Stores, [&](StoreInst *Store) {
      StoreInst *Clear = nullptr;
      if (!holdsLoadedValue(Load, *Store, Memory, Alias, Clear)) return false;
      if (Clear && P.Stores.size() != 1) return false;
      P.Clear = Clear;
      return true;
    });
  }

  // A fresh array which is not yet known elsewhere lies apart from any other.
  void findApart(Function &F, std::vector<Plan> &Plans) {
    EarliestEscapeAnalysis Escapes(Analyses.getResult<DominatorTreeAnalysis>(F));
    BatchAAResults Alias(Analyses.getResult<AAManager>(F), &Escapes);
    for (Plan &P : Plans)
      for (StoreInst *Store : P.Stores)
        if (Alias.isNoAlias(MemoryLocation::get(Store), MemoryLocation::get(P.Load)))
          P.Apart.insert(Store);
  }

  void apply(Plan &P) {
    LoadInst &Load = *P.Load;
    Value *From = Load.getPointerOperand();
    TypeSize Size = DL.getTypeStoreSize(Load.getType());
    for (ExtractValueInst *Field : P.Fields) {
      IRBuilder<> Builder(&Load);
      SmallVector<Value *, 4> Path{Builder.getInt32(0)};
      for (unsigned Index : Field->indices()) Path.push_back(Builder.getInt32(Index));
      uint64_t Offset = DL.getIndexedOffsetInType(Load.getType(), Path);
      auto *Value = Builder.CreateAlignedLoad(
          Field->getType(), Builder.CreateInBoundsGEP(Load.getType(), From, Path),
          commonAlignment(Load.getAlign(), Offset));
      Value->takeName(Field);
      Field->replaceAllUsesWith(Value);
      Field->eraseFromParent();
    }
    auto Whole = [&](Value *Pointer) {
      auto *Slot = dyn_cast<AllocaInst>(Pointer);
      return Slot && Slot->getAllocatedType() == Load.getType() &&
             !Slot->isArrayAllocation();
    };
    for (StoreInst *Store : P.Stores) {
      Value *To = Store->getPointerOperand();
      if (P.Clear) P.Clear->moveAfter(Store);
      if (is_contained(P.Ends, Store)) P.End->clone()->insertAfter(Store->getIterator());
      IRBuilder<> Builder(Store);
      // Nothing can overlap part of a slot that the copy covers. Any other
      // pair may overlap, as the load and store pair allowed. LLVM makes one
      // copy of a loop of copies, but not of moves.
      if (Whole(To) || Whole(From) || P.Apart.contains(Store))
        Builder.CreateMemCpy(To, Store->getAlign(), From, Load.getAlign(), Size);
      else
        Builder.CreateMemMove(To, Store->getAlign(), From, Load.getAlign(), Size);
      Store->eraseFromParent();
    }
    if (P.End) P.End->eraseFromParent();
    Load.eraseFromParent();
  }

  bool isLarge(Type *Ty) const {
    if (!Ty->isAggregateType()) return false;
    TypeSize Size = DL.getTypeStoreSize(Ty);
    return !Size.isScalable() && Size.getFixedValue() > 64;
  }

  // How many loads LLVM makes of one of the value.
  static uint64_t scalars(Type *Ty) {
    if (auto *Array = dyn_cast<ArrayType>(Ty))
      return Array->getNumElements() * scalars(Array->getElementType());
    auto *Struct = dyn_cast<StructType>(Ty);
    if (!Struct) return 1;
    uint64_t Count = 0;
    for (Type *Field : Struct->elements()) Count += scalars(Field);
    return Count;
  }

  // A small record with many fields is copied in fewer and wider registers too.
  // A slot keeps its scalars, which LLVM takes apart to remove it.
  bool isManyFields(const LoadInst &Load) const {
    Type *Ty = Load.getType();
    TypeSize Size = DL.getTypeStoreSize(Ty);
    auto InSlot = [](const Value *Pointer) { return isa<AllocaInst>(getUnderlyingObject(Pointer)); };
    return Ty->isStructTy() && !Size.isScalable() &&
           scalars(Ty) > 2 * divideCeil(Size.getFixedValue(), 16) &&
           !InSlot(Load.getPointerOperand()) && none_of(Load.users(), [&](const User *User) {
             auto *Store = dyn_cast<StoreInst>(User);
             return Store && InSlot(Store->getPointerOperand());
           });
  }

  // A cleanup pair hides the value that its return stores.
  void unpackPairs(Function &F) {
    for (BasicBlock &B : F) for (Instruction &I : make_early_inc_range(B)) {
      auto *Extract = dyn_cast<ExtractValueInst>(&I);
      if (!Extract || !isLarge(Extract->getAggregateOperand()->getType())) continue;
      Value *Pair = Extract->getAggregateOperand();
      if (Value *Inserted = FindInsertedValue(Pair, Extract->getIndices())) {
        Extract->replaceAllUsesWith(Inserted);
        Extract->eraseFromParent();
        RecursivelyDeleteTriviallyDeadInstructions(Pair);
      }
    }
  }

  // The uses of a slot but its address computations and lifetime markers.
  struct SlotUses {
    SmallVector<Instruction *, 4> Accesses;
    SmallVector<Instruction *, 2> Markers;
    SmallVector<Instruction *, 4> Addresses;
  };

  static bool collectUses(AllocaInst &Slot, SlotUses &Uses) {
    SmallVector<Value *, 4> Pointers{&Slot};
    while (!Pointers.empty()) {
      Value *Pointer = Pointers.pop_back_val();
      for (Use &U : Pointer->uses()) {
        auto *I = cast<Instruction>(U.getUser());
        if (isa<GetElementPtrInst>(I)) {
          Uses.Addresses.push_back(I);
          Pointers.push_back(I);
        } else if (auto *Marker = dyn_cast<IntrinsicInst>(I); Marker && Marker->isLifetimeStartOrEnd()) {
          Uses.Markers.push_back(I);
        } else if (auto *Load = dyn_cast<LoadInst>(I); Load && Load->isSimple()) {
          Uses.Accesses.push_back(I);
        } else if (auto *Store = dyn_cast<StoreInst>(I);
                   Store && Store->isSimple() && U.getOperandNo() == 1) {
          Uses.Accesses.push_back(I);
        } else if (auto *Copy = dyn_cast<MemTransferInst>(I);
                   Copy && !Copy->isVolatile() && U.getOperandNo() < 2) {
          Uses.Accesses.push_back(I);
        } else {
          return false;
        }
      }
    }
    return true;
  }

  // The slot when the copy reads (Operand 1) or writes (Operand 0) all of it.
  AllocaInst *wholeSlot(MemTransferInst &Copy, unsigned Operand) const {
    auto *Slot = dyn_cast<AllocaInst>(Copy.getArgOperand(Operand));
    auto *Size = dyn_cast<ConstantInt>(Copy.getLength());
    if (!Slot || !Size || Copy.isVolatile() || !Slot->isStaticAlloca()) return nullptr;
    auto Allocated = Slot->getAllocationSize(DL);
    if (!Allocated || Allocated->isScalable() || Allocated->getFixedValue() != Size->getZExtValue())
      return nullptr;
    Align Other = (Operand ? Copy.getDestAlign() : Copy.getSourceAlign()).valueOrOne();
    return Other >= Slot->getAlign() ? Slot : nullptr;
  }

  static void replaceSlot(AllocaInst &Slot, SlotUses &Uses, MemTransferInst &Copy, Value *With) {
    for (Instruction *Marker : Uses.Markers) Marker->eraseFromParent();
    Copy.eraseFromParent();
    Slot.replaceAllUsesWith(With);
    Slot.eraseFromParent();
  }

  // Make addresses inside a slot or argument available before the instruction.
  static bool hoistAddress(Value *Address, Instruction &Before) {
    SmallVector<GetElementPtrInst *, 4> Chain;
    while (auto *Next = dyn_cast<GetElementPtrInst>(Address)) {
      if (!Next->hasAllConstantIndices()) return false;
      if (Next->getParent() == Before.getParent() && Before.comesBefore(Next))
        Chain.push_back(Next);
      Address = Next->getPointerOperand();
    }
    auto *Slot = dyn_cast<AllocaInst>(Address);
    if (!isa<Argument>(Address) && !(Slot && Slot->isStaticAlloca())) return false;
    for (GetElementPtrInst *Next : reverse(Chain)) Next->moveBefore(Before.getIterator());
    return true;
  }

  // A value which is put together in a slot and then copied as a whole can be
  // put together in the destination. Bytes that were never written keep the
  // contents of the destination: they are the unobservable inactive storage.
  bool buildInPlace(MemTransferInst &Copy, AAResults &Alias) {
    AllocaInst *Slot = wholeSlot(Copy, 1);
    if (!Slot || Copy.getRawDest() == Slot) return false;
    SlotUses Uses;
    if (!collectUses(*Slot, Uses)) return false;
    Instruction *First = &Copy;
    auto InBlock = [&](Instruction *I) {
      if (I->getParent() != Copy.getParent() || Copy.comesBefore(I)) return false;
      if (I->comesBefore(First)) First = I;
      return true;
    };
    if (!all_of(Uses.Addresses, InBlock)) return false;
    for (Instruction *I : Uses.Accesses) {
      if (!InBlock(I)) return false;
      if (I == &Copy) continue;
      if (isa<LoadInst>(I)) return false;
      if (auto *Other = dyn_cast<MemTransferInst>(I))
        if (getUnderlyingObject(Other->getRawSource()) == Slot) return false;
    }
    MemoryLocation Target = MemoryLocation::getForDest(&Copy);
    for (Instruction &I : make_range(First->getIterator(), Copy.getIterator())) {
      if (isa<CallBase>(I) && !isa<IntrinsicInst>(I)) return false;
      if (!isGuaranteedToTransferExecutionToSuccessor(&I) ||
          isModOrRefSet(Alias.getModRefInfo(&I, Target)))
        return false;
    }
    if (!hoistAddress(Copy.getRawDest(), *First)) return false;
    replaceSlot(*Slot, Uses, Copy, Copy.getRawDest());
    return true;
  }

  // The memory state in front of an instruction. The access of a load skips the
  // writes which do not concern that load, so it does not answer this.
  static MemoryAccess *stateBefore(Instruction &I, MemorySSA &Memory, DominatorTree &Dominators) {
    BasicBlock *B = I.getParent();
    if (auto *Accesses = Memory.getBlockDefs(B))
      for (const MemoryAccess &Access : reverse(*Accesses)) {
        auto *Write = dyn_cast<MemoryDef>(&Access);
        if (!Write || Write->getMemoryInst()->comesBefore(&I))
          return const_cast<MemoryAccess *>(&Access);
      }
    for (auto *Node = Dominators.getNode(B)->getIDom(); Node; Node = Node->getIDom())
      if (auto *Accesses = Memory.getBlockDefs(Node->getBlock()))
        return const_cast<MemoryAccess *>(&Accesses->back());
    return Memory.getLiveOnEntryDef();
  }

  // A slot which only holds a copy for reading is not needed while the original
  // keeps its value.
  bool readsOriginal(MemTransferInst &Copy, AllocaInst &Slot, SlotUses &Uses, MemorySSA &Memory,
                     DominatorTree &Dominators, BatchAAResults &Alias) {
    if (!collectUses(Slot, Uses)) return false;
    MemoryLocation Source = MemoryLocation::getForSource(&Copy);
    return all_of(Uses.Accesses, [&](Instruction *I) {
      if (I == &Copy) return true;
      if (isa<StoreInst>(I) || !Dominators.isReachableFromEntry(I->getParent()) ||
          !Dominators.dominates(&Copy, I))
        return false;
      if (auto *Other = dyn_cast<MemTransferInst>(I))
        if (getUnderlyingObject(Other->getRawDest()) == &Slot) return false;
      if (regionMayEnd(Copy.getRawSource(), Copy, *I)) return false;
      MemoryAccess *Write = Memory.getWalker()->getClobberingMemoryAccess(
          stateBefore(*I, Memory, Dominators), Source, Alias);
      return Memory.dominates(Write, Memory.getMemoryAccess(&Copy));
    });
  }

  bool readOriginals(Function &F) {
    struct Replacement { MemTransferInst *Copy; AllocaInst *Slot; SlotUses Uses; };
    std::vector<Replacement> Found;
    SmallPtrSet<Value *, 8> Replaced, Read;
    MemorySSA *Memory = nullptr;
    std::optional<BatchAAResults> Alias;
    for (BasicBlock &B : F) for (Instruction &I : B) {
      auto *Copy = dyn_cast<MemTransferInst>(&I);
      AllocaInst *Slot = Copy ? wholeSlot(*Copy, 0) : nullptr;
      if (!Slot) continue;
      // Each decision is about the memory as it is, so a chain takes turns.
      Value *Root = getUnderlyingObject(Copy->getRawSource());
      if (Root == Slot || Replaced.contains(Root) || Read.contains(Slot) || Replaced.contains(Slot))
        continue;
      if (!Memory) {
        Memory = &Analyses.getResult<MemorySSAAnalysis>(F).getMSSA();
        Alias.emplace(Analyses.getResult<AAManager>(F));
      }
      Replacement R{Copy, Slot, {}};
      if (!readsOriginal(*Copy, *Slot, R.Uses, *Memory,
                         Analyses.getResult<DominatorTreeAnalysis>(F), *Alias))
        continue;
      Replaced.insert(Slot);
      Read.insert(Root);
      Found.push_back(std::move(R));
    }
    for (Replacement &R : Found) {
      // The slot overlapped nothing. The original may overlap what is written from it.
      for (Instruction *I : R.Uses.Accesses)
        if (auto *Out = dyn_cast<MemCpyInst>(I); Out && Out != R.Copy)
          Out->setCalledFunction(Intrinsic::getOrInsertDeclaration(
              F.getParent(), Intrinsic::memmove,
              {Out->getRawDest()->getType(), Out->getRawSource()->getType(),
               Out->getLength()->getType()}));
      replaceSlot(*R.Slot, R.Uses, *R.Copy, R.Copy->getRawSource());
    }
    if (!Found.empty()) Analyses.invalidate(F, PreservedAnalyses::none());
    return !Found.empty();
  }

  void removeSlots(Function &F) {
    std::vector<MemTransferInst *> Copies;
    for (BasicBlock &B : F) for (Instruction &I : B)
      if (auto *Copy = dyn_cast<MemTransferInst>(&I)) Copies.push_back(Copy);
    bool Changed = false;
    for (MemTransferInst *Copy : Copies)
      Changed |= buildInPlace(*Copy, Analyses.getResult<AAManager>(F));
    if (Changed) Analyses.invalidate(F, PreservedAnalyses::none());
    for (unsigned Round = 0; Round < 4 && readOriginals(F); ++Round) {}
  }

  static bool isByteStorage(Type *Ty) {
    if (auto *Struct = dyn_cast<StructType>(Ty))
      return all_of(Struct->elements(), isByteStorage);
    if (auto *Array = dyn_cast<ArrayType>(Ty))
      return Array->getNumElements() == 0 || isByteStorage(Array->getElementType());
    return Ty->getScalarType()->isIntegerTy(8);
  }

  // Tagged construction freezes the tag and the storage of the complete value,
  // so that a value in registers has no undefined lane. Memory needs no such
  // guarantee: inactive bytes and padding are never read, and in byte storage
  // an undefined byte cannot reach its neighbours. Store the unfrozen value.
  void storeUnfrozen(Function &F) {
    for (BasicBlock &B : F) for (Instruction &I : make_early_inc_range(B)) {
      auto *Store = dyn_cast<StoreInst>(&I);
      auto *Value = Store ? dyn_cast<InsertValueInst>(Store->getValueOperand()) : nullptr;
      if (!Value || !Store->isSimple() || !Value->hasOneUse() || !isLarge(Value->getType()))
        continue;
      auto *Ty = dyn_cast<StructType>(Value->getType());
      if (!Ty || Ty->getNumElements() != 2 || !Ty->getElementType(0)->isIntegerTy() ||
          !isByteStorage(Ty->getElementType(1)))
        continue;
      auto *Tag = dyn_cast_or_null<FreezeInst>(FindInsertedValue(Value, {0}));
      auto *Storage = dyn_cast_or_null<FreezeInst>(FindInsertedValue(Value, {1}));
      if (!Tag || !Storage) continue;
      if (isa<PoisonValue>(Storage->getOperand(0))) {
        IRBuilder<> Builder(Store);
        Builder.CreateAlignedStore(Tag, Store->getPointerOperand(), Store->getAlign());
        Store->eraseFromParent();
      } else {
        auto Field = [](FreezeInst *Frozen, unsigned Index) -> llvm::Value * {
          auto *Extract = dyn_cast<ExtractValueInst>(Frozen->getOperand(0));
          return Extract && Extract->getIndices() == ArrayRef(Index)
                     ? Extract->getAggregateOperand() : nullptr;
        };
        llvm::Value *Whole = Field(Tag, 0);
        if (!Whole || Whole != Field(Storage, 1) || Whole->getType() != Ty) continue;
        Store->setOperand(0, Whole);
      }
      RecursivelyDeleteTriviallyDeadInstructions(Value);
    }
  }

  // A store of zeros is split into one for each scalar, and those of a record of
  // kilobytes take longer than all else. Up to 256 bytes a block is no smaller
  // and may be larger. This comes last, since the steps above look for the stores.
  void clearAsBlocks(Function &F) {
    for (BasicBlock &B : F) for (Instruction &I : make_early_inc_range(B)) {
      auto *Store = dyn_cast<StoreInst>(&I);
      if (!Store || !Store->isSimple()) continue;
      Value *Zero = Store->getValueOperand();
      if (!isa<ConstantAggregateZero>(Zero) || !Zero->getType()->isAggregateType()) continue;
      TypeSize Size = DL.getTypeStoreSize(Zero->getType());
      if (Size.isScalable() || Size.getFixedValue() <= 256) continue;
      IRBuilder<> Builder(Store);
      Builder.CreateMemSet(Store->getPointerOperand(), Builder.getInt8(0), Size, Store->getAlign());
      Store->eraseFromParent();
    }
  }

public:
  AggregateCopies(const DataLayout &DL, FunctionAnalysisManager &Analyses)
      : DL(DL), Analyses(Analyses) {}

  void run(Function &F) {
    unpackPairs(F);
    storeUnfrozen(F);
    // Every decision is about the original accesses. A copy reads and writes
    // what its load and store did, so the decisions stay independent.
    std::vector<Plan> Plans;
    SmallPtrSet<StoreInst *, 8> Cleared;
    for (BasicBlock &B : F) for (Instruction &I : B) {
      auto *Load = dyn_cast<LoadInst>(&I);
      if (!Load || !Load->isSimple() || !(isLarge(Load->getType()) || isManyFields(*Load)))
        continue;
      Plan P;
      if (plan(*Load, P) && (!P.Clear || Cleared.insert(P.Clear).second))
        Plans.push_back(std::move(P));
    }
    if (!Plans.empty()) {
      findApart(F, Plans);
      for (Plan &P : Plans) apply(P);
    }
    if (!Plans.empty()) Analyses.invalidate(F, PreservedAnalyses::none());
    removeSlots(F);
    clearAsBlocks(F);
  }
};

void copyLargeAggregates(Module &M, TargetMachine &TM) {
  PassBuilder Builder(&TM);
  FunctionAnalysisManager Functions;
  Builder.registerFunctionAnalyses(Functions);
  ModuleAnalysisManager Modules;
  Functions.registerPass([&] { return ModuleAnalysisManagerFunctionProxy(Modules); });
  AggregateCopies Copies(M.getDataLayout(), Functions);
  for (Function &F : M) {
    if (F.isDeclaration()) continue;
    Copies.run(F);
    Functions.clear(F, F.getName());
  }
}

bool normalize(Module &M, Classifier &Classify, ArrayRef<LLVMValueRef> Owned,
               std::string &Error) {
  SmallPtrSet<Function *, 32> Selected;
  for (auto Ref : Owned) {
    auto *F = Ref ? dyn_cast<Function>(unwrap(Ref)) : nullptr;
    if (!F || F->getParent() != &M) {
      Error = "return owner is not a function in this module"; return false;
    }
    Selected.insert(F);
  }
  std::vector<FunctionPlan> Functions;
  std::vector<CallPlan> Calls;
  std::vector<CleanupFunctionPlan> CleanupFunctions;
  std::vector<CleanupCallPlan> CleanupCalls;
  DenseMap<Function *, size_t> Index;
  DenseMap<Function *, size_t> CleanupIndex;
  // Signatures and edges are classified and refused before anything changes. Some
  // uses are found later, and the module is then refused half rewritten. The
  // classifier's machine functions belong to its own scratch module.
  {
    for (Function &F : M) {
      if (!Selected.contains(&F)) continue;
      StructType *Pair = cleanupPair(F.getFunctionType(), F.getAttributes());
      std::optional<ResultLayout> L;
      if (!Classify.classify(F.getFunctionType(), F.getCallingConv(),
                             F.getAttributes(), F, L, Error)) return false;
      if (Pair) {
        if (!L) continue;
        Type *ValueTy = Pair->getElementType(0);
        auto ValueLayout = storageLayout(ValueTy, M.getDataLayout(), Error);
        if (!ValueLayout) return false;
        auto *ValueFT = FunctionType::get(ValueTy,
                                          F.getFunctionType()->params(), false);
        std::optional<ResultLayout> ValueIndirect;
        if (!Classify.classify(ValueFT, F.getCallingConv(), F.getAttributes(),
                               F, ValueIndirect, Error)) return false;
        CleanupIndex[&F] = CleanupFunctions.size();
        CleanupFunctions.push_back(CleanupFunctionPlan{
            &F, Pair, *L, *ValueLayout, ValueIndirect.has_value()});
        continue;
      }
      if (L) {
        Index[&F] = Functions.size();
        Functions.push_back(FunctionPlan{&F, *L});
      }
    }
    for (Function &F : M) for (BasicBlock &B : F) for (Instruction &I : B) {
      auto *CB = dyn_cast<CallBase>(&I);
      if (!CB) continue;
      Function *Callee = CB->getCalledFunction();
      if (!(Callee && Selected.contains(Callee)) &&
          !CB->hasFnAttr(OwnedCall) && !CB->hasFnAttr(NativeCall)) continue;
      AttributeList EffectiveAttrs = CB->getAttributes();
      if (Callee && Callee->hasFnAttribute(CleanupCall))
        EffectiveAttrs = EffectiveAttrs.addFnAttribute(M.getContext(), CleanupCall);
      StructType *Pair = cleanupPair(CB->getFunctionType(), EffectiveAttrs);
      std::optional<ResultLayout> L;
      if (!Classify.classify(CB->getFunctionType(), CB->getCallingConv(),
                             EffectiveAttrs, F, L, Error)) return false;
      if (Pair) {
        if (Callee && Selected.contains(Callee) &&
            (L.has_value() != CleanupIndex.contains(Callee))) {
          Error = "caller and callee disagree on cleanup transport"; return false;
        }
        if (!L) continue;
        auto *Call = dyn_cast<CallInst>(CB);
        if (!Call || Call->isMustTailCall() || Call->hasOperandBundles()) {
          Error = "unsupported split cleanup call edge"; return false;
        }
        Type *ValueTy = Pair->getElementType(0);
        auto ValueLayout = storageLayout(ValueTy, M.getDataLayout(), Error);
        if (!ValueLayout) return false;
        auto *ValueFT = FunctionType::get(ValueTy,
                                           CB->getFunctionType()->params(), false);
        std::optional<ResultLayout> ValueIndirect;
        if (!Classify.classify(ValueFT, CB->getCallingConv(), EffectiveAttrs,
                               F, ValueIndirect, Error)) return false;
        if (Callee && CleanupIndex.contains(Callee) &&
            ValueIndirect.has_value() !=
                CleanupFunctions[CleanupIndex[Callee]].ValueIndirect) {
          Error = "caller and callee disagree on cleanup value transport";
          return false;
        }
        CleanupCalls.push_back(CleanupCallPlan{
            Call, Pair, *L, *ValueLayout, ValueIndirect.has_value(),
            !CB->hasFnAttr(NativeCall),
            ValueIndirect ? cleanupMaterializingStore(*Call, *ValueLayout)
                          : nullptr});
        continue;
      }
      if (Callee && Selected.contains(Callee) &&
          (L.has_value() != Index.contains(Callee))) {
        Error = "caller and callee disagree on return transport"; return false;
      }
      if (!L) continue;
      auto *Call = dyn_cast<CallInst>(CB);
      if (!Call || Call->isMustTailCall() || Call->hasOperandBundles()) {
        Error = "unsupported indirect return call edge"; return false;
      }
      bool ProgramOwned = !CB->hasFnAttr(NativeCall);
      Calls.push_back(CallPlan{Call, *L,
          ProgramOwned ? materializingStore(*Call, *L) : nullptr, ProgramOwned});
    }
  }
  for (auto &P : CleanupFunctions) {
    Function &Old = *P.Old;
    auto *New = Function::Create(
        cleanupType(Old.getFunctionType(), P.ValueLayout, P.ValueIndirect),
        Old.getLinkage(), Old.getAddressSpace(), "", &M);
    New->copyAttributesFrom(&Old);
    New->setAttributes(cleanupAttributes(
        M.getContext(), Old.getAttributes(), Old.arg_size(), P.ValueLayout,
        P.ValueIndirect));
    New->copyMetadata(&Old, 0);
    New->takeName(&Old);
    unsigned Hidden = P.ValueIndirect ? 2 : 1;
    if (P.ValueIndirect) New->getArg(0)->setName("result.destination");
    New->getArg(Hidden - 1)->setName("cleanup.destination");
    auto NewArg = New->arg_begin();
    std::advance(NewArg, Hidden);
    for (Argument &Arg : Old.args()) {
      NewArg->takeName(&Arg);
      Arg.replaceAllUsesWith(&*NewArg++);
    }
    New->splice(New->end(), &Old);
    for (BasicBlock &B : *New) {
      auto *Ret = dyn_cast<ReturnInst>(B.getTerminator());
      if (!Ret) continue;
      Value *Pair = Ret->getReturnValue();
      if (!Pair) { Error = "cleanup return omitted its pair"; return false; }
      std::optional<FreshReturnPlan> Fresh =
          P.ValueIndirect ? freshCleanupReturn(Pair, P.ValueLayout)
                          : std::nullopt;
      IRBuilder<> Builder(Ret);
      Builder.SetCurrentDebugLocation(Ret->getDebugLoc());
      Value *ValuePart = Fresh ? nullptr
                               : Builder.CreateExtractValue(Pair, 0,
                                                            "return.value");
      Value *CleanupBit = Builder.CreateExtractValue(Pair, 1, "return.cleanup");
      Value *CleanupByte = Builder.CreateZExt(CleanupBit,
                                              Type::getInt8Ty(M.getContext()),
                                              "return.cleanup.byte");
      Builder.CreateAlignedStore(CleanupByte, New->getArg(Hidden - 1), Align(1));
      if (P.ValueIndirect) {
        if (Fresh)
          forwardFreshReturn(*Fresh, New->getArg(0));
        else
          Builder.CreateAlignedStore(ValuePart, New->getArg(0),
                                     P.ValueLayout.Alignment);
        Builder.CreateRetVoid();
      } else {
        Builder.CreateRet(ValuePart);
      }
      Ret->eraseFromParent();
    }
    P.Replacement = New;
  }
  for (auto &P : Functions) {
    Function &Old = *P.Old;
    auto *New = Function::Create(indirectType(Old.getFunctionType(), P.Layout),
                                 Old.getLinkage(), Old.getAddressSpace(), "", &M);
    New->copyAttributesFrom(&Old);
    New->setAttributes(indirectAttributes(M.getContext(), Old.getAttributes(),
                                          Old.arg_size(), P.Layout));
    New->copyMetadata(&Old, 0);
    New->takeName(&Old);
    auto NewArg = New->arg_begin();
    NewArg->setName("result.destination");
    ++NewArg;
    for (Argument &Arg : Old.args()) {
      NewArg->takeName(&Arg);
      Arg.replaceAllUsesWith(&*NewArg++);
    }
    New->splice(New->end(), &Old);
    for (BasicBlock &B : *New) {
      if (auto *Ret = dyn_cast<ReturnInst>(B.getTerminator())) {
        IRBuilder<> Builder(Ret);
        Builder.SetCurrentDebugLocation(Ret->getDebugLoc());
        Builder.CreateAlignedStore(Ret->getReturnValue(), New->getArg(0),
                                    P.Layout.Alignment);
        Builder.CreateRetVoid();
        Ret->eraseFromParent();
      }
    }
    P.Replacement = New;
  }
  for (auto &P : CleanupCalls) {
    CallInst &Old = *P.Old;
    IRBuilder<> Entry(&*Old.getFunction()->getEntryBlock().getFirstInsertionPt());
    auto *CleanupSlot = Entry.CreateAlloca(Type::getInt8Ty(M.getContext()),
                                           P.ValueLayout.AddressSpace, nullptr,
                                           "call.cleanup.storage");
    CleanupSlot->setAlignment(Align(1));
    AllocaInst *OwnedValueSlot = nullptr;
    Value *ValueSlot = P.Materialize ? P.Materialize->getPointerOperand() : nullptr;
    if (P.ValueIndirect && !ValueSlot) {
      ValueSlot = Entry.CreateAlloca(P.ValueLayout.Ty,
                                     P.ValueLayout.AddressSpace, nullptr,
                                     "call.value.storage");
      OwnedValueSlot = cast<AllocaInst>(ValueSlot);
      OwnedValueSlot->setAlignment(P.ValueLayout.Alignment);
    }
    IRBuilder<> Builder(&Old);
    Builder.SetCurrentDebugLocation(Old.getDebugLoc());
    if (P.ProgramOwned) {
      Builder.CreateLifetimeStart(CleanupSlot);
      if (OwnedValueSlot) Builder.CreateLifetimeStart(OwnedValueSlot);
    }
    SmallVector<Value *, 8> Args;
    if (ValueSlot) Args.push_back(ValueSlot);
    Args.push_back(CleanupSlot);
    for (Use &Arg : Old.args()) Args.push_back(Arg.get());
    Value *Target = Old.getCalledOperand();
    if (auto It = CleanupIndex.find(Old.getCalledFunction());
        It != CleanupIndex.end())
      Target = CleanupFunctions[It->second].Replacement;
    auto *Call = Builder.CreateCall(
        cleanupType(Old.getFunctionType(), P.ValueLayout, P.ValueIndirect),
        Target, Args);
    Call->setCallingConv(Old.getCallingConv());
    Call->setAttributes(cleanupAttributes(
        M.getContext(), Old.getAttributes(), Old.arg_size(), P.ValueLayout,
        P.ValueIndirect, P.ProgramOwned));
    Call->setDebugLoc(Old.getDebugLoc());
    Value *CleanupByte = Builder.CreateAlignedLoad(Type::getInt8Ty(M.getContext()),
                                                   CleanupSlot, Align(1),
                                                   "call.cleanup.byte");
    Value *CleanupBit = Builder.CreateTrunc(CleanupByte,
                                            Type::getInt1Ty(M.getContext()),
                                            "call.cleanup.bit");
    if (P.Materialize) {
      auto *ValueExtract = cast<ExtractValueInst>(P.Materialize->getValueOperand());
      P.Materialize->eraseFromParent();
      SmallVector<Instruction *, 2> LifetimeEnds;
      for (User *User : ValueSlot->users())
        if (auto *Intrinsic = dyn_cast<IntrinsicInst>(User);
            Intrinsic && Intrinsic->getIntrinsicID() == Intrinsic::lifetime_end)
          LifetimeEnds.push_back(Intrinsic);
      for (Instruction *End : LifetimeEnds) End->eraseFromParent();
      SmallVector<User *, 8> ValueUsers(ValueExtract->user_begin(),
                                        ValueExtract->user_end());
      for (User *User : ValueUsers) {
        auto *InstructionUser = dyn_cast<Instruction>(User);
        if (!InstructionUser || isa<PHINode>(InstructionUser)) {
          Error = "materialized cleanup value has a nonlocal SSA user";
          return false;
        }
        if (auto *Field = dyn_cast<ExtractValueInst>(InstructionUser);
            Field && Field->getNumIndices() == 1 &&
            *Field->idx_begin() == 0 &&
            isa<StructType>(P.ValueLayout.Ty)) {
          IRBuilder<> AtField(Field);
          auto *Struct = cast<StructType>(P.ValueLayout.Ty);
          Value *Pointer = AtField.CreateStructGEP(Struct, ValueSlot, 0,
                                                   "call.tag.pointer");
          Value *Tag = AtField.CreateAlignedLoad(Struct->getElementType(0), Pointer,
                                                 Align(1), "call.tag");
          Field->replaceAllUsesWith(Tag);
          Field->eraseFromParent();
          continue;
        }
        IRBuilder<> AtUse(InstructionUser);
        Value *Reload = AtUse.CreateAlignedLoad(P.ValueLayout.Ty, ValueSlot,
                                                P.ValueLayout.Alignment,
                                                "call.value");
        InstructionUser->replaceUsesOfWith(ValueExtract, Reload);
      }
      if (!ValueExtract->use_empty()) {
        Error = "materialized cleanup value retained an SSA use";
        return false;
      }
      ValueExtract->eraseFromParent();
      SmallVector<ExtractValueInst *, 4> CleanupExtracts;
      for (User *User : Old.users()) {
        auto *Extract = dyn_cast<ExtractValueInst>(User);
        if (!Extract || Extract->getNumIndices() != 1 ||
            *Extract->idx_begin() != 1) {
          Error = "materialized cleanup pair has an unsupported use";
          return false;
        }
        CleanupExtracts.push_back(Extract);
      }
      for (ExtractValueInst *Extract : CleanupExtracts) {
        Extract->replaceAllUsesWith(CleanupBit);
        Extract->eraseFromParent();
      }
    } else {
      Value *ValuePart = P.ValueIndirect
                             ? Builder.CreateAlignedLoad(P.ValueLayout.Ty, ValueSlot,
                                                         P.ValueLayout.Alignment,
                                                         "call.value")
                             : static_cast<Value *>(Call);
      Value *Pair = PoisonValue::get(P.PairTy);
      Pair = Builder.CreateInsertValue(Pair, ValuePart, 0, "call.pair.value");
      Pair = Builder.CreateInsertValue(Pair, CleanupBit, 1, "call.pair.cleanup");
      Old.replaceAllUsesWith(Pair);
    }
    if (P.ProgramOwned) {
      if (OwnedValueSlot) Builder.CreateLifetimeEnd(OwnedValueSlot);
      Builder.CreateLifetimeEnd(CleanupSlot);
    }
    Old.eraseFromParent();
  }
  for (auto &P : Calls) {
    CallInst &Old = *P.Old;
    IRBuilder<> Entry(&*Old.getFunction()->getEntryBlock().getFirstInsertionPt());
    auto *Slot = Entry.CreateAlloca(P.Layout.Ty, P.Layout.AddressSpace, nullptr,
                                    "call.result.storage");
    Slot->setAlignment(P.Layout.Alignment);
    IRBuilder<> Builder(&Old);
    Builder.SetCurrentDebugLocation(Old.getDebugLoc());
    if (P.ProgramOwned) Builder.CreateLifetimeStart(Slot);
    SmallVector<Value *, 8> Args{Slot};
    for (Use &Arg : Old.args()) Args.push_back(Arg.get());
    Value *Target = Old.getCalledOperand();
    if (auto It = Index.find(Old.getCalledFunction()); It != Index.end())
      Target = Functions[It->second].Replacement;
    auto *Call = Builder.CreateCall(indirectType(Old.getFunctionType(), P.Layout),
                                    Target, Args);
    Call->setCallingConv(Old.getCallingConv());
    Call->setAttributes(indirectAttributes(M.getContext(), Old.getAttributes(),
                                           Old.arg_size(), P.Layout, P.ProgramOwned));
    Call->setDebugLoc(Old.getDebugLoc());
    // A result pointer into this frame cannot carry the original tail marker.
    if (P.Materialize) {
      Builder.CreateMemCpy(P.Materialize->getPointerOperand(),
                           P.Materialize->getAlign(), Slot, P.Layout.Alignment,
                           P.Layout.Size);
      P.Materialize->eraseFromParent();
    } else if (!Old.use_empty()) {
      auto *Value = Builder.CreateAlignedLoad(P.Layout.Ty, Slot,
                                               P.Layout.Alignment, "call.result");
      Old.replaceAllUsesWith(Value);
    }
    if (P.ProgramOwned) Builder.CreateLifetimeEnd(Slot);
    Old.eraseFromParent();
  }
  SmallVector<Function *, 32> ParameterOwners;
  // SmallPtrSet iteration follows pointer allocation order. Rewriting parameter owners in that
  // order changes definition order and object bytes across otherwise identical compiler runs.
  for (Function &Candidate : M) {
    Function *F = &Candidate;
    if (!Selected.contains(F)) continue;
    if (!F->hasFnAttribute(ParameterOwner)) continue;
    if (auto It = Index.find(F); It != Index.end())
      ParameterOwners.push_back(Functions[It->second].Replacement);
    else if (auto It = CleanupIndex.find(F); It != CleanupIndex.end())
      ParameterOwners.push_back(CleanupFunctions[It->second].Replacement);
    else
      ParameterOwners.push_back(F);
  }
  for (auto &P : Functions) {
    P.Old->replaceAllUsesWith(P.Replacement);
    P.Old->eraseFromParent();
  }
  for (auto &P : CleanupFunctions) {
    P.Old->replaceAllUsesWith(P.Replacement);
    P.Old->eraseFromParent();
  }
  if (!normalizeParameters(M, Classify, ParameterOwners, Error)) return false;
  if (!splitTaggedResultLoads(M, Error)) return false;
  // Source-owned markers are invocation-local and never enter bitcode/cache.
  for (Function &F : M) for (BasicBlock &B : F) for (Instruction &I : B)
    if (auto *Call = dyn_cast<CallBase>(&I)) {
      Call->removeFnAttr(OwnedCall);
      Call->removeFnAttr(NativeCall);
      Call->removeFnAttr(CleanupCall);
    }
  for (Function &F : M) F.removeFnAttr(CleanupCall);
  for (Function &F : M) F.removeFnAttr(ParameterOwner);
  return true;
}
} // namespace

// Input handles belong to the caller's live LLVM context. Only the error message
// escapes; LLVMDisposeMessage releases it. The caller has verified the module and
// drops it on failure, for a refusal may come when a part is already rewritten.
extern "C" int align_normalize_return_transport(
    LLVMModuleRef MRef, LLVMTargetMachineRef TMRef, const LLVMValueRef *Owned,
    size_t Count, char **ErrorOut) {
  if (!ErrorOut) return 1;
  *ErrorOut = nullptr;
  if (!MRef || !TMRef || (!Owned && Count)) {
    *ErrorOut = LLVMCreateMessage("invalid return transport input"); return 1;
  }
  Module &M = *unwrap(MRef);
  std::string Error;
  raw_string_ostream Stream(Error);
  TargetMachine &TM = *reinterpret_cast<TargetMachine *>(TMRef);
  if (M.getDataLayout() != TM.createDataLayout() ||
      M.getTargetTriple() != TM.getTargetTriple()) {
    *ErrorOut = LLVMCreateMessage("module and target return context disagree"); return 1;
  }
  Classifier Classify(TM, M);
  if (!normalize(M, Classify, ArrayRef<LLVMValueRef>(Owned, Count), Error)) {
    *ErrorOut = LLVMCreateMessage(Error.c_str()); return 1;
  }
  // The copies ask analyses, which need a module that is well-formed.
  Error.clear();
  if (verifyModule(M, &Stream)) {
    *ErrorOut = LLVMCreateMessage(Error.c_str()); return 1;
  }
  copyLargeAggregates(M, TM);
  Error.clear();
  if (verifyModule(M, &Stream)) {
    *ErrorOut = LLVMCreateMessage(Error.c_str()); return 1;
  }
  return 0;
}
