//! D12 producer-owned static Query metadata thunk generation.

use crate::{
    BuiltStaticArtifact, GeneratedMetaDetail, GeneratedQueryMetaEntry, GeneratedQueryMetaRow,
    generated_query_meta_rows,
};
use align_ast::{BinOp, ParamMode};
use align_interface::{
    Driver, DriverRestriction, MetaNullability, MetaStatementClass, StaticArtifact,
    VerificationState,
};
use align_mir::{Block, Const, Function, Operand, Program, ProgramCall, Rvalue, Stmt, Term};
use align_sema::{IntTy, Scalar, Ty, hir};

use align_mir::QueryMetaTypes as MetaTypes;

fn enum_variant(program: &Program, enum_id: u32, name: &str) -> Result<u32, String> {
    program
        .enums
        .get(enum_id as usize)
        .and_then(|definition| {
            definition
                .variants
                .iter()
                .position(|variant| variant.name == name)
        })
        .and_then(|index| u32::try_from(index).ok())
        .ok_or_else(|| format!("generated QueryMeta enum variant `{name}` is absent"))
}


fn value_id(values: &mut Vec<Ty>, ty: Ty) -> Result<u32, String> {
    let id = u32::try_from(values.len())
        .map_err(|_| "generated QueryMeta thunk has too many values".to_string())?;
    values.push(ty);
    Ok(id)
}


const I64: Ty = Ty::Int(IntTy {
    bits: 64,
    signed: true,
});

/// What one field of a row holds.
#[derive(Clone, PartialEq, Eq)]
enum Field {
    Text(String),
    OptionText(Option<String>),
    Int(i64),
    OptionInt(Option<i64>),
    Variant { enum_id: u32, variant: u32 },
}

/// The fields of one row in the order of `pkg.db.QueryMeta`.
fn row_fields(
    program: &Program,
    types: &MetaTypes,
    row: &GeneratedQueryMetaRow,
) -> Result<[Field; 24], String> {
    let variant = |enum_id, name| {
        enum_variant(program, enum_id, name).map(|variant| Field::Variant { enum_id, variant })
    };
    let text = |value: &String| Field::Text(value.clone());
    let option_text = |value: &Option<String>| Field::OptionText(value.clone());
    Ok([
        text(&row.query_id),
        variant(
            types.driver,
            match row.driver {
                Driver::SQLite => "SQLite",
                Driver::PostgreSQL => "PostgreSQL",
            },
        )?,
        variant(
            types.restriction,
            match row.driver_restriction {
                DriverRestriction::AnySupportedDriver => "AnySupportedDriver",
                DriverRestriction::SQLiteOnly => "SQLiteOnly",
                DriverRestriction::PostgreSQLOnly => "PostgreSQLOnly",
            },
        )?,
        variant(
            types.statement_class,
            match row.statement_class {
                MetaStatementClass::Select => "Select",
                MetaStatementClass::Dml => "Dml",
                MetaStatementClass::Ddl => "Ddl",
                MetaStatementClass::Native => "Native",
                MetaStatementClass::Unknown => "Unknown",
            },
        )?,
        text(&row.artifact_digest),
        variant(
            types.state,
            match row.state {
                VerificationState::Declared => "Declared",
                VerificationState::DatabaseChecked => "DatabaseChecked",
            },
        )?,
        option_text(&row.metadata_fingerprint),
        text(&row.source_sql_hash),
        text(&row.driver_wire_sql_hash),
        Field::Int(row.rewrite_format_version),
        option_text(&row.prepare_identity),
        option_text(&row.schema_identity),
        option_text(&row.server_identity),
        variant(
            types.entry,
            match row.entry {
                GeneratedQueryMetaEntry::Summary => "Summary",
                GeneratedQueryMetaEntry::Parameter => "Parameter",
                GeneratedQueryMetaEntry::Column => "Column",
            },
        )?,
        Field::OptionInt(row.ordinal),
        option_text(&row.source_name),
        option_text(&row.source_alias),
        option_text(&row.logical_type),
        option_text(&row.native_type),
        Field::OptionInt(row.native_type_id),
        option_text(&row.origin_schema),
        option_text(&row.origin_table),
        option_text(&row.origin_column),
        variant(
            types.nullable,
            match row.nullable {
                MetaNullability::Yes => "Yes",
                MetaNullability::No => "No",
                MetaNullability::Unknown => "Unknown",
            },
        )?,
    ])
}

