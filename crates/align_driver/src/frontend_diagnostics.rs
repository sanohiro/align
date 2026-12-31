//! Plan 290. Cache logical warning locations only. File ids belong to one walk.

use align_hash::HashMap;
use std::sync::{Arc, OnceLock};

use align_diag::{Diagnostic, Diagnostics, Severity};
use align_interface::{Hash128, InterfaceSummary};
use align_span::{FileId, SourceMap, Span};

use crate::LoadedUnit;
use crate::unit_cache::{CachedDiagnostic, DiagnosticOrigin};

type Present = [(String, Hash128)];
type Summaries = HashMap<String, InterfaceSummary>;
type Closures = HashMap<String, Vec<String>>;
pub(super) type Rendered = HashMap<String, Interface>;

/// Exactly the modules actually passed to sema, in order. A missing dependency
/// still contributes to the persistent key but has no source to diagnose.
pub(super) fn present(deps: &[String], summaries: &Summaries) -> Vec<(String, Hash128)> {
    deps.iter()
        .filter_map(|d| summaries.get(d).map(|s| (d.clone(), s.interface_hash)))
        .collect()
}

/// Text, file registration and parsing are separate. Checking a candidate may
/// render text. Only an admitted hit or a real check can register a file.
/// Only a real check or rehydration needs an AST.
pub(super) struct Interface {
    pub source: String,
    digest: OnceLock<Hash128>,
    fid: Option<FileId>,
    pub ast: Option<Arc<align_ast::File>>,
}

impl Interface {
    fn digest(&self) -> Hash128 {
        *self
            .digest
            .get_or_init(|| Hash128::of(self.source.as_bytes()))
    }

    pub fn register(&mut self, map: &mut SourceMap, name: &str) -> FileId {
        *self
            .fid
            .get_or_insert_with(|| map.add_file(format!("<interface:{name}>"), self.source.clone()))
    }

    pub fn parse(&mut self, fid: FileId) {
        self.fid = Some(fid);
        self.ast.get_or_insert_with(|| {
            let mut sink = Diagnostics::new();
            let tokens = align_lexer::tokenize(fid, &self.source, &mut sink);
            Arc::new(align_parser::parse_file(tokens, &mut sink))
        });
    }

    pub fn rehydrate(&mut self, next: &mut usize) -> Option<()> {
        let fid = match self.fid {
            Some(fid) => fid,
            None => {
                let fid = FileId::try_from(*next).ok()?;
                *next = next.checked_add(1)?;
                fid
            }
        };
        self.parse(fid);
        Some(())
    }
}

/// A successful summary was built after its own closure entered the
/// walk's memo. Its text is independent of the importing unit.
pub(super) fn render<'a>(
    rendered: &'a mut Rendered,
    module: &str,
    summary: &InterfaceSummary,
    closures: &Closures,
) -> Result<&'a mut Interface, String> {
    if !rendered.contains_key(module) {
        let deps = closures.get(module).ok_or("missing module closure")?;
        let refs: Vec<_> = deps.iter().map(String::as_str).collect();
        let source =
            align_interface::summary_to_source(summary, &refs).map_err(|err| err.to_string())?;
        rendered.insert(
            module.to_owned(),
            Interface {
                source,
                digest: OnceLock::new(),
                fid: None,
                ast: None,
            },
        );
    }
    rendered
        .get_mut(module)
        .ok_or_else(|| "missing rendered interface".to_owned())
}

fn valid_span(source: &str, lo: u32, hi: u32) -> bool {
    source.get(lo as usize..hi as usize).is_some()
}

/// Build once per capture, only when a warning needs an interface.
/// None marks an ambiguous file id, even if it occurs more than twice.
fn origins_by_file<'a>(
    deps: &Present,
    rendered: &'a Rendered,
) -> HashMap<FileId, Option<(usize, &'a Interface)>> {
    let mut origins = HashMap::with_capacity_and_hasher(deps.len(), Default::default());
    for (ordinal, (module, _)) in deps.iter().enumerate() {
        let Some(interface) = rendered.get(module) else {
            continue;
        };
        let Some(fid) = interface.fid else { continue };
        origins
            .entry(fid)
            .and_modify(|slot| *slot = None)
            .or_insert(Some((ordinal, interface)));
    }
    origins
}

