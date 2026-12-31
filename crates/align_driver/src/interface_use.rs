//! Plan 467. What a unit reads of the interfaces below it: the items whose names stand in its
//! source, and what these name in turn. The check of a unit is a function of its own source and of
//! this part, so the identity of the part is the identity of the interfaces for the unit.

use std::collections::BTreeSet;

use align_hash::{HashMap, HashSet};
use align_interface::{Hash128, InterfaceSummary};

use crate::unit_cache;

/// The interfaces of one walk, added after everything which they import.
#[derive(Default)]
pub(super) struct Interfaces {
    modules: Vec<Module>,
    places: HashMap<String, usize>,
    /// By the last segment of the path, which stands in every reference to a module.
    by_last: HashMap<String, Vec<usize>>,
    /// The items which declare a C function. It is called without a path, from any module.
    foreign: HashMap<String, Vec<(usize, usize)>>,
}

struct Module {
    path: String,
    items: Vec<Item>,
    by_name: HashMap<String, usize>,
}

struct Item {
    name: String,
    hash: Hash128,
    /// Module and item.
    uses: Vec<(usize, usize)>,
    /// The modules whose names stand in it.
    modules: Vec<usize>,
}

/// The part of one interface which a unit reads.
pub(super) struct Used {
    pub module: String,
    names: HashSet<String>,
    /// The modules which this part names, sorted.
    imports: Vec<String>,
    pub key: unit_cache::DepState,
}

impl Used {
    pub fn part(&self, summary: &InterfaceSummary) -> InterfaceSummary {
        align_interface::restrict(summary, |name| self.names.contains(name))
    }

    /// What the checker reads of the interface, as source.
    pub fn source(&self, part: &InterfaceSummary) -> Result<String, String> {
        let imports: Vec<&str> = self.imports.iter().map(String::as_str).collect();
        align_interface::summary_to_source(part, &imports).map_err(|error| error.to_string())
    }
}

/// The compiler itself looks up functions of its packages, whose names stand in no source.
fn is_read_whole(module: &str) -> bool {
    module.starts_with("pkg.")
}

fn last_segment(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

impl Interfaces {
    pub fn add(&mut self, summary: &InterfaceSummary, closure: &[String]) {
        let place = self.modules.len();
        let path = summary.unit.clone();
        let offers = align_interface::offers(summary);
        let mut scope: HashSet<usize> = self.places_of(closure).into_iter().collect();
        self.by_last.entry(last_segment(&path).to_owned()).or_default().push(place);
        self.places.insert(path.clone(), place);
        for (item, offer) in offers.iter().enumerate() {
            for name in &offer.foreign {
                self.foreign.entry((*name).to_owned()).or_default().push((place, item));
            }
        }
        self.modules.push(Module {
            path,
            by_name: offers.iter().enumerate().map(|(item, offer)| (offer.name.to_owned(), item)).collect(),
            items: Vec::new(),
        });
        scope.insert(place);
        let items = offers
            .iter()
            .map(|offer| {
                let modules = self.modules_named_by(&offer.names, &scope);
                let mut uses = self.named_by(&offer.names, &modules, &scope);
                // Its own module needs no path.
                let own = &self.modules[place].by_name;
                uses.extend(offer.names.iter().filter_map(|name| Some((place, *own.get(*name)?))));
                Item { name: offer.name.to_owned(), hash: offer.hash, uses, modules }
            })
            .collect();
        self.modules[place].items = items;
    }

    /// The parts of its interfaces which a unit reads, in the order of its closure. A module is
    /// among them if the unit imports or names it, even if it reads nothing of it, because an error
    /// can tell so.
    pub fn used_by(&self, source: &str, imports: &[String], closure: &[String]) -> Vec<Used> {
        let closure = self.places_of(closure);
        let scope: HashSet<usize> = closure.iter().copied().collect();
        let names: HashSet<&str> = align_interface::identifiers(source).collect();
        let mut used: HashMap<usize, BTreeSet<usize>> = HashMap::default();
        let named = self.modules_named_by(&names, &scope);
        let mut work = self.named_by(&names, &named, &scope);
        for module in self.places_of(imports).into_iter().chain(named) {
            used.entry(module).or_default();
        }
        for &module in &closure {
            if is_read_whole(&self.modules[module].path) {
                used.entry(module).or_default();
                work.extend((0..self.modules[module].items.len()).map(|item| (module, item)));
            }
        }
        while let Some((module, item)) = work.pop() {
            if used.entry(module).or_default().insert(item) {
                let item = &self.modules[module].items[item];
                work.extend(&item.uses);
                for &module in &item.modules {
                    used.entry(module).or_default();
                }
            }
        }
        closure
            .iter()
            .filter_map(|place| {
                let module = &self.modules[*place];
                let items = used.get(place)?;
                let imports: BTreeSet<&str> = items
                    .iter()
                    .flat_map(|item| &module.items[*item].modules)
                    .filter(|import| *import != place)
                    .map(|import| self.modules[*import].path.as_str())
                    .collect();
                let imports: Vec<String> = imports.into_iter().map(str::to_owned).collect();
                let mut hashes = Vec::with_capacity(16 * items.len());
                for item in items {
                    let hash = module.items[*item].hash;
                    hashes.extend(hash.lo.to_le_bytes());
                    hashes.extend(hash.hi.to_le_bytes());
                }
                Some(Used {
                    module: module.path.clone(),
                    names: items.iter().map(|item| module.items[*item].name.clone()).collect(),
                    key: unit_cache::DepState::Present {
                        interface_hash: Hash128::of(&hashes),
                        closure_digest: unit_cache::closure_digest(&imports),
                    },
                    imports,
                })
            })
            .collect()
    }

    /// The modules in `scope` which a text with these identifiers can name.
    fn modules_named_by(&self, names: &HashSet<&str>, scope: &HashSet<usize>) -> Vec<usize> {
        names.iter().filter_map(|name| self.by_last.get(*name)).flatten().copied().filter(|place| scope.contains(place)).collect()
    }

    /// The items in `scope` which such a text can name: with a path to one of `modules`, or a C function.
    fn named_by(&self, names: &HashSet<&str>, modules: &[usize], scope: &HashSet<usize>) -> Vec<(usize, usize)> {
        let with_path = modules
            .iter()
            .flat_map(|&place| names.iter().filter_map(move |name| Some((place, *self.modules[place].by_name.get(*name)?))));
        let foreign = names.iter().filter_map(|name| self.foreign.get(*name)).flatten().copied();
        with_path.chain(foreign.filter(|(place, _)| scope.contains(place))).collect()
    }

    /// A module without an interface, because it has an error, has no place.
    fn places_of(&self, modules: &[String]) -> Vec<usize> {
        modules.iter().filter_map(|module| self.places.get(module).copied()).collect()
    }
}