/// Store one field into the row, which is slot 3.
fn store_field(
    values: &mut Vec<Ty>,
    stmts: &mut Vec<Stmt>,
    index: usize,
    field: &Field,
) -> Result<(), String> {
    let mut value = |ty, rvalue| {
        let id = value_id(values, ty)?;
        stmts.push(Stmt::Let(id, rvalue));
        Ok::<_, String>(Operand::Value(id))
    };
    let int = |value: i64| Operand::Const(Const::Int(i128::from(value), I64));
    let stored = match field {
        Field::Text(text) => value(Ty::Str, Rvalue::StrLit(text.clone()))?,
        Field::OptionText(Some(text)) => {
            let text = value(Ty::Str, Rvalue::StrLit(text.clone()))?;
            value(Ty::Option(Scalar::Str), Rvalue::OptionSome(text))?
        }
        Field::OptionText(None) => value(Ty::Option(Scalar::Str), Rvalue::OptionNone)?,
        Field::Int(number) => int(*number),
        Field::OptionInt(number) => value(
            Ty::Option(Scalar::Int(IntTy {
                bits: 64,
                signed: true,
            })),
            number.map_or(Rvalue::OptionNone, |number| Rvalue::OptionSome(int(number))),
        )?,
        Field::Variant { enum_id, variant } => value(
            Ty::Enum(*enum_id),
            Rvalue::MakeEnum {
                enum_id: *enum_id,
                variant: *variant,
                payload: Vec::new(),
            },
        )?,
    };
    let index = u32::try_from(index)
        .map_err(|_| "generated QueryMeta field index exceeds u32::MAX".to_string())?;
    stmts.push(Stmt::StoreField(3, vec![index], stored));
    Ok(())
}

/// Build the one D12 QueryMeta materializer referenced by a Query descriptor header.
pub(crate) fn generate_query_meta_thunk(
    program: &Program,
    symbol: &str,
    artifact: &BuiltStaticArtifact,
) -> Result<(ProgramCall, Function), String> {
    let types = MetaTypes::resolve(program)?;
    let StaticArtifact::Query(query) = &artifact.artifact else {
        return Err("a command cannot generate a QueryMeta thunk".to_string());
    };
    let name = ProgramCall::try_from_logical(&format!("{symbol}$query_meta_v1"))
        .map_err(|_| "generated QueryMeta symbol is invalid".to_string())?;
    let mut candidates = Vec::new();
    for (driver_tag, driver) in [(0u8, Driver::SQLite), (1u8, Driver::PostgreSQL)] {
        if !query
            .driver_entries
            .iter()
            .any(|entry| entry.driver == driver)
        {
            continue;
        }
        for (detail_tag, detail) in [
            (0u8, GeneratedMetaDetail::Names),
            (1u8, GeneratedMetaDetail::Summary),
            (2u8, GeneratedMetaDetail::Full),
        ] {
            for (index, row) in
                generated_query_meta_rows(&artifact.artifact, artifact.digest, driver, detail)?
                    .into_iter()
                    .enumerate()
            {
                candidates.push((
                    driver_tag,
                    detail_tag,
                    i64::try_from(index).map_err(|_| {
                        "generated QueryMeta row index exceeds i64::MAX".to_string()
                    })?,
                    row_fields(program, &types, &row)?,
                ));
            }
        }
    }
    Ok((name.clone(), materializer(name, types.row, candidates)?))
}

