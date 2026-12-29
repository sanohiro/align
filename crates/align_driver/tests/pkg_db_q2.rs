//! pkg.db Q2/D2+D4 native scalar execution owners.

mod common;
use common::*;
mod db_harness;
use db_harness::*;



// ================================================================================================
// Layer-1 migrated cases.
//
// Each is ONE record: the #[test] executes it and layer1_case_fingerprints_match_the_golden
// hashes it, both through `Case`, so the pipeline, module set, child environment, and expected
// exit cannot drift from what actually runs. Module constants are prefixed per case because two
// different cases legitimately define a module named QUERY.
// ================================================================================================
const Q2_SQLITE_CONNECT_MAIN: &str = r#"module main
import pkg.db.sqlite

fn main() -> i32 {
  result := pkg.db.sqlite.connect(":memory:", [
    pkg.db.sqlite.ConnectOption.OpenReadWrite,
    pkg.db.sqlite.ConnectOption.Create,
    pkg.db.sqlite.ConnectOption.BusyTimeoutNs(1),
    pkg.db.sqlite.ConnectOption.Pragma("foreign_keys", "ON"),
    pkg.db.sqlite.ConnectOption.Pragma("application_id", "42"),
  ])
  return match result {
    Ok(connection) => 42
    Err(_) => 1
  }
}
"#;

const Q2_SQLITE_INVALID_CONNECT_MAIN: &str = r#"module main
import pkg.db
import pkg.db.sqlite

fn is_unsupported(result: Result<pkg.db.conn, pkg.db.Error>) -> bool = match result {
  Ok(connection) => false
  Err(error) => match error { Unsupported(_) => true, _ => false }
}

fn main() -> i32 {
  bad_timeout := is_unsupported(pkg.db.sqlite.connect(":memory:", [
    pkg.db.sqlite.ConnectOption.BusyTimeoutNs(0),
  ]))
  conflicting_mode := is_unsupported(pkg.db.sqlite.connect(":memory:", [
    pkg.db.sqlite.ConnectOption.OpenReadOnly,
    pkg.db.sqlite.ConnectOption.Create,
  ]))
  duplicate_pragma := is_unsupported(pkg.db.sqlite.connect(":memory:", [
    pkg.db.sqlite.ConnectOption.Pragma("foreign_keys", "ON"),
    pkg.db.sqlite.ConnectOption.Pragma("FOREIGN_KEYS", "OFF"),
  ]))
  invalid_pragma := is_unsupported(pkg.db.sqlite.connect(":memory:", [
    pkg.db.sqlite.ConnectOption.Pragma("bad-name", "ON"),
  ]))
  if bad_timeout && conflicting_mode && duplicate_pragma && invalid_pragma { return 42 }
  return 1
}
"#;

const Q2_POSTGRES_NUL_MAIN: &str = r#"module main
import pkg.db
import pkg.db.postgres

fn main() -> i32 {
  result := pkg.db.postgres.connect("postgresql://local\0host/db", [])
  return match result {
    Err(error) => match error {
      Encode(contract) => if contract.item == "postgres.connect.url" { 42 } else { 2 }
      _ => 3
    }
    Ok(_) => 1
  }
}
"#;

const Q2_POSTGRES_NATIVE_SCALAR_COMMAND: &str = r#"module app.pg_command
import pkg.db
import pkg.db.postgres

pub Params { value: i64 }

pub fn command() -> pkg.db.command<Params> = pkg.db.postgres.command(
  "UPDATE stub SET value = :value /* COMMAND_OK */",
  [],
  [pkg.db.postgres.CommandOption.ParameterType("value", "int8")],
)

pub fn row_command() -> pkg.db.command<Params> = pkg.db.postgres.command(
  "SELECT :value AS value /* ROW_COMMAND */",
  [],
  [pkg.db.postgres.CommandOption.ParameterType("value", "int8")],
)

pub fn malformed_affected() -> pkg.db.command<Params> = pkg.db.postgres.command(
  "UPDATE stub SET value = :value /* COMMAND_OK AFFECTED_MALFORMED */",
  [],
  [pkg.db.postgres.CommandOption.ParameterType("value", "int8")],
)
"#;

const Q2_POSTGRES_NATIVE_SCALAR_QUERY: &str = r#"module app.pg_query
import pkg.db
import pkg.db.postgres

pub Params { value: i64 }
pub Row { value: i64 }

pub fn one() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn zero() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* ZERO_ROWS */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn bad_first() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* BAD_FIRST */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn valid_first() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* VALID_FIRST */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn constraint() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* NATIVE_CONSTRAINT */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn serialization() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* NATIVE_SERIALIZATION */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn deadlock() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* NATIVE_DEADLOCK */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn cancelled() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* NATIVE_CANCELLED */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)

pub fn null_result() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value /* NULL_RESULT */",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)
"#;

const Q2_POSTGRES_NATIVE_SCALAR_MAIN: &str = r#"module main
import pkg.db
import pkg.db.postgres
import app.pg_command
import app.pg_query

extern "C" {
  fn align_pg_reset()
  fn align_pg_connect_calls() -> i32
  fn align_pg_finish_calls() -> i32
  fn align_pg_execute_calls() -> i32
  fn align_pg_clear_calls() -> i32
  fn align_pg_protocol_ok() -> i32
  fn align_pg_last_timeout() -> i32
}

