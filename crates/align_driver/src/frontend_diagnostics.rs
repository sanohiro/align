//! Plan 290. Cache logical warning locations only. File ids belong to one walk.

use align_hash::HashMap;
use align_diag::{Diagnostic, Diagnostics, Severity};
use align_interface::{Hash128, InterfaceSummary};
use align_span::{FileId, SourceMap, Span};

use crate::LoadedUnit;
use crate::interface_use::Used;
use crate::unit_cache::{CachedDiagnostic, DiagnosticOrigin};

type Summaries = HashMap<String, InterfaceSummary>;

pub(super) fn present(deps: &[String], summaries: &Summaries) -> Vec<(String, Hash128)> {
    deps.iter()
        .filter_map(|d| summaries.get(d).map(|s| (d.clone(), s.interface_hash)))
        .collect()
}

/// What one unit reads of one interface, as source. Two units can read different parts, so this
/// text belongs to the unit, and it gets a file only when a diagnostic points into it.
pub(super) struct Interface {
    pub module: String,
    pub source: String,
    fid: FileId,
}

impl Interface {
    /// `ordinal` is its place among the interfaces of the unit. Until it has a file, its id is one
    /// which no file has.
    pub fn new(ordinal: usize, module: &str, source: String) -> Interface {
        Interface { module: module.to_owned(), source, fid: private_id(ordinal) }
    }

    pub fn register(&mut self, map: &mut SourceMap) -> FileId {
        if self.fid as usize >= map.files().len() {
            self.fid = map.add_file(format!("<interface:{}>", self.module), self.source.clone());
        }
        self.fid
    }

    pub fn parse(&self) -> align_ast::File {
        let mut sink = Diagnostics::new();
        let tokens = align_lexer::tokenize(self.fid, &self.source, &mut sink);
        align_parser::parse_file(tokens, &mut sink)
    }
}

fn private_id(ordinal: usize) -> FileId {
    FileId::MAX - u32::try_from(ordinal).unwrap_or_else(|_| panic!("a unit reads {ordinal} interfaces"))
}

/// Give a diagnostic of a check a place in `map`.
pub(super) fn located(mut diagnostic: Diagnostic, read: &mut [Interface], map: &mut SourceMap) -> Diagnostic {
    if let Some(span) = &mut diagnostic.span
        && let Some((_, interface)) =
            read.iter_mut().enumerate().find(|(ordinal, _)| private_id(*ordinal) == span.file)
    {
        span.file = interface.register(map);
    }
    diagnostic
}

fn valid_span(source: &str, lo: u32, hi: u32) -> bool {
    source.get(lo as usize..hi as usize).is_some()
}

/// The diagnostics of a check in the form of the cache. None if one of them has no place there.
pub(super) fn capture(diags: &Diagnostics, unit: &LoadedUnit, read: &[Interface]) -> Option<Vec<CachedDiagnostic>> {
    diags
        .iter()
        .map(|diagnostic| {
            if diagnostic.severity != Severity::Warning {
                return None;
            }
            let span = diagnostic.span?;
            let (source, origin) = if span.file == unit.fid {
                (&unit.src, DiagnosticOrigin::Unit)
            } else {
                let (ordinal, interface) =
                    read.iter().enumerate().find(|(_, interface)| interface.fid == span.file)?;
                let source_digest = Hash128::of(interface.source.as_bytes());
                (&interface.source, DiagnosticOrigin::Interface { ordinal: u32::try_from(ordinal).ok()?, source_digest })
            };
            valid_span(source, span.lo, span.hi).then(|| CachedDiagnostic {
                origin,
                severity: diagnostic.severity,
                message: diagnostic.message.clone(),
                lo: span.lo,
                hi: span.hi,
            })
        })
        .collect()
}

/// Diagnostics of an earlier check on their way into this walk.
pub(super) struct Sources<'a> {
    pub unit: &'a LoadedUnit,
    pub used: &'a [Used],
    pub summaries: &'a Summaries,
    /// The interfaces which a candidate pointed into, by their ordinals.
    pub read: std::collections::BTreeMap<usize, Interface>,
}

impl Sources<'_> {
    fn interface(&mut self, ordinal: u32) -> Option<&mut Interface> {
        let ordinal = ordinal as usize;
        if !self.read.contains_key(&ordinal) {
            let used = self.used.get(ordinal)?;
            let source = used.source(&used.part(self.summaries.get(&used.module)?)).ok()?;
            self.read.insert(ordinal, Interface::new(ordinal, &used.module, source));
        }
        self.read.get_mut(&ordinal)
    }

    /// This is also the last validation before the store checks the rejection
    /// marker. A failed candidate cannot attach even the first diagnostic.
    pub fn validate(&mut self, records: &[CachedDiagnostic]) -> bool {
        records.iter().all(|record| {
            record.severity == Severity::Warning
                && match record.origin {
                    DiagnosticOrigin::Unit => valid_span(&self.unit.src, record.lo, record.hi),
                    DiagnosticOrigin::Interface { ordinal, source_digest } => {
                        self.interface(ordinal).is_some_and(|interface| {
                            source_digest == Hash128::of(interface.source.as_bytes())
                                && valid_span(&interface.source, record.lo, record.hi)
                        })
                    }
                }
        })
    }

    /// Called immediately after the full vector and candidate were admitted.
    pub fn replay(&mut self, records: &[CachedDiagnostic], map: &mut SourceMap, diags: &mut Diagnostics) -> bool {
        let mut replay = Vec::with_capacity(records.len());
        for record in records {
            let fid = match record.origin {
                DiagnosticOrigin::Unit => self.unit.fid,
                DiagnosticOrigin::Interface { ordinal, .. } => match self.interface(ordinal) {
                    Some(interface) => interface.register(map),
                    None => return false,
                },
            };
            replay.push(Diagnostic {
                severity: record.severity,
                message: record.message.clone(),
                span: Some(Span::new(fid, record.lo, record.hi)),
            });
        }
        for diagnostic in replay {
            diags.push(diagnostic);
        }
        true
    }
}
