//! The schema of migration 0003 (decisions 243, 260, 264, 283, 285 and 288): the exact objects of
//! the updated database, what the import tables, the rules, the Whose pick, the history and the new
//! columns of `postings` and `book` accept and refuse, the one name for one owner in one place, the
//! named CHECKs and the ids that are never given out twice. Every row is written with
//! unchecked SQL assembled from test constants, as decision 57 allows for schema tests, inside
//! transactions that are rolled back. A refusal is held to SQLite's extended code (decision 94)
//! and to its whole message, which names the CHECK, the column or the columns of the unique index
//! that refused.

mod common;

use nage_core::storage::{Storage, WriteTransaction};
use nage_core::test_support::open_migrated;
use sqlx::{AssertSqlSafe, Row as _};

use common::{begin, roll_back, sqlite_code};

/// `SQLITE_CONSTRAINT_CHECK`.
const CHECK: i32 = 275;
/// `SQLITE_CONSTRAINT_FOREIGNKEY`: an insert or update naming a row that does not exist.
const FOREIGN_KEY: i32 = 787;
/// `SQLITE_CONSTRAINT_NOTNULL`.
const NOT_NULL: i32 = 1299;
/// `SQLITE_CONSTRAINT_TRIGGER`, which is also how SQLite answers a refused `ON DELETE RESTRICT`.
const TRIGGER: i32 = 1811;
/// `SQLITE_CONSTRAINT_UNIQUE`.
const UNIQUE: i32 = 2067;
/// `SQLITE_CONSTRAINT_DATATYPE`: a STRICT table refusing a value its column cannot hold.
const DATATYPE: i32 = 3091;

/// The message SQLite gives a refused foreign key, on a delete and on an insert alike.
const FOREIGN_KEY_MESSAGE: &str = "FOREIGN KEY constraint failed";

/// A valid RFC 3339 UTC whole-second timestamp, as an SQL literal.
const NOW: &str = "'2026-11-08T12:00:00Z'";
/// A later one.
const LATER: &str = "'2026-11-09T08:30:00Z'";
/// A 64-character hash, as an SQL literal.
const HASH_A: &str = "'0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'";
/// Another.
const HASH_B: &str = "'fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210'";

/// Texts no timestamp column takes: a 13th month (whose round trip is NULL, so that only the
/// CHECK's `IS` refuses it), a 30th of February, a word, SQLite's own `now`, a space for the `T`,
/// an offset for the `Z`, a part of a second and nothing at all.
const BAD_TIMES: &[&str] = &[
    "'2026-13-01T00:00:00Z'",
    "'2026-02-30T00:00:00Z'",
    "'yesterday'",
    "'now'",
    "'2026-11-08 12:00:00Z'",
    "'2026-11-08T12:00:00+00:00'",
    "'2026-11-08T12:00:00.5Z'",
    "''",
];
/// Texts no date column takes: a 13th month, a 30th of February, no dashes, no leading zeros, a
/// time behind the day, SQLite's own `now` and nothing at all.
const BAD_DATES: &[&str] = &[
    "'2026-13-01'",
    "'2026-02-30'",
    "'20261108'",
    "'2026-2-3'",
    "'2026-11-08T12:00:00Z'",
    "'now'",
    "''",
];
/// Texts no hash column takes: 63 characters, 65, an upper-case letter, a `g` and nothing at all.
const BAD_HASHES: &[&str] = &[
    "'fedcba9876543210fedcba9876543210fedcba9876543210fedcba987654321'",
    "'fedcba9876543210fedcba9876543210fedcba9876543210fedcba98765432100'",
    "'FEDCBA9876543210fedcba9876543210fedcba9876543210fedcba9876543210'",
    "'fedcba9876543210fedcba9876543210fedcba9876543210fedcba987654321g'",
    "''",
];
/// Texts no JSON column takes: a word, an object left open, a key without quotes (JSON5, not
/// JSON) and nothing at all.
const BAD_JSON: &[&str] = &["'plain words'", "'{\"a\":1'", "'{a:1}'", "''"];

/// A column and the SQL literal it is given.
type Value = (&'static str, &'static str);

/// A table's row every constraint accepts, with a value for every column.
#[derive(Clone, Copy)]
struct SampleRow {
    table: &'static str,
    values: &'static [Value],
}

impl SampleRow {
    /// The INSERT statement for this row with `changes` put in the place of its own values.
    fn insert(self, changes: &[(&str, &str)]) -> String {
        for (column, _) in changes {
            assert!(
                self.values.iter().any(|(name, _)| name == column),
                "the sample row of {} has no column {column}",
                self.table
            );
        }
        let columns: Vec<&str> = self.values.iter().map(|(name, _)| *name).collect();
        let literals: Vec<&str> = self
            .values
            .iter()
            .map(|(name, literal)| {
                changes
                    .iter()
                    .find(|(column, _)| column == name)
                    .map_or(*literal, |(_, changed)| *changed)
            })
            .collect();
        format!(
            "INSERT INTO {} ({}) VALUES ({})",
            self.table,
            columns.join(", "),
            literals.join(", ")
        )
    }
}

/// A member created by user 1.
const USER: SampleRow = SampleRow {
    table: "users",
    values: &[
        ("id", "20"),
        ("username", "'guest'"),
        ("username_folded", "'guest'"),
        ("display_name", "'Guest'"),
        ("password_hash", "'hash'"),
        ("is_admin", "0"),
        ("created_by", "1"),
        ("created_at", NOW),
        ("updated_by", "NULL"),
        ("updated_at", "NULL"),
        ("disabled_by", "NULL"),
        ("disabled_at", "NULL"),
    ],
};

/// An asset under the Assets root.
const ACCOUNT: SampleRow = SampleRow {
    table: "accounts",
    values: &[
        ("id", "20"),
        ("name", "'Spare'"),
        ("name_folded", "'spare'"),
        ("parent_id", "1"),
        ("kind", "'asset'"),
        ("system_key", "NULL"),
        ("owner_user_id", "NULL"),
        ("is_balance_only", "0"),
        ("archived_at", "NULL"),
        ("created_by", "1"),
        ("created_at", NOW),
        ("updated_by", "1"),
        ("updated_at", NOW),
    ],
};

/// A live entry.
const ENTRY: SampleRow = SampleRow {
    table: "transactions",
    values: &[
        ("id", "20"),
        ("date", "'2026-11-08'"),
        ("payee", "'Market'"),
        ("memo", "''"),
        ("origin", "'manual'"),
        ("version", "1"),
        ("created_by", "1"),
        ("created_at", NOW),
        ("updated_by", "1"),
        ("updated_at", NOW),
        ("deleted_by", "NULL"),
        ("deleted_at", "NULL"),
    ],
};

/// A posting of entry 1 on Checking, its import columns empty.
const POSTING: SampleRow = SampleRow {
    table: "postings",
    values: &[
        ("id", "20"),
        ("transaction_id", "1"),
        ("account_id", "3"),
        ("amount", "-1000"),
        ("bank_date", "NULL"),
        ("import_row_id", "NULL"),
        ("fingerprint", "NULL"),
        ("expects_mirror", "0"),
    ],
};

/// A saved format for Checking.
const FORMAT: SampleRow = SampleRow {
    table: "import_profiles",
    values: &[
        ("id", "20"),
        ("name", "'Card export'"),
        ("default_account_id", "3"),
        ("config", "'{\"delimiter\":\",\"}'"),
        ("config_fingerprint_hash", HASH_A),
        ("created_by", "1"),
        ("created_at", NOW),
        ("updated_by", "1"),
        ("updated_at", NOW),
    ],
};

/// A finished import into Checking, every column filled.
const IMPORT: SampleRow = SampleRow {
    table: "imports",
    values: &[
        ("id", "20"),
        ("profile_id", "1"),
        ("account_id", "3"),
        ("selector_value", "'everyday'"),
        ("file_name", "'november.csv'"),
        ("file_sha256", HASH_B),
        ("header", "'[\"Date\",\"Amount\"]'"),
        ("config_fingerprint_hash", HASH_A),
        ("min_date", "'2026-11-01'"),
        ("max_date", "'2026-11-08'"),
        ("row_count", "2"),
        ("imported_by", "1"),
        ("imported_at", NOW),
    ],
};

/// A row of import 1, every column filled.
const IMPORT_ROW: SampleRow = SampleRow {
    table: "import_rows",
    values: &[
        ("id", "20"),
        ("import_id", "1"),
        ("row_index", "20"),
        ("raw", "'[\"2026-11-08\",\"-10.00\"]'"),
        ("date", "'2026-11-08'"),
        ("amount", "-1000"),
        ("description", "'MARKET 12'"),
        ("payee", "'Market'"),
        ("memo", "''"),
        ("bank_id", "'A-1'"),
        ("fingerprint", HASH_A),
        ("outcome", "'created'"),
        ("duplicate_of_posting_id", "NULL"),
    ],
};

/// A rule that puts a row into Groceries.
const RULE: SampleRow = SampleRow {
    table: "rules",
    values: &[
        ("id", "20"),
        ("priority", "20"),
        ("name", "'Food'"),
        ("enabled", "1"),
        ("conditions", "'[{\"contains\":\"market\"}]'"),
        ("set_account_id", "4"),
        ("set_payee", "'Market'"),
        ("created_by", "1"),
        ("created_at", NOW),
        ("updated_by", "1"),
        ("updated_at", NOW),
    ],
};

/// User 1's pick of user 2.
const PICK: SampleRow = SampleRow {
    table: "whose_picks",
    values: &[("id", "20"), ("user_id", "1"), ("picked_user_id", "2")],
};