fn exercise() -> i32 {
  unsafe { align_pg_reset() }
  connected := pkg.db.postgres.connect("postgresql://stub/db", [
    pkg.db.postgres.ConnectOption.ApplicationName("align-q2"),
    pkg.db.postgres.ConnectOption.ConnectTimeoutNs(1),
    pkg.db.postgres.ConnectOption.Parameter("options", "-c statement_timeout=20"),
  ])
  return match connected {
    Err(_) => 1
    Ok(connection) => {
      target := pkg.db.exec_conn(connection)
      statement := app.pg_command.command()
      command := pkg.db.postgres.execute_native(
        target,
        statement,
        app.pg_command.Params { value: 7 },
        [],
        [],
      )
      command_ok := match command {
        Ok(detail) => match detail.rows_affected { Some(value) => value == 2, None => false }
        Err(_) => false
      }
      arena out {
        selected := pkg.db.postgres.one_native(
          target, app.pg_query.one(), app.pg_query.Params { value: 42 }, out, [], [],
        )
        selected_ok := match selected { Ok(row) => row.value == 42, Err(_) => false }
        zero := pkg.db.postgres.one_native(
          target, app.pg_query.zero(), app.pg_query.Params { value: 1 }, out, [], [],
        )
        zero_ok := match zero {
          Err(error) => match error {
            Cardinality(detail) => detail.observed_at_least == 0
            _ => false
          }
          Ok(_) => false
        }
        bad_first := pkg.db.postgres.one_native(
          target, app.pg_query.bad_first(), app.pg_query.Params { value: 5 }, out, [], [],
        )
        bad_first_ok := match bad_first {
          Err(error) => match error { Decode(_) => true, _ => false }
          Ok(_) => false
        }
        valid_first := pkg.db.postgres.one_native(
          target, app.pg_query.valid_first(), app.pg_query.Params { value: 5 }, out, [], [],
        )
        valid_first_ok := match valid_first {
          Err(error) => match error {
            Cardinality(detail) => detail.observed_at_least == 2
            _ => false
          }
          Ok(_) => false
        }
        row_command := pkg.db.postgres.execute_native(
          target,
          app.pg_command.row_command(),
          app.pg_command.Params { value: 9 },
          [],
          [],
        )
        row_command_ok := match row_command {
          Err(error) => match error {
            InvalidQuery(contract) => contract.item == "db.command.row"
            _ => false
          }
          Ok(_) => false
        }
        malformed_affected := pkg.db.postgres.execute_native(
          target,
          app.pg_command.malformed_affected(),
          app.pg_command.Params { value: 9 },
          [],
          [],
        )
        malformed_affected_ok := match malformed_affected {
          Err(error) => match error {
            Native(native) => native.message == "stub execution failure"
              && match native.sqlstate { Some(state) => state == "XX000", None => false }
              && match native.detail { Some(detail) => detail == "stub detail", None => false }
            _ => false
          }
          Ok(_) => false
        }
        constraint := pkg.db.postgres.one_native(
          target, app.pg_query.constraint(), app.pg_query.Params { value: 1 }, out, [], [],
        )
        constraint_ok := match constraint {
          Err(error) => match error {
            Constraint(native) => match native.constraint {
              Some(name) => name == "stub_constraint"
              None => false
            }
            _ => false
          }
          Ok(_) => false
        }
        serialization := pkg.db.postgres.one_native(
          target, app.pg_query.serialization(), app.pg_query.Params { value: 1 }, out, [], [],
        )
        serialization_ok := match serialization {
          Err(error) => match error { Serialization(_) => true, _ => false }
          Ok(_) => false
        }
        deadlock := pkg.db.postgres.one_native(
          target, app.pg_query.deadlock(), app.pg_query.Params { value: 1 }, out, [], [],
        )
        deadlock_ok := match deadlock {
          Err(error) => match error { Deadlock(_) => true, _ => false }
          Ok(_) => false
        }
        cancelled := pkg.db.postgres.one_native(
          target, app.pg_query.cancelled(), app.pg_query.Params { value: 1 }, out, [], [],
        )
        cancelled_ok := match cancelled {
          Err(error) => match error { Cancelled(_) => true, _ => false }
          Ok(_) => false
        }
        null_result := pkg.db.postgres.one_native(
          target, app.pg_query.null_result(), app.pg_query.Params { value: 1 }, out, [], [],
        )
        null_result_ok := match null_result {
          Err(error) => match error {
            Connection(native) => native.message == "stub connection failure"
            _ => false
          }
          Ok(_) => false
        }
        native_calls_ok := unsafe {
          align_pg_connect_calls() == 1 && align_pg_execute_calls() == 12
            && align_pg_clear_calls() == 11 && align_pg_protocol_ok() == 1
            && align_pg_last_timeout() == 2 && align_pg_finish_calls() == 1
        }
        if command_ok && selected_ok && zero_ok && bad_first_ok && valid_first_ok
          && row_command_ok && malformed_affected_ok && constraint_ok && serialization_ok
          && deadlock_ok && cancelled_ok && null_result_ok && native_calls_ok { 42 } else { 2 }
      }
    }
  }
}

fn main() -> i32 {
  result := exercise()
  if result != 42 { return result }
  return unsafe { if align_pg_finish_calls() == 1 { 42 } else { 3 } }
}
"#;

const Q2_POSTGRES_CONNECT_OPTIONS_MAIN: &str = r#"module main
import pkg.db
import pkg.db.postgres

extern "C" {
  fn align_pg_reset()
  fn align_pg_connect_calls() -> i32
  fn align_pg_finish_calls() -> i32
  fn align_pg_encoding_calls() -> i32
  fn align_pg_last_timeout() -> i32
}

fn rejected(url: str, options: slice<pkg.db.postgres.ConnectOption>, item: str) -> bool {
  unsafe { align_pg_reset() }
  result := pkg.db.postgres.connect(url, options)
  error_ok := match result {
    Err(error) => match error {
      Unsupported(contract) => contract.item == item
      Encode(contract) => contract.item == item
      _ => false
    }
    Ok(_) => false
  }
  return unsafe { error_ok && align_pg_connect_calls() == 0 && align_pg_finish_calls() == 0 }
}

fn opens_with_timeout(ns: i64) -> bool {
  result := pkg.db.postgres.connect(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.ConnectTimeoutNs(ns)],
  )
  return match result { Ok(_) => true, Err(_) => false }
}

fn timeout_case(ns: i64, expected_seconds: i32) -> bool {
  unsafe { align_pg_reset() }
  connected := opens_with_timeout(ns)
  return unsafe {
    connected && align_pg_connect_calls() == 1 && align_pg_finish_calls() == 1
      && align_pg_encoding_calls() == 1 && align_pg_last_timeout() == expected_seconds
  }
}

fn connection_failures_close_in_status_order() -> bool {
  unsafe { align_pg_reset() }
  bad := pkg.db.postgres.connect("postgresql://stub/bad-connection", [])
  bad_ok := match bad {
    Err(error) => match error {
      Connection(native) => native.message == "stub connection failure"
      _ => false
    }
    Ok(_) => false
  }
  bad_counts := unsafe {
    align_pg_connect_calls() == 1 && align_pg_finish_calls() == 1
      && align_pg_encoding_calls() == 0
  }
  unsafe { align_pg_reset() }
  encoding := pkg.db.postgres.connect("postgresql://stub/bad-encoding", [])
  encoding_ok := match encoding {
    Err(error) => match error {
      Unsupported(contract) => contract.item == "postgres.connection.client_encoding"
      _ => false
    }
    Ok(_) => false
  }
  encoding_counts := unsafe {
    align_pg_connect_calls() == 1 && align_pg_finish_calls() == 1
      && align_pg_encoding_calls() == 1
  }
  return bad_ok && bad_counts && encoding_ok && encoding_counts
}