pub(super) fn capture(
    diags: &Diagnostics,
    unit: &LoadedUnit,
    deps: &Present,
    rendered: &Rendered,
) -> Option<Vec<CachedDiagnostic>> {
    let mut origins = None;
    diags
        .iter()
        .map(|diagnostic| {
            if diagnostic.severity != Severity::Warning {
                return None;
            }
            let span = diagnostic.span?;
            let origin = if span.file == unit.fid {
                if !valid_span(&unit.src, span.lo, span.hi) {
                    return None;
                }
                DiagnosticOrigin::Unit
            } else {
                let by_file = origins.get_or_insert_with(|| origins_by_file(deps, rendered));
                let (index, interface) = by_file.get(&span.file).copied().flatten()?;
                if !valid_span(&interface.source, span.lo, span.hi) {
                    return None;
                }
                DiagnosticOrigin::Interface {
                    ordinal: u32::try_from(index).ok()?,
                    source_digest: interface.digest(),
                }
            };
            Some(CachedDiagnostic {
                origin,
                severity: diagnostic.severity,
                message: diagnostic.message.clone(),
                lo: span.lo,
                hi: span.hi,
            })
        })
        .collect()
}

pub(super) struct Sources<'a> {
    pub unit: &'a LoadedUnit,
    pub deps: &'a Present,
    pub summaries: &'a Summaries,
    pub closures: &'a Closures,
}

impl Sources<'_> {
    /// This is also the last validation before the store checks the rejection
    /// marker. A failed candidate cannot attach even the first diagnostic.
    pub fn validate(&self, records: &[CachedDiagnostic], rendered: &mut Rendered) -> bool {
        records.iter().all(|record| {
            if record.severity != Severity::Warning {
                return false;
            }
            let source = match record.origin {
                DiagnosticOrigin::Unit => &self.unit.src,
                DiagnosticOrigin::Interface {
                    ordinal,
                    source_digest,
                } => {
                    let Some((name, _)) = self.deps.get(ordinal as usize) else {
                        return false;
                    };
                    let Some(summary) = self.summaries.get(name) else {
                        return false;
                    };
                    let Ok(interface) = render(rendered, name, summary, self.closures) else {
                        return false;
                    };
                    if source_digest != interface.digest() {
                        return false;
                    }
                    &interface.source
                }
            };
            valid_span(source, record.lo, record.hi)
        })
    }

    /// Called immediately after the full vector and candidate were admitted.
    /// The ordered dependencies and render cache have not changed in between.
    pub fn replay(
        &self,
        records: &[CachedDiagnostic],
        rendered: &mut Rendered,
        map: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> bool {
        let mut replay = Vec::with_capacity(records.len());
        for record in records {
            let fid = match record.origin {
                DiagnosticOrigin::Unit => self.unit.fid,
                DiagnosticOrigin::Interface { ordinal, .. } => {
                    let Some((name, _)) = self.deps.get(ordinal as usize) else {
                        return false;
                    };
                    let Some(interface) = rendered.get_mut(name) else {
                        return false;
                    };
                    interface.register(map, name)
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_capture_rejects_ambiguous_ids() {
        let mut map = SourceMap::new();
        let mut diags = Diagnostics::new();
        let loaded = crate::load_units(&mut map, "main.align", "fn main() {}", &mut diags, None);
        let unit = &loaded[0];
        let shared = map.add_file("<interface:first>", "abc");
        let other = map.add_file("<interface:second>", "abc");
        let mut deps = Vec::new();
        let mut rendered = Rendered::default();
        let digest = Hash128::of(b"abc");
        let warnings = |file| {
            let mut diags = Diagnostics::new();
            for lo in 0..3 {
                diags.push(Diagnostic {
                    severity: Severity::Warning,
                    message: "warning".into(),
                    span: Some(Span::new(file, lo, lo + 1)),
                });
            }
            diags
        };
        for (module, fid) in [
            ("first", shared),
            ("second", other),
            ("third", shared),
            ("fourth", shared),
        ] {
            deps.push((module.to_owned(), digest));
            rendered.insert(
                module.to_owned(),
                Interface {
                    source: "abc".into(),
                    digest: OnceLock::new(),
                    fid: Some(fid),
                    ast: None,
                },
            );
            let result = capture(&warnings(shared), unit, &deps, &rendered);
            if deps.len() <= 2 {
                assert_eq!(result.unwrap().len(), 3);
            } else {
                assert!(result.is_none(), "ambiguous id at {module}");
            }
            if deps.len() >= 2 {
                let unique = capture(&warnings(other), unit, &deps, &rendered).unwrap();
                assert_eq!(unique.len(), 3);
                assert!(unique.iter().all(|warning| warning.origin
                    == DiagnosticOrigin::Interface {
                        ordinal: 1,
                        source_digest: digest,
                    }));
            }
        }
    }
}