/// A history line of entry 1.
const LINE: SampleRow = SampleRow {
    table: "change_log",
    values: &[
        ("id", "20"),
        ("transaction_id", "1"),
        ("version", "1"),
        ("how", "'created'"),
        ("changed_by", "1"),
        ("changed_at", NOW),
        ("document", "'{\"layout\":1}'"),
    ],
};

/// The foreign keys of 0003: the row that holds the column, the column and a row of the table it
/// points at.
const FOREIGN_KEYS: [(SampleRow, &str, SampleRow); 15] = [
    (FORMAT, "default_account_id", ACCOUNT),
    (FORMAT, "created_by", USER),
    (FORMAT, "updated_by", USER),
    (IMPORT, "profile_id", FORMAT),
    (IMPORT, "account_id", ACCOUNT),
    (IMPORT, "imported_by", USER),
    (IMPORT_ROW, "import_id", IMPORT),
    (IMPORT_ROW, "duplicate_of_posting_id", POSTING),
    (RULE, "set_account_id", ACCOUNT),
    (RULE, "created_by", USER),
    (RULE, "updated_by", USER),
    (PICK, "user_id", USER),
    (PICK, "picked_user_id", USER),
    (LINE, "changed_by", USER),
    (POSTING, "import_row_id", IMPORT_ROW),
];

/// A change of a sample row that the schema must refuse, with SQLite's extended code and message.
struct Refused {
    changes: Vec<Value>,
    code: i32,
    message: String,
}

/// The one refusal of `changes` with `code` and `message`.
fn refused(changes: &[Value], code: i32, message: &str) -> Vec<Refused> {
    vec![Refused {
        changes: changes.to_vec(),
        code,
        message: message.to_owned(),
    }]
}

/// Each of `literals` in `column` refused by the CHECK named `name`.
fn by_check(column: &'static str, literals: &[&'static str], name: &str) -> Vec<Refused> {
    literals
        .iter()
        .flat_map(|literal| {
            refused(
                &[(column, literal)],
                CHECK,
                &format!("CHECK constraint failed: {name}"),
            )
        })
        .collect()
}