fn main() -> i32 {
  invalid_timeout := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.ConnectTimeoutNs(0)],
    "postgres.connect.connect_timeout_ns",
  )
  overflow_timeout := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.ConnectTimeoutNs(2147483647000000001)],
    "postgres.connect.connect_timeout_ns",
  )
  duplicate := rejected(
    "postgresql://stub/db",
    [
      pkg.db.postgres.ConnectOption.ApplicationName("one"),
      pkg.db.postgres.ConnectOption.ApplicationName("two"),
    ],
    "postgres.connect.parameter",
  )
  url_collision := rejected(
    "postgresql://stub/db?application_name=url-app",
    [pkg.db.postgres.ConnectOption.ApplicationName("option-app")],
    "postgres.connect.parameter",
  )
  direct_encoding := rejected(
    "postgresql://stub/db?client_encoding=LATIN1",
    [],
    "postgres.connection.client_encoding",
  )
  option_encoding_a := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.Parameter("options", "-c client_encoding=LATIN1")],
    "postgres.connection.client_encoding",
  )
  option_encoding_b := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.Parameter("options", "-cCLIENT-ENCODING=LATIN1")],
    "postgres.connection.client_encoding",
  )
  option_encoding_c := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.Parameter("options", "--CLIENT_ENCODING=LATIN1")],
    "postgres.connection.client_encoding",
  )
  malformed_c := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.Parameter("options", "-c")],
    "postgres.connect.options",
  )
  malformed_escape := rejected(
    "postgresql://stub/db",
    [pkg.db.postgres.ConnectOption.Parameter("options", "statement_timeout=20\\")],
    "postgres.connect.options",
  )
  timeout_one := timeout_case(1, 2)
  timeout_second := timeout_case(1000000000, 2)
  timeout_two := timeout_case(2000000000, 2)
  timeout_three := timeout_case(2000000001, 3)
  if !invalid_timeout { return 10 }
  if !overflow_timeout { return 11 }
  if !duplicate { return 12 }
  if !url_collision { return 13 }
  if !direct_encoding { return 14 }
  if !option_encoding_a { return 15 }
  if !option_encoding_b { return 16 }
  if !option_encoding_c { return 17 }
  if !malformed_c { return 18 }
  if !malformed_escape { return 19 }
  if !timeout_one { return 20 }
  if !timeout_second { return 22 }
  if !timeout_two { return 23 }
  if !timeout_three { return 24 }
  if !connection_failures_close_in_status_order() { return 21 }
  return 42
}
"#;

const Q2_POSTGRES_BYTEA_CODEC: &str = r#"module pkg.db.codec_test
import pkg.db.internal.postgres

fn byte_at(pointer: raw, offset: i64) -> u8 {
  unsafe { return raw.load(pointer, offset) }
}

pub fn run() -> i32 {
  mut input := buffer(4)
  input.put_u8(0)
  input.put_u8(15)
  input.put_u8(16)
  input.put_u8(255)
  bytes := input.bytes()
  text := pkg.db.internal.postgres.encode_bytea_text(bytes)
  binary := pkg.db.internal.postgres.encode_bytea_binary(bytes)
  unsafe {
    text_ok := pkg.db.internal.postgres.bytea_text_length(bytes) == 10
      && byte_at(text, 0) == 92
      && byte_at(text, 1) == 120
      && byte_at(text, 2) == 48
      && byte_at(text, 3) == 48
      && byte_at(text, 4) == 48
      && byte_at(text, 5) == 102
      && byte_at(text, 6) == 49
      && byte_at(text, 7) == 48
      && byte_at(text, 8) == 102
      && byte_at(text, 9) == 102
      && byte_at(text, 10) == 0
    binary_ok := pkg.db.internal.postgres.bytea_binary_length(bytes) == 4
      && byte_at(binary, 0) == 0
      && byte_at(binary, 1) == 15
      && byte_at(binary, 2) == 16
      && byte_at(binary, 3) == 255
    pkg.db.internal.postgres.free_bytea_buffer(text)
    pkg.db.internal.postgres.free_bytea_buffer(binary)
    if text_ok && binary_ok { return 42 }
    return 1
  }
}

"#;

const Q2_POSTGRES_BYTEA_MAIN: &str = r#"module main
import pkg.db.codec_test

fn main() -> i32 = pkg.db.codec_test.run()
"#;

const Q2_COMMON_POSTGRES_QUERY: &str = r#"module app.common_pg
import pkg.db
import pkg.db.postgres

pub Params { value: i64 }
pub Row { value: i64 }

pub fn command() -> pkg.db.command<Params> = pkg.db.postgres.command(
  "UPDATE stub SET value = :value /* COMMAND_OK */",
  [],
  [pkg.db.postgres.CommandOption.ParameterType("value", "int8")],
)

pub fn query() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT CAST(:value AS BIGINT) AS value",
  [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "int8")],
)
"#;

const Q2_COMMON_POSTGRES_MAIN: &str = r#"module main
import pkg.db
import pkg.db.postgres
import app.common_pg

extern "C" {
  fn align_pg_reset()
  fn align_pg_connect_calls() -> i32
  fn align_pg_execute_calls() -> i32
  fn align_pg_clear_calls() -> i32
}

fn main() -> i32 {
  unsafe { align_pg_reset() }
  connected := pkg.db.postgres.connect("postgresql://stub/db", [])
  return match connected {
    Err(_) => 1
    Ok(connection) => {
      target := pkg.db.exec_conn(connection)
      command := pkg.db.execute(
        target,
        app.common_pg.command(),
        app.common_pg.Params { value: 7 },
        [],
      )
      command_ok := match command {
        Ok(result) => match result.rows_affected { Some(value) => value == 2, None => false }
        Err(_) => false
      }
      arena out {
        selected := pkg.db.one(
          target,
          app.common_pg.query(),
          app.common_pg.Params { value: 42 },
          out,
          [],
        )
        selected_ok := match selected { Ok(row) => row.value == 42, Err(_) => false }
        native_ok := unsafe {
          align_pg_connect_calls() == 1 && align_pg_execute_calls() == 2
            && align_pg_clear_calls() == 2
        }
        if command_ok && selected_ok && native_ok { 42 } else { 2 }
      }
    }
  }
}
"#;

const Q2_INHERITED_ENVIRONMENT_MAIN: &str = r#"module main
import std.env
import pkg.db
import pkg.db.sqlite
import pkg.db.postgres

fn main() -> i32 {
  optional := env.get("ALIGN_DB_Q2_INHERITED") else { return 3 }
  return match optional {
    Some(value) => if value == "inherited-value" { 42 } else { 2 }
    None => 1
  }
}
"#;

