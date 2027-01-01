//! Plan 467. An interface as the separate items which an importer can name.

use align_hash::{HashMap, HashSet};

use crate::{codec, Hash128, IFnBody, IType, ITypeParam, InterfaceSummary};

/// All items of one name: a unit which names it reads each of them.
pub struct Offer<'a> {
    pub name: &'a str,
    /// Of everything which an importer reads of these items.
    pub hash: Hash128,
    /// Every identifier in them. An item of another one is behind one of these.
    pub names: HashSet<&'a str>,
    /// The C functions which they declare. Every module can call these without a path.
    pub foreign: Vec<&'a str>,
}

/// The items of an interface, in the order of their names.
pub fn offers(summary: &InterfaceSummary) -> Vec<Offer<'_>> {
    let mut items: HashMap<&str, (codec::Writer, HashSet<&str>)> = HashMap::default();
    let mut foreign: HashMap<&str, Vec<&str>> = HashMap::default();
    let mut graphs = summary.owned_json_graphs.iter().map(|graph| (graph.type_name.as_str(), graph)).collect::<HashMap<_, _>>();
    macro_rules! item {
        ($tag:literal, $write:path, $item:expr) => {{
            let (writer, names) = items.entry($item.name.as_str()).or_insert_with(|| (codec::Writer::new(), HashSet::default()));
            writer.u8($tag);
            $write(writer, $item);
            (writer, names)
        }};
    }
    for constant in &summary.consts {
        let (_, names) = item!(0, codec::write_const, constant);
        constant.ty.iter().for_each(|ty| names_of_type(ty, names));
        names.extend(identifiers(&constant.value_src));
    }
    for structure in &summary.structs {
        let (writer, names) = item!(1, codec::write_struct, structure);
        if let Some(graph) = graphs.remove(structure.name.as_str()) {
            codec::write_owned_json_entry(writer, graph);
        }
        names_of_params(&structure.type_params, names);
        structure.fields.iter().for_each(|(_, ty)| names_of_type(ty, names));
        names.extend(structure.generic_body.iter().flat_map(|body| identifiers(body)));
    }
    for sum in &summary.enums {
        let (_, names) = item!(2, codec::write_enum, sum);
        names_of_params(&sum.type_params, names);
        sum.variants.iter().flat_map(|(_, payload)| payload).for_each(|ty| names_of_type(ty, names));
        names.extend(sum.generic_body.iter().flat_map(|body| identifiers(body)));
    }
    for resource in &summary.resources {
        let (_, names) = item!(3, codec::write_resource, resource);
        names_of_params(&resource.type_params, names);
    }
    for function in &summary.fns {
        let (_, names) = item!(4, codec::write_fn, function);
        names_of_params(&function.type_params, names);
        function.params.iter().for_each(|param| names_of_type(&param.ty, names));
        names_of_type(&function.ret, names);
        match &function.body {
            IFnBody::Absent => {}
            IFnBody::GenericTemplate(source) => names.extend(identifiers(source)),
            IFnBody::ConcreteInline { source, externs, .. } => {
                names.extend(identifiers(source));
                foreign.entry(function.name.as_str()).or_default().extend(externs.iter().map(|external| external.name.as_str()));
                for ty in externs.iter().flat_map(|external| external.params.iter().chain([&external.ret])) {
                    names_of_type(ty, names);
                }
            }
        }
    }
    let mut offers: Vec<_> = items
        .into_iter()
        .map(|(name, (writer, names))| Offer {
            name,
            hash: Hash128::of(&writer.buf),
            names,
            foreign: foreign.remove(name).unwrap_or_default(),
        })
        .collect();
    offers.sort_unstable_by_key(|offer| offer.name);
    offers
}

/// The interface with only the items whose names `keep` accepts. It has the hashes of the whole.
pub fn restrict(summary: &InterfaceSummary, keep: impl Fn(&str) -> bool) -> InterfaceSummary {
    macro_rules! kept {
        ($field:ident, $name:ident) => {
            summary.$field.iter().filter(|item| keep(&item.$name)).cloned().collect()
        };
    }
    InterfaceSummary {
        unit: summary.unit.clone(),
        fns: kept!(fns, name),
        structs: kept!(structs, name),
        owned_json_graphs: kept!(owned_json_graphs, type_name),
        enums: kept!(enums, name),
        resources: kept!(resources, name),
        consts: kept!(consts, name),
        capabilities: summary.capabilities.clone(),
        interface_hash: summary.interface_hash,
        impl_hash: summary.impl_hash,
    }
}

/// Everything in `source` which looks like an identifier, also in its comments and strings. Behind
/// a backslash the first letter may be of an escape in a template, so the rest counts too.
pub fn identifiers(source: &str) -> impl Iterator<Item = &str> {
    let in_word = |byte: &u8| *byte == b'_' || byte.is_ascii_alphanumeric();
    let mut at = 0;
    let mut behind_escape = None;
    std::iter::from_fn(move || {
        if let Some(rest) = behind_escape.take() {
            return Some(rest);
        }
        loop {
            let rest = &source.as_bytes()[at..];
            let start = at + rest.iter().position(in_word)?;
            let len = source.as_bytes()[start..].iter().position(|byte| !in_word(byte));
            at = len.map_or(source.len(), |len| start + len);
            if !source.as_bytes()[start].is_ascii_digit() {
                if start > 0 && source.as_bytes()[start - 1] == b'\\' && at > start + 1 {
                    behind_escape = Some(&source[start + 1..at]);
                }
                return Some(&source[start..at]);
            }
        }
    })
}

fn names_of_params<'a>(params: &'a [ITypeParam], names: &mut HashSet<&'a str>) {
    names.extend(params.iter().filter_map(|param| param.bound.as_deref()).flat_map(identifiers));
}

fn names_of_type<'a>(ty: &'a IType, names: &mut HashSet<&'a str>) {
    let mut work = vec![ty];
    while let Some(ty) = work.pop() {
        match ty {
            IType::Named { path, args } => {
                names.extend(identifiers(path));
                work.extend(args);
            }
            IType::FixedArray { element, .. } => work.push(element),
            IType::Tuple(elements) => work.extend(elements),
            IType::Fn { params, ret, .. } => {
                work.extend(params.iter().map(|param| &param.ty));
                work.push(ret);
            }
        }
    }
}