/// The function from a driver, a detail and an index to a row, or to none.
///
/// The fields which all rows have in common are stored once before the first test, equal rows
/// share one block, and one block returns whichever row was completed.
fn materializer(
    name: ProgramCall,
    row_id: u32,
    candidates: Vec<(u8, u8, i64, [Field; 24])>,
) -> Result<Function, String> {
    let u8_ty = Ty::Int(IntTy {
        bits: 8,
        signed: false,
    });
    let row_ty = Ty::Struct(row_id);
    let option_ty = Ty::Option(Scalar::Struct(row_id));
    let mut rows: Vec<&[Field; 24]> = Vec::new();
    let targets = candidates
        .iter()
        .map(|(.., fields)| {
            rows.iter().position(|row| *row == fields).unwrap_or_else(|| {
                rows.push(fields);
                rows.len() - 1
            })
        })
        .collect::<Vec<_>>();
    let shared: [bool; 24] =
        std::array::from_fn(|field| rows.iter().all(|row| row[field] == rows[0][field]));
    let block_id = |index: usize| {
        u32::try_from(index).map_err(|_| "generated QueryMeta block count exceeds u32::MAX".to_string())
    };
    // The tests come first, then the rows, the end without a row, and the end with one.
    let none_block = block_id(candidates.len() + rows.len())?;
    let some_block = block_id(candidates.len() + rows.len() + 1)?;
    let mut values = Vec::new();
    let mut blocks = Vec::new();
    for (candidate, ((driver, detail, index, _), target)) in candidates.iter().zip(&targets).enumerate() {
        let mut stmts = Vec::new();
        if candidate == 0 {
            for (index, field) in rows[0].iter().enumerate().filter(|(index, _)| shared[*index]) {
                store_field(&mut values, &mut stmts, index, field)?;
            }
        }
        let driver_eq = value_id(&mut values, Ty::Bool)?;
        stmts.push(Stmt::Let(
            driver_eq,
            Rvalue::Bin(
                BinOp::Eq,
                Operand::Arg(0),
                Operand::Const(Const::Int(i128::from(*driver), u8_ty)),
            ),
        ));
        let detail_eq = value_id(&mut values, Ty::Bool)?;
        stmts.push(Stmt::Let(
            detail_eq,
            Rvalue::Bin(
                BinOp::Eq,
                Operand::Arg(1),
                Operand::Const(Const::Int(i128::from(*detail), u8_ty)),
            ),
        ));
        let driver_detail = value_id(&mut values, Ty::Bool)?;
        stmts.push(Stmt::Let(
            driver_detail,
            Rvalue::Bin(
                BinOp::And,
                Operand::Value(driver_eq),
                Operand::Value(detail_eq),
            ),
        ));
        let index_eq = value_id(&mut values, Ty::Bool)?;
        stmts.push(Stmt::Let(
            index_eq,
            Rvalue::Bin(
                BinOp::Eq,
                Operand::Arg(2),
                Operand::Const(Const::Int(i128::from(*index), I64)),
            ),
        ));
        let matched = value_id(&mut values, Ty::Bool)?;
        stmts.push(Stmt::Let(
            matched,
            Rvalue::Bin(
                BinOp::And,
                Operand::Value(driver_detail),
                Operand::Value(index_eq),
            ),
        ));
        blocks.push(Block {
            id: block_id(candidate)?,
            stmts,
            stmt_lines: Vec::new(),
            term: Term::Branch(
                Operand::Value(matched),
                block_id(candidates.len() + target)?,
                if candidate + 1 == candidates.len() {
                    none_block
                } else {
                    block_id(candidate + 1)?
                },
            ),
        });
    }
    for (target, row) in rows.iter().enumerate() {
        let mut stmts = Vec::new();
        for (index, field) in row.iter().enumerate().filter(|(index, _)| !shared[*index]) {
            store_field(&mut values, &mut stmts, index, field)?;
        }
        blocks.push(Block {
            id: block_id(candidates.len() + target)?,
            stmts,
            stmt_lines: Vec::new(),
            term: Term::Goto(some_block),
        });
    }
    let none = value_id(&mut values, option_ty)?;
    blocks.push(Block {
        id: none_block,
        stmts: vec![Stmt::Let(none, Rvalue::OptionNone)],
        stmt_lines: Vec::new(),
        term: Term::Return(Some(Operand::Value(none))),
    });
    if !rows.is_empty() {
        let loaded = value_id(&mut values, row_ty)?;
        let wrapped = value_id(&mut values, option_ty)?;
        blocks.push(Block {
            id: some_block,
            stmts: vec![
                Stmt::Let(loaded, Rvalue::Load(3)),
                Stmt::Let(wrapped, Rvalue::OptionSome(Operand::Value(loaded))),
            ],
            stmt_lines: Vec::new(),
            term: Term::Return(Some(Operand::Value(wrapped))),
        });
    }

    Ok(Function {
        name,
        params: vec![0, 1, 2],
        param_modes: vec![ParamMode::ByValue; 3],
        borrow_mut_cleanup_slots: vec![None; 3],
        ret: option_ty,
        return_borrow: hir::ReturnBorrowSummary::None,
        return_region: hir::ReturnRegionSummary::None,
        return_cleanup: hir::ReturnCleanupAbi::None,
        slots: vec![u8_ty, u8_ty, I64, row_ty],
        slot_align: vec![None; 4],
        value_tys: values,
        blocks,
        entry: 0,
        exceptional_edges: Vec::new(),
        unrolled: Vec::new(),
        apart: Vec::new(),
        cold: false,
        exportable: false,
        available_externally: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(operand: &Operand, args: &[i128], values: &[Option<Value>]) -> i128 {
        match operand {
            Operand::Arg(index) => args[*index as usize],
            Operand::Const(Const::Int(value, _)) => *value,
            Operand::Value(id) => match values[*id as usize] {
                Some(Value::Bool(value)) => i128::from(value),
                _ => panic!("value {id} is not a number"),
            },
            other => panic!("{other:?} is not a number"),
        }
    }

    #[derive(Clone)]
    enum Value {
        Bool(bool),
        Field(Field),
        Row([Option<Field>; 24]),
    }

    /// Run the function as it is written.
    fn run(function: &Function, args: [i128; 3]) -> Option<[Option<Field>; 24]> {
        let mut values = vec![None; function.value_tys.len()];
        let mut row: [Option<Field>; 24] = std::array::from_fn(|_| None);
        let mut block = function.entry;
        loop {
            let body = function.blocks.iter().find(|body| body.id == block).expect("the block exists");
            for statement in &body.stmts {
                let field = |operand: &Operand, values: &[Option<Value>]| match operand {
                    Operand::Value(id) => match &values[*id as usize] {
                        Some(Value::Field(field)) => field.clone(),
                        _ => panic!("value {id} is not a field"),
                    },
                    other => Field::Int(i64::try_from(number(other, &args, values)).expect("an i64")),
                };
                match statement {
                    Stmt::StoreField(3, path, operand) => row[path[0] as usize] = Some(field(operand, &values)),
                    Stmt::Let(id, rvalue) => {
                        let ty = function.value_tys[*id as usize];
                        values[*id as usize] = Some(match rvalue {
                            Rvalue::Bin(BinOp::Eq, a, b) => Value::Bool(number(a, &args, &values) == number(b, &args, &values)),
                            Rvalue::Bin(BinOp::And, a, b) => Value::Bool(number(a, &args, &values) & number(b, &args, &values) != 0),
                            Rvalue::StrLit(text) => Value::Field(Field::Text(text.clone())),
                            Rvalue::MakeEnum { enum_id, variant, .. } => {
                                Value::Field(Field::Variant { enum_id: *enum_id, variant: *variant })
                            }
                            Rvalue::Load(3) => Value::Row(row.clone()),
                            Rvalue::OptionNone if ty == Ty::Option(Scalar::Str) => Value::Field(Field::OptionText(None)),
                            Rvalue::OptionNone if ty == Ty::Option(Scalar::Struct(7)) => return None,
                            Rvalue::OptionNone => Value::Field(Field::OptionInt(None)),
                            Rvalue::OptionSome(Operand::Value(id)) if matches!(values[*id as usize], Some(Value::Row(_))) => {
                                values[*id as usize].clone().expect("the row was loaded")
                            }
                            Rvalue::OptionSome(operand) => Value::Field(match field(operand, &values) {
                                Field::Text(text) => Field::OptionText(Some(text)),
                                Field::Int(number) => Field::OptionInt(Some(number)),
                                _ => panic!("an option holds a text or a number"),
                            }),
                            other => panic!("unexpected {other:?}"),
                        });
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
            block = match &body.term {
                Term::Goto(next) => *next,
                Term::Branch(condition, yes, no) => if number(condition, &args, &values) != 0 { *yes } else { *no },
                Term::Return(Some(Operand::Value(id))) => match &values[*id as usize] {
                    Some(Value::Row(row)) => return Some(row.clone()),
                    _ => panic!("the result is a row"),
                },
                other => panic!("unexpected {other:?}"),
            };
        }
    }

    #[test]
    fn every_row_is_the_one_which_was_asked_for() {
        let row = |query: &str, ordinal: Option<i64>, name: Option<&str>, version: i64| -> [Field; 24] {
            std::array::from_fn(|index| match index {
                0 => Field::Text(query.to_string()),
                1 | 2 | 3 | 5 | 13 | 23 => Field::Variant { enum_id: 9, variant: index as u32 % 3 },
                4 | 7 | 8 => Field::Text(format!("text {index}")),
                9 => Field::Int(version),
                14 => Field::OptionInt(ordinal),
                15 => Field::OptionText(name.map(str::to_string)),
                19 => Field::OptionInt(None),
                _ => Field::OptionText((index % 2 == 0).then(|| format!("option {index}"))),
            })
        };
        let summary = row("q", None, None, 1);
        let first = row("q", Some(0), Some("a"), 1);
        let cases = [
            vec![],
            vec![(0, 0, 0, summary.clone())],
            // Equal rows for two details, different ones under one index of two drivers.
            vec![
                (0, 0, 0, summary.clone()),
                (0, 1, 0, summary.clone()),
                (0, 1, 1, first.clone()),
                (0, 1, 2, row("q", Some(1), None, 1)),
                (1, 0, 0, row("q", None, None, 2)),
                (1, 2, 1, first),
                (1, 2, 2, row("other", Some(1), Some(""), 1)),
            ],
        ];
        for candidates in cases {
            let name = ProgramCall::try_from_logical("q$query_meta_v1").expect("a valid name");
            let function = materializer(name, 7, candidates.clone()).expect("the function is built");
            for driver in 0..3u8 {
                for detail in 0..4u8 {
                    for index in -1..5i64 {
                        let expected = candidates
                            .iter()
                            .find(|(a, b, c, _)| (*a, *b, *c) == (driver, detail, index))
                            .map(|(.., row)| row.clone().map(Some));
                        let actual = run(&function, [driver.into(), detail.into(), index.into()]);
                        assert!(actual == expected, "{driver} {detail} {index} of {}", candidates.len());
                    }
                }
            }
            let stores = function.blocks.iter().flat_map(|block| &block.stmts).filter(|stmt| matches!(stmt, Stmt::StoreField(..))).count();
            // Of the 24 fields four differ in the last case, which has five different rows.
            assert_eq!(stores, [0, 24, 20 + 4 * 5][candidates.len().min(2)]);
        }
    }

    #[test]
    fn every_field_of_a_row_has_its_place() {
        let mut program = Program::default();
        program.enums = [
            &["SQLite", "PostgreSQL"][..],
            &["AnySupportedDriver", "SQLiteOnly", "PostgreSQLOnly"],
            &["Select", "Dml", "Ddl", "Native", "Unknown"],
            &["Declared", "DatabaseChecked"],
            &["Summary", "Parameter", "Column"],
            &["Yes", "No", "Unknown"],
        ]
        .into_iter()
        .map(|names| hir::EnumDef {
            name: String::new(),
            source_name: String::new(),
            variants: names
                .iter()
                .map(|name| hir::EnumVariant { name: name.to_string(), payload: Vec::new(), field_base: 1 })
                .collect(),
        })
        .collect();
        let types = MetaTypes { row: 0, driver: 0, restriction: 1, statement_class: 2, state: 3, entry: 4, nullable: 5 };
        // Every text is the name of its field.
        let row = GeneratedQueryMetaRow {
            query_id: "query_id".into(),
            driver: Driver::PostgreSQL,
            driver_restriction: DriverRestriction::PostgreSQLOnly,
            statement_class: MetaStatementClass::Native,
            artifact_digest: "artifact_digest".into(),
            state: VerificationState::DatabaseChecked,
            metadata_fingerprint: Some("metadata_fingerprint".into()),
            source_sql_hash: "source_sql_hash".into(),
            driver_wire_sql_hash: "driver_wire_sql_hash".into(),
            rewrite_format_version: 7,
            prepare_identity: Some("prepare_identity".into()),
            schema_identity: Some("schema_identity".into()),
            server_identity: Some("server_identity".into()),
            entry: GeneratedQueryMetaEntry::Column,
            ordinal: Some(8),
            source_name: Some("source_name".into()),
            source_alias: Some("source_alias".into()),
            logical_type: Some("logical_type".into()),
            native_type: Some("native_type".into()),
            native_type_id: Some(9),
            origin_schema: Some("origin_schema".into()),
            origin_table: Some("origin_table".into()),
            origin_column: Some("origin_column".into()),
            nullable: MetaNullability::No,
        };
        let fields = row_fields(&program, &types, &row).expect("the fields");
        for (field, name) in fields.iter().zip(align_mir::QUERY_META_FIELDS) {
            let right = match field {
                Field::Text(text) | Field::OptionText(Some(text)) => text == name,
                Field::OptionText(None) | Field::OptionInt(None) => false,
                Field::Int(number) => (*number, name) == (7, "rewrite_format_version"),
                Field::OptionInt(Some(number)) => [(8, "ordinal"), (9, "native_type_id")].contains(&(*number, name)),
                Field::Variant { enum_id, variant } => [
                    (0, 1, "driver"),
                    (1, 2, "driver_restriction"),
                    (2, 3, "statement_class"),
                    (3, 1, "state"),
                    (4, 2, "entry"),
                    (5, 1, "nullable"),
                ]
                .contains(&(*enum_id, *variant, name)),
            };
            assert!(right, "{name}");
        }
    }
}