const CASE_SQLITE_CONNECT: Case = Case {
    label: "pkg-db-q2-sqlite-connect",
    runner: RunnerKind::WholeProgram,
    needs: Needs::Backend,
    links: &[],
    counters: &[],
    modules: q2_modules,
    main: Q2_SQLITE_CONNECT_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

const CASE_SQLITE_INVALID_CONNECT: Case = Case {
    label: "pkg-db-q2-sqlite-invalid-connect",
    runner: RunnerKind::WholeProgram,
    needs: Needs::Backend,
    links: &[],
    counters: &[],
    modules: q2_modules,
    main: Q2_SQLITE_INVALID_CONNECT_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

const CASE_POSTGRES_NUL: Case = Case {
    label: "pkg-db-q2-postgres-nul",
    runner: RunnerKind::WholeProgram,
    needs: Needs::Backend,
    links: &[],
    counters: &[],
    modules: q2_modules,
    main: Q2_POSTGRES_NUL_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

fn q2_postgres_native_scalar_modules() -> Vec<(&'static str, &'static str)> {
    let mut modules = q2_modules();
    modules.push(("app/pg_command.align", Q2_POSTGRES_NATIVE_SCALAR_COMMAND));
    modules.push(("app/pg_query.align", Q2_POSTGRES_NATIVE_SCALAR_QUERY));
    modules
}

const CASE_POSTGRES_NATIVE_SCALAR: Case = Case {
    label: "pkg-db-q2-postgres-native-scalar",
    runner: RunnerKind::PerUnitC,
    needs: Needs::BackendAndCc,
    links: &[&PG],
    counters: &[],
    modules: q2_postgres_native_scalar_modules,
    main: Q2_POSTGRES_NATIVE_SCALAR_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

const CASE_POSTGRES_CONNECT_OPTIONS: Case = Case {
    label: "pkg-db-q2-postgres-connect-options",
    runner: RunnerKind::PerUnitC,
    needs: Needs::BackendAndCc,
    links: &[&PG],
    counters: &[],
    modules: q2_modules,
    main: Q2_POSTGRES_CONNECT_OPTIONS_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

fn q2_postgres_bytea_modules() -> Vec<(&'static str, &'static str)> {
    let mut modules = q2_modules();
    modules.push(("pkg/db/codec_test.align", Q2_POSTGRES_BYTEA_CODEC));
    modules
}

const CASE_POSTGRES_BYTEA: Case = Case {
    label: "pkg-db-q2-postgres-bytea",
    runner: RunnerKind::WholeProgram,
    needs: Needs::Backend,
    links: &[],
    counters: &[],
    modules: q2_postgres_bytea_modules,
    main: Q2_POSTGRES_BYTEA_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

fn q2_common_postgres_modules() -> Vec<(&'static str, &'static str)> {
    let mut modules = q2_modules();
    modules.push(("app/common_pg.align", Q2_COMMON_POSTGRES_QUERY));
    modules
}

const CASE_COMMON_POSTGRES: Case = Case {
    label: "pkg-db-q2-common-postgres",
    runner: RunnerKind::PerUnitC,
    needs: Needs::BackendAndCc,
    links: &[&PG],
    counters: &[],
    modules: q2_common_postgres_modules,
    main: Q2_COMMON_POSTGRES_MAIN,
    envs: &[],
    expected_exit: 42,
    expect_counters: &[],
};

const CASE_INHERITED_ENVIRONMENT: Case = Case {
    label: "pkg-db-q2-inherited-environment",
    runner: RunnerKind::WholeProgram,
    needs: Needs::Backend,
    links: &[],
    counters: &[],
    modules: q2_modules,
    main: Q2_INHERITED_ENVIRONMENT_MAIN,
    envs: &[("ALIGN_DB_Q2_INHERITED", "inherited-value")],
    expected_exit: 42,
    expect_counters: &[],
};

/// Every Layer-1 case in this suite, for the fingerprint golden.
const LAYER1_CASES: &[&Case] = &[
    &CASE_SQLITE_CONNECT,
    &CASE_SQLITE_INVALID_CONNECT,
    &CASE_POSTGRES_NUL,
    &CASE_POSTGRES_NATIVE_SCALAR,
    &CASE_POSTGRES_CONNECT_OPTIONS,
    &CASE_POSTGRES_BYTEA,
    &CASE_COMMON_POSTGRES,
    &CASE_INHERITED_ENVIRONMENT,
];

/// The shared suite module list — deliberately empty.
///
/// q2's owners exercise the package surface directly, and the minimality of each program is part of
/// what it proves (see 16-test-policy.md, "Build-once/run-many is not applied to q2"). The few
/// cases that need an app module add their own on top of this.
fn q2_modules() -> Vec<(&'static str, &'static str)> {
    Vec::new()
}

/// The layout the non-`Case` owners use, derived from the same module list the cases use.
fn package_files(main: &str) -> Layout {
    let mut layout = Layout::new();
    for (path, source) in q2_modules() {
        layout = layout.module(path, source);
    }
    layout.main(main)
}

#[test]
fn sqlite_connect_mir_retains_private_native_helpers() {
    let main = r#"module main
import pkg.db.sqlite

fn main() -> i32 {
  result := pkg.db.sqlite.connect(":memory:", [])
  return match result { Ok(_) => 42, Err(_) => 1 }
}
"#;
    let files = package_files(main);
    let whole = whole_mir_multi("pkg-db-q2-sqlite-helper-whole", &files.files(), "main.align");
    assert!(whole.contains("fn pkg.db.sqlite$c_string("), "{whole}");
    assert!(
        whole.contains("call program pkg.db.sqlite$c_string("),
        "{whole}"
    );

    let per_unit = build_per_unit_multi("pkg-db-q2-sqlite-helper-unit", &files.files(), "main.align");
    let sqlite = align_mir::print::program_to_string(&per_unit.unit("pkg.db.sqlite").mir);
    assert!(sqlite.contains("fn pkg.db.sqlite$c_string("), "{sqlite}");
    assert!(
        sqlite.contains("call program pkg.db.sqlite$c_string("),
        "{sqlite}"
    );
}

#[test]
fn sqlite_connect_configures_and_drops_one_native_connection() {
    CASE_SQLITE_CONNECT.run();
}

#[test]
fn sqlite_connect_rejects_invalid_input_before_open() {
    CASE_SQLITE_INVALID_CONNECT.run();
}

#[test]
fn postgres_connect_rejects_embedded_nul_before_libpq() {
    CASE_POSTGRES_NUL.run();
}

#[test]
fn sqlite_native_command_and_one_execute_generated_i64_thunks() {
    if !backend_available() {
        return;
    }
    const SETUP: &str = r#"module app.setup
import pkg.db
import pkg.db.sqlite

pub Params { marker: i64 }

pub fn command() -> pkg.db.command<Params> =
  pkg.db.sqlite.command("CREATE TABLE items AS SELECT :marker AS value WHERE 0", [], [])
"#;
    const READ: &str = r#"module app.read
import pkg.db
import pkg.db.sqlite

pub Params { value: i64 }
pub Row { value: i64 }

pub fn query() -> pkg.db.query<Params, Row> =
  pkg.db.sqlite.query("SELECT CAST(:value AS INTEGER) AS value", [], [])
"#;
    const ITEMS: &str = r#"module app.items
import pkg.db
import pkg.db.sqlite

pub Params { value: i64 }
pub Row { value: i64 }

pub fn insert() -> pkg.db.command<Params> =
  pkg.db.sqlite.command("INSERT INTO items(value) VALUES (:value), (:value)", [], [])

pub fn query() -> pkg.db.query<Params, Row> =
  pkg.db.sqlite.query("SELECT value AS value FROM items WHERE value = :value", [], [])
"#;
    const MALFORMED: &str = r#"module app.malformed
import pkg.db
import pkg.db.sqlite

pub Params { marker: i64 }
pub Row { value: i64 }

pub fn setup() -> pkg.db.command<Params> = pkg.db.sqlite.command(
  "CREATE TABLE malformed_items AS SELECT :marker AS marker, 'bad' AS value WHERE 0",
  [],
  [],
)

pub fn insert() -> pkg.db.command<Params> = pkg.db.sqlite.command(
  "INSERT INTO malformed_items(marker, value) VALUES (:marker, 'bad'), (:marker, :marker)",
  [],
  [],
)

pub fn bad_first() -> pkg.db.query<Params, Row> = pkg.db.sqlite.query(
  "SELECT value AS value FROM malformed_items WHERE marker = :marker ORDER BY rowid",
  [],
  [],
)

pub fn valid_first() -> pkg.db.query<Params, Row> = pkg.db.sqlite.query(
  "SELECT value AS value FROM malformed_items WHERE marker = :marker ORDER BY rowid DESC",
  [],
  [],
)
"#;
    const TIMEOUT: &str = r#"module app.timeout
import pkg.db
import pkg.db.sqlite

pub Params { marker: i64 }
pub Row { timeout: i64 }

pub fn query() -> pkg.db.query<Params, Row> = pkg.db.sqlite.query(
  "SELECT timeout AS timeout FROM pragma_busy_timeout WHERE :marker = :marker",
  [],
  [],
)
"#;
    const INVALID: &str = r#"module app.invalid
import pkg.db
import pkg.db.sqlite

pub Params { value: i64 }
pub Row { value: i64 }

pub fn row_command() -> pkg.db.command<Params> = pkg.db.sqlite.command(
  "SELECT :value AS value",
  [],
  [],
)
"#;
    let main = r#"module main
import pkg.db
import pkg.db.sqlite
import app.setup
import app.read
import app.items
import app.malformed
import app.timeout
import app.invalid

fn main() -> i32 {
  connected := pkg.db.sqlite.connect(":memory:", [
    pkg.db.sqlite.ConnectOption.BusyTimeoutNs(3000000),
  ])
  return match connected {
    Err(_) => 1
    Ok(connection) => {
      target := pkg.db.exec_conn(connection)
      executed := pkg.db.sqlite.execute_native(
        target,
        app.setup.command(),
        app.setup.Params { marker: 1 },
        [],
        [],
      )
      match executed {
        Err(error) => match error {
          Unsupported(_) => 2
          InvalidQuery(_) => 4
          Connection(native) => {
            print(native.message)
            match native.extended_code { Some(code) => code as i32, None => 5 }
          }
          Decode(_) => 6
          DriverMismatch(_) => 7
          _ => 8
        }
        Ok(_) => arena out {
          during_timeout := pkg.db.sqlite.one_native(
            target,
            app.timeout.query(),
            app.timeout.Params { marker: 1 },
            out,
            [],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(7000000)],
          )
          after_timeout := pkg.db.sqlite.one_native(
            target, app.timeout.query(), app.timeout.Params { marker: 1 }, out, [], [],
          )
          during_timeout_ok := match during_timeout {
            Ok(row) => row.timeout == 7
            Err(_) => false
          }
          after_timeout_ok := match after_timeout {
            Ok(row) => row.timeout == 3
            Err(_) => false
          }
          common_winner := pkg.db.sqlite.one_native(
            target,
            app.read.query(),
            app.read.Params { value: 1 },
            out,
            [pkg.db.ExecuteOption.TimeoutNs(0)],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(0)],
          )
          common_winner_ok := match common_winner {
            Err(error) => match error {
              Unsupported(contract) => contract.item == "db.execute.timeout_ns"
              _ => false
            }
            Ok(_) => false
          }
          bad_native := pkg.db.sqlite.one_native(
            target,
            app.read.query(),
            app.read.Params { value: 1 },
            out,
            [],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(0)],
          )
          duplicate_native := pkg.db.sqlite.one_native(
            target,
            app.read.query(),
            app.read.Params { value: 1 },
            out,
            [],
            [
              pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(1000000),
              pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(2000000),
            ],
          )
          overflow_native := pkg.db.sqlite.one_native(
            target,
            app.read.query(),
            app.read.Params { value: 1 },
            out,
            [],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(2147483647000001)],
          )
          bad_native_ok := match bad_native {
            Err(error) => match error {
              Unsupported(contract) => contract.item == "sqlite.execute.busy_timeout_ns"
              _ => false
            }
            Ok(_) => false
          }
          duplicate_native_ok := match duplicate_native {
            Err(error) => match error {
              Unsupported(contract) => contract.item == "sqlite.execute.busy_timeout_ns"
              _ => false
            }
            Ok(_) => false
          }
          overflow_native_ok := match overflow_native {
            Err(error) => match error {
              Unsupported(contract) => contract.item == "sqlite.execute.busy_timeout_ns"
              _ => false
            }
            Ok(_) => false
          }
          if !during_timeout_ok || !after_timeout_ok || !common_winner_ok
            || !bad_native_ok || !duplicate_native_ok || !overflow_native_ok {
            return 11
          }
          zero := pkg.db.sqlite.one_native(
            target,
            app.items.query(),
            app.items.Params { value: 7 },
            out,
            [],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(9000000)],
          )
          zero_ok := match zero {
            Err(error) => match error {
              Cardinality(detail) => detail.observed_at_least == 0
              _ => false
            }
            Ok(_) => false
          }
          after_zero := pkg.db.sqlite.one_native(
            target, app.timeout.query(), app.timeout.Params { marker: 1 }, out, [], [],
          )
          after_zero_ok := match after_zero { Ok(row) => row.timeout == 3, Err(_) => false }
          inserted := pkg.db.sqlite.execute_native(
            target, app.items.insert(), app.items.Params { value: 7 }, [], [],
          )
          inserted_ok := match inserted {
            Ok(detail) => match detail.rows_affected { Some(count) => count == 2, None => false }
            Err(_) => false
          }
          many := pkg.db.sqlite.one_native(
            target, app.items.query(), app.items.Params { value: 7 }, out, [], [],
          )
          many_ok := match many {
            Err(error) => match error {
              Cardinality(detail) => detail.observed_at_least == 2
              _ => false
            }
            Ok(_) => false
          }
          if !zero_ok || !after_zero_ok || !inserted_ok || !many_ok { return 9 }
          malformed_setup := pkg.db.sqlite.execute_native(
            target, app.malformed.setup(), app.malformed.Params { marker: 11 }, [], [],
          )
          malformed_insert := pkg.db.sqlite.execute_native(
            target, app.malformed.insert(), app.malformed.Params { marker: 11 }, [], [],
          )
          setup_ok := match malformed_setup { Ok(_) => true, Err(_) => false }
          insert_ok := match malformed_insert { Ok(_) => true, Err(_) => false }
          bad_first := pkg.db.sqlite.one_native(
            target,
            app.malformed.bad_first(),
            app.malformed.Params { marker: 11 },
            out,
            [],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(11000000)],
          )
          bad_first_ok := match bad_first {
            Err(error) => match error { Decode(_) => true, _ => false }
            Ok(_) => false
          }
          valid_first := pkg.db.sqlite.one_native(
            target, app.malformed.valid_first(), app.malformed.Params { marker: 11 }, out, [], [],
          )
          valid_first_ok := match valid_first {
            Err(error) => match error {
              Cardinality(detail) => detail.observed_at_least == 2
              _ => false
            }
            Ok(_) => false
          }
          after_bad_first := pkg.db.sqlite.one_native(
            target, app.timeout.query(), app.timeout.Params { marker: 1 }, out, [], [],
          )
          after_bad_first_ok := match after_bad_first {
            Ok(row) => row.timeout == 3
            Err(_) => false
          }
          if !setup_ok || !insert_ok || !bad_first_ok || !after_bad_first_ok
            || !valid_first_ok { return 10 }
          row_command := pkg.db.sqlite.execute_native(
            target,
            app.invalid.row_command(),
            app.invalid.Params { value: 13 },
            [],
            [pkg.db.sqlite.ExecuteOption.BusyTimeoutNs(13000000)],
          )
          row_command_ok := match row_command {
            Err(error) => match error {
              InvalidQuery(contract) => contract.item == "db.command.row"
              _ => false
            }
            Ok(_) => false
          }
          after_invalid := pkg.db.sqlite.one_native(
            target, app.timeout.query(), app.timeout.Params { marker: 1 }, out, [], [],
          )
          after_invalid_ok := match after_invalid {
            Ok(row) => row.timeout == 3
            Err(_) => false
          }
          if !row_command_ok || !after_invalid_ok {
            return 12
          }
          selected := pkg.db.sqlite.one_native(
            target, app.read.query(), app.read.Params { value: 42 }, out, [], [],
          )
          match selected { Ok(row) => row.value as i32, Err(_) => 3 }
        }
      }
    }
  }
}
"#;
    let files = package_files(main)
        .module("app/setup.align", SETUP)
        .module("app/read.align", READ)
        .module("app/items.align", ITEMS)
        .module("app/malformed.align", MALFORMED)
        .module("app/timeout.align", TIMEOUT)
        .module("app/invalid.align", INVALID);
    let built = build_per_unit_multi("pkg-db-q2-sqlite-native-scalar", &files.files(), "main.align");
    let main_mir = align_mir::print::program_to_string(&built.unit("main").mir);
    assert!(
        main_mir.contains("fn main("),
        "entry MIR lost main:\n{main_mir}"
    );
    let callbacks_mir = align_mir::print::program_to_string(&built.unit("pkg.db.internal").mir);
    assert!(
        callbacks_mir.contains("fn pkg.db.internal$bind_i64_v1("),
        "summary: {:?}\n{callbacks_mir}",
        built.unit("pkg.db.internal").summary.fns,
    );
    assert!(
        callbacks_mir.contains("fn pkg.db.internal$validate_row_count_v1("),
        "{callbacks_mir}"
    );
    assert!(
        callbacks_mir.contains("fn pkg.db.internal$validate_i64_v1("),
        "{callbacks_mir}"
    );
    assert!(
        callbacks_mir.contains("fn pkg.db.internal$read_i64_v1("),
        "{callbacks_mir}"
    );
    let output = built.link_and_run();
    assert_eq!(
        output.status.code(),
        Some(42),
        "stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn postgres_native_command_and_one_own_buffered_results() {
    CASE_POSTGRES_NATIVE_SCALAR.run();
}

#[test]
fn postgres_connect_options_validate_before_open_and_close_once() {
    CASE_POSTGRES_CONNECT_OPTIONS.run();
}

#[test]
fn common_surface_dispatches_to_sqlite_without_driver_cycle() {
    if !backend_available() {
        return;
    }
    const COMMAND: &str = r#"module app.common_command
import pkg.db

pub Params { marker: i64 }

pub fn create() -> pkg.db.command<Params> = pkg.db.command(
  "CREATE TABLE common_items AS SELECT :marker AS value WHERE 0",
  [],
)
"#;
    const QUERY: &str = r#"module app.common_query
import pkg.db

pub Params { value: i64 }
pub Row { value: i64 }

pub fn one() -> pkg.db.query<Params, Row> = pkg.db.query(
  "SELECT CAST(:value AS INTEGER) AS value",
  [],
)
"#;
    let main = r#"module main
import std.crypto
import pkg.db
import pkg.db.sqlite
import app.common_command
import app.common_query

fn main() -> i32 {
  connected := pkg.db.sqlite.connect(":memory:", [])
  return match connected {
    Err(_) => 1
    Ok(connection) => {
      target := pkg.db.exec_conn(connection)
      created := pkg.db.execute(
        target,
        app.common_command.create(),
        app.common_command.Params { marker: 1 },
        [],
      )
      created_ok := match created {
        Ok(result) => match result.rows_affected { Some(value) => value == 0, None => false }
        Err(_) => false
      }
      arena out {
        selected := pkg.db.one(
          target,
          app.common_query.one(),
          app.common_query.Params { value: 42 },
          out,
          [],
        )
        selected_ok := match selected { Ok(row) => row.value == 42, Err(_) => false }
        timeout := pkg.db.one(
          target,
          app.common_query.one(),
          app.common_query.Params { value: 42 },
          out,
          [pkg.db.ExecuteOption.TimeoutNs(0)],
        )
        timeout_ok := match timeout {
          Err(error) => match error {
            Unsupported(contract) => contract.item == "db.execute.timeout_ns"
            _ => false
          }
          Ok(_) => false
        }
        digest := crypto.sha256("libpq link order")
        crypto_ok := digest.len() == 32
        if created_ok && selected_ok && timeout_ok && crypto_ok { 42 } else { 2 }
      }
    }
  }
}

"#;
    let files = package_files(main)
        .module("app/common_command.align", COMMAND)
        .module("app/common_query.align", QUERY);
    let whole = build_and_run_multi_with_static_descriptors(
        "pkg-db-q2-common-sqlite-whole",
        &files.files(),
        "main.align",
    );
    assert_eq!(
        whole.status.code(),
        Some(42),
        "whole stdout: {}; stderr: {}",
        String::from_utf8_lossy(&whole.stdout),
        String::from_utf8_lossy(&whole.stderr),
    );
    let built = build_per_unit_multi("pkg-db-q2-common-sqlite", &files.files(), "main.align");
    let link_libs = built.link_libs_union();
    assert!(
        link_libs.iter().any(|linked| linked.name() == "pq"),
        "missing libpq: {link_libs:?}"
    );
    let ordered_link_libs = order_link_libs(&link_libs);
    let position = |library: &str| {
        ordered_link_libs
            .iter()
            .rposition(|linked| linked.name() == library)
            .unwrap_or_else(|| {
                panic!("missing `{library}` in ordered link list: {ordered_link_libs:?}")
            })
    };
    assert!(
        position("pq") < position("ssl")
            && position("ssl") < position("crypto")
            && position("crypto") < position("zstd")
            && position("zstd") < position("z"),
        "libpq native closure must be ordered dependent-first: {ordered_link_libs:?}"
    );
    let output = built.link_and_run();
    assert_eq!(
        output.status.code(),
        Some(42),
        "stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let main_mir = align_mir::print::program_to_string(&built.unit("main").mir);
    assert!(
        main_mir.contains("call_with_cleanup program pkg.db.internal.sqlite$execute_prevalidated$"),
        "common execute did not lower to the SQLite engine:\n{main_mir}"
    );
    assert!(
        main_mir.contains("call_with_cleanup program pkg.db.internal.sqlite$rows_prevalidated$")
            && main_mir
                .contains("call_with_cleanup program pkg.db.internal.sqlite$next_prevalidated$"),
        "common one did not lower through SQLite streaming:\n{main_mir}"
    );
}

#[test]
fn postgres_bytea_codecs_preserve_text_and_binary_boundaries() {
    CASE_POSTGRES_BYTEA.run();
}

#[test]
fn common_surface_dispatches_to_postgres_engine() {
    CASE_COMMON_POSTGRES.run();
}

#[test]
fn postgres_required_mode_requires_configuration() {
    assert_ne!(
        live_postgres(),
        LiveDecision::Fail,
        "ALIGN_DB_POSTGRES_REQUIRED=1 requires ALIGN_DB_POSTGRES_URL"
    );
}

#[test]
fn inherited_environment_survives_pkg_db_link_closure() {
    CASE_INHERITED_ENVIRONMENT.run();
}

#[test]
fn postgres_required_portable_query_runs_against_both_drivers() {
    if !backend_available() {
        return;
    }
    let Some(postgres_url) = live_postgres_url("postgres portable-query integration") else {
        return;
    };
    const QUERY: &str = r#"module app.portable_query
import pkg.db

pub Params { value: i64 }
pub Row { value: i64 }

pub fn query() -> pkg.db.query<Params, Row> = pkg.db.query(
  "SELECT CAST(:value AS BIGINT) AS value",
  [],
)
"#;
    let main = r#"module main
import pkg.db
import pkg.db.sqlite
import pkg.db.postgres
import app.portable_query

fn run(url: str) -> i32 {
  sqlite := pkg.db.sqlite.connect(":memory:", [])
  postgres := pkg.db.postgres.connect(url, [])
  return match sqlite {
    Err(_) => 2
    Ok(sqlite_connection) => match postgres {
      Err(_) => 3
      Ok(postgres_connection) => {
        sqlite_target := pkg.db.exec_conn(sqlite_connection)
        postgres_target := pkg.db.exec_conn(postgres_connection)
        arena sqlite_out {
          sqlite_row := pkg.db.one(
            sqlite_target,
            app.portable_query.query(),
            app.portable_query.Params { value: 42 },
            sqlite_out,
            [],
          )
          sqlite_ok := match sqlite_row { Ok(row) => row.value == 42, Err(_) => false }
          arena postgres_out {
            postgres_row := pkg.db.one(
              postgres_target,
              app.portable_query.query(),
              app.portable_query.Params { value: 42 },
              postgres_out,
              [],
            )
            postgres_ok := match postgres_row { Ok(row) => row.value == 42, Err(_) => false }
            if sqlite_ok && postgres_ok { 42 } else { 4 }
          }
        }
      }
    }
  }
}

fn main(args: array<str>) -> Result<(), Error> {
  print(run(args[1]))
  return Ok(())
}
"#;
    // The live case's own layout, through the same builder every other case uses.
    let files = package_files(main).module("app/portable_query.align", QUERY);
    let output = build_and_run_multi_with_static_descriptors_args_with_env(
        "pkg-db-q2-required-postgres-portable",
        &files.files(),
        "main.align",
        &[postgres_url.as_str()],
        &[],
    );
    assert!(
        output.status.success(),
        "status: {:?}; stdout: {}; stderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "42\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn postgres_required_float_text_preserves_finite_extremes() {
    if !backend_available() {
        return;
    }
    let Some(url) = live_postgres_url("PostgreSQL canonical float Text parameters") else {
        return;
    };
    const QUERY: &str = r#"module app.float_text_query
import pkg.db
import pkg.db.postgres

pub Params { value: f64 }
pub Row { bits: str }
pub fn query() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT encode(float8send(CAST(:value AS float8)), 'hex') AS bits", [],
  [pkg.db.postgres.QueryOption.ParameterType("value", "float8")],
)
"#;
    const ROUNDED: &str = r#"module app.float_rounded
import pkg.db
import pkg.db.postgres

pub Params { digits: str }
pub Row { setting: str, value: f64 }
pub fn query() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT set_config('extra_float_digits', CAST(:digits AS text), false) AS setting, 1.7976931348623157e308::float8 AS value",
  [], [],
)
"#;
    // The server states the exact bits of every value it sends as text.
    const RESULTS: &str = r#"module app.float_results
import pkg.db
import pkg.db.postgres

pub Params { count: i64 }
pub Row { wide: f64, wide_bits: i64, narrow: f32, narrow_bits: i32 }
pub fn query() -> pkg.db.query<Params, Row> = pkg.db.postgres.query(
  "SELECT wide AS wide, ('x' || encode(float8send(wide), 'hex'))::bit(64)::int8 AS wide_bits, wide::float4 AS narrow, ('x' || encode(float4send(wide::float4), 'hex'))::bit(32)::int4 AS narrow_bits FROM (SELECT CASE WHEN n < 100 THEN (n * 0.1)::float8 WHEN n = 100 THEN 'NaN'::float8 WHEN n = 101 THEN 'Infinity'::float8 WHEN n = 102 THEN '-Infinity'::float8 ELSE sqrt(n::float8) * power(10::float8, n % 60 - 30) * (1 - 2 * (n % 2)) END AS wide FROM generate_series(0, CAST(:count AS int8)) AS n) AS source",
  [], [],
)
"#;
    let main = r#"module main
import pkg.db
import pkg.db.postgres
import app.float_results
import app.float_rounded
import app.float_text_query

extern "C" {
  fn align_rt_f64_from_bits(bits: u64) -> f64
  fn align_rt_f32_to_bits(value: f32) -> u32
  fn align_rt_f64_to_bits(value: f64) -> u64
}

fn results_exact(borrow connection: pkg.db.conn) -> bool {
  mut rows := pkg.db.postgres.rows_native(
    pkg.db.exec_conn(connection), app.float_results.query(),
    app.float_results.Params { count: 4999 }, [],
    [pkg.db.postgres.ExecuteOption.ResultFormat(pkg.db.postgres.Format.Text)],
  ) else { return false }
  mut count := 0
  loop {
    available := pkg.db.next(rows) else { return false }
    row := available else { break }
    unsafe {
      if count == 100 {
        // The sign of a NaN is not part of the text.
        if row.wide == row.wide || row.narrow == row.narrow { return false }
      } else {
        if align_rt_f64_to_bits(row.wide) as i64 != row.wide_bits { return false }
        if align_rt_f32_to_bits(row.narrow) as i32 != row.narrow_bits { return false }
      }
    }
    count = count + 1
  }
  return count == 5000
}

// With fewer digits the server rounds the largest float8 up, beyond the finite range.
fn rounded_up_is_an_error(borrow connection: pkg.db.conn) -> bool {
  mut rows := pkg.db.postgres.rows_native(
    pkg.db.exec_conn(connection), app.float_rounded.query(),
    app.float_rounded.Params { digits: "0" }, [],
    [pkg.db.postgres.ExecuteOption.ResultFormat(pkg.db.postgres.Format.Text)],
  ) else { return false }
  return match pkg.db.next(rows) {
    Err(error) => match error { Decode(_) => true, _ => false }
    Ok(_) => false
  }
}

fn row_matches(borrow mut rows: pkg.db.rows<app.float_text_query.Row>, expected: str) -> bool {
  available := pkg.db.next(rows) else { return false }
  row := available else { return false }
  if row.bits != expected { return false }
  match pkg.db.next(rows) else { return false } {
    Some(_) => false
    None => true
  }
}

fn direct(borrow connection: pkg.db.conn, value: f64, expected: str) -> bool {
  mut rows := pkg.db.postgres.rows_native(
    pkg.db.exec_conn(connection), app.float_text_query.query(),
    app.float_text_query.Params { value: value }, [],
    [pkg.db.postgres.ExecuteOption.ParameterFormat("value", pkg.db.postgres.Format.Text)],
  ) else { return false }
  return row_matches(rows, expected)
}

fn prepared(
  borrow mut statement: pkg.db.stmt<app.float_text_query.Params, app.float_text_query.Row>,
  value: f64, expected: str,
) -> bool {
  mut rows := pkg.db.postgres.rows_stmt_native(
    statement, app.float_text_query.Params { value: value }, [],
    [pkg.db.postgres.ExecuteOption.ParameterFormat("value", pkg.db.postgres.Format.Text)],
  ) else { return false }
  return row_matches(rows, expected)
}

fn run(url: str) -> i32 {
  connection := pkg.db.postgres.connect(url, []) else { return 1 }
  mut statement := pkg.db.prepare(
    pkg.db.exec_conn(connection), app.float_text_query.query(), [],
  ) else { return 2 }
  bits: [u64; 8] := [
    0x16687e92154ef7ac, 0x6974e718d7d7625a,
    0x7fefffffffffffff, 0xffefffffffffffff,
    0x0010000000000000, 0x0000000000000001,
    0x8000000000000001, 0x8000000000000000,
  ]
  expected := [
    "16687e92154ef7ac", "6974e718d7d7625a", "7fefffffffffffff", "ffefffffffffffff",
    "0010000000000000", "0000000000000001", "8000000000000001", "8000000000000000",
  ]
  mut index := 0
  loop {
    if index == bits.len() { break }
    value := unsafe { align_rt_f64_from_bits(bits[index]) }
    if !direct(connection, value, expected[index]) { return 10 + (index as i32) }
    if !prepared(statement, value, expected[index]) { return 20 + (index as i32) }
    index = index + 1
  }
  if !results_exact(connection) { return 30 }
  if !rounded_up_is_an_error(connection) { return 31 }
  return 42
}

fn main(args: array<str>) -> Result<(), Error> {
  print(run(args[1]))
  return Ok(())
}
"#;
    let files = package_files(main)
        .module("app/float_text_query.align", QUERY)
        .module("app/float_results.align", RESULTS)
        .module("app/float_rounded.align", ROUNDED);
    // Keep every fixture below one exclusively acquired, immediately guarded directory.
    let stage = align_driver::ArtifactStage::temp("pkg-db-q2-float-text")
        .expect("acquire float Text fixture");
    for (name, source) in files.files() {
        let path = stage.path().join(name);
        std::fs::create_dir_all(path.parent().expect("module parent")).expect("module directory");
        std::fs::write(path, source).expect("write module");
    }
    let entry = stage.path().join("main.align").display().to_string();
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry, main);
    assert!(!checked.diags.has_errors(), "{}",
        align_driver::format_diagnostics(&sm, &checked.diags));
    let mut unit_sm = SourceMap::new();
    let per_unit = check_per_unit(&mut unit_sm, &entry, main);
    assert!(!per_unit.diags.has_errors(), "{}",
        align_driver::format_diagnostics(&unit_sm, &per_unit.diags));
    let mir = lower_to_mir_with_static_descriptors(&checked, &mut sm, stage.path())
        .expect("install static descriptors");
    let object = stage.path().join("main.o");
    let executable = stage.path().join(format!("main{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(&mir, &object, BuildTarget::Baseline, Profile::Release, &[], false)
        .expect("codegen float Text owner");
    link_executable(&align_driver::CDriver::default(), &object, &executable,
        &mir.link_libs, Profile::Release).expect("link float Text owner");

    use std::os::unix::process::CommandExt;
    use std::time::{Duration, Instant};
    struct ChildOwner {
        child: Option<std::process::Child>,
        deadline: Instant,
    }
    impl Drop for ChildOwner {
        fn drop(&mut self) {
            if let Some(child) = self.child.as_mut() {
                if let Ok(pid) = i32::try_from(child.id()) {
                    // SAFETY: the owned child leads its own process group.
                    unsafe { libc::kill(-pid, libc::SIGKILL) };
                }
                let _ = child.kill();
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                        Ok(None) => std::thread::sleep(Duration::from_millis(1)),
                    }
                    if Instant::now() >= self.deadline {
                        eprintln!("float Text child kill/reap exceeded its owner deadline");
                        break;
                    }
                }
            }
        }
    }
    let stdout = stage.path().join("stdout");
    let stderr = stage.path().join("stderr");
    let mut command = std::process::Command::new(executable);
    command.arg(&url).process_group(0)
        .stdout(std::fs::File::create(&stdout).expect("stdout capture"))
        .stderr(std::fs::File::create(&stderr).expect("stderr capture"));
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut owner = ChildOwner {
        child: Some(command.spawn().expect("spawn float Text owner")),
        deadline,
    };
    let status = loop {
        assert!(Instant::now() + Duration::from_secs(5) < owner.deadline,
            "float Text child exceeded its work deadline");
        match owner.child.as_mut().expect("armed child").try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("poll float Text child: {error}"),
        }
    };
    owner.child.take();
    let output = std::process::Output {
        status,
        stdout: std::fs::read(stdout).expect("stdout evidence"),
        stderr: std::fs::read(stderr).expect("stderr evidence"),
    };
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"42\n", "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

/// The Layer-1 migration's forward guard for this suite.
///
/// Regenerate ONLY with a reviewed reason, from the panic message this emits.
const LAYER1_FINGERPRINT_GOLDEN: &str = "\
pkg-db-q2-common-postgres a9428d3064bd4bbe
pkg-db-q2-inherited-environment 6b238881e77c869c
pkg-db-q2-postgres-bytea 5ed11aecc1521c4c
pkg-db-q2-postgres-connect-options 656bca47d6e7057a
pkg-db-q2-postgres-native-scalar c09ae5eb7915a814
pkg-db-q2-postgres-nul 8917c451b60242e7
pkg-db-q2-sqlite-connect 5a2490e68e61e517
pkg-db-q2-sqlite-invalid-connect cc4b62703c14a7e8
";

#[test]
fn layer1_case_fingerprints_match_the_golden() {
    let mut log = FingerprintLog::new();
    for case in LAYER1_CASES {
        log.record(&case.fingerprint());
    }
    log.assert_matches(LAYER1_FINGERPRINT_GOLDEN);
}