/// NULL in each of `columns` of `table` refused by its NOT NULL.
fn by_not_null(table: &str, columns: &[&'static str]) -> Vec<Refused> {
    columns
        .iter()
        .flat_map(|column| {
            refused(
                &[(column, "NULL")],
                NOT_NULL,
                &format!("NOT NULL constraint failed: {table}.{column}"),
            )
        })
        .collect()
}

/// `changes` refused by the unique index over `columns`, written as SQLite names them.
fn by_unique(changes: &[Value], columns: &str) -> Vec<Refused> {
    refused(
        changes,
        UNIQUE,
        &format!("UNIQUE constraint failed: {columns}"),
    )
}

/// `literal`, of SQLite's type `kind`, refused by the INTEGER column `column` of `table`.
fn by_integer(
    table: &str,
    column: &'static str,
    literal: &'static str,
    kind: &str,
) -> Vec<Refused> {
    refused(
        &[(column, literal)],
        DATATYPE,
        &format!("cannot store {kind} value in INTEGER column {table}.{column}"),
    )
}

/// Executes one unchecked statement inside `tx`.
async fn execute(tx: &mut WriteTransaction, sql: &str) -> Result<(), sqlx::Error> {
    sqlx::query(AssertSqlSafe(sql.to_owned()))
        .execute(&mut **tx)
        .await
        .map(|_| ())
}

/// Executes `sql`, which the schema must accept.
async fn accept(tx: &mut WriteTransaction, sql: &str) {
    execute(tx, sql)
        .await
        .unwrap_or_else(|error| panic!("the schema refused `{sql}`: {error}"));
}

/// Executes `sql`, which the schema must refuse with the extended result code `code` and exactly
/// `message`. A refused statement is rolled back by itself and the transaction stays open.
async fn refuse(tx: &mut WriteTransaction, sql: &str, code: i32, message: &str) {
    let error = match execute(tx, sql).await {
        Ok(()) => panic!("the schema accepted `{sql}`"),
        Err(error) => error,
    };
    let found = error
        .as_database_error()
        .map(|database| database.message().to_owned());
    assert_eq!(
        (sqlite_code(&error), found.as_deref()),
        (Some(code), Some(message)),
        "SQLite's code and message for `{sql}`"
    );
}

/// Inserts `row` with each case's changes, which the schema must refuse as the case says, and
/// asserts that the table holds as many rows as before.
async fn refuse_all(tx: &mut WriteTransaction, row: SampleRow, cases: Vec<Refused>) {
    let before = count(tx, row.table).await;
    for case in cases {
        refuse(tx, &row.insert(&case.changes), case.code, &case.message).await;
    }
    let after = count(tx, row.table).await;
    assert_eq!(after, before, "rows of {} after the refusals", row.table);
}

/// Reads the first column of every row `sql` returns, as text.
async fn texts(tx: &mut WriteTransaction, sql: &str) -> Vec<String> {
    sqlx::query(AssertSqlSafe(sql.to_owned()))
        .fetch_all(&mut **tx)
        .await
        .unwrap_or_else(|error| panic!("cannot read `{sql}`: {error}"))
        .iter()
        .map(|row| {
            row.try_get_unchecked::<String, _>(0)
                .unwrap_or_else(|error| panic!("`{sql}` did not answer text: {error}"))
        })
        .collect()
}

/// Reads the one integer `sql` returns.
async fn integer(tx: &mut WriteTransaction, sql: &str) -> i64 {
    sqlx::query(AssertSqlSafe(sql.to_owned()))
        .fetch_one(&mut **tx)
        .await
        .unwrap_or_else(|error| panic!("cannot read `{sql}`: {error}"))
        .try_get_unchecked::<i64, _>(0)
        .unwrap_or_else(|error| panic!("`{sql}` did not answer an integer: {error}"))
}

/// How many rows `table` holds.
async fn count(tx: &mut WriteTransaction, table: &str) -> i64 {
    integer(tx, &format!("SELECT count(*) FROM {table}")).await
}

/// Begins a write transaction and inserts the seed rows: Sam (1, the admin) and Alex (2); the
/// roots Assets (1) and Expenses (2), Checking (3) and Savings (5) under Assets and Groceries (4)
/// under Expenses; the entry Market (1) with its postings on Checking (1) and Groceries (2); a
/// format (1), an import with it into Checking (1), a row of that import (1) and a rule (1).
async fn seeded(storage: &Storage, label: &str) -> WriteTransaction {
    let mut tx = begin(storage, label).await;
    let rows = [
        USER.insert(&[
            ("id", "1"),
            ("username", "'sam'"),
            ("username_folded", "'sam'"),
            ("display_name", "'Sam'"),
            ("is_admin", "1"),
            ("created_by", "NULL"),
        ]),
        USER.insert(&[
            ("id", "2"),
            ("username", "'alex'"),
            ("username_folded", "'alex'"),
            ("display_name", "'Alex'"),
        ]),
        ACCOUNT.insert(&[
            ("id", "1"),
            ("name", "'Assets'"),
            ("name_folded", "'assets'"),
            ("parent_id", "NULL"),
            ("system_key", "'assets'"),
        ]),
        ACCOUNT.insert(&[
            ("id", "2"),
            ("name", "'Expenses'"),
            ("name_folded", "'expenses'"),
            ("parent_id", "NULL"),
            ("kind", "'expense'"),
            ("system_key", "'expenses'"),
        ]),
        ACCOUNT.insert(&[
            ("id", "3"),
            ("name", "'Checking'"),
            ("name_folded", "'checking'"),
        ]),
        ACCOUNT.insert(&[
            ("id", "4"),
            ("name", "'Groceries'"),
            ("name_folded", "'groceries'"),
            ("parent_id", "2"),
            ("kind", "'expense'"),
        ]),
        ACCOUNT.insert(&[
            ("id", "5"),
            ("name", "'Savings'"),
            ("name_folded", "'savings'"),
        ]),
        ENTRY.insert(&[("id", "1")]),
        POSTING.insert(&[("id", "1"), ("amount", "-4500")]),
        POSTING.insert(&[("id", "2"), ("account_id", "4"), ("amount", "4500")]),
        FORMAT.insert(&[("id", "1"), ("name", "'Everyday export'")]),
        IMPORT.insert(&[("id", "1"), ("file_sha256", HASH_A)]),
        IMPORT_ROW.insert(&[("id", "1"), ("row_index", "0")]),
        RULE.insert(&[("id", "1"), ("priority", "1")]),
    ];
    for sql in rows {
        accept(&mut tx, &sql).await;
    }
    tx
}

/// Asserts that `table`'s columns, as `name type notnull pk` in declaration order with
/// ` DEFAULT <value>` behind one that has a default and ` HIDDEN <kind>` behind a generated one,
/// which `pragma_table_info` leaves out, are `expected`.
async fn assert_columns(tx: &mut WriteTransaction, table: &str, expected: &[&str]) {
    let found = texts(
        tx,
        &format!(
            "SELECT name || ' ' || type || ' ' || \"notnull\" || ' ' || pk || coalesce(' DEFAULT ' || dflt_value, '') || CASE hidden WHEN 0 THEN '' ELSE ' HIDDEN ' || hidden END FROM pragma_table_xinfo('{table}') ORDER BY cid"
        ),
    )
    .await;
    assert_eq!(
        found, expected,
        "the columns (name type notnull pk default hidden) of {table}"
    );
}

/// Asserts that `table`'s foreign keys, as `from -> table.to on_delete` in the order of their
/// column names with ` ON UPDATE <action>` behind one that has an action there, are `expected`.
async fn assert_foreign_keys(tx: &mut WriteTransaction, table: &str, expected: &[&str]) {
    let found = texts(
        tx,
        &format!(
            "SELECT \"from\" || ' -> ' || \"table\" || '.' || \"to\" || ' ' || on_delete || CASE on_update WHEN 'NO ACTION' THEN '' ELSE ' ON UPDATE ' || on_update END FROM pragma_foreign_key_list('{table}') ORDER BY \"from\""
        ),
    )
    .await;
    assert_eq!(
        found, expected,
        "the foreign keys (from -> table.to on_delete on_update) of {table}"
    );
}

/// Asserts that `table`'s indexes, as `name unique origin partial: columns` in name order, are
/// `expected`; an origin of `c` is a `CREATE INDEX` of its own.
async fn assert_indexes(tx: &mut WriteTransaction, table: &str, expected: &[&str]) {
    let found = texts(
        tx,
        &format!(
            "SELECT list.name || ' ' || list.\"unique\" || ' ' || list.origin || ' ' || list.partial || ': ' || (SELECT group_concat(info.name, ', ' ORDER BY info.seqno) FROM pragma_index_info(list.name) AS info) FROM pragma_index_list('{table}') AS list ORDER BY list.name"
        ),
    )
    .await;
    assert_eq!(
        found, expected,
        "the indexes (name unique origin partial: columns) of {table}"
    );
}

/// The updated database holds exactly the recorded tables, indexes and triggers beside SQLite's
/// own `sqlite_*` entries and sqlx's bookkeeping table: the six tables and twelve indexes of 0003
/// are there and no trigger more than 0002's three; of the indexes 0002 made, the one on a place
/// and a folded name is gone, and the statement of each other is still the one 0002 wrote.
///
/// Proves: SPEC decisions 285 and 288: the updated database holds exactly the recorded tables, indexes and triggers, and 0003 adds no trigger and changes no index of 0002 but the one on a place and a folded name, which it drops
#[tokio::test]
async fn the_updated_database_holds_exactly_the_recorded_objects() {
    let (_dir, storage) = open_migrated().await;
    let label = "the objects of the updated database";
    let mut tx = begin(&storage, label).await;

    let objects = texts(
        &mut tx,
        "SELECT type || ' ' || name || ' ' || tbl_name FROM sqlite_schema \
         WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name <> '_sqlx_migrations' ORDER BY type, name",
    )
    .await;
    assert_eq!(
        objects,
        [
            "index accounts_parent_name_folded_joint accounts",
            "index accounts_parent_owner_name_folded accounts",
            "index accounts_root_name_folded accounts",
            "index accounts_system_key accounts",
            "index change_log_transaction_version change_log",
            "index import_profiles_name import_profiles",
            "index import_rows_import_row_index import_rows",
            "index imports_account_file_sha256 imports",
            "index postings_account_fingerprint postings",
            "index postings_account_transaction postings",
            "index postings_import_row postings",
            "index postings_transaction postings",
            "index rules_priority rules",
            "index sessions_token_hash sessions",
            "index transactions_date_id transactions",
            "index transactions_live_date_id transactions",
            "index users_username_folded users",
            "index whose_picks_user_joint whose_picks",
            "index whose_picks_user_person whose_picks",
            "table accounts accounts",
            "table book book",
            "table change_log change_log",
            "table import_profiles import_profiles",
            "table import_rows import_rows",
            "table imports imports",
            "table postings postings",
            "table rules rules",
            "table sessions sessions",
            "table transactions transactions",
            "table users users",
            "table whose_picks whose_picks",
            "trigger accounts_kind_matches_parent_on_insert accounts",
            "trigger accounts_kind_matches_parent_on_move accounts",
            "trigger accounts_kind_never_changes accounts",
        ],
        "the schema objects (type, name, table) of the updated database"
    );

    let released = texts(
        &mut tx,
        "SELECT sql FROM sqlite_schema WHERE type = 'index' AND name IN ('accounts_parent_name_folded', 'accounts_root_name_folded', 'accounts_system_key', 'postings_account_transaction', 'sessions_token_hash', 'transactions_date_id', 'transactions_live_date_id', 'users_username_folded') ORDER BY name",
    )
    .await;
    assert_eq!(
        released,
        [
            "CREATE UNIQUE INDEX accounts_root_name_folded ON accounts (name_folded) WHERE parent_id IS NULL",
            "CREATE UNIQUE INDEX accounts_system_key ON accounts (system_key) WHERE system_key IS NOT NULL",
            "CREATE INDEX postings_account_transaction ON postings (account_id, transaction_id)",
            "CREATE UNIQUE INDEX sessions_token_hash ON sessions (token_hash)",
            "CREATE INDEX transactions_date_id ON transactions (date, id)",
            "CREATE INDEX transactions_live_date_id ON transactions (date, id) WHERE deleted_at IS NULL",
            "CREATE UNIQUE INDEX users_username_folded ON users (username_folded)",
        ],
        "the statements of the indexes of 0002 that 0003 leaves"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// Every column of the six new tables, of `postings` and of `book`, in declaration order, with its
/// type, NOT NULL, primary key and default, none of them generated; and over the whole database,
/// sqlx's own table aside, `postings.expects_mirror` is the one column that has a default, 0, and
/// no table or index names a collation, so that every text is compared as it is.
///
/// Proves: SPEC decision 285: every column of the six new tables, of postings and of book with its type, NOT NULL and primary key, and no default but the 0 of postings.expects_mirror
#[tokio::test]
async fn migration_0003_has_the_recorded_columns_and_one_default() {
    let (_dir, storage) = open_migrated().await;
    let label = "the columns of 0003";
    let mut tx = begin(&storage, label).await;

    let tables: [(&str, &[&str]); 8] = [
        (
            "import_profiles",
            &[
                "id INTEGER 0 1",
                "name TEXT 1 0",
                "default_account_id INTEGER 0 0",
                "config TEXT 1 0",
                "config_fingerprint_hash TEXT 1 0",
                "created_by INTEGER 1 0",
                "created_at TEXT 1 0",
                "updated_by INTEGER 1 0",
                "updated_at TEXT 1 0",
            ],
        ),
        (
            "imports",
            &[
                "id INTEGER 0 1",
                "profile_id INTEGER 0 0",
                "account_id INTEGER 1 0",
                "selector_value TEXT 0 0",
                "file_name TEXT 1 0",
                "file_sha256 TEXT 1 0",
                "header TEXT 0 0",
                "config_fingerprint_hash TEXT 0 0",
                "min_date TEXT 0 0",
                "max_date TEXT 0 0",
                "row_count INTEGER 0 0",
                "imported_by INTEGER 1 0",
                "imported_at TEXT 1 0",
            ],
        ),
        (
            "import_rows",
            &[
                "id INTEGER 0 1",
                "import_id INTEGER 1 0",
                "row_index INTEGER 1 0",
                "raw TEXT 1 0",
                "date TEXT 0 0",
                "amount INTEGER 0 0",
                "description TEXT 0 0",
                "payee TEXT 0 0",
                "memo TEXT 0 0",
                "bank_id TEXT 0 0",
                "fingerprint TEXT 0 0",
                "outcome TEXT 1 0",
                "duplicate_of_posting_id INTEGER 0 0",
            ],
        ),
        (
            "rules",
            &[
                "id INTEGER 0 1",
                "priority INTEGER 1 0",
                "name TEXT 1 0",
                "enabled INTEGER 1 0",
                "conditions TEXT 1 0",
                "set_account_id INTEGER 1 0",
                "set_payee TEXT 0 0",
                "created_by INTEGER 1 0",
                "created_at TEXT 1 0",
                "updated_by INTEGER 1 0",
                "updated_at TEXT 1 0",
            ],
        ),
        (
            "whose_picks",
            &[
                "id INTEGER 0 1",
                "user_id INTEGER 1 0",
                "picked_user_id INTEGER 0 0",
            ],
        ),
        (
            "change_log",
            &[
                "id INTEGER 0 1",
                "transaction_id INTEGER 1 0",
                "version INTEGER 1 0",
                "how TEXT 1 0",
                "changed_by INTEGER 1 0",
                "changed_at TEXT 1 0",
                "document TEXT 0 0",
            ],
        ),
        (
            "postings",
            &[
                "id INTEGER 0 1",
                "transaction_id INTEGER 1 0",
                "account_id INTEGER 1 0",
                "amount INTEGER 1 0",
                "bank_date TEXT 0 0",
                "import_row_id INTEGER 0 0",
                "fingerprint TEXT 0 0",
                "expects_mirror INTEGER 1 0 DEFAULT 0",
            ],
        ),
        (
            "book",
            &[
                "id INTEGER 0 1",
                "name TEXT 1 0",
                "currency TEXT 1 0",
                "minor_digits INTEGER 1 0",
                "created_at TEXT 1 0",
                "start_here_done_at TEXT 0 0",
            ],
        ),
    ];
    for (table, expected) in tables {
        assert_columns(&mut tx, table, expected).await;
    }

    let defaults = texts(
        &mut tx,
        "SELECT entry.name || '.' || col.name || ' ' || col.dflt_value FROM sqlite_schema AS entry, pragma_table_info(entry.name) AS col \
         WHERE entry.type = 'table' AND entry.name <> '_sqlx_migrations' AND col.dflt_value IS NOT NULL",
    )
    .await;
    assert_eq!(
        defaults,
        ["postings.expects_mirror 0"],
        "the columns of the database with a default"
    );

    let collated = texts(
        &mut tx,
        "SELECT name FROM sqlite_schema WHERE sql LIKE '%COLLATE%' AND name <> '_sqlx_migrations' ORDER BY name",
    )
    .await;
    assert_eq!(collated, [""; 0], "the tables and indexes with a collation");

    roll_back(tx, label).await;
    storage.close().await;
}

/// Each foreign key of the six new tables and of `postings` points at the recorded column with
/// `ON DELETE RESTRICT` and no action on an update, and `book` has none; the history's one foreign
/// key is the person, so
/// `change_log.transaction_id` points at nothing. The keys are also those the two behaviour tests
/// below go through, one case each.
///
/// Proves: SPEC decisions 92 and 283: each foreign key of 0003 names its target with ON DELETE RESTRICT, and change_log.transaction_id has none
#[tokio::test]
async fn the_foreign_keys_of_0003_restrict_and_the_history_has_none_to_the_entries() {
    let (_dir, storage) = open_migrated().await;
    let label = "the foreign keys of 0003";
    let mut tx = begin(&storage, label).await;

    let tables: [(&str, &[&str]); 8] = [
        (
            "import_profiles",
            &[
                "created_by -> users.id RESTRICT",
                "default_account_id -> accounts.id RESTRICT",
                "updated_by -> users.id RESTRICT",
            ],
        ),
        (
            "imports",
            &[
                "account_id -> accounts.id RESTRICT",
                "imported_by -> users.id RESTRICT",
                "profile_id -> import_profiles.id RESTRICT",
            ],
        ),
        (
            "import_rows",
            &[
                "duplicate_of_posting_id -> postings.id RESTRICT",
                "import_id -> imports.id RESTRICT",
            ],
        ),
        (
            "rules",
            &[
                "created_by -> users.id RESTRICT",
                "set_account_id -> accounts.id RESTRICT",
                "updated_by -> users.id RESTRICT",
            ],
        ),
        (
            "whose_picks",
            &[
                "picked_user_id -> users.id RESTRICT",
                "user_id -> users.id RESTRICT",
            ],
        ),
        ("change_log", &["changed_by -> users.id RESTRICT"]),
        (
            "postings",
            &[
                "account_id -> accounts.id RESTRICT",
                "import_row_id -> import_rows.id RESTRICT",
                "transaction_id -> transactions.id RESTRICT",
            ],
        ),
        ("book", &[]),
    ];
    let mut pinned = Vec::new();
    for (table, expected) in tables {
        assert_foreign_keys(&mut tx, table, expected).await;
        pinned.extend(expected.iter().map(|key| format!("{table}.{key}")));
    }
    // The two keys of postings that 0002 made have their cases in schema_0002.rs.
    pinned.retain(|key| {
        !key.starts_with("postings.account_id ") && !key.starts_with("postings.transaction_id ")
    });
    pinned.sort_unstable();
    let mut cases: Vec<String> = FOREIGN_KEYS
        .iter()
        .map(|(row, column, parent)| {
            format!("{}.{column} -> {}.id RESTRICT", row.table, parent.table)
        })
        .collect();
    cases.sort_unstable();
    assert_eq!(cases, pinned, "the foreign keys the behaviour tests cover");

    roll_back(tx, label).await;
    storage.close().await;
}

/// Each index of the six new tables and of `postings` covers its recorded columns in order, is
/// unique or not and partial or not as recorded, and was made by a statement of its own, never by
/// a `UNIQUE` inside a table; the four partial ones keep their WHERE clauses, pinned as text, since
/// no pragma shows them. The two 0003 gave `accounts` have the test after this one.
///
/// Proves: SPEC decisions 99 and 285: each index of 0003 covers the recorded columns, is unique or not and partial or not as recorded, its WHERE clause pinned as text
#[tokio::test]
async fn the_indexes_of_0003_have_their_columns_uniqueness_and_where() {
    let (_dir, storage) = open_migrated().await;
    let label = "the indexes of 0003";
    let mut tx = begin(&storage, label).await;

    let tables: [(&str, &[&str]); 7] = [
        ("import_profiles", &["import_profiles_name 1 c 0: name"]),
        (
            "imports",
            &["imports_account_file_sha256 1 c 0: account_id, file_sha256"],
        ),
        (
            "import_rows",
            &["import_rows_import_row_index 1 c 0: import_id, row_index"],
        ),
        ("rules", &["rules_priority 1 c 0: priority"]),
        (
            "whose_picks",
            &[
                "whose_picks_user_joint 1 c 1: user_id",
                "whose_picks_user_person 1 c 1: user_id, picked_user_id",
            ],
        ),
        (
            "change_log",
            &["change_log_transaction_version 1 c 0: transaction_id, version"],
        ),
        (
            "postings",
            &[
                "postings_account_fingerprint 1 c 1: account_id, fingerprint",
                "postings_account_transaction 0 c 0: account_id, transaction_id",
                "postings_import_row 1 c 1: import_row_id",
                "postings_transaction 0 c 0: transaction_id",
            ],
        ),
    ];
    for (table, expected) in tables {
        assert_indexes(&mut tx, table, expected).await;
    }

    let partial = texts(
        &mut tx,
        "SELECT sql FROM sqlite_schema WHERE type = 'index' AND tbl_name IN ('import_profiles', 'imports', 'import_rows', 'rules', 'whose_picks', 'change_log', 'postings') AND sql LIKE '% WHERE %' ORDER BY name",
    )
    .await;
    assert_eq!(
        partial,
        [
            "CREATE UNIQUE INDEX postings_account_fingerprint ON postings (account_id, fingerprint) WHERE fingerprint IS NOT NULL",
            "CREATE UNIQUE INDEX postings_import_row ON postings (import_row_id) WHERE import_row_id IS NOT NULL",
            "CREATE UNIQUE INDEX whose_picks_user_joint ON whose_picks (user_id) WHERE picked_user_id IS NULL",
            "CREATE UNIQUE INDEX whose_picks_user_person ON whose_picks (user_id, picked_user_id) WHERE picked_user_id IS NOT NULL",
        ],
        "the statements of the partial indexes of 0003"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// The indexes of `accounts` are four, each unique and partial: the two of 0003, on a place, an
/// owner and a folded name where the account has an owner and on a place and a folded name where it
/// has none, and the two of 0002 it leaves, the roots' and the system key's. The statement of each
/// is pinned as text, its WHERE clause with it, since no pragma shows one; 0002's index on a place
/// and a folded name, whoever the owner, is not there under its name or any other.
///
/// Proves: SPEC decision 288, INV-10 (schema half): after 0003 the index accounts_parent_name_folded is gone, accounts_parent_owner_name_folded and accounts_parent_name_folded_joint stand unique with their columns and WHERE clauses pinned as text, and accounts_root_name_folded and accounts_system_key are as 0002 made them
#[tokio::test]
async fn the_name_indexes_of_accounts_are_by_owner_after_0003() {
    let (_dir, storage) = open_migrated().await;
    let label = "the indexes of accounts";
    let mut tx = begin(&storage, label).await;

    assert_indexes(
        &mut tx,
        "accounts",
        &[
            "accounts_parent_name_folded_joint 1 c 1: parent_id, name_folded",
            "accounts_parent_owner_name_folded 1 c 1: parent_id, owner_user_id, name_folded",
            "accounts_root_name_folded 1 c 1: name_folded",
            "accounts_system_key 1 c 1: system_key",
        ],
    )
    .await;

    let statements = texts(
        &mut tx,
        "SELECT sql FROM sqlite_schema WHERE type = 'index' AND tbl_name = 'accounts' ORDER BY name",
    )
    .await;
    assert_eq!(
        statements,
        [
            "CREATE UNIQUE INDEX accounts_parent_name_folded_joint ON accounts (parent_id, name_folded) WHERE owner_user_id IS NULL",
            "CREATE UNIQUE INDEX accounts_parent_owner_name_folded ON accounts (parent_id, owner_user_id, name_folded) WHERE owner_user_id IS NOT NULL",
            "CREATE UNIQUE INDEX accounts_root_name_folded ON accounts (name_folded) WHERE parent_id IS NULL",
            "CREATE UNIQUE INDEX accounts_system_key ON accounts (system_key) WHERE system_key IS NOT NULL",
        ],
        "the statements of the indexes of accounts"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// The tables declared AUTOINCREMENT are `imports`, `import_rows` and `rules` of 0003 and
/// `transactions` and `postings` of 0002, and no other: the formats, the picks and the history
/// have plain ids.
///
/// Proves: SPEC decision 285: of the tables of 0003 imports, import_rows and rules alone are AUTOINCREMENT, beside 0002's transactions and postings
#[tokio::test]
async fn autoincrement_stands_where_rows_are_deleted_and_nowhere_else() {
    let (_dir, storage) = open_migrated().await;
    let label = "the AUTOINCREMENT tables";
    let mut tx = begin(&storage, label).await;

    let tables = texts(
        &mut tx,
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND sql LIKE '%PRIMARY KEY AUTOINCREMENT%' ORDER BY name",
    )
    .await;
    assert_eq!(
        tables,
        [
            "import_rows",
            "imports",
            "postings",
            "rules",
            "transactions"
        ],
        "the tables declared AUTOINCREMENT"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// In the stored text of the six new tables, and of `postings` and `book` from the first column
/// 0003 added on, every `CHECK` stands behind `CONSTRAINT <name>`; each name begins with its
/// table's; and the names are exactly the thirty recorded ones, each once. The CHECKs that 0001 and
/// 0002 gave `postings` and `book` have no name and are not looked at.
///
/// Proves: SPEC decision 260: every CHECK in the text of 0003's tables and columns carries a name, no two alike, and the set of names is the recorded one
#[tokio::test]
async fn every_check_of_0003_has_a_name_and_the_names_are_pinned() {
    let (_dir, storage) = open_migrated().await;
    let label = "the names of the CHECKs";
    let mut tx = begin(&storage, label).await;

    let tables = [
        ("import_profiles", "import_profiles"),
        ("imports", "imports"),
        ("import_rows", "import_rows"),
        ("rules", "rules"),
        ("whose_picks", "whose_picks"),
        ("change_log", "change_log"),
        ("postings", "bank_date"),
        ("book", "start_here_done_at"),
    ];
    let mut names = Vec::new();
    for (table, first) in tables {
        let sql = texts(
            &mut tx,
            &format!("SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = '{table}'"),
        )
        .await
        .join("");
        let words: Vec<&str> = sql
            .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .filter(|word| !word.is_empty())
            .collect();
        let start = words
            .iter()
            .position(|word| *word == first)
            .unwrap_or_else(|| panic!("no {first} in the text of {table}: {sql}"));
        for (at, word) in words.iter().enumerate().skip(start) {
            if !word.eq_ignore_ascii_case("CHECK") {
                continue;
            }
            assert!(
                at >= 2 && words[at - 2].eq_ignore_ascii_case("CONSTRAINT"),
                "a CHECK of {table} without a name, behind `{}`",
                words[at.saturating_sub(4)..at].join(" ")
            );
            let name = words[at - 1];
            assert!(
                name.starts_with(&format!("{table}_")),
                "the CHECK {name} does not begin with its table, {table}"
            );
            names.push(name.to_owned());
        }
    }
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "book_start_here_done_at_is_a_timestamp",
            "change_log_changed_at_is_a_timestamp",
            "change_log_document_is_json",
            "change_log_how_is_a_key",
            "change_log_version_is_positive",
            "import_profiles_config_fingerprint_hash_is_hex",
            "import_profiles_config_is_json",
            "import_profiles_created_at_is_a_timestamp",
            "import_profiles_updated_at_is_a_timestamp",
            "import_rows_date_is_a_date",
            "import_rows_fingerprint_is_hex",
            "import_rows_outcome_is_known",
            "import_rows_raw_is_json",
            "import_rows_row_index_is_not_negative",
            "imports_config_fingerprint_hash_is_hex",
            "imports_dates_are_a_pair",
            "imports_file_sha256_is_hex",
            "imports_header_is_json",
            "imports_imported_at_is_a_timestamp",
            "imports_max_date_is_a_date",
            "imports_min_date_is_a_date",
            "imports_row_count_is_not_negative",
            "postings_bank_date_is_a_date",
            "postings_expects_mirror_is_a_boolean",
            "postings_fingerprint_is_hex",
            "rules_conditions_is_json",
            "rules_created_at_is_a_timestamp",
            "rules_enabled_is_a_boolean",
            "rules_priority_is_positive",
            "rules_updated_at_is_a_timestamp",
        ],
        "the names of the CHECKs of 0003"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// `import_profiles` accepts a format with a default account, one without, changed later by another
/// person, two formats of one content under two names, and a name that differs from another's by a
/// capital alone (the index compares the text as it is); it refuses a `config` that is no JSON, a
/// hash of another form, a stamp of no real instant, NULL in each NOT NULL column and a second
/// format of the same name.
///
/// Proves: SPEC 7 import_profiles, decision 285: a valid format taken, with and without a default account; each named rule, NOT NULL and a second format of the same name refused with SQLite's extended code
#[tokio::test]
async fn import_profiles_accept_valid_rows_and_refuse_the_rest() {
    let (_dir, storage) = open_migrated().await;
    let label = "the import_profiles table";
    let mut tx = seeded(&storage, label).await;

    let accepted = [
        FORMAT.insert(&[("id", "2"), ("name", "'Joint export'")]),
        FORMAT.insert(&[
            ("id", "3"),
            ("name", "'Savings export'"),
            ("default_account_id", "NULL"),
            ("updated_by", "2"),
            ("updated_at", LATER),
        ]),
        FORMAT.insert(&[("id", "4"), ("name", "'everyday export'")]),
    ];
    for sql in accepted {
        accept(&mut tx, &sql).await;
    }

    let cases = [
        by_check("config", BAD_JSON, "import_profiles_config_is_json"),
        by_check(
            "config_fingerprint_hash",
            BAD_HASHES,
            "import_profiles_config_fingerprint_hash_is_hex",
        ),
        by_check(
            "created_at",
            BAD_TIMES,
            "import_profiles_created_at_is_a_timestamp",
        ),
        by_check(
            "updated_at",
            BAD_TIMES,
            "import_profiles_updated_at_is_a_timestamp",
        ),
        by_not_null(
            "import_profiles",
            &[
                "name",
                "config",
                "config_fingerprint_hash",
                "created_by",
                "created_at",
                "updated_by",
                "updated_at",
            ],
        ),
        by_unique(
            &[
                ("name", "'Everyday export'"),
                ("config_fingerprint_hash", HASH_B),
            ],
            "import_profiles.name",
        ),
    ];
    refuse_all(&mut tx, FORMAT, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// `imports` accepts an import with every column filled, one with neither format, selector,
/// header, hash, dates nor count, one of no rows, one of a single day, and the seeded file again
/// for another account; it refuses each named rule's bad values, one date of the pair without the
/// other, a count that is no number, NULL in each NOT NULL column, and the seeded file a second
/// time for its account, whatever its name and format.
///
/// Proves: SPEC 7 imports, decisions 243 and 285, INV-15 (schema half): an import without a profile, a header, dates or a count taken; each named rule, one date of the pair alone and the same file twice for one account refused, the same file for another account taken
#[tokio::test]
async fn imports_accept_valid_rows_and_refuse_the_rest() {
    let (_dir, storage) = open_migrated().await;
    let label = "the imports table";
    let mut tx = seeded(&storage, label).await;

    let accepted = [
        IMPORT.insert(&[("id", "2"), ("account_id", "5"), ("file_sha256", HASH_A)]),
        IMPORT.insert(&[
            ("id", "3"),
            (
                "file_sha256",
                "'0000000000000000000000000000000000000000000000000000000000000003'",
            ),
            ("profile_id", "NULL"),
            ("selector_value", "NULL"),
            ("header", "NULL"),
            ("config_fingerprint_hash", "NULL"),
            ("min_date", "NULL"),
            ("max_date", "NULL"),
            ("row_count", "NULL"),
        ]),
        IMPORT.insert(&[
            ("id", "4"),
            (
                "file_sha256",
                "'0000000000000000000000000000000000000000000000000000000000000004'",
            ),
            ("min_date", "'2026-11-08'"),
            ("row_count", "0"),
        ]),
    ];
    for sql in accepted {
        accept(&mut tx, &sql).await;
    }

    let pair = "CHECK constraint failed: imports_dates_are_a_pair";
    let cases = [
        by_check("file_sha256", BAD_HASHES, "imports_file_sha256_is_hex"),
        by_check("header", BAD_JSON, "imports_header_is_json"),
        by_check(
            "config_fingerprint_hash",
            BAD_HASHES,
            "imports_config_fingerprint_hash_is_hex",
        ),
        by_check("min_date", BAD_DATES, "imports_min_date_is_a_date"),
        by_check("max_date", BAD_DATES, "imports_max_date_is_a_date"),
        refused(&[("min_date", "NULL")], CHECK, pair),
        refused(&[("max_date", "NULL")], CHECK, pair),
        by_check("row_count", &["-1"], "imports_row_count_is_not_negative"),
        by_integer("imports", "row_count", "'many'", "TEXT"),
        by_check(
            "imported_at",
            BAD_TIMES,
            "imports_imported_at_is_a_timestamp",
        ),
        by_not_null(
            "imports",
            &[
                "account_id",
                "file_name",
                "file_sha256",
                "imported_by",
                "imported_at",
            ],
        ),
        by_unique(
            &[
                ("file_sha256", HASH_A),
                ("file_name", "'again.csv'"),
                ("profile_id", "NULL"),
            ],
            "imports.account_id, imports.file_sha256",
        ),
    ];
    refuse_all(&mut tx, IMPORT, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// `import_rows` accepts a row of each of the seven outcomes, one with nothing but its place, its
/// kept text and its outcome, kept rows that are JSON and no list, a row that names the posting it
/// repeats, amounts at both ends of the range, a fingerprint seen before, and one place in two
/// imports; it refuses an outcome outside the seven, the bad values of each named rule, an amount
/// that is no whole number, NULL in each NOT NULL column and a second row at one place of an
/// import. The rule's own list is read from the stored text: the seven and no eighth.
///
/// Proves: SPEC 7 import_rows, decisions 243 and 285, INV-16 (schema half, the outcomes): each of the seven outcomes taken and an eighth refused, a kept row that is JSON but no list taken, each named rule and a second row at one place of an import refused
#[tokio::test]
async fn import_rows_accept_valid_rows_and_refuse_the_rest() {
    let (_dir, storage) = open_migrated().await;
    let label = "the import_rows table";
    let mut tx = seeded(&storage, label).await;
    accept(&mut tx, &IMPORT.insert(&[("id", "2")])).await;

    let accepted: &[&[(&str, &str)]] = &[
        &[("id", "2"), ("row_index", "1"), ("outcome", "'created'")],
        &[
            ("id", "3"),
            ("row_index", "2"),
            ("outcome", "'matched_transfer'"),
        ],
        &[
            ("id", "4"),
            ("row_index", "3"),
            ("outcome", "'linked_manual'"),
        ],
        &[
            ("id", "5"),
            ("row_index", "4"),
            ("outcome", "'skipped_duplicate'"),
            ("duplicate_of_posting_id", "1"),
        ],
        &[
            ("id", "6"),
            ("row_index", "5"),
            ("outcome", "'skipped_deleted'"),
        ],
        &[
            ("id", "7"),
            ("row_index", "6"),
            ("outcome", "'skipped_filtered'"),
            ("date", "NULL"),
            ("amount", "NULL"),
            ("description", "NULL"),
            ("payee", "NULL"),
            ("memo", "NULL"),
            ("bank_id", "NULL"),
            ("fingerprint", "NULL"),
        ],
        &[("id", "8"), ("row_index", "7"), ("outcome", "'review'")],
        &[
            ("id", "9"),
            ("row_index", "8"),
            ("raw", "'{\"amount\":\"-10.00\"}'"),
            ("amount", "-9223372036854775808"),
        ],
        &[
            ("id", "10"),
            ("row_index", "9"),
            ("raw", "'\"one line of text\"'"),
            ("amount", "9223372036854775807"),
        ],
        &[("id", "11"), ("import_id", "2"), ("row_index", "0")],
    ];
    for changes in accepted {
        accept(&mut tx, &IMPORT_ROW.insert(changes)).await;
    }

    let cases = [
        by_check(
            "row_index",
            &["-1"],
            "import_rows_row_index_is_not_negative",
        ),
        by_check("raw", BAD_JSON, "import_rows_raw_is_json"),
        by_check("date", BAD_DATES, "import_rows_date_is_a_date"),
        by_integer("import_rows", "amount", "1.5", "REAL"),
        by_check("fingerprint", BAD_HASHES, "import_rows_fingerprint_is_hex"),
        by_check(
            "outcome",
            &[
                "'merged'",
                "'skipped'",
                "'skipped_removed'",
                "'CREATED'",
                "''",
            ],
            "import_rows_outcome_is_known",
        ),
        by_not_null("import_rows", &["import_id", "row_index", "raw", "outcome"]),
        by_unique(
            &[("row_index", "0"), ("fingerprint", HASH_B)],
            "import_rows.import_id, import_rows.row_index",
        ),
    ];
    refuse_all(&mut tx, IMPORT_ROW, cases.into_iter().flatten().collect()).await;

    let sql = texts(
        &mut tx,
        "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'import_rows'",
    )
    .await
    .join("");
    let outcomes: Vec<&str> = sql
        .split_once("outcome IN (")
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(list, _)| list)
        .unwrap_or_else(|| panic!("no list of outcomes in {sql}"))
        .split(',')
        .map(str::trim)
        .collect();
    assert_eq!(
        outcomes,
        [
            "'created'",
            "'matched_transfer'",
            "'linked_manual'",
            "'skipped_duplicate'",
            "'skipped_deleted'",
            "'skipped_filtered'",
            "'review'",
        ],
        "the outcomes the rule lists"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// `rules` accepts a rule with a payee, one without that is switched off and was changed later by
/// another person, and two rules of one name; it refuses a priority under 1, an `enabled` that is
/// neither 0 nor 1, conditions that are no JSON, a stamp of no real instant, NULL in each NOT NULL
/// column and a second rule at one priority.
///
/// Proves: SPEC 7 rules, decision 285: a valid rule taken, with and without a payee; each named rule, NOT NULL and a second rule at one priority refused with SQLite's extended code
#[tokio::test]
async fn rules_accept_valid_rows_and_refuse_the_rest() {
    let (_dir, storage) = open_migrated().await;
    let label = "the rules table";
    let mut tx = seeded(&storage, label).await;

    let accepted = [
        RULE.insert(&[("id", "2"), ("priority", "2")]),
        RULE.insert(&[
            ("id", "3"),
            ("priority", "3"),
            ("enabled", "0"),
            ("set_payee", "NULL"),
            ("updated_by", "2"),
            ("updated_at", LATER),
        ]),
    ];
    for sql in accepted {
        accept(&mut tx, &sql).await;
    }

    let cases = [
        by_check("priority", &["0", "-1"], "rules_priority_is_positive"),
        by_check("enabled", &["2", "-1"], "rules_enabled_is_a_boolean"),
        by_integer("rules", "enabled", "'yes'", "TEXT"),
        by_check("conditions", BAD_JSON, "rules_conditions_is_json"),
        by_check("created_at", BAD_TIMES, "rules_created_at_is_a_timestamp"),
        by_check("updated_at", BAD_TIMES, "rules_updated_at_is_a_timestamp"),
        by_not_null(
            "rules",
            &[
                "priority",
                "name",
                "enabled",
                "conditions",
                "set_account_id",
                "created_by",
                "created_at",
                "updated_by",
                "updated_at",
            ],
        ),
        by_unique(&[("priority", "1"), ("name", "'Other'")], "rules.priority"),
    ];
    refuse_all(&mut tx, RULE, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// `whose_picks` accepts for Sam the Joint row, Sam's own and Alex's, and the same three for Alex;
/// it refuses a second Joint row and a second row for one person, each by its own partial index,
/// and a pick of nobody's.
///
/// Proves: SPEC decisions 246, 264 and 285: a user's Joint row and a row for each person taken, a second of either refused, and the same picks taken for another user
#[tokio::test]
async fn whose_picks_take_one_joint_row_and_one_row_per_person_for_a_user() {
    let (_dir, storage) = open_migrated().await;
    let label = "the whose_picks table";
    let mut tx = seeded(&storage, label).await;

    let accepted = [
        [("id", "1"), ("user_id", "1"), ("picked_user_id", "NULL")],
        [("id", "2"), ("user_id", "1"), ("picked_user_id", "1")],
        [("id", "3"), ("user_id", "1"), ("picked_user_id", "2")],
        [("id", "4"), ("user_id", "2"), ("picked_user_id", "NULL")],
        [("id", "5"), ("user_id", "2"), ("picked_user_id", "1")],
        [("id", "6"), ("user_id", "2"), ("picked_user_id", "2")],
    ];
    for changes in accepted {
        accept(&mut tx, &PICK.insert(&changes)).await;
    }

    let cases = [
        by_unique(&[("picked_user_id", "NULL")], "whose_picks.user_id"),
        by_unique(
            &[("picked_user_id", "2")],
            "whose_picks.user_id, whose_picks.picked_user_id",
        ),
        by_not_null("whose_picks", &["user_id"]),
    ];
    refuse_all(&mut tx, PICK, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// `change_log` accepts a line of each key this version writes, a key it does not know (the list is
/// the core's), keys of one and of forty characters, and the largest version; it refuses a version
/// under 1, a key with a capital, a dash, a space or a digit, an empty one and one of forty-one
/// characters, a time of no real instant, a document that is no JSON, and NULL in each NOT NULL
/// column.
///
/// Proves: SPEC decisions 243 and 283: a valid line taken; a version of 0, a key of other characters, empty or longer than 40, a time of no real instant and a document that is not JSON refused with SQLite's extended code
#[tokio::test]
async fn change_log_accepts_valid_lines_and_refuses_the_rest() {
    let (_dir, storage) = open_migrated().await;
    let label = "the change_log table";
    let mut tx = seeded(&storage, label).await;

    let accepted = [
        [("id", "1"), ("version", "1"), ("how", "'created'")],
        [("id", "2"), ("version", "2"), ("how", "'edited'")],
        [("id", "3"), ("version", "3"), ("how", "'removed'")],
        [("id", "4"), ("version", "4"), ("how", "'at_update'")],
        [("id", "5"), ("version", "5"), ("how", "'merged'")],
        [("id", "6"), ("version", "6"), ("how", "'a'")],
        [
            ("id", "7"),
            ("version", "9223372036854775807"),
            ("how", "'abcdefghijklmnopqrstuvwxyz_abcdefghijklm'"),
        ],
    ];
    for changes in accepted {
        accept(&mut tx, &LINE.insert(&changes)).await;
    }
    let longest = integer(&mut tx, "SELECT max(length(how)) FROM change_log").await;
    assert_eq!(longest, 40, "the longest key taken");

    let cases = [
        by_check("version", &["0", "-1"], "change_log_version_is_positive"),
        by_check(
            "how",
            &[
                "'Created'",
                "'at-update'",
                "'at update'",
                "'edited2'",
                "''",
                "'abcdefghijklmnopqrstuvwxyz_abcdefghijklmn'",
            ],
            "change_log_how_is_a_key",
        ),
        by_check(
            "changed_at",
            BAD_TIMES,
            "change_log_changed_at_is_a_timestamp",
        ),
        by_check("document", BAD_JSON, "change_log_document_is_json"),
        by_not_null(
            "change_log",
            &[
                "transaction_id",
                "version",
                "how",
                "changed_by",
                "changed_at",
            ],
        ),
    ];
    refuse_all(&mut tx, LINE, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// A line of entry 99, which does not exist, is taken; and when the entry Market is deleted with
/// its postings, its two lines stand as they were, beside that one.
///
/// Proves: SPEC decisions 243 and 261: a line whose entry does not exist is taken, and deleting an entry with its postings leaves its lines as they were
#[tokio::test]
async fn a_history_line_needs_no_entry_and_outlives_its_own() {
    let (_dir, storage) = open_migrated().await;
    let label = "a line without its entry";
    let mut tx = seeded(&storage, label).await;

    for sql in [
        LINE.insert(&[("id", "1")]),
        LINE.insert(&[
            ("id", "2"),
            ("version", "2"),
            ("how", "'edited'"),
            ("changed_by", "2"),
            ("changed_at", LATER),
            ("document", "'{\"layout\":1,\"version\":2}'"),
        ]),
        LINE.insert(&[("id", "3"), ("transaction_id", "99")]),
    ] {
        accept(&mut tx, &sql).await;
    }
    let lines = "SELECT id || ' ' || transaction_id || ' ' || version || ' ' || how || ' ' || changed_by || ' ' || changed_at || ' ' || document FROM change_log ORDER BY id";
    let expected = [
        "1 1 1 created 1 2026-11-08T12:00:00Z {\"layout\":1}",
        "2 1 2 edited 2 2026-11-09T08:30:00Z {\"layout\":1,\"version\":2}",
        "3 99 1 created 1 2026-11-08T12:00:00Z {\"layout\":1}",
    ];
    let before = texts(&mut tx, lines).await;
    assert_eq!(before, expected, "the lines while Market stands");

    accept(&mut tx, "DELETE FROM postings WHERE transaction_id = 1").await;
    accept(&mut tx, "DELETE FROM transactions WHERE id = 1").await;
    let entries = count(&mut tx, "transactions").await;
    assert_eq!(entries, 0, "entries after Market was deleted");
    let after = texts(&mut tx, lines).await;
    assert_eq!(after, expected, "the lines once Market is gone");

    roll_back(tx, label).await;
    storage.close().await;
}

/// A line without a document, the closing line of an entry removed for good, is taken, and its
/// document is NULL.
///
/// Proves: SPEC decisions 261 and 283: the closing line of an entry removed for good, a line without a document, is admitted by the table
#[tokio::test]
async fn a_history_line_may_stand_without_a_document() {
    let (_dir, storage) = open_migrated().await;
    let label = "a line without a document";
    let mut tx = seeded(&storage, label).await;

    accept(&mut tx, &LINE.insert(&[("document", "NULL")])).await;
    let stored = texts(
        &mut tx,
        "SELECT transaction_id || ' ' || version || ' ' || typeof(document) FROM change_log",
    )
    .await;
    assert_eq!(stored, ["1 1 null"], "the closing line, stored");

    roll_back(tx, label).await;
    storage.close().await;
}

/// With a line of entry 1 for version 1, another version of entry 1 and version 1 of entry 2 are
/// taken; a second line of entry 1 for version 1 is refused by the unique index, whoever wrote it,
/// however it came about, with a document or without.
///
/// Proves: SPEC decision 283: a second line for one entry and version is refused by the unique index, another version and another entry are taken
#[tokio::test]
async fn an_entry_has_one_history_line_for_a_version() {
    let (_dir, storage) = open_migrated().await;
    let label = "one line for a version";
    let mut tx = seeded(&storage, label).await;

    for sql in [
        LINE.insert(&[("id", "1")]),
        LINE.insert(&[("id", "2"), ("version", "2")]),
        LINE.insert(&[("id", "3"), ("transaction_id", "2")]),
    ] {
        accept(&mut tx, &sql).await;
    }

    let columns = "change_log.transaction_id, change_log.version";
    let cases = [
        by_unique(&[("how", "'edited'")], columns),
        by_unique(&[("changed_by", "2"), ("changed_at", LATER)], columns),
        by_unique(&[("document", "NULL")], columns),
    ];
    refuse_all(&mut tx, LINE, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// A posting written without any of the four columns holds NULL, NULL, NULL and 0; a bank date
/// without an import row, an import row without a bank date, and all four filled are taken; a bank
/// date that is no day, a fingerprint of another form and an `expects_mirror` that is neither 0 nor
/// 1 are refused.
///
/// Proves: INV-6 (schema half, the bank date), SPEC decision 285: a posting without any of the four columns named holds NULL, NULL, NULL and 0; a bank date without an import row and an import row without a bank date taken; each named rule refused
#[tokio::test]
async fn the_import_columns_of_postings_accept_valid_values_and_refuse_the_rest() {
    let (_dir, storage) = open_migrated().await;
    let label = "the import columns of postings";
    let mut tx = seeded(&storage, label).await;
    accept(
        &mut tx,
        &IMPORT_ROW.insert(&[("id", "2"), ("row_index", "1")]),
    )
    .await;

    accept(
        &mut tx,
        "INSERT INTO postings (id, transaction_id, account_id, amount) VALUES (3, 1, 3, -1000)",
    )
    .await;
    let empty = texts(
        &mut tx,
        "SELECT typeof(bank_date) || ' ' || typeof(import_row_id) || ' ' || typeof(fingerprint) || ' ' || typeof(expects_mirror) || ' ' || expects_mirror FROM postings WHERE id = 3",
    )
    .await;
    assert_eq!(
        empty,
        ["null null null integer 0"],
        "the import columns of a posting that names none of them"
    );

    for sql in [
        POSTING.insert(&[("id", "4"), ("bank_date", "'2026-11-09'")]),
        POSTING.insert(&[("id", "5"), ("import_row_id", "1")]),
        POSTING.insert(&[
            ("id", "6"),
            ("bank_date", "'2024-02-29'"),
            ("import_row_id", "2"),
            ("fingerprint", HASH_A),
            ("expects_mirror", "1"),
        ]),
    ] {
        accept(&mut tx, &sql).await;
    }

    let cases = [
        by_check("bank_date", BAD_DATES, "postings_bank_date_is_a_date"),
        by_check("fingerprint", BAD_HASHES, "postings_fingerprint_is_hex"),
        by_check(
            "expects_mirror",
            &["2", "-1"],
            "postings_expects_mirror_is_a_boolean",
        ),
        by_integer("postings", "expects_mirror", "'yes'", "TEXT"),
        by_not_null("postings", &["expects_mirror"]),
    ];
    refuse_all(&mut tx, POSTING, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// With a fingerprint on Checking, the same one on Savings, another one on Checking and further
/// postings on Checking without any are taken; a second posting with it on Checking is refused,
/// also from another entry, and still once the first one's entry is removed.
///
/// Proves: INV-17 (schema half): a second posting with one fingerprint on one account refused, the same fingerprint on another account and any number of postings without one taken
#[tokio::test]
async fn a_fingerprint_is_taken_once_on_an_account() {
    let (_dir, storage) = open_migrated().await;
    let label = "the fingerprint of a posting";
    let mut tx = seeded(&storage, label).await;

    for sql in [
        ENTRY.insert(&[("id", "2")]),
        POSTING.insert(&[("id", "3"), ("fingerprint", HASH_A)]),
        POSTING.insert(&[("id", "4"), ("fingerprint", HASH_A), ("account_id", "5")]),
        POSTING.insert(&[("id", "5"), ("fingerprint", HASH_B)]),
        POSTING.insert(&[("id", "6")]),
        POSTING.insert(&[("id", "7")]),
    ] {
        accept(&mut tx, &sql).await;
    }

    let columns = "postings.account_id, postings.fingerprint";
    let cases = || {
        [
            by_unique(&[("fingerprint", HASH_A)], columns),
            by_unique(&[("fingerprint", HASH_A), ("transaction_id", "2")], columns),
        ]
        .into_iter()
        .flatten()
        .collect()
    };
    refuse_all(&mut tx, POSTING, cases()).await;
    accept(
        &mut tx,
        &format!(
            "UPDATE transactions SET version = 2, deleted_by = 1, deleted_at = {LATER} WHERE id = 1"
        ),
    )
    .await;
    refuse_all(&mut tx, POSTING, cases()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// With a posting on import row 1, one on import row 2 and further postings on none are taken; a
/// second posting on import row 1 is refused, on the same account and on another.
///
/// Proves: INV-16 (schema half): a second posting on one import row refused, any number of postings without one taken
#[tokio::test]
async fn an_import_row_is_linked_to_one_posting() {
    let (_dir, storage) = open_migrated().await;
    let label = "the import row of a posting";
    let mut tx = seeded(&storage, label).await;

    for sql in [
        IMPORT_ROW.insert(&[("id", "2"), ("row_index", "1")]),
        POSTING.insert(&[("id", "3"), ("import_row_id", "1")]),
        POSTING.insert(&[("id", "4"), ("import_row_id", "2")]),
        POSTING.insert(&[("id", "5")]),
        POSTING.insert(&[("id", "6")]),
    ] {
        accept(&mut tx, &sql).await;
    }

    let cases = [
        by_unique(&[("import_row_id", "1")], "postings.import_row_id"),
        by_unique(
            &[("import_row_id", "1"), ("account_id", "5")],
            "postings.import_row_id",
        ),
    ];
    refuse_all(&mut tx, POSTING, cases.into_iter().flatten().collect()).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// The columns SQLite names when `accounts_parent_owner_name_folded` refuses a row: the message
/// names an index by its columns alone, which tell the three name indexes of `accounts` apart.
const OWNERS_INDEX: &str = "accounts.parent_id, accounts.owner_user_id, accounts.name_folded";
/// The columns it names when `accounts_parent_name_folded_joint` does.
const JOINT_INDEX: &str = "accounts.parent_id, accounts.name_folded";
/// The column it names when `accounts_root_name_folded` does.
const ROOTS_INDEX: &str = "accounts.name_folded";

/// Beside the joint Checking under Assets, Sam's CHECKING and Alex's Checking, archived since, are
/// taken, and the same three inside Savings. A further account of that folded name is refused in
/// either place: for Sam and for Alex, whose own is archived, by the owner's index, and without an
/// owner by the joint one, as a second Groceries among the categories is. A second root of a
/// root's folded name is refused by the roots' index, with an owner or without. No refusal leaves
/// a row behind.
///
/// Proves: SPEC decision 288, INV-10 (schema half): pairs planted through SQL, a joint account and two people's of one folded name stand together in one place and the same names stand in another; a second one for one owner is refused by the owner's index, a second joint one by the joint index, and two roots of one name by the roots' index
#[tokio::test]
async fn one_owner_has_a_name_once_in_a_place_and_two_owners_may_share_it() {
    let (_dir, storage) = open_migrated().await;
    let label = "one name for one owner in one place";
    let mut tx = seeded(&storage, label).await;

    let checking: [Value; 2] = [("name", "'Checking'"), ("name_folded", "'checking'")];
    let capitals: [Value; 2] = [("name", "'CHECKING'"), ("name_folded", "'checking'")];
    let accepted: [(&[Value], &[Value]); 5] = [
        (&capitals, &[("id", "6"), ("owner_user_id", "1")]),
        (
            &checking,
            &[
                ("id", "7"),
                ("owner_user_id", "2"),
                ("archived_at", LATER),
                ("updated_at", LATER),
            ],
        ),
        (&checking, &[("id", "8"), ("parent_id", "5")]),
        (
            &checking,
            &[("id", "9"), ("parent_id", "5"), ("owner_user_id", "1")],
        ),
        (
            &checking,
            &[("id", "10"), ("parent_id", "5"), ("owner_user_id", "2")],
        ),
    ];
    for (name, rest) in accepted {
        accept(&mut tx, &ACCOUNT.insert(&[name, rest].concat())).await;
    }

    let mut cases = Vec::new();
    for parent in ["1", "5"] {
        for (owner, index) in [
            ("1", OWNERS_INDEX),
            ("2", OWNERS_INDEX),
            ("NULL", JOINT_INDEX),
        ] {
            for name in [checking, capitals] {
                let place = [("parent_id", parent), ("owner_user_id", owner)];
                cases.extend(by_unique(&[name, place].concat(), index));
            }
        }
    }
    cases.extend(by_unique(
        &[
            ("name", "'GROCERIES'"),
            ("name_folded", "'groceries'"),
            ("parent_id", "2"),
            ("kind", "'expense'"),
        ],
        JOINT_INDEX,
    ));
    for owner in ["NULL", "1"] {
        cases.extend(by_unique(
            &[
                ("name", "'ASSETS'"),
                ("name_folded", "'assets'"),
                ("parent_id", "NULL"),
                ("owner_user_id", owner),
            ],
            ROOTS_INDEX,
        ));
    }
    refuse_all(&mut tx, ACCOUNT, cases).await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// The joint Checking (3), Sam's (6) and Alex's (7) under Assets. Giving Alex's or the joint one to
/// Sam is refused by the owner's index and making Alex's or Sam's joint by the joint one, and all
/// three stay whose they were. Alex's is then given to a third person, Guest, who has none there;
/// that frees the name for Alex, who takes the joint one, and that in turn frees it for a joint
/// one, which Sam's becomes.
///
/// Proves: SPEC decision 288, INV-10 (schema half): an UPDATE that gives an account to a person who has that name in that place, and one that makes it joint beside a joint one, are each refused by the index of the owner it would have, and one that gives it to a third person is taken
#[tokio::test]
async fn an_owner_changed_to_one_who_has_the_name_there_is_refused() {
    let (_dir, storage) = open_migrated().await;
    let label = "a change of owner";
    let mut tx = seeded(&storage, label).await;
    accept(&mut tx, &USER.insert(&[])).await;
    for (id, owner) in [("6", "1"), ("7", "2")] {
        accept(
            &mut tx,
            &ACCOUNT.insert(&[
                ("id", id),
                ("name", "'Checking'"),
                ("name_folded", "'checking'"),
                ("owner_user_id", owner),
            ]),
        )
        .await;
    }

    let give = |id: &str, owner: &str| {
        format!("UPDATE accounts SET owner_user_id = {owner} WHERE id = {id}")
    };
    let owners = "SELECT id || ' ' || coalesce(owner_user_id, 'joint') FROM accounts WHERE name_folded = 'checking' ORDER BY id";
    for (id, owner, index) in [
        ("7", "1", OWNERS_INDEX),
        ("3", "1", OWNERS_INDEX),
        ("7", "NULL", JOINT_INDEX),
        ("6", "NULL", JOINT_INDEX),
    ] {
        refuse(
            &mut tx,
            &give(id, owner),
            UNIQUE,
            &format!("UNIQUE constraint failed: {index}"),
        )
        .await;
    }
    let kept = texts(&mut tx, owners).await;
    assert_eq!(
        kept,
        ["3 joint", "6 1", "7 2"],
        "the owners after the refusals"
    );

    for (id, owner) in [("7", "20"), ("3", "2"), ("6", "NULL")] {
        accept(&mut tx, &give(id, owner)).await;
    }
    let given = texts(&mut tx, owners).await;
    assert_eq!(
        given,
        ["3 2", "6 joint", "7 20"],
        "the owners after the changes"
    );

    roll_back(tx, label).await;
    storage.close().await;
}

/// A book written without the time Start here was done holds none; a real instant is taken, any
/// other text is refused by the column's named rule and leaves the time as it was, and the time can
/// be emptied again.
///
/// Proves: SPEC decisions 247, 264 and 285: book.start_here_done_at takes nothing or a real instant and refuses any other text by its named rule
#[tokio::test]
async fn the_books_start_here_time_is_empty_or_a_timestamp() {
    let (_dir, storage) = open_migrated().await;
    let label = "the time of Start here";
    let mut tx = begin(&storage, label).await;
    let stored = "SELECT coalesce(start_here_done_at, 'none') FROM book";

    accept(
        &mut tx,
        &format!(
            "INSERT INTO book (id, name, currency, minor_digits, created_at) VALUES (1, 'Household', 'CAD', 2, {NOW})"
        ),
    )
    .await;
    let new = texts(&mut tx, stored).await;
    assert_eq!(new, ["none"], "the time of a new book");

    accept(
        &mut tx,
        &format!("UPDATE book SET start_here_done_at = {LATER}"),
    )
    .await;
    for literal in BAD_TIMES {
        refuse(
            &mut tx,
            &format!("UPDATE book SET start_here_done_at = {literal}"),
            CHECK,
            "CHECK constraint failed: book_start_here_done_at_is_a_timestamp",
        )
        .await;
    }
    let done = texts(&mut tx, stored).await;
    assert_eq!(
        done,
        ["2026-11-09T08:30:00Z"],
        "the time after the refusals"
    );
    accept(&mut tx, "UPDATE book SET start_here_done_at = NULL").await;

    roll_back(tx, label).await;
    storage.close().await;
}

/// For each of the fifteen foreign keys of 0003, a row that is valid but for that one column, which
/// names a row 99 that does not exist, is refused by the foreign key; the same row as it stands is
/// taken, so nothing else refused it.
///
/// Proves: SPEC decisions 92 and 285: a row of each new table, and a posting's import row, that names a parent which does not exist is refused, one case for each foreign key
#[tokio::test]
async fn the_foreign_keys_of_0003_refuse_a_missing_parent() {
    let (_dir, storage) = open_migrated().await;
    let label = "a missing parent";
    let mut tx = seeded(&storage, label).await;

    for (row, column, _) in FOREIGN_KEYS {
        refuse(
            &mut tx,
            &row.insert(&[(column, "99")]),
            FOREIGN_KEY,
            FOREIGN_KEY_MESSAGE,
        )
        .await;
    }
    for row in [FORMAT, IMPORT, IMPORT_ROW, RULE, PICK, LINE, POSTING] {
        accept(&mut tx, &row.insert(&[])).await;
    }

    roll_back(tx, label).await;
    storage.close().await;
}

/// For each of the fifteen foreign keys of 0003, a parent of its own (50) that only one row (60)
/// names, by that column alone: deleting the parent is refused with SQLite's code for a restricted
/// delete and both rows stay as they were; once the row that names it is gone, the parent can go,
/// so it was that column that held it.
///
/// Proves: SPEC decisions 92 and 285: deleting a user, an account, a format, an import, an import's row or a posting that a row of 0003 names is refused and every row stays
#[tokio::test]
async fn the_foreign_keys_of_0003_refuse_deleting_what_they_point_at() {
    let (_dir, storage) = open_migrated().await;
    let label = "the restrict rule of 0003";
    let mut tx = seeded(&storage, label).await;

    for (row, column, parent) in FOREIGN_KEYS {
        accept(&mut tx, &parent.insert(&[("id", "50")])).await;
        accept(&mut tx, &row.insert(&[("id", "60"), (column, "50")])).await;

        let delete_parent = format!("DELETE FROM {} WHERE id = 50", parent.table);
        refuse(&mut tx, &delete_parent, TRIGGER, FOREIGN_KEY_MESSAGE).await;
        let left = integer(
            &mut tx,
            &format!(
                "SELECT (SELECT count(*) FROM {} WHERE id = 50) + (SELECT count(*) FROM {} WHERE id = 60 AND {column} = 50)",
                parent.table, row.table
            ),
        )
        .await;
        assert_eq!(
            left, 2,
            "the parent and the row whose {}.{column} names it, after the refused delete",
            row.table
        );

        accept(&mut tx, &format!("DELETE FROM {} WHERE id = 60", row.table)).await;
        accept(&mut tx, &delete_parent).await;
    }

    roll_back(tx, label).await;
    storage.close().await;
}

/// After row 7, the newest of `imports`, of `import_rows` and of `rules`, is deleted, the next one
/// is given 8; `import_profiles`, whose ids are plain, gives the freed 7 again, which shows that
/// the rule is the three tables' own.
///
/// Proves: SPEC decision 285: after the newest import, import row or rule is deleted, the next one gets a higher number
#[tokio::test]
async fn imports_import_rows_and_rules_never_reuse_an_id() {
    let (_dir, storage) = open_migrated().await;
    let label = "the ids of 0003";
    let mut tx = seeded(&storage, label).await;

    // Row 6 stays, so that a plain id would be 7 again.
    let tables: [(SampleRow, [Value; 2], i64); 4] = [
        (IMPORT, [("id", "6"), ("account_id", "5")], 8),
        (IMPORT_ROW, [("id", "6"), ("row_index", "6")], 8),
        (RULE, [("id", "6"), ("priority", "6")], 8),
        (FORMAT, [("id", "6"), ("name", "'Kept export'")], 7),
    ];
    for (row, kept, next) in tables {
        accept(&mut tx, &row.insert(&kept)).await;
        accept(&mut tx, &row.insert(&[("id", "7")])).await;
        accept(&mut tx, &format!("DELETE FROM {} WHERE id = 7", row.table)).await;
        accept(&mut tx, &row.insert(&[("id", "NULL")])).await;
        let id = integer(&mut tx, "SELECT last_insert_rowid()").await;
        assert_eq!(id, next, "the id of {} after row 7 was deleted", row.table);
    }

    roll_back(tx, label).await;
    storage.close().await;
}
