use crate::hir::{self, Block, Expr, ExprKind, MatchArm, Stage, StageKind, Stmt, TemplatePart};

/// Conservative producer ceiling for one checked-HIR function body:
/// `2 * (parser MAX_EXPR_DEPTH + 1) + 1 == 259`.
pub const MAX_CHECKED_HIR_DEPTH: usize = 259;

#[derive(Clone, Copy)]
pub(crate) enum BodyRecord<'a> {
    Block(&'a Block),
    BlockExit {
        id: usize,
    },
    Stmt(&'a Stmt),
    StmtExit {
        stmt: &'a Stmt,
        id: usize,
    },
    Expr(&'a Expr),
    ExprExit {
        expression: &'a Expr,
        id: usize,
        children_completed: bool,
    },
    MatchArm {
        scrutinee: &'a Expr,
        arm: &'a MatchArm,
    },
    MatchArmExit {
        id: usize,
    },
    Stage(&'a Stage),
    StageExit {
        id: usize,
    },
    TemplatePart(&'a TemplatePart),
    TemplatePartExit {
        id: usize,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum CloneEvent<'a> {
    RecordEnter { id: usize, record: BodyRecord<'a> },
    RecordExit { id: usize },
}

/// Statement and expression boundaries in a checked function body.
#[derive(Clone, Copy)]
pub enum BodyEvent<'a> {
    StmtEnter(&'a Stmt),
    StmtExit(&'a Stmt),
    ExprEnter(&'a Expr),
    ExprExit {
        expression: &'a Expr,
        children_completed: bool,
    },
    MatchArmEnter {
        scrutinee: &'a Expr,
        arm: &'a MatchArm,
    },
}

/// Whether control certainly never reaches the end of a record, without using the process stack.
///
/// What a record always evaluates stands in one list, for one of it which leaves is enough. Only the
/// arms of an `if` or a `match` are alternatives, which have to leave all. The list of an arm begins
/// behind that of the code around it.
pub(crate) fn record_diverges(root: BodyRecord<'_>) -> bool {
    struct Alternatives<'a> {
        els: Option<&'a Block>,
        arms: &'a [MatchArm],
        start: usize,
    }

    let mut record = root;
    let mut work = Vec::new();
    let mut open = Vec::<Alternatives<'_>>::new();
    loop {
        let leaves = match record {
            // `return` leaves the function and `break` the loop.
            BodyRecord::Stmt(Stmt::Return(_) | Stmt::Break { .. }) => true,
            BodyRecord::Expr(expression) => match &expression.kind {
                ExprKind::If { cond, then, els } => {
                    work.push((BodyRecord::Expr(cond), 0));
                    open.push(Alternatives { els: Some(els), arms: &[], start: work.len() });
                    work.push((BodyRecord::Block(then), 0));
                    false
                }
                ExprKind::Match { scrutinee, arms, .. } if !arms.is_empty() => {
                    work.push((BodyRecord::Expr(scrutinee), 0));
                    open.push(Alternatives { els: None, arms: &arms[1..], start: work.len() });
                    work.push((BodyRecord::Expr(&arms[0].body), 0));
                    false
                }
                // A loop with no `break` never yields and control never reaches past it.
                ExprKind::Loop { diverges, .. } => *diverges,
                // Unit-typed only because Align has no Never type.
                ExprKind::ProcessExit { .. } | ExprKind::ProcessAbort => true,
                // The other operand is conditional.
                ExprKind::Binary {
                    op: align_ast::BinOp::And | align_ast::BinOp::Or,
                    lhs: first,
                    ..
                }
                | ExprKind::ElseUnwrap { opt: first, .. } => {
                    work.push((BodyRecord::Expr(first), 0));
                    false
                }
                // Every other child is evaluated. This is what makes a wrapper such as
                // `id(loop {})`, a template hole or a capture of a pipeline leave.
                _ => {
                    push_children(record, 0, &mut work);
                    false
                }
            },
            _ => {
                push_children(record, 0, &mut work);
                false
            }
        };
        if leaves {
            // This decides its list, and the last arm of an expression the list around it.
            loop {
                let Some(alternatives) = open.last_mut() else { return true };
                work.truncate(alternatives.start);
                if let Some(els) = alternatives.els.take() {
                    work.push((BodyRecord::Block(els), 0));
                    break;
                }
                if let Some((arm, rest)) = alternatives.arms.split_first() {
                    alternatives.arms = rest;
                    work.push((BodyRecord::Expr(&arm.body), 0));
                    break;
                }
                open.pop();
            }
        }
        // An arm of which nothing is left goes on, and so does its expression.
        while open.last().is_some_and(|alternatives| alternatives.start == work.len()) {
            open.pop();
        }
        match work.pop() {
            Some((next, _)) => record = next,
            None => return false,
        }
    }
}

fn transparent_record_diverges(record: BodyRecord<'_>) -> bool {
    match record {
        BodyRecord::Stmt(_)
        | BodyRecord::Expr(_)
        | BodyRecord::Stage(_)
        | BodyRecord::TemplatePart(_) => record_diverges(record),
        BodyRecord::Block(_)
        | BodyRecord::MatchArm { .. }
        | BodyRecord::BlockExit { .. }
        | BodyRecord::StmtExit { .. }
        | BodyRecord::ExprExit { .. }
        | BodyRecord::MatchArmExit { .. }
        | BodyRecord::StageExit { .. }
        | BodyRecord::TemplatePartExit { .. } => false,
    }
}

fn record_is_strict_expression_child(record: BodyRecord<'_>) -> bool {
    matches!(
        record,
        BodyRecord::Expr(_) | BodyRecord::Stage(_) | BodyRecord::TemplatePart(_)
    )
}

fn exit_record(record: BodyRecord<'_>, id: usize, children_completed: bool) -> BodyRecord<'_> {
    match record {
        BodyRecord::Block(_) => BodyRecord::BlockExit { id },
        BodyRecord::Stmt(stmt) => BodyRecord::StmtExit { stmt, id },
        BodyRecord::Expr(expression) => BodyRecord::ExprExit {
            expression,
            id,
            children_completed,
        },
        BodyRecord::MatchArm { .. } => BodyRecord::MatchArmExit { id },
        BodyRecord::Stage(_) => BodyRecord::StageExit { id },
        BodyRecord::TemplatePart(_) => BodyRecord::TemplatePartExit { id },
        BodyRecord::BlockExit { .. }
        | BodyRecord::StmtExit { .. }
        | BodyRecord::ExprExit { .. }
        | BodyRecord::MatchArmExit { .. }
        | BodyRecord::StageExit { .. }
        | BodyRecord::TemplatePartExit { .. } => record,
    }
}

/// Check every stored function body before a recursive checked-HIR consumer can run.
///
/// Every body is an independent root at depth one. The match over [`ExprKind`] is deliberately
/// exhaustive: adding a record-bearing expression must update the depth proof in the same change.
pub fn checked_hir_body_depth_is_valid(program: &hir::Program) -> bool {
    for function in &program.fns {
        if !walk_body_records(
            BodyRecord::Block(&function.body),
            MAX_CHECKED_HIR_DEPTH,
            None,
            None,
            false,
        ) {
            return false;
        }
    }
    true
}

/// Check one function body against the common checked-HIR record ceiling before a body consumer can
/// start its own replay. This uses the same explicit worklist as the program-level proof.
pub(crate) fn checked_hir_block_depth_is_valid(body: &Block) -> bool {
    walk_body_records(
        BodyRecord::Block(body),
        MAX_CHECKED_HIR_DEPTH,
        None,
        None,
        false,
    )
}

/// The records directly below one, in producer order.
fn push_children<'a>(record: BodyRecord<'a>, child_depth: usize, work: &mut Vec<(BodyRecord<'a>, usize)>) {
    match record {
        BodyRecord::Block(block) => {
            work.extend(
                block
                    .stmts
                    .iter()
                    .map(|stmt| (BodyRecord::Stmt(stmt), child_depth)),
            );
            if let Some(value) = block.value.as_deref() {
                work.push((BodyRecord::Expr(value), child_depth));
            }
        }
        BodyRecord::Stmt(stmt) => match stmt {
            Stmt::Let { init, .. } | Stmt::LetTuple { init, .. } => {
                work.push((BodyRecord::Expr(init), child_depth));
            }
            Stmt::Assign { value, .. }
            | Stmt::AssignVecLane { value, .. }
            | Stmt::AssignField { value, .. } => {
                work.push((BodyRecord::Expr(value), child_depth));
            }
            Stmt::AssignIndex { index, value, .. }
            | Stmt::AssignElemField { index, value, .. }
            | Stmt::AssignElem { index, value, .. } => {
                work.push((BodyRecord::Expr(index), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            Stmt::Return(value) | Stmt::Break { value, .. } => {
                if let Some(value) = value.as_ref() {
                    work.push((BodyRecord::Expr(value), child_depth));
                }
            }
            Stmt::TestAssert { condition, .. } | Stmt::Expr(condition) => {
                work.push((BodyRecord::Expr(condition), child_depth));
            }
        },
        BodyRecord::MatchArm { arm, .. } => {
            work.push((BodyRecord::Expr(&arm.body), child_depth));
        }
        BodyRecord::Stage(stage) => match &stage.kind {
            StageKind::Map { captures, .. } | StageKind::Where { captures, .. } => {
                work.extend(
                    captures
                        .iter()
                        .map(|capture| (BodyRecord::Expr(capture), child_depth)),
                );
            }
            StageKind::WhereStrContains { needle } => {
                work.push((BodyRecord::Expr(needle), child_depth));
            }
            StageKind::WhereField { .. } | StageKind::Project { .. } => {}
        },
        BodyRecord::TemplatePart(part) => match part {
            TemplatePart::Hole(expr) | TemplatePart::JsonStr(expr) | TemplatePart::JsonDoc(expr) => {
                work.push((BodyRecord::Expr(expr), child_depth));
            }
            TemplatePart::OptionField { access, .. }
            | TemplatePart::OptionStructField { access, .. }
            | TemplatePart::StructArrayField { access, .. }
            | TemplatePart::ScalarArrayField { access, .. }
            | TemplatePart::UnionValue { access, .. } => {
                work.push((BodyRecord::Expr(access), child_depth));
            }
            TemplatePart::Text(_) | TemplatePart::PopComma => {}
        },
        BodyRecord::Expr(expr) => match &expr.kind {
            ExprKind::Unit
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Local(_)
            | ExprKind::FnValue(_)
            | ExprKind::SqliteCallbackDescriptor { .. }
            | ExprKind::Wait
            | ExprKind::Field { .. }
            | ExprKind::SoaColumn { .. }
            | ExprKind::IndexField { .. }
            | ExprKind::OptionNone
            | ExprKind::ArrayGroupAgg { .. }
            | ExprKind::ArrayGroupAggMulti { .. }
            | ExprKind::ArrayDictEncode { .. }
            | ExprKind::ReaderStdin
            | ExprKind::WriterStd { .. }
            | ExprKind::TimeNow
            | ExprKind::TimeInstant
            | ExprKind::OsHost
    | ExprKind::OsIdentity
    | ExprKind::OsMemory { .. }
            | ExprKind::ProcessCpuCount
            | ExprKind::ProcessAbort
            | ExprKind::RandSeed
    | ExprKind::CryptoDigestNew
            | ExprKind::RawNull
            | ExprKind::HttpClient
            | ExprKind::TemplateHtmlNew { .. } => {}
            ExprKind::Unary { expr, .. }
            | ExprKind::Cast(expr)
            | ExprKind::TaskGet(expr)
            | ExprKind::OptionSome(expr)
            | ExprKind::ResultOk(expr)
            | ExprKind::ResultErr(expr)
            | ExprKind::Try(expr)
            | ExprKind::RawAlloc(expr) | ExprKind::RawTryAlloc(expr)
            | ExprKind::RawFree(expr)
            | ExprKind::RawIsNull(expr)
            | ExprKind::ResourceBorrow { owner: expr, .. }
            | ExprKind::ResourceRaw {
                reference: expr, ..
            }
            | ExprKind::ResourceIntoRaw { owner: expr, .. }
            | ExprKind::HeapNew(expr)
            | ExprKind::BoxGet(expr)
            | ExprKind::BoxClone(expr)
            | ExprKind::StrClone(expr)
            | ExprKind::StrBorrow(expr)
            | ExprKind::BuilderToString(expr)
            | ExprKind::ArrayToSlice(expr)
            | ExprKind::Len(expr)
            | ExprKind::BorrowedIndex { index: expr, .. }
            | ExprKind::ArrayBuilderBuild(expr) => {
                work.push((BodyRecord::Expr(expr), child_depth));
            }
            ExprKind::HttpCtxUpgradeReady { ctx: expr }
            | ExprKind::HttpCtxPeerEof { ctx: expr }
            | ExprKind::HttpUpgradeShutdown { upgrade: expr } => {
                work.push((BodyRecord::Expr(expr), child_depth));
            }
            ExprKind::CloneIn { value, region } => {
                work.push((BodyRecord::Expr(value), child_depth));
                work.push((BodyRecord::Expr(region), child_depth));
            }
            ExprKind::Binary { lhs, rhs, .. }
            | ExprKind::IntArith { lhs, rhs, .. }
            | ExprKind::ResultMapErr {
                result: lhs,
                f: rhs,
            }
            | ExprKind::RawLoad {
                ptr: lhs,
                offset: rhs,
                ..
            }
            | ExprKind::RawOffset {
                ptr: lhs,
                offset: rhs,
            }
            | ExprKind::StrSplit { source: lhs, separator: rhs }
            | ExprKind::StrCharBoundary { receiver: lhs, index: rhs }
            | ExprKind::ArrayTruncate { receiver: lhs, new_len: rhs, .. }
            | ExprKind::StrPredicate {
                haystack: lhs,
                needle: rhs,
                ..
            }
            | ExprKind::BuilderWrite {
                builder: lhs,
                arg: rhs,
                ..
            }
            | ExprKind::ArrayDot { a: lhs, b: rhs, .. }
            | ExprKind::ArrayChunks {
                source: lhs,
                n: rhs,
                ..
            }
            | ExprKind::Index {
                recv: lhs,
                index: rhs,
            }
            | ExprKind::ElemField {
                recv: lhs,
                index: rhs,
                ..
            }
            | ExprKind::JsonDocGet { doc: lhs, key: rhs }
            | ExprKind::JsonDocAt {
                doc: lhs,
                index: rhs,
            }
            | ExprKind::JsonDocKey {
                doc: lhs,
                index: rhs,
            }
            | ExprKind::ReaderRead {
                reader: lhs,
                buffer: rhs,
            }
            | ExprKind::ReaderReadLine {
                reader: lhs,
                buffer: rhs,
            }
            | ExprKind::WriterWrite {
                writer: lhs,
                arg: rhs,
                ..
            }
            | ExprKind::LogNew {
                output: lhs,
                minimum: rhs,
            }
            | ExprKind::LogEnabled {
                logger: lhs,
                level: rhs,
            }
            | ExprKind::XmlAttributeName {
                reader: lhs,
                index: rhs,
            }
            | ExprKind::XmlAttributeValue {
                reader: lhs,
                index: rhs,
            }
            | ExprKind::CodecBatchName {
                batch: lhs,
                index: rhs,
            }
            | ExprKind::CodecBatchKind {
                batch: lhs,
                index: rhs,
            }
            | ExprKind::CodecBatchFind {
                batch: lhs,
                name: rhs,
            }
            | ExprKind::CodecBatchI64s {
                batch: lhs,
                index: rhs,
            }
            | ExprKind::CodecBatchF64s {
                batch: lhs,
                index: rhs,
            }
            | ExprKind::CodecBatchBools {
                batch: lhs,
                index: rhs,
            }
            | ExprKind::CodecBatchStrs {
                batch: lhs,
                index: rhs,
            }
            | ExprKind::CodecColumnAt {
                column: lhs,
                index: rhs,
            }
            | ExprKind::IoCopy {
                reader: lhs,
                writer: rhs,
            }
            | ExprKind::BufferPut {
                buffer: lhs,
                value: rhs,
                ..
            }
            | ExprKind::BufferAppend {
                buffer: lhs,
                data: rhs,
            }
            | ExprKind::ArrayBuilderPush {
                builder: lhs,
                value: rhs,
                ..
            }
            | ExprKind::ArrayBuilderAppend {
                builder: lhs,
                data: rhs,
            }
            | ExprKind::FsWriteFile {
                path: lhs,
                data: rhs,
                ..
            }
            | ExprKind::RenameNoReplace {
                source: lhs,
                destination: rhs,
            }
            | ExprKind::ReaderOpenBeneath {
                root: lhs,
                relative: rhs,
            }
            | ExprKind::ReaderOpenBeneathSingleLink {
                root: lhs,
                relative: rhs,
            }
            | ExprKind::CreateExclusiveBeneath {
                root: lhs,
                relative: rhs,
            }
            | ExprKind::TcpConnect {
                host: lhs,
                port: rhs,
            }
            | ExprKind::TcpReadTimeout { conn: lhs, ns: rhs }
            | ExprKind::TcpWriteTimeout { conn: lhs, ns: rhs }
            | ExprKind::TcpListen {
                host: lhs,
                port: rhs,
            }
            | ExprKind::UdpBind {
                host: lhs,
                port: rhs,
            }
            | ExprKind::UdpRecvFrom {
                sock: lhs,
                buffer: rhs,
            }
            | ExprKind::PathJoin { a: lhs, b: rhs }
            | ExprKind::EnvSet {
                name: lhs,
                value: rhs,
            }
            | ExprKind::ProcessSpawn {
                cmd: lhs,
                args: rhs,
            }
            | ExprKind::ChildKill {
                child: lhs,
                sig: rhs,
            }
            | ExprKind::ProcessExec {
                cmd: lhs,
                args: rhs,
            }
            | ExprKind::ProcessCommand {
                cmd: lhs,
                args: rhs,
            }
            | ExprKind::CommandCwd {
                command: lhs,
                dir: rhs,
            }
            | ExprKind::CommandTimeout {
                command: lhs,
                ns: rhs,
            }
            | ExprKind::CommandMaxCapture {
                command: lhs,
                limit: rhs,
            }
            | ExprKind::RegexIsMatch {
                regex: lhs,
                text: rhs,
            }
            | ExprKind::RegexFindAll {
                regex: lhs,
                text: rhs,
            }
            | ExprKind::RegexSplit {
                regex: lhs,
                text: rhs,
            }
            | ExprKind::RegexCaptures {
                regex: lhs,
                text: rhs,
            }
            | ExprKind::RegexGroupIndex {
                regex: lhs,
                name: rhs,
            }
            | ExprKind::CapturesGroup {
                caps: lhs,
                index: rhs,
            }
            | ExprKind::CliParse {
                cmd: lhs,
                args: rhs,
            }
            | ExprKind::CliGetBool {
                parsed: lhs,
                name: rhs,
            }
            | ExprKind::CliGetI64 {
                parsed: lhs,
                name: rhs,
            }
            | ExprKind::CliGetF64 {
                parsed: lhs,
                name: rhs,
            }
            | ExprKind::CliOccurrences {
                parsed: lhs,
                name: rhs,
            }
            | ExprKind::CliGetStr {
                parsed: lhs,
                name: rhs,
            }
            | ExprKind::HttpRequest {
                method: lhs,
                url: rhs,
            }
            | ExprKind::HttpBody {
                req: lhs,
                data: rhs,
            }
            | ExprKind::HttpRequestTimeout { req: lhs, ns: rhs }
            | ExprKind::HttpRequestMaxResponseBodyBytes {
                req: lhs,
                limit: rhs,
            }
            | ExprKind::HttpRespHeader {
                resp: lhs,
                name: rhs,
            }
            | ExprKind::HttpClientTimeout {
                client: lhs,
                ns: rhs,
            }
            | ExprKind::HttpClientMaxResponseBodyBytes {
                client: lhs,
                limit: rhs,
            }
            | ExprKind::HttpServerMaxRequestBodyBytes {
                server: lhs,
                limit: rhs,
            }
            | ExprKind::HttpClientGet {
                client: lhs,
                url: rhs,
            }
            | ExprKind::HttpClientRequest {
                client: lhs,
                req: rhs,
                ..
            }
            | ExprKind::HttpClientRequestStream {
                client: lhs,
                req: rhs,
            }
            | ExprKind::HttpReadStreamHeader {
                stream: lhs,
                name: rhs,
            }
            | ExprKind::HttpReadStreamRead {
                stream: lhs,
                buffer: rhs,
            }
            | ExprKind::HttpSseStreamNext {
                stream: lhs,
                buffer: rhs,
            }
            | ExprKind::HttpCtxHeader {
                headers: lhs,
                name: rhs,
            }
            | ExprKind::HttpHeadersCount {
                headers: lhs,
                name: rhs,
            }
            | ExprKind::HttpHeadersTokensValid {
                headers: lhs,
                name: rhs,
            }
            | ExprKind::HttpRbBody { rb: lhs, data: rhs }
            | ExprKind::HttpRespond { ctx: lhs, rb: rhs }
            | ExprKind::HttpRespondStream { ctx: lhs, rb: rhs }
            | ExprKind::HttpRespondUpgrade { ctx: lhs, rb: rhs }
            | ExprKind::HttpUpgradeWrite {
                upgrade: lhs,
                data: rhs,
            }
            | ExprKind::HttpUpgradeDeadline {
                upgrade: lhs,
                timeout_ns: rhs,
            }
            | ExprKind::HttpStreamWriteTimeoutNs { stream: lhs, timeout_ns: rhs }
            | ExprKind::HttpServerAcceptTimeoutNs { server: lhs, timeout_ns: rhs }
            | ExprKind::HttpStreamSend {
                stream: lhs,
                chunk: rhs,
                ..
            }
            | ExprKind::HttpStreamReject {
                stream: lhs,
                rb: rhs,
            }
            | ExprKind::CryptoCtEqual { a: lhs, b: rhs }
    | ExprKind::CryptoDigestUpdate { digest: lhs, data: rhs }
            | ExprKind::CryptoHmac {
                key: lhs,
                data: rhs,
            } => {
                work.push((BodyRecord::Expr(lhs), child_depth));
                work.push((BodyRecord::Expr(rhs), child_depth));
            }
            ExprKind::LogLine {
                logger,
                level,
                message,
                ..
            } => {
                work.push((BodyRecord::Expr(message), child_depth));
                work.push((BodyRecord::Expr(level), child_depth));
                work.push((BodyRecord::Expr(logger), child_depth));
            }
            ExprKind::CodecEncoderPut {
                encoder,
                name,
                values,
                ..
            } => {
                work.push((BodyRecord::Expr(values), child_depth));
                work.push((BodyRecord::Expr(name), child_depth));
                work.push((BodyRecord::Expr(encoder), child_depth));
            }
            ExprKind::FrameInnerJoin {
                left,
                right,
                max_pairs,
                ..
            } => {
                work.push((BodyRecord::Expr(max_pairs), child_depth));
                work.push((BodyRecord::Expr(right), child_depth));
                work.push((BodyRecord::Expr(left), child_depth));
            }
            ExprKind::RawPointerLoad { ptr, offset } => {
                work.push((BodyRecord::Expr(offset), child_depth));
                work.push((BodyRecord::Expr(ptr), child_depth));
            }
            ExprKind::StaticDescriptorView { ptr, .. } => {
                work.push((BodyRecord::Expr(ptr), child_depth));
            }
            ExprKind::MathOp { operands, .. }
            | ExprKind::Closure {
                captures: operands, ..
            }
            | ExprKind::EnumValue {
                payload: operands, ..
            }
            | ExprKind::Call { args: operands, .. }
            | ExprKind::HttpTlsClient { args: operands }
            | ExprKind::FsTree { args: operands, .. }
            | ExprKind::ProcessLive { args: operands, .. }
            | ExprKind::StructLit {
                fields: operands, ..
            }
            | ExprKind::Tuple {
                elems: operands, ..
            }
            | ExprKind::ArrayLit {
                elems: operands, ..
            }
            | ExprKind::ConstArray {
                elems: operands, ..
            }
            | ExprKind::ArrayZip {
                sources: operands, ..
            }
            | ExprKind::VecLit {
                elems: operands, ..
            } => {
                work.extend(
                    operands
                        .iter()
                        .map(|operand| (BodyRecord::Expr(operand), child_depth)),
                );
            }
            ExprKind::CallFnValue { callee, args } => {
                work.push((BodyRecord::Expr(callee), child_depth));
                work.extend(args.iter().map(|arg| (BodyRecord::Expr(arg), child_depth)));
            }
            ExprKind::RawCall {
                guard,
                callee,
                args,
                ..
            } => {
                if let Some(guard) = guard.as_deref() {
                    work.push((BodyRecord::Expr(guard), child_depth));
                }
                work.push((BodyRecord::Expr(callee), child_depth));
                work.extend(args.iter().map(|arg| (BodyRecord::Expr(arg), child_depth)));
            }
            ExprKind::TaskGroup(block)
            | ExprKind::Block(block)
            | ExprKind::FloatScope { block, .. }
            | ExprKind::Arena(block)
            | ExprKind::NamedArena { block, .. }
            | ExprKind::Unsafe(block) => {
                work.push((BodyRecord::Block(block), child_depth));
            }
            ExprKind::Loop { body, .. } => {
                work.push((BodyRecord::Block(body), child_depth));
            }
            ExprKind::Match { scrutinee, arms, .. } => {
                work.push((BodyRecord::Expr(scrutinee), child_depth));
                work.extend(
                    arms.iter()
                        .map(|arm| (BodyRecord::MatchArm { scrutinee, arm }, child_depth)),
                );
            }
            ExprKind::Spawn { closure, .. } => {
                work.push((BodyRecord::Expr(closure), child_depth));
            }
            ExprKind::If { cond, then, els } => {
                work.push((BodyRecord::Expr(cond), child_depth));
                work.push((BodyRecord::Block(then), child_depth));
                work.push((BodyRecord::Block(els), child_depth));
            }
            ExprKind::CsvDecode {
                input,
                arena,
                options,
                ..
            } => {
                work.push((BodyRecord::Expr(input), child_depth));
                work.push((BodyRecord::Expr(arena), child_depth));
                work.push((BodyRecord::Expr(options), child_depth));
            }
            ExprKind::TemplateHtmlWrite { output, value, .. }
            | ExprKind::TemplateHtmlRaw { output, value, .. } => {
                work.push((BodyRecord::Expr(output), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            ExprKind::TemplateHtmlToString { output, .. } => {
                work.push((BodyRecord::Expr(output), child_depth));
            }
            ExprKind::TupleIndex { recv, .. }
            | ExprKind::StrTrim { recv, .. }
            | ExprKind::ArrayToSoa { source: recv, .. }
            | ExprKind::JsonDecode { input: recv, .. }
            | ExprKind::JsonOwnedDecode { input: recv, .. }
            | ExprKind::JsonDecodeArray { input: recv, .. }
            | ExprKind::StrParseI64 { input: recv }
            | ExprKind::JsonDecodeScalar { input: recv, .. }
            | ExprKind::JsonDecodeStructArray { input: recv, .. }
            | ExprKind::JsonDecodeSoa { input: recv, .. }
            | ExprKind::JsonDecodeUnion { input: recv, .. }
            | ExprKind::JsonDoc { input: recv }
            | ExprKind::JsonDocKind { doc: recv }
            | ExprKind::JsonDocAsStr { doc: recv }
            | ExprKind::JsonDocAsScalar { doc: recv, .. }
            | ExprKind::JsonDocLen { doc: recv }
            | ExprKind::JsonDocCollect { doc: recv, .. }
            | ExprKind::JsonScan { input: recv, .. }
            | ExprKind::FsReadFile { path: recv }
            | ExprKind::FsCreatePrivateTempDir { prefix: recv }
            | ExprKind::ReaderOpen { path: recv, .. }
            | ExprKind::WriterCreate { path: recv }
            | ExprKind::CreateExclusive { path: recv }
            | ExprKind::ReaderBuffered { reader: recv }
            | ExprKind::BytesAsStr { bytes: recv }
            | ExprKind::WriterFlush { writer: recv } | ExprKind::WriterSync { writer: recv }
            | ExprKind::LogFlush { logger: recv }
            | ExprKind::XmlParse { input: recv }
            | ExprKind::XmlNext { reader: recv }
            | ExprKind::XmlName { reader: recv }
            | ExprKind::XmlAttributeCount { reader: recv }
            | ExprKind::XmlText { reader: recv }
            | ExprKind::CodecOpen { input: recv }
            | ExprKind::CodecBatchRows { batch: recv }
            | ExprKind::CodecBatchColumns { batch: recv }
            | ExprKind::CodecColumnLen { column: recv }
            | ExprKind::CodecEncoderNew { rows: recv }
            | ExprKind::CodecEncoderFinish { encoder: recv }
    | ExprKind::CryptoDigestFinish { digest: recv }
            | ExprKind::FileCreateRw { path: recv }
            | ExprKind::FileOpenRw { path: recv }
            | ExprKind::FileOpenRo { path: recv, .. } | ExprKind::FileCreateRwExclusive { path: recv }
            | ExprKind::FileLen { file: recv } | ExprKind::FileSync { file: recv }
            | ExprKind::BufferBytes { buffer: recv }
            | ExprKind::BuilderBytes { builder: recv }
            | ExprKind::StrBytes { inner: recv }
            | ExprKind::BytesView { bytes: recv, .. }
            | ExprKind::BitsetReduce { view: recv, .. }
            | ExprKind::SliceAsBytes { slice: recv, .. }
            | ExprKind::BufferLen { buffer: recv } | ExprKind::BufferCapacity { buffer: recv } | ExprKind::BuilderLen { builder: recv } | ExprKind::ArrayBuilderLen { builder: recv }
            | ExprKind::FsExists { path: recv }
            | ExprKind::FsRemove { path: recv }
            | ExprKind::FsCreateDir { path: recv }
            | ExprKind::FsIsDir { path: recv }
            | ExprKind::FsRemoveEmptyDir { path: recv }
            | ExprKind::FsReadDir { path: recv }
            | ExprKind::DnsResolve { host: recv }
            | ExprKind::ConnReader { conn: recv }
            | ExprKind::ConnWriter { conn: recv }
            | ExprKind::SocketLocalAddr { socket: recv }
            | ExprKind::TcpAccept { listener: recv }
            | ExprKind::UnixSocket { input: recv, .. }
            | ExprKind::FsReadFileView { path: recv }
            | ExprKind::FsReadBytesView { path: recv }
            | ExprKind::PathComponent { path: recv, .. }
            | ExprKind::PathNormalize { path: recv }
            | ExprKind::EnvGet { name: recv }
            | ExprKind::TimeSleep { ns: recv }
            | ExprKind::ProcessExit { code: recv }
            | ExprKind::ChildWait { child: recv }
            | ExprKind::CommandEnvClear { command: recv }
            | ExprKind::CommandRun { command: recv }
            | ExprKind::CommandRunBytes { command: recv }
            | ExprKind::RunOutputStdout { out: recv }
            | ExprKind::RunOutputStderr { out: recv }
            | ExprKind::RunBytesStdout { out: recv }
            | ExprKind::RunBytesStderr { out: recv }
            | ExprKind::EncodingEncode { data: recv, .. }
            | ExprKind::TimeFormat { ns: recv, .. }
            | ExprKind::TimeParse { input: recv, .. }
            | ExprKind::UnicodeNfc { input: recv }
            | ExprKind::EncodingDecode { input: recv, .. }
            | ExprKind::Utf8Valid { data: recv }
            | ExprKind::RandSeedWith { seed: recv }
            | ExprKind::RandNext { rng: recv }
            | ExprKind::RegexCompile { pattern: recv }
            | ExprKind::RegexGroupCount { regex: recv }
            | ExprKind::CliCommand { name: recv }
            | ExprKind::CliUsage { cmd: recv }
            | ExprKind::HttpParse { data: recv }
            | ExprKind::HttpRespStatus { resp: recv }
            | ExprKind::HttpRespBody { resp: recv }
            | ExprKind::HttpReadStreamStatus { stream: recv, .. }
            | ExprKind::HttpReadStreamSse { stream: recv }
            | ExprKind::HttpSseStreamLastEventId { stream: recv }
            | ExprKind::HttpSseStreamRetryMs { stream: recv }
            | ExprKind::HttpAccept { server: recv }
            | ExprKind::HttpCtxMethod { ctx: recv }
            | ExprKind::HttpCtxPath { ctx: recv }
            | ExprKind::HttpCtxView { ctx: recv }
            | ExprKind::HttpCtxHeaders { ctx: recv }
            | ExprKind::HttpCtxBody { ctx: recv }
            | ExprKind::HttpResponseBuilder { status: recv }
            | ExprKind::HttpStreamFinish { stream: recv }
            | ExprKind::CryptoRandom { out: recv }
            | ExprKind::CryptoHash { data: recv, .. } => {
                work.push((BodyRecord::Expr(recv), child_depth));
            }
            ExprKind::ElseUnwrap { opt, fallback } => {
                work.push((BodyRecord::Expr(opt), child_depth));
                work.push((BodyRecord::Expr(fallback), child_depth));
            }
            ExprKind::RawStore { ptr, offset, value }
            | ExprKind::Select {
                mask: ptr,
                a: offset,
                b: value,
            }
            | ExprKind::VecStore {
                dst: ptr,
                index: offset,
                value,
                ..
            }
            | ExprKind::RegexReplace {
                regex: ptr,
                text: offset,
                repl: value,
                ..
            }
            | ExprKind::HttpHeader {
                req: ptr,
                name: offset,
                value,
            }
            | ExprKind::HttpClientPost {
                client: ptr,
                url: offset,
                body: value,
            }
            | ExprKind::HttpRbHeader {
                rb: ptr,
                name: offset,
                value,
            }
            | ExprKind::HttpHeadersContainsToken {
                headers: ptr,
                name: offset,
                token: value,
                ..
            }
            | ExprKind::HttpRespondTimeoutNs { ctx: ptr, rb: offset, timeout_ns: value }
            | ExprKind::HttpUpgradeReadExact {
                upgrade: ptr,
                out: offset,
                count: value,
            } => {
                work.push((BodyRecord::Expr(ptr), child_depth));
                work.push((BodyRecord::Expr(offset), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            ExprKind::CompressStream { reader, writer, numeric, dictionary, .. } => {
                for input in [reader, writer, numeric] { work.push((BodyRecord::Expr(input), child_depth)); }
                if let Some(value) = dictionary { work.push((BodyRecord::Expr(value), child_depth)); }
            }
            ExprKind::Compress { data, level, dictionary, .. }
            | ExprKind::Decompress { data, max_bytes: level, dictionary, .. } => {
                work.push((BodyRecord::Expr(data), child_depth));
                work.push((BodyRecord::Expr(level), child_depth));
                if let Some(value) = dictionary { work.push((BodyRecord::Expr(value), child_depth)); }
            }
            ExprKind::ArrayBuilderNew { region, capacity, .. } => {
                if let Some(region) = region {
                    work.push((BodyRecord::Expr(region), child_depth));
                }
                work.push((BodyRecord::Expr(capacity), child_depth));
            }
            ExprKind::BufferNew { capacity, fill, alignment, pages } | ExprKind::BufferTryNew { capacity, fill, alignment, pages } => {
                work.push((BodyRecord::Expr(capacity), child_depth));
                if let Some(value) = fill { work.push((BodyRecord::Expr(value), child_depth)); }
                work.push((BodyRecord::Expr(alignment), child_depth));
                work.push((BodyRecord::Expr(pages), child_depth));
            }
            ExprKind::BuilderNew { capacity } => {
                if let Some(value) = capacity.as_deref() {
                    work.push((BodyRecord::Expr(value), child_depth));
                }
            }
            ExprKind::RegexFind { regex, text, start } => {
                work.push((BodyRecord::Expr(regex), child_depth));
                work.push((BodyRecord::Expr(text), child_depth));
                if let Some(start) = start.as_deref() {
                    work.push((BodyRecord::Expr(start), child_depth));
                }
            }
            ExprKind::CliFlag {
                cmd, name, default, ..
            } => {
                work.push((BodyRecord::Expr(cmd), child_depth));
                work.push((BodyRecord::Expr(name), child_depth));
                if let Some(default) = default.as_deref() {
                    work.push((BodyRecord::Expr(default), child_depth));
                }
            }
            ExprKind::SliceRange { recv, start, end, .. } => {
                work.push((BodyRecord::Expr(recv), child_depth));
                if let Some(start) = start.as_deref() {
                    work.push((BodyRecord::Expr(start), child_depth));
                }
                if let Some(end) = end.as_deref() {
                    work.push((BodyRecord::Expr(end), child_depth));
                }
            }
            ExprKind::VecSumWhere { vec, mask, .. } => {
                work.push((BodyRecord::Expr(vec), child_depth));
                work.push((BodyRecord::Expr(mask), child_depth));
            }
            ExprKind::VecDot { a, b, .. } => {
                work.push((BodyRecord::Expr(a), child_depth));
                work.push((BodyRecord::Expr(b), child_depth));
            }
            ExprKind::VecMinMax { vec, .. } | ExprKind::VecSum { vec, .. } => {
                work.push((BodyRecord::Expr(vec), child_depth));
            }
            ExprKind::VecLoad { src, index, .. } => {
                work.push((BodyRecord::Expr(src), child_depth));
                work.push((BodyRecord::Expr(index), child_depth));
            }
            ExprKind::ArraySum { source, stages, .. }
            | ExprKind::ArrayCount { source, stages }
            | ExprKind::ArrayMinMax { source, stages, .. }
            | ExprKind::ArraySort { source, stages, .. }
            | ExprKind::ArrayToArray { source, stages, .. } => {
                work.push((BodyRecord::Expr(source), child_depth));
                work.extend(
                    stages
                        .iter()
                        .map(|stage| (BodyRecord::Stage(stage), child_depth)),
                );
            }
            ExprKind::ArrayAnyAll {
                source,
                stages,
                captures,
                ..
            }
            | ExprKind::ArraySortBy {
                source,
                stages,
                captures,
                ..
            }
            | ExprKind::ArraySortCmp { source, stages, captures, .. }
            | ExprKind::ArrayPartition {
                source,
                stages,
                captures,
                ..
            }
            | ExprKind::ArrayParMap {
                source,
                stages,
                captures,
                ..
            } => {
                work.push((BodyRecord::Expr(source), child_depth));
                work.extend(
                    stages
                        .iter()
                        .map(|stage| (BodyRecord::Stage(stage), child_depth)),
                );
                work.extend(
                    captures
                        .iter()
                        .map(|capture| (BodyRecord::Expr(capture), child_depth)),
                );
            }
            ExprKind::ArrayReduce {
                source,
                stages,
                captures,
                init,
                ..
            }
            | ExprKind::ArrayScan {
                source,
                stages,
                captures,
                init,
                ..
            } => {
                work.push((BodyRecord::Expr(source), child_depth));
                work.extend(
                    stages
                        .iter()
                        .map(|stage| (BodyRecord::Stage(stage), child_depth)),
                );
                work.extend(
                    captures
                        .iter()
                        .map(|capture| (BodyRecord::Expr(capture), child_depth)),
                );
                work.push((BodyRecord::Expr(init), child_depth));
            }
            ExprKind::ArrayMapInto {
                source,
                stages,
                dst,
                ..
            } => {
                work.push((BodyRecord::Expr(source), child_depth));
                work.extend(
                    stages
                        .iter()
                        .map(|stage| (BodyRecord::Stage(stage), child_depth)),
                );
                work.push((BodyRecord::Expr(dst), child_depth));
            }
            ExprKind::Template(parts) => {
                work.extend(
                    parts
                        .iter()
                        .map(|part| (BodyRecord::TemplatePart(part), child_depth)),
                );
            }
            ExprKind::JsonEncode { plan, max_bytes, options, .. } => {
                if let crate::hir::JsonEncodePlan::Pieces(parts) = plan {
                    work.extend(parts.iter().map(|part| (BodyRecord::TemplatePart(part), child_depth)));
                }
                for argument in max_bytes.iter().chain(options.iter()) {
                    work.push((BodyRecord::Expr(argument), child_depth));
                }
            }
            ExprKind::FileReadAt { file, offset, destination } => {
                for child in [file, offset, destination] { work.push((BodyRecord::Expr(child), child_depth)); }
            }
            ExprKind::FilePreadInto { file, buffer, destination_offset, length, offset } => {
                for child in [file, buffer, destination_offset, length, offset] {
                    work.push((BodyRecord::Expr(child), child_depth));
                }
            }
            ExprKind::FilePread {
                file,
                buffer,
                offset,
            }
            | ExprKind::FilePwrite {
                file,
                data: buffer,
                offset,
            } => {
                work.push((BodyRecord::Expr(file), child_depth));
                work.push((BodyRecord::Expr(buffer), child_depth));
                work.push((BodyRecord::Expr(offset), child_depth));
            }
            ExprKind::BytesRead { bytes, offset, .. } => {
                work.push((BodyRecord::Expr(bytes), child_depth));
                work.push((BodyRecord::Expr(offset), child_depth));
            }
            ExprKind::BytesSet { bytes, offset, value, .. } => {
                work.push((BodyRecord::Expr(bytes), child_depth));
                work.push((BodyRecord::Expr(offset), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            ExprKind::BytesFill { bytes, value, .. } => {
                work.push((BodyRecord::Expr(bytes), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            ExprKind::BufferAppendFilled { buffer, length, value } => {
                work.push((BodyRecord::Expr(buffer), child_depth));
                work.push((BodyRecord::Expr(length), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            ExprKind::BytesCopyFrom { dst, src } => {
                work.push((BodyRecord::Expr(dst), child_depth));
                work.push((BodyRecord::Expr(src), child_depth));
            }
            ExprKind::UdpSendTo {
                sock,
                data,
                host,
                port,
            } => {
                work.push((BodyRecord::Expr(sock), child_depth));
                work.push((BodyRecord::Expr(data), child_depth));
                work.push((BodyRecord::Expr(host), child_depth));
                work.push((BodyRecord::Expr(port), child_depth));
            }
            ExprKind::CommandEnv {
                command,
                name,
                value,
            } => {
                work.push((BodyRecord::Expr(command), child_depth));
                work.push((BodyRecord::Expr(name), child_depth));
                work.push((BodyRecord::Expr(value), child_depth));
            }
            ExprKind::RandRange { rng, lo, hi } => {
                work.push((BodyRecord::Expr(rng), child_depth));
                work.push((BodyRecord::Expr(lo), child_depth));
                work.push((BodyRecord::Expr(hi), child_depth));
            }
            ExprKind::RandShuffle { rng, xs, .. } => {
                work.push((BodyRecord::Expr(rng), child_depth));
                work.push((BodyRecord::Expr(xs), child_depth));
            }
            ExprKind::RandSample { rng, xs, k, .. } => {
                work.push((BodyRecord::Expr(rng), child_depth));
                work.push((BodyRecord::Expr(xs), child_depth));
                work.push((BodyRecord::Expr(k), child_depth));
            }
            ExprKind::HttpGetMany {
                client,
                urls,
                max_concurrency,
            } => {
                work.push((BodyRecord::Expr(client), child_depth));
                work.push((BodyRecord::Expr(urls), child_depth));
                work.push((BodyRecord::Expr(max_concurrency), child_depth));
            }
            ExprKind::HttpServe { host, port, .. } => {
                work.push((BodyRecord::Expr(host), child_depth));
                work.push((BodyRecord::Expr(port), child_depth));
            }
            ExprKind::CryptoHkdf {
                salt,
                ikm,
                info,
                len,
            } => {
                work.push((BodyRecord::Expr(salt), child_depth));
                work.push((BodyRecord::Expr(ikm), child_depth));
                work.push((BodyRecord::Expr(info), child_depth));
                work.push((BodyRecord::Expr(len), child_depth));
            }
            ExprKind::CryptoAead {
                key,
                nonce,
                input,
                aad,
                ..
            } => {
                work.push((BodyRecord::Expr(key), child_depth));
                work.push((BodyRecord::Expr(nonce), child_depth));
                work.push((BodyRecord::Expr(input), child_depth));
                work.push((BodyRecord::Expr(aad), child_depth));
            }
            ExprKind::CryptoArgon2 {
                password,
                salt,
                params,
            } => {
                work.push((BodyRecord::Expr(password), child_depth));
                work.push((BodyRecord::Expr(salt), child_depth));
                work.push((BodyRecord::Expr(params), child_depth));
            }
            ExprKind::CryptoPrivateKeyFromPem { pem, .. }
            | ExprKind::CryptoPublicKeyFromPem { pem, .. } => {
                work.push((BodyRecord::Expr(pem), child_depth));
            }
            ExprKind::CryptoPublicKeyFromJwk { first, second, .. } => {
                work.push((BodyRecord::Expr(first), child_depth));
                if let Some(second) = second {
                    work.push((BodyRecord::Expr(second), child_depth));
                }
            }
            ExprKind::CryptoSign { key, message, .. } => {
                work.push((BodyRecord::Expr(key), child_depth));
                work.push((BodyRecord::Expr(message), child_depth));
            }
            ExprKind::CryptoVerify { key, message, signature, .. } => {
                work.push((BodyRecord::Expr(key), child_depth));
                work.push((BodyRecord::Expr(message), child_depth));
                work.push((BodyRecord::Expr(signature), child_depth));
            }
            ExprKind::ResourceFromRaw { raw, parent, .. } => {
                work.push((BodyRecord::Expr(raw), child_depth));
                if let Some(parent) = parent {
                    work.push((BodyRecord::Expr(parent), child_depth));
                }
            }
            ExprKind::ResourceViewFromRaw {
                owner, ptr, len, ..
            } => {
                work.push((BodyRecord::Expr(owner), child_depth));
                work.push((BodyRecord::Expr(ptr), child_depth));
                work.push((BodyRecord::Expr(len), child_depth));
            }
        },
        BodyRecord::BlockExit { .. }
        | BodyRecord::StmtExit { .. }
        | BodyRecord::ExprExit { .. }
        | BodyRecord::MatchArmExit { .. }
        | BodyRecord::StageExit { .. }
        | BodyRecord::TemplatePartExit { .. } => {}
    }
}

fn walk_body_records<'a>(
    root: BodyRecord<'a>,
    max_depth: usize,
    mut events: Option<&mut Vec<BodyEvent<'a>>>,
    mut clone_events: Option<&mut Vec<CloneEvent<'a>>>,
    reachable_only: bool,
) -> bool {
    let mut work = vec![(root, 1usize)];
    let mut next_clone_id = 1usize;
    while let Some((record, depth)) = work.pop() {
        if depth > max_depth {
            return false;
        }
        let (clone_id, children_completed) = match record {
            BodyRecord::BlockExit { id, .. }
            | BodyRecord::StmtExit { id, .. }
            | BodyRecord::MatchArmExit { id, .. }
            | BodyRecord::StageExit { id, .. }
            | BodyRecord::TemplatePartExit { id, .. } => (id, true),
            BodyRecord::ExprExit {
                id,
                children_completed,
                ..
            } => (id, children_completed),
            BodyRecord::Block(_)
            | BodyRecord::Stmt(_)
            | BodyRecord::Expr(_)
            | BodyRecord::MatchArm { .. }
            | BodyRecord::Stage(_)
            | BodyRecord::TemplatePart(_) => (0, true),
        };
        if clone_id != 0
            || matches!(
                record,
                BodyRecord::BlockExit { .. }
                    | BodyRecord::StmtExit { .. }
                    | BodyRecord::ExprExit { .. }
                    | BodyRecord::MatchArmExit { .. }
                    | BodyRecord::StageExit { .. }
                    | BodyRecord::TemplatePartExit { .. }
            )
        {
            if let Some(clone_events) = clone_events.as_mut() {
                clone_events.push(CloneEvent::RecordExit { id: clone_id });
            }
            if let Some(events) = events.as_mut() {
                match record {
                    BodyRecord::StmtExit { stmt, .. } => events.push(BodyEvent::StmtExit(stmt)),
                    BodyRecord::ExprExit { expression, .. } => events.push(BodyEvent::ExprExit {
                        expression,
                        children_completed,
                    }),
                    BodyRecord::BlockExit { .. }
                    | BodyRecord::MatchArmExit { .. }
                    | BodyRecord::StageExit { .. }
                    | BodyRecord::TemplatePartExit { .. }
                    | BodyRecord::Block(_)
                    | BodyRecord::Stmt(_)
                    | BodyRecord::Expr(_)
                    | BodyRecord::MatchArm { .. }
                    | BodyRecord::Stage(_)
                    | BodyRecord::TemplatePart(_) => {}
                }
            }
            continue;
        }
        let clone_id = if let Some(clone_events) = clone_events.as_mut() {
            let id = next_clone_id;
            next_clone_id = match next_clone_id.checked_add(1) {
                Some(next) => next,
                None => return false,
            };
            clone_events.push(CloneEvent::RecordEnter { id, record });
            id
        } else {
            0
        };
        if let Some(events) = events.as_mut() {
            match record {
                BodyRecord::Stmt(stmt) => events.push(BodyEvent::StmtEnter(stmt)),
                BodyRecord::Expr(expr) => events.push(BodyEvent::ExprEnter(expr)),
                BodyRecord::MatchArm { scrutinee, arm } => {
                    events.push(BodyEvent::MatchArmEnter { scrutinee, arm });
                }
                BodyRecord::Block(_) | BodyRecord::Stage(_) | BodyRecord::TemplatePart(_) => {}
                BodyRecord::BlockExit { .. }
                | BodyRecord::StmtExit { .. }
                | BodyRecord::ExprExit { .. }
                | BodyRecord::MatchArmExit { .. }
                | BodyRecord::StageExit { .. }
                | BodyRecord::TemplatePartExit { .. } => {}
            }
        }
        let child_depth = depth + 1;
        let child_start = work.len();
        push_children(record, child_depth, &mut work);
        let mut expression_children_completed = true;
        if reachable_only {
            let first_diverging = work[child_start..]
                .iter()
                .position(|(child, _)| transparent_record_diverges(*child));
            if let Some(index) = first_diverging {
                expression_children_completed =
                    !record_is_strict_expression_child(work[child_start + index].0);
                work.truncate(child_start + index + 1);
            }
        }
        work.push((
            exit_record(record, clone_id, expression_children_completed),
            depth,
        ));
        // Children were appended in producer order. Reverse only this record's suffix so the
        // LIFO worklist completes the first child before starting the next one.
        work[child_start..].reverse();
    }
    true
}

/// Stable child-first expression order for one mutable HIR root.
///
/// Collection itself holds only shared references. The returned pointers are used after the walk
/// completes; finalization changes types and metadata but never replaces an `Expr`, child vector, or
/// block, so their addresses stay valid for the duration of that pass.
pub(crate) fn expr_postorder_mut(root: &mut Expr) -> Vec<*mut Expr> {
    let mut events = Vec::new();
    let root = &*root;
    let valid = walk_body_records(
        BodyRecord::Expr(root),
        usize::MAX,
        Some(&mut events),
        None,
        false,
    );
    debug_assert!(valid);
    events
        .into_iter()
        .filter_map(|event| match event {
            BodyEvent::ExprExit { expression, .. } => Some(expression as *const Expr as *mut Expr),
            BodyEvent::StmtEnter(_)
            | BodyEvent::StmtExit(_)
            | BodyEvent::ExprEnter(_)
            | BodyEvent::MatchArmEnter { .. } => None,
        })
        .collect()
}

/// Stable child-first statement order below one mutable HIR expression root.
///
/// Like [`expr_postorder_mut`], collection completes before the caller mutates any record. This is
/// used by final table compaction, which must rewrite nominal ids stored directly on statements in
/// blocks nested below an expression as well as the ids carried by the expressions themselves.
pub(crate) fn stmt_postorder_mut(root: &mut Expr) -> Vec<*mut Stmt> {
    let mut events = Vec::new();
    let root = &*root;
    let valid = walk_body_records(
        BodyRecord::Expr(root),
        usize::MAX,
        Some(&mut events),
        None,
        false,
    );
    debug_assert!(valid);
    events
        .into_iter()
        .filter_map(|event| match event {
            BodyEvent::StmtExit(statement) => Some(statement as *const Stmt as *mut Stmt),
            BodyEvent::StmtEnter(_)
            | BodyEvent::ExprEnter(_)
            | BodyEvent::ExprExit { .. }
            | BodyEvent::MatchArmEnter { .. } => None,
        })
        .collect()
}

/// Stable child-first expression order for a shared HIR root.
pub(crate) fn expr_postorder(root: &Expr) -> Vec<&Expr> {
    let mut events = Vec::new();
    let valid = walk_body_records(
        BodyRecord::Expr(root),
        usize::MAX,
        Some(&mut events),
        None,
        false,
    );
    debug_assert!(valid);
    events
        .into_iter()
        .filter_map(|event| match event {
            BodyEvent::ExprExit { expression, .. } => Some(expression),
            BodyEvent::StmtEnter(_)
            | BodyEvent::StmtExit(_)
            | BodyEvent::ExprEnter(_)
            | BodyEvent::MatchArmEnter { .. } => None,
        })
        .collect()
}

/// The functions which a pipeline calls for each element.
pub fn pipeline_functions(program: &hir::Program) -> align_hash::HashSet<&str> {
    let mut functions = align_hash::HashSet::default();
    let mut work: Vec<_> = program.fns.iter().map(|f| (BodyRecord::Block(&f.body), 0)).collect();
    while let Some((record, _)) = work.pop() {
        match &record {
            BodyRecord::Stage(Stage { kind: StageKind::Map { func, .. } | StageKind::Where { func, .. }, .. }) => {
                functions.insert(func.as_str());
            }
            BodyRecord::Expr(Expr {
                kind:
                    ExprKind::ArrayAnyAll { func, .. }
                    | ExprKind::ArrayReduce { func, .. }
                    | ExprKind::ArrayScan { func, .. }
                    | ExprKind::ArrayPartition { func, .. }
                    | ExprKind::ArrayParMap { func, .. },
                ..
            }) => {
                functions.insert(func.as_str());
            }
            _ => {}
        }
        push_children(record, 0, &mut work);
    }
    functions
}

/// Direct expression children in producer order.
///
/// Non-expression body records (blocks, statements, stages, and template parts) are transparent
/// here: they are opened in their place, while an expression is taken and not opened. MIR lowering
/// uses this relation to schedule eager child lowering without consuming the native call stack.
pub fn direct_expr_children(root: &Expr) -> Vec<&Expr> {
    let (mut work, mut children) = (Vec::new(), Vec::new());
    push_children(BodyRecord::Expr(root), 0, &mut work);
    work.reverse();
    while let Some((record, _)) = work.pop() {
        if let BodyRecord::Expr(expression) = record {
            children.push(expression);
        } else {
            let start = work.len();
            push_children(record, 0, &mut work);
            work[start..].reverse();
        }
    }
    children
}

/// Walk every syntactic occurrence, including captures and unreachable code.
pub fn body_events(root: &Block) -> Vec<BodyEvent<'_>> {
    let mut events = Vec::new();
    let valid = walk_body_records(
        BodyRecord::Block(root),
        usize::MAX,
        Some(&mut events),
        None,
        false,
    );
    debug_assert!(valid);
    events
}

/// Full numeric enter/exit frames for iterative HIR reconstruction.
///
/// Unlike the analysis event stream, this includes blocks, statements, stages, template parts,
/// and match arms. Each occurrence receives a monotone frame id, so a consumer can rebuild or
/// tear down the owned tree without using source spans or address identity.
pub(crate) fn clone_events(root: &Block) -> Option<Vec<CloneEvent<'_>>> {
    let mut events = Vec::new();
    if !walk_body_records(
        BodyRecord::Block(root),
        usize::MAX,
        None,
        Some(&mut events),
        false,
    ) {
        return None;
    }
    Some(events)
}

/// Source-order enter/exit events with unreachable siblings removed after a diverging child.
///
/// Alternative `if`/`match` branches remain present because their block/arm records are not
/// sequential expression children. Consumers can therefore replay all runtime possibilities while
/// skipping statements, arguments, captures, and tails that cannot be reached.
pub(crate) fn reachable_body_events(root: &Block) -> Vec<BodyEvent<'_>> {
    let mut events = Vec::new();
    let valid = walk_body_records(
        BodyRecord::Block(root),
        usize::MAX,
        Some(&mut events),
        None,
        true,
    );
    debug_assert!(valid);
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IntTy, Ty};
    use align_ast::UnOp;
    use align_span::Span;

    /// The same question as `record_diverges`, asked of each part in turn.
    fn leaves(record: BodyRecord<'_>) -> bool {
        match record {
            BodyRecord::Stmt(Stmt::Return(_) | Stmt::Break { .. }) => return true,
            BodyRecord::Expr(expression) => match &expression.kind {
                ExprKind::If { cond, then, els } => {
                    return leaves(BodyRecord::Expr(cond))
                        || leaves(BodyRecord::Block(then)) && leaves(BodyRecord::Block(els));
                }
                ExprKind::Match { scrutinee, arms, .. } if !arms.is_empty() => {
                    return leaves(BodyRecord::Expr(scrutinee))
                        || arms.iter().all(|arm| leaves(BodyRecord::Expr(&arm.body)));
                }
                ExprKind::Loop { diverges, .. } => return *diverges,
                ExprKind::ProcessExit { .. } | ExprKind::ProcessAbort => return true,
                ExprKind::Binary { op: align_ast::BinOp::And | align_ast::BinOp::Or, lhs: first, .. }
                | ExprKind::ElseUnwrap { opt: first, .. } => return leaves(BodyRecord::Expr(first)),
                _ => {}
            },
            _ => {}
        }
        let mut children = Vec::new();
        push_children(record, 0, &mut children);
        children.into_iter().any(|(child, _)| leaves(child))
    }

    #[test]
    fn code_leaves_if_a_part_or_all_arms_leave() {
        struct Trees(u32);
        impl Trees {
            fn pick(&mut self, count: u32) -> u32 {
                self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (self.0 >> 16) % count
            }
            fn boxed(&mut self, depth: u32) -> Box<Expr> {
                Box::new(self.expr(depth))
            }
            fn block(&mut self, depth: u32) -> Block {
                let stmts = (0..self.pick(3))
                    .map(|_| match self.pick(8) {
                        0 => Stmt::Return(None),
                        1 => Stmt::Break { value: Some(self.expr(depth)), accepted: false },
                        _ => Stmt::Expr(self.expr(depth)),
                    })
                    .collect();
                Block { stmts, value: (self.pick(2) == 0).then(|| self.boxed(depth)) }
            }
            fn expr(&mut self, depth: u32) -> Expr {
                let kind = match if depth == 0 { self.pick(3) } else { self.pick(12) } {
                    0 => ExprKind::Unit,
                    1 => ExprKind::Bool(true),
                    2 if self.pick(2) == 0 => ExprKind::ProcessAbort,
                    2 => ExprKind::Loop { body: self.block(0), diverges: self.pick(2) == 0, body_locals: 0..0 },
                    3..6 => ExprKind::If {
                        cond: self.boxed(depth - 1),
                        then: self.block(depth - 1),
                        els: self.block(depth - 1),
                    },
                    6..8 => ExprKind::Match {
                        scrutinee: self.boxed(depth - 1),
                        arms: (0..self.pick(4))
                            .map(|_| MatchArm {
                                variants: Vec::new(),
                                values: Vec::new(),
                                bindings: Vec::new(),
                                borrowed_bindings: Vec::new(),
                                body: self.expr(depth - 1),
                            })
                            .collect(),
                        borrowed_place: None,
                    },
                    op @ 8..10 => ExprKind::Binary {
                        op: if op == 8 { align_ast::BinOp::And } else { align_ast::BinOp::Add },
                        float_mode: hir::FloatMode::STRICT,
                        lhs: self.boxed(depth - 1),
                        rhs: self.boxed(depth - 1),
                    },
                    10 => ExprKind::ElseUnwrap { opt: self.boxed(depth - 1), fallback: self.boxed(depth - 1) },
                    _ => ExprKind::Unsafe(self.block(depth - 1)),
                };
                Expr { kind, ty: Ty::Unit, span: Span::new(0, 0, 0) }
            }
        }

        let (mut trees, mut seen) = (Trees(1), [0; 2]);
        for _ in 0..60_000 {
            let root = trees.expr(4);
            let expected = leaves(BodyRecord::Expr(&root));
            assert_eq!(record_diverges(BodyRecord::Expr(&root)), expected, "{root:?}");
            if matches!(root.kind, ExprKind::If { .. } | ExprKind::Match { .. }) {
                seen[usize::from(expected)] += 1;
            }
        }
        assert!(seen.iter().all(|count| *count > 4_000), "{seen:?}");
    }

    #[derive(Clone, Copy, Debug)]
    enum Shape {
        BlockStmt,
        MatchArm,
        Stage,
        TemplatePart,
    }

    #[derive(Clone, Copy, Debug)]
    enum MoveControlShape {
        ShortCircuit,
        ShortCircuitLhs,
        ElseUnwrap,
        ElseOpt,
        If,
        IfElse,
        IfCondition,
        LoopBreak,
        LoopRepeat,
        ReduceInit,
        ScanInit,
        MapIntoDst,
        MatchFirst,
        MatchSecond,
        MatchScrutinee,
        BlockLet,
        BlockAssign,
        BlockReturn,
        BlockLetTuple,
        BlockBreak,
        BlockAssignField,
        BlockAssignVecLane,
        BlockAssignIndexValue,
        BlockAssignIndexIndex,
        BlockAssignElemValue,
        BlockAssignElemIndex,
        BlockExprSequence,
    }

    fn int_ty() -> Ty {
        Ty::Int(IntTy {
            bits: 64,
            signed: true,
        })
    }

    fn leaf() -> Expr {
        Expr {
            kind: ExprKind::Int(0),
            ty: int_ty(),
            span: Span::new(0, 0, 0),
        }
    }

    fn wrap(shape: Shape, child: Expr) -> (Expr, usize) {
        let span = Span::new(0, 0, 0);
        let (kind, added_depth) = match shape {
            Shape::BlockStmt => (
                ExprKind::Block(Block {
                    stmts: vec![Stmt::Expr(child)],
                    value: None,
                }),
                3,
            ),
            Shape::MatchArm => (
                ExprKind::Match {
                    scrutinee: Box::new(leaf()),
                    arms: vec![MatchArm {
                        variants: Vec::new(),
                        values: Vec::new(),
                        bindings: Vec::new(),
                        borrowed_bindings: Vec::new(),
                        body: child,
                    }],
                    borrowed_place: None,
                },
                2,
            ),
            Shape::Stage => (
                ExprKind::ArraySum {
                    float_mode: hir::FloatMode::STRICT,
                    source: Box::new(leaf()),
                    stages: vec![Stage {
                        kind: StageKind::Map {
                            func: "f".to_string(),
                            captures: vec![child],
                        },
                        out_ty: int_ty(),
                    }],
                },
                2,
            ),
            Shape::TemplatePart => (ExprKind::Template(vec![TemplatePart::Hole(child)]), 2),
        };
        (
            Expr {
                kind,
                ty: int_ty(),
                span,
            },
            added_depth,
        )
    }

    fn program_with_depth(shape: Shape, body_depth: usize) -> hir::Program {
        assert!(body_depth >= 2);
        let target_expr_depth = body_depth - 1;
        let delta = match shape {
            Shape::BlockStmt => 3,
            Shape::MatchArm | Shape::Stage | Shape::TemplatePart => 2,
        };
        let mut expr = leaf();
        let mut expr_depth = 1;
        while expr_depth + delta <= target_expr_depth {
            (expr, _) = wrap(shape, expr);
            expr_depth += delta;
        }
        while expr_depth < target_expr_depth {
            expr = Expr {
                kind: ExprKind::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(expr),
                },
                ty: int_ty(),
                span: Span::new(0, 0, 0),
            };
            expr_depth += 1;
        }

        hir::Program {
            fns: vec![hir::Fn {
                name: "deep".to_string(),
                origin: hir::FnOrigin::Source {
                    is_entry: false,
                    is_public: false,
                },
                params: Vec::new(),
                param_modes: Vec::new(),
                ret: int_ty(),
                return_borrow: hir::ReturnBorrowSummary::None,
                return_region: hir::ReturnRegionSummary::None,
                return_cleanup: hir::ReturnCleanupAbi::None,
                parallel_transfer: hir::ReturnBorrowSummary::None,
                mutable_access: None,
                callback_contract: None,
                mutable_retention: Some(vec![hir::MutableRetentionDestination::default(); 0]),
                mutable_view_effect: None,
                locals: Vec::new(),
                body: Block {
                    stmts: Vec::new(),
                    value: Some(Box::new(expr)),
                },
                span: Span::new(0, 0, 0),
                drop_locals: Vec::new(),
                drop_individual_locals: Vec::new(),
                drop_individual_exprs: Default::default(),
            }],
            externs: Vec::new(),
            link_libs: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            tagged_types: Vec::new(),
            tuples: Vec::new(),
            fn_types: Vec::new(),
            imported_fns: Vec::new(),
        }
    }

    fn move_program_at_boundary() -> hir::Program {
        let span = Span::new(0, 0, 0);
        let result_ty = Ty::Option(crate::Scalar::String);
        let mut expression = Expr {
            kind: ExprKind::OptionSome(Box::new(Expr {
                kind: ExprKind::Local(0),
                ty: Ty::String,
                span,
            })),
            ty: result_ty,
            span,
        };
        let mut expression_depth = 2;
        while expression_depth < MAX_CHECKED_HIR_DEPTH - 1 {
            expression = Expr {
                kind: ExprKind::Block(Block {
                    stmts: Vec::new(),
                    value: Some(Box::new(expression)),
                }),
                ty: result_ty,
                span,
            };
            expression_depth += 2;
        }
        assert_eq!(expression_depth, MAX_CHECKED_HIR_DEPTH - 1);
        hir::Program {
            fns: vec![hir::Fn {
                name: "deep_move".to_string(),
                origin: hir::FnOrigin::Source {
                    is_entry: false,
                    is_public: false,
                },
                params: vec![0],
                param_modes: vec![align_ast::ParamMode::ByValue],
                ret: result_ty,
                return_borrow: hir::ReturnBorrowSummary::None,
                return_region: hir::ReturnRegionSummary::None,
                return_cleanup: hir::ReturnCleanupAbi::DynamicBit,
                parallel_transfer: hir::ReturnBorrowSummary::None,
                mutable_access: None,
                callback_contract: None,
                mutable_retention: Some(vec![hir::MutableRetentionDestination::default(); 1]),
                mutable_view_effect: None,
                locals: vec![hir::Local {
                    id: 0,
                    name: "value".to_string(),
                    ty: Ty::String,
                    is_mut: false,
                    is_param: true,
                    align: None,
                }],
                body: Block {
                    stmts: Vec::new(),
                    value: Some(Box::new(expression)),
                },
                span,
                drop_locals: Vec::new(),
                drop_individual_locals: Vec::new(),
                drop_individual_exprs: Default::default(),
            }],
            externs: Vec::new(),
            link_libs: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            tagged_types: Vec::new(),
            tuples: Vec::new(),
            fn_types: Vec::new(),
            imported_fns: Vec::new(),
        }
    }

    fn move_call_program_at_boundary() -> hir::Program {
        let span = Span::new(0, 0, 0);
        let mut expression = Expr {
            kind: ExprKind::Local(0),
            ty: Ty::String,
            span,
        };
        let mut expression_depth = 1;
        while expression_depth < MAX_CHECKED_HIR_DEPTH - 1 {
            expression = Expr {
                kind: ExprKind::Call {
                    func: "consume".to_string(),
                    args: vec![
                        Expr {
                            kind: ExprKind::Int(0),
                            ty: int_ty(),
                            span,
                        },
                        expression,
                    ],
                    type_args: Vec::new(),
                },
                ty: Ty::String,
                span,
            };
            expression_depth += 1;
        }
        assert_eq!(expression_depth, MAX_CHECKED_HIR_DEPTH - 1);
        hir::Program {
            fns: vec![hir::Fn {
                name: "deep_move_call".to_string(),
                origin: hir::FnOrigin::Source {
                    is_entry: false,
                    is_public: false,
                },
                params: vec![0],
                param_modes: vec![align_ast::ParamMode::ByValue],
                ret: Ty::String,
                return_borrow: hir::ReturnBorrowSummary::None,
                return_region: hir::ReturnRegionSummary::None,
                return_cleanup: hir::ReturnCleanupAbi::DynamicBit,
                parallel_transfer: hir::ReturnBorrowSummary::None,
                mutable_access: None,
                callback_contract: None,
                mutable_retention: Some(vec![hir::MutableRetentionDestination::default(); 1]),
                mutable_view_effect: None,
                locals: vec![hir::Local {
                    id: 0,
                    name: "value".to_string(),
                    ty: Ty::String,
                    is_mut: false,
                    is_param: true,
                    align: None,
                }],
                body: Block {
                    stmts: Vec::new(),
                    value: Some(Box::new(expression)),
                },
                span,
                drop_locals: Vec::new(),
                drop_individual_locals: Vec::new(),
                drop_individual_exprs: Default::default(),
            }],
            externs: Vec::new(),
            link_libs: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            tagged_types: Vec::new(),
            tuples: Vec::new(),
            fn_types: Vec::new(),
            imported_fns: Vec::new(),
        }
    }

    fn move_shape_program_at_boundary(shape: Shape) -> hir::Program {
        let span = Span::new(0, 0, 0);
        let target_expression_depth = MAX_CHECKED_HIR_DEPTH - 1;
        let delta = match shape {
            Shape::BlockStmt => 3,
            Shape::MatchArm | Shape::Stage | Shape::TemplatePart => 2,
        };
        let mut expression = Expr {
            kind: ExprKind::Local(0),
            ty: Ty::String,
            span,
        };
        let mut expression_depth = 1;
        while expression_depth + delta <= target_expression_depth {
            (expression, _) = wrap(shape, expression);
            expression_depth += delta;
        }
        while expression_depth < target_expression_depth {
            expression = Expr {
                kind: ExprKind::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(expression),
                },
                ty: int_ty(),
                span,
            };
            expression_depth += 1;
        }
        assert_eq!(expression_depth, target_expression_depth);
        let ret = expression.ty;
        hir::Program {
            fns: vec![hir::Fn {
                name: "deep_move_shape".to_string(),
                origin: hir::FnOrigin::Source {
                    is_entry: false,
                    is_public: false,
                },
                params: vec![0],
                param_modes: vec![align_ast::ParamMode::ByValue],
                ret,
                return_borrow: hir::ReturnBorrowSummary::None,
                return_region: hir::ReturnRegionSummary::None,
                return_cleanup: if ret == Ty::String {
                    hir::ReturnCleanupAbi::DynamicBit
                } else {
                    hir::ReturnCleanupAbi::None
                },
                parallel_transfer: hir::ReturnBorrowSummary::None,
                mutable_access: None,
                callback_contract: None,
                mutable_retention: Some(vec![hir::MutableRetentionDestination::default(); 1]),
                mutable_view_effect: None,
                locals: vec![hir::Local {
                    id: 0,
                    name: "value".to_string(),
                    ty: Ty::String,
                    is_mut: false,
                    is_param: true,
                    align: None,
                }],
                body: Block {
                    stmts: Vec::new(),
                    value: Some(Box::new(expression)),
                },
                span,
                drop_locals: Vec::new(),
                drop_individual_locals: Vec::new(),
                drop_individual_exprs: Default::default(),
            }],
            externs: Vec::new(),
            link_libs: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            tagged_types: Vec::new(),
            tuples: Vec::new(),
            fn_types: Vec::new(),
            imported_fns: Vec::new(),
        }
    }

    fn move_control_program_at_boundary(shape: MoveControlShape) -> hir::Program {
        let span = Span::new(0, 0, 0);
        let target_expression_depth = MAX_CHECKED_HIR_DEPTH - 1;
        let delta = match shape {
            MoveControlShape::ShortCircuit
            | MoveControlShape::ShortCircuitLhs
            | MoveControlShape::ElseUnwrap
            | MoveControlShape::ElseOpt
            | MoveControlShape::ReduceInit
            | MoveControlShape::ScanInit
            | MoveControlShape::MapIntoDst => 1,
            MoveControlShape::MatchScrutinee => 1,
            MoveControlShape::If
            | MoveControlShape::IfElse
            | MoveControlShape::IfCondition
            | MoveControlShape::MatchFirst
            | MoveControlShape::MatchSecond => 2,
            MoveControlShape::LoopBreak
            | MoveControlShape::LoopRepeat
            | MoveControlShape::BlockLet
            | MoveControlShape::BlockAssign
            | MoveControlShape::BlockReturn
            | MoveControlShape::BlockLetTuple
            | MoveControlShape::BlockBreak
            | MoveControlShape::BlockAssignField
            | MoveControlShape::BlockAssignVecLane
            | MoveControlShape::BlockAssignIndexValue
            | MoveControlShape::BlockAssignIndexIndex
            | MoveControlShape::BlockAssignElemValue
            | MoveControlShape::BlockAssignElemIndex
            | MoveControlShape::BlockExprSequence => 3,
        };
        let mut expression = Expr {
            kind: ExprKind::StrBorrow(Box::new(Expr {
                kind: ExprKind::Local(0),
                ty: Ty::String,
                span,
            })),
            ty: Ty::Str,
            span,
        };
        let mut expression_depth = 2;
        while expression_depth + delta <= target_expression_depth {
            let kind = match shape {
                MoveControlShape::ShortCircuit => ExprKind::Binary {
                    float_mode: hir::FloatMode::STRICT,
                    op: crate::BinOp::And,
                    lhs: Box::new(Expr {
                        kind: ExprKind::Bool(true),
                        ty: Ty::Bool,
                        span,
                    }),
                    rhs: Box::new(expression),
                },
                MoveControlShape::ShortCircuitLhs => ExprKind::Binary {
                    float_mode: hir::FloatMode::STRICT,
                    op: crate::BinOp::And,
                    lhs: Box::new(expression),
                    rhs: Box::new(Expr {
                        kind: ExprKind::Bool(true),
                        ty: Ty::Bool,
                        span,
                    }),
                },
                MoveControlShape::ElseUnwrap => ExprKind::ElseUnwrap {
                    opt: Box::new(Expr {
                        kind: ExprKind::OptionNone,
                        ty: Ty::Option(crate::Scalar::Int(IntTy {
                            bits: 64,
                            signed: true,
                        })),
                        span,
                    }),
                    fallback: Box::new(expression),
                },
                MoveControlShape::ElseOpt => ExprKind::ElseUnwrap {
                    opt: Box::new(expression),
                    fallback: Box::new(Expr {
                        kind: ExprKind::StrBorrow(Box::new(Expr {
                            kind: ExprKind::Local(0),
                            ty: Ty::String,
                            span,
                        })),
                        ty: Ty::Str,
                        span,
                    }),
                },
                MoveControlShape::If => ExprKind::If {
                    cond: Box::new(Expr {
                        kind: ExprKind::Bool(true),
                        ty: Ty::Bool,
                        span,
                    }),
                    then: Block {
                        stmts: Vec::new(),
                        value: Some(Box::new(expression)),
                    },
                    els: Block {
                        stmts: Vec::new(),
                        value: Some(Box::new(leaf())),
                    },
                },
                MoveControlShape::IfElse => ExprKind::If {
                    cond: Box::new(Expr {
                        kind: ExprKind::Bool(true),
                        ty: Ty::Bool,
                        span,
                    }),
                    then: Block {
                        stmts: Vec::new(),
                        value: Some(Box::new(Expr {
                            kind: ExprKind::StrBorrow(Box::new(Expr {
                                kind: ExprKind::Local(0),
                                ty: Ty::String,
                                span,
                            })),
                            ty: Ty::Str,
                            span,
                        })),
                    },
                    els: Block {
                        stmts: Vec::new(),
                        value: Some(Box::new(expression)),
                    },
                },
                MoveControlShape::IfCondition => ExprKind::If {
                    cond: Box::new(expression),
                    then: Block {
                        stmts: Vec::new(),
                        value: Some(Box::new(leaf())),
                    },
                    els: Block {
                        stmts: Vec::new(),
                        value: Some(Box::new(leaf())),
                    },
                },
                MoveControlShape::LoopBreak => ExprKind::Loop {
                    body: Block {
                        stmts: vec![Stmt::Break {
                            value: Some(expression),
                            accepted: true,
                        }],
                        value: None,
                    },
                    diverges: false,
                    body_locals: 0..0,
                },
                MoveControlShape::LoopRepeat => ExprKind::Loop {
                    body: Block {
                        stmts: vec![Stmt::Expr(expression)],
                        value: None,
                    },
                    diverges: true,
                    body_locals: 0..0,
                },
                MoveControlShape::ReduceInit => ExprKind::ArrayReduce {
                    source: Box::new(Expr {
                        kind: ExprKind::Local(0),
                        ty: Ty::String,
                        span,
                    }),
                    stages: Vec::new(),
                    func: "reduce".to_string(),
                    captures: Vec::new(),
                    init: Box::new(expression),
                },
                MoveControlShape::ScanInit => ExprKind::ArrayScan {
                    source: Box::new(Expr {
                        kind: ExprKind::Local(0),
                        ty: Ty::String,
                        span,
                    }),
                    stages: Vec::new(),
                    func: "scan".to_string(),
                    captures: Vec::new(),
                    init: Box::new(expression),
                    elem: int_ty(),
                },
                MoveControlShape::MapIntoDst => ExprKind::ArrayMapInto {
                    source: Box::new(Expr {
                        kind: ExprKind::Local(0),
                        ty: Ty::String,
                        span,
                    }),
                    stages: Vec::new(),
                    dst: Box::new(expression),
                    elem: int_ty(),
                },
                MoveControlShape::MatchFirst => ExprKind::Match {
                    scrutinee: Box::new(leaf()),
                    arms: vec![
                        MatchArm {
                            variants: Vec::new(),
                            values: Vec::new(),
                            bindings: Vec::new(),
                            borrowed_bindings: Vec::new(),
                            body: expression,
                        },
                        MatchArm {
                            variants: Vec::new(),
                            values: Vec::new(),
                            bindings: Vec::new(),
                            borrowed_bindings: Vec::new(),
                            body: Expr {
                                kind: ExprKind::StrBorrow(Box::new(Expr {
                                    kind: ExprKind::Local(0),
                                    ty: Ty::String,
                                    span,
                                })),
                                ty: Ty::Str,
                                span,
                            },
                        },
                    ],
                    borrowed_place: None,
                },
                MoveControlShape::MatchSecond => ExprKind::Match {
                    scrutinee: Box::new(leaf()),
                    arms: vec![
                        MatchArm {
                            variants: Vec::new(),
                            values: Vec::new(),
                            bindings: Vec::new(),
                            borrowed_bindings: Vec::new(),
                            body: Expr {
                                kind: ExprKind::StrBorrow(Box::new(Expr {
                                    kind: ExprKind::Local(0),
                                    ty: Ty::String,
                                    span,
                                })),
                                ty: Ty::Str,
                                span,
                            },
                        },
                        MatchArm {
                            variants: Vec::new(),
                            values: Vec::new(),
                            bindings: Vec::new(),
                            borrowed_bindings: Vec::new(),
                            body: expression,
                        },
                    ],
                    borrowed_place: None,
                },
                MoveControlShape::MatchScrutinee => ExprKind::Match {
                    scrutinee: Box::new(expression),
                    arms: vec![MatchArm {
                        variants: Vec::new(),
                        values: Vec::new(),
                        bindings: Vec::new(),
                        borrowed_bindings: Vec::new(),
                        body: leaf(),
                    }],
                    borrowed_place: None,
                },
                MoveControlShape::BlockLet => ExprKind::Block(Block {
                    stmts: vec![Stmt::Let {
                        local: 0,
                        init: expression,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssign => ExprKind::Block(Block {
                    stmts: vec![Stmt::Assign {
                        local: 0,
                        value: expression,
                        drop_old: std::cell::Cell::new(false),
                        drop_new: std::cell::Cell::new(false),
                    }],
                    value: None,
                }),
                MoveControlShape::BlockReturn => ExprKind::Block(Block {
                    stmts: vec![Stmt::Return(Some(expression))],
                    value: None,
                }),
                MoveControlShape::BlockLetTuple => ExprKind::Block(Block {
                    stmts: vec![Stmt::LetTuple {
                        locals: vec![Some(0)],
                        tuple_id: 0,
                        init: expression,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockBreak => ExprKind::Block(Block {
                    stmts: vec![Stmt::Break {
                        value: Some(expression),
                        accepted: false,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssignField => ExprKind::Block(Block {
                    stmts: vec![Stmt::AssignField {
                        root: 0,
                        path: vec![0],
                        value: expression,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssignVecLane => ExprKind::Block(Block {
                    stmts: vec![Stmt::AssignVecLane {
                        local: 0,
                        lane: 0,
                        value: expression,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssignIndexValue => ExprKind::Block(Block {
                    stmts: vec![Stmt::AssignIndex {
                        base: 0,
                        path: Vec::new(),
                        index: leaf(),
                        value: expression,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssignIndexIndex => ExprKind::Block(Block {
                    stmts: vec![Stmt::AssignIndex {
                        base: 0,
                        path: Vec::new(),
                        index: expression,
                        value: leaf(),
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssignElemValue => ExprKind::Block(Block {
                    stmts: vec![Stmt::AssignElem {
                        base: 0,
                        index: leaf(),
                        struct_id: 0,
                        soa: false,
                        value: expression,
                    }],
                    value: None,
                }),
                MoveControlShape::BlockAssignElemIndex => ExprKind::Block(Block {
                    stmts: vec![Stmt::AssignElem {
                        base: 0,
                        index: expression,
                        struct_id: 0,
                        soa: false,
                        value: leaf(),
                    }],
                    value: None,
                }),
                MoveControlShape::BlockExprSequence => ExprKind::Block(Block {
                    stmts: vec![
                        Stmt::Expr(leaf()),
                        Stmt::Expr(expression),
                        Stmt::Expr(leaf()),
                    ],
                    value: None,
                }),
            };
            expression = Expr {
                kind,
                ty: match shape {
                    MoveControlShape::ShortCircuit | MoveControlShape::ShortCircuitLhs => Ty::Bool,
                    MoveControlShape::ElseUnwrap
                    | MoveControlShape::ElseOpt
                    | MoveControlShape::If
                    | MoveControlShape::IfElse
                    | MoveControlShape::IfCondition
                    | MoveControlShape::LoopBreak
                    | MoveControlShape::LoopRepeat
                    | MoveControlShape::ReduceInit
                    | MoveControlShape::ScanInit
                    | MoveControlShape::MapIntoDst
                    | MoveControlShape::MatchFirst
                    | MoveControlShape::MatchSecond
                    | MoveControlShape::MatchScrutinee => int_ty(),
                    MoveControlShape::BlockLet
                    | MoveControlShape::BlockAssign
                    | MoveControlShape::BlockReturn
                    | MoveControlShape::BlockLetTuple
                    | MoveControlShape::BlockBreak
                    | MoveControlShape::BlockAssignField
                    | MoveControlShape::BlockAssignVecLane
                    | MoveControlShape::BlockAssignIndexValue
                    | MoveControlShape::BlockAssignIndexIndex
                    | MoveControlShape::BlockAssignElemValue
                    | MoveControlShape::BlockAssignElemIndex
                    | MoveControlShape::BlockExprSequence => Ty::Unit,
                },
                span,
            };
            expression_depth += delta;
        }
        while expression_depth < target_expression_depth {
            expression = Expr {
                kind: ExprKind::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(expression),
                },
                ty: int_ty(),
                span,
            };
            expression_depth += 1;
        }
        assert_eq!(expression_depth, target_expression_depth);
        let ret = expression.ty;
        hir::Program {
            fns: vec![hir::Fn {
                name: "deep_move_control".to_string(),
                origin: hir::FnOrigin::Source {
                    is_entry: false,
                    is_public: false,
                },
                params: vec![0],
                param_modes: vec![align_ast::ParamMode::ByValue],
                ret,
                return_borrow: hir::ReturnBorrowSummary::None,
                return_region: hir::ReturnRegionSummary::None,
                return_cleanup: if ret == Ty::String {
                    hir::ReturnCleanupAbi::DynamicBit
                } else {
                    hir::ReturnCleanupAbi::None
                },
                parallel_transfer: hir::ReturnBorrowSummary::None,
                mutable_access: None,
                callback_contract: None,
                mutable_retention: Some(vec![hir::MutableRetentionDestination::default(); 1]),
                mutable_view_effect: None,
                locals: vec![hir::Local {
                    id: 0,
                    name: "value".to_string(),
                    ty: Ty::String,
                    is_mut: false,
                    is_param: true,
                    align: None,
                }],
                body: Block {
                    stmts: Vec::new(),
                    value: Some(Box::new(expression)),
                },
                span,
                drop_locals: Vec::new(),
                drop_individual_locals: Vec::new(),
                drop_individual_exprs: Default::default(),
            }],
            externs: Vec::new(),
            link_libs: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            tagged_types: Vec::new(),
            tuples: Vec::new(),
            fn_types: Vec::new(),
            imported_fns: Vec::new(),
        }
    }

    #[test]
    fn checked_hir_depth_closure_matrix() {
        for shape in [
            Shape::BlockStmt,
            Shape::MatchArm,
            Shape::Stage,
            Shape::TemplatePart,
        ] {
            for depth in [MAX_CHECKED_HIR_DEPTH - 1, MAX_CHECKED_HIR_DEPTH] {
                assert!(
                    checked_hir_body_depth_is_valid(&program_with_depth(shape, depth)),
                    "{shape:?} depth {depth} was rejected"
                );
            }
            let depth = MAX_CHECKED_HIR_DEPTH + 1;
            assert!(
                !checked_hir_body_depth_is_valid(&program_with_depth(shape, depth)),
                "{shape:?} depth {depth} was accepted"
            );
        }

        let program = program_with_depth(Shape::BlockStmt, MAX_CHECKED_HIR_DEPTH);
        std::thread::Builder::new()
            .name("checked-hir-divergence-depth".to_string())
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let root = program.fns[0]
                    .body
                    .value
                    .as_deref()
                    .expect("deep body value");
                assert!(
                    !crate::hir_expr_diverges(root),
                    "nested expression statements do not make the body diverge"
                );
                let effects = crate::fn_effects(
                    &program,
                    &align_hash::HashMap::default(),
                );
                assert_eq!(
                    effects.get("deep"),
                    Some(&crate::FnEffect::Pure),
                    "the accepted checked-HIR boundary must scan effects without process-stack recursion"
                );

                let mut move_programs = vec![
                    move_program_at_boundary(),
                    move_call_program_at_boundary(),
                ];
                move_programs.extend([
                    move_shape_program_at_boundary(Shape::BlockStmt),
                    move_shape_program_at_boundary(Shape::MatchArm),
                    move_shape_program_at_boundary(Shape::Stage),
                    move_shape_program_at_boundary(Shape::TemplatePart),
                    move_control_program_at_boundary(
                        MoveControlShape::ShortCircuit,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::ShortCircuitLhs,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::ElseUnwrap,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::ElseOpt,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::If,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::IfElse,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::IfCondition,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::LoopBreak,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::LoopRepeat,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::ReduceInit,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::ScanInit,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::MapIntoDst,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::MatchFirst,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::MatchSecond,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::MatchScrutinee,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockLet,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssign,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockReturn,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockLetTuple,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockBreak,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssignField,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssignVecLane,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssignIndexValue,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssignIndexIndex,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssignElemValue,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockAssignElemIndex,
                    ),
                    move_control_program_at_boundary(
                        MoveControlShape::BlockExprSequence,
                    ),
                ]);
                for move_program in move_programs {
                    assert!(checked_hir_body_depth_is_valid(&move_program));
                    let mut diagnostics = crate::Diagnostics::new();
                    let named_return_borrow = align_hash::HashMap::default();
                    let named_param_modes = align_hash::HashMap::default();
                    let named_borrow_mut_retention = align_hash::HashMap::default();
                    let named_view_effect = align_hash::HashMap::default();
                    let callable_targets =
                        vec![crate::CallableTargetSet::new(); move_program.fn_types.len()];
                    let callable_target_ids = align_hash::HashMap::default();
                    let callable_parallel_targets = crate::CallableTransferSet::new();
                    let no_access = crate::MutableAccessMap::default();
                    let no_contracts = crate::callback_access::ContractMap::default();
                    crate::MoveCheck {
                        f: &move_program.fns[0],
                        diags: &mut diagnostics,
                        named_return_borrow: crate::Tracked::untracked(&named_return_borrow),
                        named_parallel_transfer: crate::Tracked::untracked(&named_return_borrow),
                        named_mutable_access: crate::Tracked::untracked(&no_access),
                        named_callback_contracts: crate::Tracked::untracked(&no_contracts),
                        task_groups: align_hash::HashMap::default(),
                        immediate_task_closures: Default::default(),
                        types_needing_borrowed_snapshot: Default::default(),
                        named_param_modes: &named_param_modes,
                        named_borrow_mut_retention: crate::Tracked::untracked(&named_borrow_mut_retention),
                        named_view_effect: crate::Tracked::untracked(&named_view_effect),
                        summary_dependencies: None,
                        tuples: &move_program.tuples,
                        structs: &move_program.structs,
                        enums: &move_program.enums,
                        tagged_types: &move_program.tagged_types,
                        fn_types: &move_program.fn_types,
                        callable_targets: crate::Tracked::untracked(&callable_targets),
                        callable_target_ids: &callable_target_ids,
                        callable_parallel_targets: crate::Tracked::untracked(&callable_parallel_targets),
                        loop_breaks: Vec::new(),
                        borrows: crate::BorrowState::default(),
                        next_pipeline_snapshot: 0,
                        loop_borrow_breaks: Vec::new(),
                        loop_value_breaks: Vec::new(),
                        loop_value_facts: align_hash::HashMap::default(),
                        control_value_facts: align_hash::HashMap::default(),
                        walked_value_facts: align_hash::HashMap::default(),
                        walked_self_contents: align_hash::HashMap::default(),
                        walked_storage_facts: align_hash::HashMap::default(),
                        walked_backing_facts: align_hash::HashMap::default(),
                        pending_call_completions: align_hash::HashMap::default(),
                        mutable_call_argument_snapshots: align_hash::HashSet::default(),
                        borrow_mut_place_snapshots: align_hash::HashSet::default(),
                        value_snapshot_frames: Vec::new(),
                        value_snapshot_places: align_hash::HashMap::default(),
                        completed_origin_places: align_hash::HashMap::default(),
                        reported_invalid_value_actions: align_hash::HashSet::default(),
                        loop_iter_drops: Vec::new(),
                        arena_depth: 0,
                        return_roots: crate::BorrowRoots::new(),
                        parallel_transfer_roots: crate::BorrowRoots::new(),
                        mutable_access_roots: crate::BorrowRoots::new(),
                        callback_returns: Default::default(),
                        callback_requirements: Default::default(),
                        conditional_access: Default::default(),
                        borrow_mut_retention: vec![
                            crate::BorrowMutRetentionDestination::default();
                            move_program.fns[0].params.len()
                        ],
                        view_effect_exits: None,
                        non_fallthrough: align_hash::HashSet::default(),
                        borrow_fact_cache: std::cell::RefCell::new(None),
                        collecting_move_children: false,
                        move_children: Vec::new(),
                        borrowed_projection_owners: crate::borrowed_projection_owners(&move_program.fns[0].body),
                    }
                    .check();
                    assert!(
                        !diagnostics.has_errors(),
                        "the accepted checked-HIR boundary must check moves and borrows without process-stack recursion"
                    );
                }

                let mut diagnostics = crate::Diagnostics::new();
                let named_return_region = align_hash::HashMap::default();
                let named_param_modes = align_hash::HashMap::default();
                let named_borrow_mut_retention = align_hash::HashMap::default();
                let named_view_effect = align_hash::HashMap::default();
                let callable_target_ids = align_hash::HashMap::default();
                {
                    let function = &program.fns[0];
                    let mut escape = crate::EscapeCheck {
                        f: function,
                        diags: &mut diagnostics,
                        named_return_region: &named_return_region,
                        named_param_modes: &named_param_modes,
                        named_borrow_mut_retention: &named_borrow_mut_retention,
                        named_view_effect: &named_view_effect,
                        callable_targets: &[],
                        callable_target_ids: &callable_target_ids,
                        fn_types: &program.fn_types,
                        tuples: &program.tuples,
                        structs: &program.structs,
                        enums: &program.enums,
                        tagged_types: &program.tagged_types,
                        state: crate::EscapeState::default(),
                        drop_region: align_hash::HashMap::default(),
                        drop_individual: align_hash::HashMap::default(),
                        drop_individual_exprs: align_hash::HashMap::default(),
                        decl_depth: align_hash::HashMap::default(),
                        task_group_regions: Vec::new(),
                        allocation_regions: Vec::new(),
                        allocation_region_by_expr: align_hash::HashMap::default(),
                        region_capabilities: align_hash::HashMap::default(),
                        borrowed_projection_owners: crate::borrowed_projection_owners(&function.body),
                        flow: crate::EscapeFlowCfg::new(),
                        flow_current: 0,
                        loop_exit_blocks: Vec::new(),
                        collecting_walk_children: false,
                        walk_children: Vec::new(),
                    };
                    escape.check();
                }
                assert!(
                    !diagnostics.has_errors(),
                    "the accepted checked-HIR boundary must build and solve escape flow without process-stack recursion"
                );
            })
            .expect("spawn checked-HIR divergence owner")
            .join()
            .expect("checked-HIR divergence owner");
    }
}
