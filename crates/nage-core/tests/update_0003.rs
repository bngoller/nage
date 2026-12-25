//! The history's first lines as migration 0003 writes them (decisions 155, 261 and 283): one line
//! for the current version of every entry already in the book, who last set it and when, the
//! document letter for letter, a damaged book that still updates, one that does not and is left
//! whole (decision 291), and every other new table and column left empty. A 0.2.0 database is
//! prepared with unchecked SQL assembled from test constants, as decision 57 allows for schema and
//! corruption tests.

mod common;

use std::path::{Path, PathBuf};

use nage_core::storage::{self, MIGRATOR, MigrationReport, Storage, StorageOptions};
use nage_core::test_support::{TestDir, fixture_copy, migrate};
use sqlx::migrate::MigrateError;
use sqlx::{AssertSqlSafe, Connection as _};

use common::{corrupt, exec, raw_connection};

/// The instant every row of the 0.2.0 book is stamped with.
const SEEDED: &str = "2026-01-02T12:00:00Z";
/// A later instant, for an edit.
const EDITED: &str = "2026-02-03T09:15:00Z";
/// A later one still, for a removal.
const REMOVED: &str = "2026-03-04T10:20:30Z";

/// The place of the other side of every opening balance.
const OPENING_BALANCES: &str =
    r#"[{"name":"Equity","owner":null},{"name":"Opening Balances","owner":null}]"#;

/// The tables 0003 makes, in name order.
const NEW_TABLES: [&str; 6] = [
    "change_log",
    "import_profiles",
    "import_rows",
    "imports",
    "rules",
    "whose_picks",
];

/// A line of the history without its document: the entry, the version, how, who and when.
type Line = (i64, i64, String, i64, String);

/// The first line of `entry` at `version`, set by `by` at `at`.
fn line(entry: i64, version: i64, by: i64, at: &str) -> Line {
    (entry, version, String::from("at_update"), by, at.to_owned())
}

/// The first line of each of the 0.2.0 book's six entries as the book was committed: all by Sam
/// (user 1) but the credit card's (entry 5), which is Alex's (user 2).
fn seeded_lines() -> Vec<Line> {
    (1..=6)
        .map(|entry| line(entry, 1, if entry == 5 { 2 } else { 1 }, SEEDED))
        .collect()
}

/// A copy of the 0.2.0 book in a data folder of its own, `statements` run on it before any update,
/// with foreign keys off when `fk_off`.
async fn book_with(fk_off: bool, statements: &[&str]) -> (TestDir, PathBuf) {
    let (dir, path) = fixture_copy("0.2.0");
    corrupt(&path, fk_off, statements).await;
    (dir, path)
}

/// Updates the 0.2.0 database at `path` to version 3, which must succeed.
async fn update(path: &Path) -> Storage {
    let storage = Storage::open(path, &StorageOptions::default())
        .await
        .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
    assert_eq!(
        migrate(&storage).await,
        MigrationReport {
            applied: 1,
            schema_version: Some(3),
        },
        "the update of a 0.2.0 database"
    );
    storage
}

/// Updates the 0.2.0 database at `path` on a connection that reads every table backwards wherever a
/// statement names no order (SQLite's own aid for finding an order nobody asked for), so that an
/// order the migration owes only to how SQLite reads a table comes out reversed.
async fn update_reading_backwards(path: &Path) -> Storage {
    let mut conn = raw_connection(path, true).await;
    exec(&mut conn, &["PRAGMA reverse_unordered_selects = ON"]).await;
    MIGRATOR
        .run(&mut conn)
        .await
        .unwrap_or_else(|error| panic!("cannot update {}: {error}", path.display()));
    conn.close()
        .await
        .unwrap_or_else(|error| panic!("cannot close {}: {error}", path.display()));
    Storage::open(path, &StorageOptions::default())
        .await
        .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()))
}

/// Every line of the history, in the order the lines were written.
async fn lines(storage: &Storage) -> Vec<Line> {
    sqlx::query_as(
        "SELECT transaction_id, version, how, changed_by, changed_at FROM change_log ORDER BY id",
    )
    .fetch_all(storage.reader())
    .await
    .unwrap_or_else(|error| panic!("cannot read the history: {error}"))
}

/// The whole document of the one line of `entry`.
async fn document(storage: &Storage, entry: i64) -> String {
    sqlx::query_scalar("SELECT document FROM change_log WHERE transaction_id = ?1")
        .bind(entry)
        .fetch_one(storage.reader())
        .await
        .unwrap_or_else(|error| panic!("cannot read the line of entry {entry}: {error}"))
}

/// What the document of `entry` holds at the JSON path `at`: SQLite's name for its JSON type and
/// the value as text (none for a JSON null); a path that leads nowhere fails the test.
async fn value(storage: &Storage, entry: i64, at: &str) -> (String, Option<String>) {
    let (kind, text): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT json_type(document, ?2), CAST(json_extract(document, ?2) AS TEXT) FROM change_log WHERE transaction_id = ?1",
    )
    .bind(entry)
    .bind(at)
    .fetch_one(storage.reader())
    .await
    .unwrap_or_else(|error| panic!("cannot read {at} of entry {entry}: {error}"));
    (
        kind.unwrap_or_else(|| panic!("the line of entry {entry} holds nothing at {at}")),
        text,
    )
}

/// The text of [`value`], which must not be a JSON null.
async fn text(storage: &Storage, entry: i64, at: &str) -> String {
    value(storage, entry, at)
        .await
        .1
        .unwrap_or_else(|| panic!("{at} of entry {entry} is null"))
}

/// The one number the statement `sql`, assembled from test constants, answers.
async fn number(storage: &Storage, sql: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(sql.to_owned()))
        .fetch_one(storage.reader())
        .await
        .unwrap_or_else(|error| panic!("cannot execute `{sql}`: {error}"))
}

/// The texts the statement `sql`, assembled from test constants, answers, in alphabetical order.
async fn names(storage: &Storage, sql: &str) -> Vec<String> {
    let mut found: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sql.to_owned()))
        .fetch_all(storage.reader())
        .await
        .unwrap_or_else(|error| panic!("cannot execute `{sql}`: {error}"));
    found.sort_unstable();
    found
}

/// Asserts that the document of `entry`, which has a side, holds every column the updated database
/// gives an entry and its sides, each with the stored value and type, and beside them the layout,
/// the list of sides and each side's place alone; and that no side is missing. The one column left
/// out is a side's `transaction_id`, which is the document's own `id`.
async fn assert_fields_are_the_stored_columns(storage: &Storage, entry: i64) {
    let columns = names(
        storage,
        "SELECT name FROM pragma_table_info('transactions')",
    )
    .await;
    let mut expected = columns.clone();
    expected.extend(["layout", "postings"].map(String::from));
    expected.sort_unstable();
    assert_eq!(
        names(
            storage,
            &format!(
                "SELECT f.key FROM change_log AS l, json_each(l.document) AS f WHERE l.transaction_id = {entry}"
            ),
        )
        .await,
        expected,
        "the fields of entry {entry}'s document"
    );
    for column in columns {
        let same = number(
            storage,
            &format!(
                "SELECT json_extract(l.document, '$.{column}') IS t.{column} FROM change_log AS l JOIN transactions AS t ON t.id = l.transaction_id WHERE t.id = {entry}"
            ),
        )
        .await;
        assert_eq!(same, 1, "{column} of entry {entry} against its column");
    }
    let sides = number(
        storage,
        &format!("SELECT COUNT(*) FROM postings WHERE transaction_id = {entry}"),
    )
    .await;
    let columns = names(
        storage,
        "SELECT name FROM pragma_table_info('postings') WHERE name <> 'transaction_id'",
    )
    .await;
    let mut expected = columns.clone();
    expected.push(String::from("account_place"));
    expected.sort_unstable();
    assert_eq!(
        names(
            storage,
            &format!(
                "SELECT f.key FROM change_log AS l, json_each(l.document, '$.postings') AS s, json_each(s.value) AS f WHERE l.transaction_id = {entry} GROUP BY f.key HAVING COUNT(*) = {sides}"
            ),
        )
        .await,
        expected,
        "the fields every side of entry {entry} has"
    );
    for column in columns {
        let same = number(
            storage,
            &format!(
                "SELECT COUNT(*) FROM change_log AS l, json_each(l.document, '$.postings') AS s JOIN postings AS p ON p.id = json_extract(s.value, '$.id') AND p.transaction_id = l.transaction_id WHERE l.transaction_id = {entry} AND json_extract(s.value, '$.{column}') IS p.{column}"
            ),
        )
        .await;
        assert_eq!(
            same, sides,
            "sides of entry {entry} whose {column} is the stored one"
        );
    }
}

/// The 0.2.0 book as it was committed: six lines, in the order of the entries' numbers, each at
/// version 1, `at_update`, by who last set the entry and at the book's own instant; and the same
/// lines in the same order when SQLite reads the tables backwards.
///
/// Proves: SPEC decisions 261 and 283: on a copy of the 0.2.0 book one line for each entry and no other, with its number, its version, the key at_update, and who and when from the entry's own stamps, no time read from a clock
#[tokio::test]
async fn the_update_writes_one_line_for_each_entry_of_the_0_2_0_book() {
    let (_dir, path) = fixture_copy("0.2.0");
    let storage = update(&path).await;
    assert_eq!(lines(&storage).await, seeded_lines(), "the first lines");
    assert_eq!(
        number(&storage, "SELECT COUNT(*) FROM transactions").await,
        6,
        "the entries of the book"
    );
    storage.close().await;

    let (_dir, path) = fixture_copy("0.2.0");
    let storage = update_reading_backwards(&path).await;
    assert_eq!(
        lines(&storage).await,
        seeded_lines(),
        "the first lines with the tables read backwards"
    );
    storage.close().await;
}

/// Entry 1, made by Sam and at version 3 since Alex, deactivated afterwards, set it last: one line,
/// for version 3 alone, by Alex at that time, whose document says who made the entry too; the
/// other entries keep theirs, Alex's own among them.
///
/// Proves: SPEC decision 261: an entry at a later version, last set by another person, gets one line for that version, by that person and at that time, never by who made it
#[tokio::test]
async fn an_edited_entrys_first_line_names_who_last_set_it() {
    let (_dir, path) = book_with(
        false,
        &[
            &format!(
                "UPDATE transactions SET version = 3, updated_by = 2, updated_at = '{EDITED}' WHERE id = 1"
            ),
            &format!("UPDATE users SET disabled_by = 1, disabled_at = '{REMOVED}' WHERE id = 2"),
        ],
    )
    .await;
    let storage = update(&path).await;
    let mut expected = seeded_lines();
    expected[0] = line(1, 3, 2, EDITED);
    assert_eq!(lines(&storage).await, expected, "the first lines");
    for (at, stored) in [
        ("$.version", "3"),
        ("$.created_by", "1"),
        ("$.created_at", SEEDED),
        ("$.updated_by", "2"),
        ("$.updated_at", EDITED),
    ] {
        assert_eq!(text(&storage, 1, at).await, stored, "{at}");
    }
    storage.close().await;
}

/// Entry 1, made by Sam, last changed by Sam and then removed by Alex, which left the updated pair
/// alone: one line, by Alex at the time of the removal, whose document holds both pairs.
///
/// Proves: SPEC decisions 100, 261 and 283: a removed entry gets one line, by who removed it and at that time, though its updated pair names another
#[tokio::test]
async fn a_removed_entrys_first_line_names_who_removed_it() {
    let (_dir, path) = book_with(
        false,
        &[&format!(
            "UPDATE transactions SET version = 3, updated_by = 1, updated_at = '{EDITED}', deleted_by = 2, deleted_at = '{REMOVED}' WHERE id = 1"
        )],
    )
    .await;
    let storage = update(&path).await;
    let mut expected = seeded_lines();
    expected[0] = line(1, 3, 2, REMOVED);
    assert_eq!(lines(&storage).await, expected, "the first lines");
    for (at, stored) in [
        ("$.updated_by", "1"),
        ("$.updated_at", EDITED),
        ("$.deleted_by", "2"),
        ("$.deleted_at", REMOVED),
    ] {
        assert_eq!(text(&storage, 1, at).await, stored, "{at}");
    }
    storage.close().await;
}

/// The Holiday fund and the Savings account it stands in, both renamed before the update, and three
/// accounts made one inside the other under it, the last of which now holds entry 2's side, all but
/// Savings archived since: six parts from the root down, the most a place may have (INV-9), each by
/// its name as it is, never its folded name, an archived account's place like any other's; the other
/// side's place has its own two parts. In a damaged book a seventh account inside the last, which the
/// rules of 0002 admit, holds entry 3's side: it is joined to its root, so its place is there whole.
///
/// Proves: SPEC decision 283: account_place is an array of parts from the root down, each part's name as it is at the update, on a nested account that was renamed before it
#[tokio::test]
async fn a_first_line_holds_the_accounts_place_from_the_root_down() {
    let (_dir, path) = book_with(
        false,
        &[
            "UPDATE accounts SET name = 'Rainy Days', name_folded = 'rainy days' WHERE name = 'Savings'",
            "UPDATE accounts SET name = 'Summer Trip', name_folded = 'summer trip' WHERE name = 'Holiday fund'",
            &format!(
                "INSERT INTO accounts (id, name, name_folded, parent_id, kind, is_balance_only, created_by, created_at, updated_by, updated_at) SELECT 90, 'Flights', 'flights', id, kind, 0, 1, '{SEEDED}', 1, '{SEEDED}' FROM accounts WHERE name = 'Summer Trip'"
            ),
            &format!(
                "INSERT INTO accounts (id, name, name_folded, parent_id, kind, is_balance_only, created_by, created_at, updated_by, updated_at) SELECT 91, 'Outbound', 'outbound', id, kind, 0, 1, '{SEEDED}', 1, '{SEEDED}' FROM accounts WHERE id = 90"
            ),
            &format!(
                "INSERT INTO accounts (id, name, name_folded, parent_id, kind, is_balance_only, created_by, created_at, updated_by, updated_at) SELECT 92, 'Seats', 'seats', id, kind, 0, 1, '{SEEDED}', 1, '{SEEDED}' FROM accounts WHERE id = 91"
            ),
            &format!(
                "INSERT INTO accounts (id, name, name_folded, parent_id, kind, is_balance_only, created_by, created_at, updated_by, updated_at) SELECT 93, 'Window', 'window', id, kind, 0, 1, '{SEEDED}', 1, '{SEEDED}' FROM accounts WHERE id = 92"
            ),
            "UPDATE postings SET account_id = 92 WHERE id = (SELECT MAX(id) FROM postings WHERE transaction_id = 2)",
            "UPDATE postings SET account_id = 93 WHERE id = (SELECT MAX(id) FROM postings WHERE transaction_id = 3)",
            &format!(
                "UPDATE accounts SET archived_at = '{REMOVED}' WHERE name IN ('Summer Trip', 'Flights', 'Outbound', 'Seats')"
            ),
        ],
    )
    .await;
    let storage = update(&path).await;
    assert_eq!(
        value(&storage, 2, "$.postings[1].account_place").await,
        (
            String::from("array"),
            Some(String::from(
                r#"[{"name":"Assets","owner":null},{"name":"Rainy Days","owner":null},{"name":"Summer Trip","owner":null},{"name":"Flights","owner":null},{"name":"Outbound","owner":null},{"name":"Seats","owner":null}]"#
            ))
        ),
        "the place of the nested account"
    );
    assert_eq!(
        text(&storage, 3, "$.postings[1].account_place").await,
        r#"[{"name":"Assets","owner":null},{"name":"Rainy Days","owner":null},{"name":"Summer Trip","owner":null},{"name":"Flights","owner":null},{"name":"Outbound","owner":null},{"name":"Seats","owner":null},{"name":"Window","owner":null}]"#,
        "the place of an account deeper than the rules allow"
    );
    assert_eq!(
        text(&storage, 2, "$.postings[0].account_place").await,
        OPENING_BALANCES,
        "the place of the other side"
    );
    assert_eq!(
        text(&storage, 1, "$.postings[1].account_place").await,
        r#"[{"name":"Assets","owner":null},{"name":"Chequing","owner":null}]"#,
        "the place of an account beside them"
    );
    storage.close().await;
}

/// Sam's Emergency fund in the joint Savings, and Alex's Credit card: the person's part alone holds
/// the person's number, every other part null. And with Savings and the root given to Alex, which
/// the rules of 0002 admit, the first two parts hold Alex's number while the one below them stays
/// Sam's, and the joint Holiday fund in the same Savings stays nobody's; the person that this
/// damaged book stores for Opening Balances, which may have none, stands in its place too.
///
/// Proves: SPEC decision 283: on a person's account inside a joint one, the person's part of account_place holds that person's number and every other part null
#[tokio::test]
async fn a_first_line_keeps_whose_each_part_of_a_place_is() {
    let (_dir, path) = fixture_copy("0.2.0");
    let storage = update(&path).await;
    for (entry, place) in [
        (
            3,
            r#"[{"name":"Assets","owner":null},{"name":"Savings","owner":null},{"name":"Emergency fund","owner":1}]"#,
        ),
        (
            5,
            r#"[{"name":"Liabilities","owner":null},{"name":"Credit card","owner":2}]"#,
        ),
    ] {
        assert_eq!(
            text(&storage, entry, "$.postings[1].account_place").await,
            place,
            "the place of entry {entry}'s account"
        );
        assert_eq!(
            text(&storage, entry, "$.postings[0].account_place").await,
            OPENING_BALANCES,
            "the place of entry {entry}'s other side"
        );
    }
    storage.close().await;

    let (_dir, path) = book_with(
        false,
        &[
            "UPDATE accounts SET owner_user_id = 2 WHERE name IN ('Assets', 'Savings')",
            "UPDATE accounts SET owner_user_id = 1 WHERE name = 'Opening Balances'",
        ],
    )
    .await;
    let storage = update(&path).await;
    assert_eq!(
        text(&storage, 3, "$.postings[0].account_place").await,
        r#"[{"name":"Equity","owner":null},{"name":"Opening Balances","owner":1}]"#,
        "an account under Equity to which a damaged book gives an owner"
    );
    assert_eq!(
        text(&storage, 3, "$.postings[1].account_place").await,
        r#"[{"name":"Assets","owner":2},{"name":"Savings","owner":2},{"name":"Emergency fund","owner":1}]"#,
        "a place with two owners"
    );
    assert_eq!(
        text(&storage, 2, "$.postings[1].account_place").await,
        r#"[{"name":"Assets","owner":2},{"name":"Savings","owner":2},{"name":"Holiday fund","owner":null}]"#,
        "a joint account inside a person's"
    );
    storage.close().await;
}

/// Three damaged books, each of which updates and gives every entry its line: the Holiday fund's
/// row gone, so that entry 2's own side has no account; the Savings row gone, so that the two
/// accounts under it are cut off from their root; and Savings put under its own Holiday fund, a
/// circle without a root that the rules of 0002 admit. The side stays, with its account's number,
/// its amount and a place of null, beside the other side with its place. In a fourth, entry 2's own
/// side sits on a root (INV-8), whose account is there: its place is that root alone.
///
/// Proves: SPEC decision 283: in a damaged 0.2.0 database a side whose account is missing stays in its entry's first line with an account_place of null, beside the other side with its place, and the update goes through
#[tokio::test]
async fn a_side_whose_account_is_missing_stays_in_its_first_line() {
    let books: [(&str, &str, &[i64]); 3] = [
        (
            "an account missing",
            "DELETE FROM accounts WHERE name = 'Holiday fund'",
            &[2],
        ),
        (
            "a parent missing",
            "DELETE FROM accounts WHERE name = 'Savings'",
            &[2, 3],
        ),
        (
            "a circle",
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE name = 'Holiday fund') WHERE name = 'Savings'",
            &[2, 3],
        ),
    ];
    for (label, damage, without_a_place) in books {
        let (_dir, path) = book_with(true, &[damage]).await;
        let storage = update(&path).await;
        assert_eq!(
            lines(&storage).await,
            seeded_lines(),
            "the first lines with {label}"
        );
        for entry in 1..=6 {
            assert_fields_are_the_stored_columns(&storage, entry).await;
            let (kind, _) = value(&storage, entry, "$.postings[1].account_place").await;
            let expected = if without_a_place.contains(&entry) {
                "null"
            } else {
                "array"
            };
            assert_eq!(
                kind, expected,
                "the place of entry {entry}'s own side with {label}"
            );
            assert_eq!(
                text(&storage, entry, "$.postings[0].account_place").await,
                OPENING_BALANCES,
                "the place of entry {entry}'s other side with {label}"
            );
        }
        storage.close().await;
    }

    let (_dir, path) = book_with(
        false,
        &["UPDATE postings SET account_id = (SELECT id FROM accounts WHERE name = 'Assets') WHERE id = (SELECT MAX(id) FROM postings WHERE transaction_id = 2)"],
    )
    .await;
    let storage = update(&path).await;
    assert_fields_are_the_stored_columns(&storage, 2).await;
    assert_eq!(
        text(&storage, 2, "$.postings[1].account_place").await,
        r#"[{"name":"Assets","owner":null}]"#,
        "the place of a side on a root"
    );
    storage.close().await;
}

/// A damaged book whose stamps name user 99, whom it does not hold: entry 1 last set by 99 and
/// entry 2 removed by 99 get no line, though somebody else stands in their other stamps; entry 3
/// last set by 99 but removed by Alex and entry 4 made by 99 but last set by Sam get theirs, as the
/// entries beside them do.
///
/// Proves: SPEC decision 283: in a damaged 0.2.0 database an entry whose last change names no user gets no line, while every other entry gets its own and the update goes through
#[tokio::test]
async fn an_entry_whose_last_change_names_nobody_gets_no_first_line() {
    let (_dir, path) = book_with(
        true,
        &[
            "UPDATE transactions SET updated_by = 99 WHERE id = 1",
            &format!(
                "UPDATE transactions SET version = 2, deleted_by = 99, deleted_at = '{REMOVED}' WHERE id = 2"
            ),
            &format!(
                "UPDATE transactions SET version = 2, updated_by = 99, deleted_by = 2, deleted_at = '{REMOVED}' WHERE id = 3"
            ),
            "UPDATE transactions SET created_by = 99 WHERE id = 4",
        ],
    )
    .await;
    let storage = update(&path).await;
    assert_eq!(
        lines(&storage).await,
        vec![
            line(3, 2, 2, REMOVED),
            line(4, 1, 1, SEEDED),
            line(5, 1, 2, SEEDED),
            line(6, 1, 1, SEEDED),
        ],
        "the first lines"
    );
    assert_eq!(text(&storage, 3, "$.updated_by").await, "99", "entry 3");
    assert_eq!(text(&storage, 4, "$.created_by").await, "99", "entry 4");
    assert_eq!(
        number(&storage, "SELECT COUNT(*) FROM transactions").await,
        6,
        "the entries of the book"
    );
    storage.close().await;
}

/// Names, a payee and a memo with quotes, backslashes, control characters and letters outside
/// ASCII, and others that read as JSON themselves, a root's name among them: each stands in the
/// document as a JSON text, and reads back as exactly the text the book holds.
///
/// Proves: SPEC decision 283: an account name, a payee and a memo that hold a quote, a backslash and a control character, and ones that read as JSON themselves, are stored in the document as the same text
#[tokio::test]
async fn a_first_line_keeps_odd_names_and_texts_as_they_are() {
    let names = [
        ("Assets", r#"["Assets"]"#),
        ("Savings", "Sam's \"rainy\" \\ days\u{7}\t\u{1f}"),
        (
            "Holiday fund",
            "\\\"\\u0041\n\u{1}\u{7f} caf\u{e9} \u{1f3d6}",
        ),
        ("Emergency fund", r#"{"name":"Assets","owner":1}"#),
        ("Chequing", "null"),
    ];
    let texts = [
        (1, "null", "12.50"),
        (2, "The \"corner\" \\ shop\u{8}", "a\\b\r\n\"c\"\u{1b}"),
        (3, r#"["x",1]"#, r#"{"layout":2}"#),
    ];
    let (_dir, path) = fixture_copy("0.2.0");
    let mut conn = raw_connection(&path, true).await;
    for (name, odd) in names {
        let changed = sqlx::query("UPDATE accounts SET name = ?2 WHERE name = ?1")
            .bind(name)
            .bind(odd)
            .execute(&mut conn)
            .await
            .unwrap_or_else(|error| panic!("cannot rename {name}: {error}"))
            .rows_affected();
        assert_eq!(changed, 1, "accounts renamed from {name}");
    }
    for (entry, payee, memo) in texts {
        sqlx::query("UPDATE transactions SET payee = ?2, memo = ?3 WHERE id = ?1")
            .bind(entry)
            .bind(payee)
            .bind(memo)
            .execute(&mut conn)
            .await
            .unwrap_or_else(|error| panic!("cannot change entry {entry}: {error}"));
    }
    conn.close()
        .await
        .unwrap_or_else(|error| panic!("cannot close {}: {error}", path.display()));

    let storage = update(&path).await;
    let as_text = |text: &str| (String::from("text"), Some(text.to_owned()));
    for (entry, payee, memo) in texts {
        assert_eq!(
            value(&storage, entry, "$.payee").await,
            as_text(payee),
            "the payee of entry {entry}"
        );
        assert_eq!(
            value(&storage, entry, "$.memo").await,
            as_text(memo),
            "the memo of entry {entry}"
        );
        assert_fields_are_the_stored_columns(&storage, entry).await;
    }
    let [assets, savings, holiday, emergency, chequing] = names.map(|(_, odd)| odd);
    for (entry, place) in [
        (1, vec![assets, chequing]),
        (2, vec![assets, savings, holiday]),
        (3, vec![assets, savings, emergency]),
    ] {
        for (index, name) in place.iter().enumerate() {
            let at = format!("$.postings[1].account_place[{index}].name");
            assert_eq!(
                value(&storage, entry, &at).await,
                as_text(name),
                "{at} of entry {entry}"
            );
        }
        let parts = number(
            &storage,
            &format!(
                "SELECT json_array_length(document, '$.postings[1].account_place') FROM change_log WHERE transaction_id = {entry}"
            ),
        )
        .await;
        assert_eq!(
            usize::try_from(parts).ok(),
            Some(place.len()),
            "the parts of entry {entry}'s place"
        );
    }
    storage.close().await;
}

/// An entry of three sides, the last written first: they stand by their own numbers, 21, 22 and
/// 23, whose accounts' numbers are neither rising nor falling, the first side's the highest; and
/// the document is the same when SQLite reads the tables backwards.
///
/// Proves: SPEC decision 283: the postings of a first line stand in the order of their ids, on an entry whose first side sits on the account with the higher number
#[tokio::test]
async fn the_sides_of_a_first_line_follow_their_own_numbers() {
    let side = |id: i64, account: &str, amount: i64| {
        format!(
            "INSERT INTO postings (id, transaction_id, account_id, amount) SELECT {id}, 20, id, {amount} FROM accounts WHERE name = '{account}'"
        )
    };
    let statements = [
        format!(
            "INSERT INTO transactions (id, date, payee, memo, origin, version, created_by, created_at, updated_by, updated_at) VALUES (20, '2026-01-02', 'Market', '', 'manual', 1, 1, '{SEEDED}', 1, '{SEEDED}')"
        ),
        side(23, "Chequing", -3000),
        side(21, "Pets", 1000),
        side(22, "Opening Balances", 2000),
    ];
    let statements = statements.each_ref().map(String::as_str);
    let (_dir, path) = book_with(false, &statements).await;
    let storage = update(&path).await;
    let accounts: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM postings WHERE transaction_id = 20 ORDER BY id")
            .fetch_all(storage.reader())
            .await
            .unwrap_or_else(|error| panic!("cannot read the sides: {error}"));
    assert!(
        accounts[0] > accounts[2] && accounts[2] > accounts[1],
        "the accounts' numbers {accounts:?} do not tell the two orders apart"
    );
    for (index, (id, account, amount)) in [
        (21, "Pets", 1000),
        (22, "Opening Balances", 2000),
        (23, "Chequing", -3000),
    ]
    .into_iter()
    .enumerate()
    {
        let at = |field: &str| format!("$.postings[{index}].{field}");
        assert_eq!(
            text(&storage, 20, &at("id")).await,
            id.to_string(),
            "the number of side {index}"
        );
        assert_eq!(
            text(&storage, 20, &at("account_place[1].name")).await,
            account,
            "the account of side {index}"
        );
        assert_eq!(
            text(&storage, 20, &at("amount")).await,
            amount.to_string(),
            "the amount of side {index}"
        );
    }
    assert_fields_are_the_stored_columns(&storage, 20).await;
    let forwards = document(&storage, 20).await;
    storage.close().await;

    let (_dir, path) = book_with(false, &statements).await;
    let storage = update_reading_backwards(&path).await;
    assert_eq!(
        document(&storage, 20).await,
        forwards,
        "the document with the tables read backwards"
    );
    storage.close().await;
}

/// An entry without a side, which the rules of 0002 admit: its line's list of sides is there and
/// empty.
///
/// Proves: SPEC decision 283: an entry that has no postings gets its line, whose postings are an empty array and not null
#[tokio::test]
async fn an_entry_without_sides_gets_a_first_line_with_an_empty_list() {
    let (_dir, path) = book_with(false, &["DELETE FROM postings WHERE transaction_id = 4"]).await;
    let storage = update(&path).await;
    assert_eq!(lines(&storage).await, seeded_lines(), "the first lines");
    assert_eq!(
        value(&storage, 4, "$.postings").await,
        (String::from("array"), Some(String::from("[]"))),
        "the sides of the entry without one"
    );
    storage.close().await;
}

/// Two whole documents of layout 1, letter for letter: entry 3 as the 0.2.0 book holds it, its
/// removal empty, on Sam's Emergency fund; and entry 5, given a payee, a memo, a later version and
/// three stamps that differ from each other. Every field of both is also held to the stored column
/// of its name.
///
/// Proves: SPEC decision 283: the document of layout 1 of one entry, letter for letter, each field equal to the stored column and each side with its account's place as parts
#[tokio::test]
async fn a_first_lines_document_is_pinned_letter_for_letter() {
    let (_dir, path) = book_with(
        false,
        &[&format!(
            "UPDATE transactions SET payee = 'Market', memo = 'Two bags', version = 4, updated_by = 1, updated_at = '{EDITED}', deleted_by = 2, deleted_at = '{REMOVED}' WHERE id = 5"
        )],
    )
    .await;
    let storage = update(&path).await;
    for (entry, expected) in [
        (
            3,
            concat!(
                r#"{"layout":1,"id":3,"date":"2026-01-01","payee":"","memo":"","origin":"opening_balance","#,
                r#""version":1,"created_by":1,"created_at":"2026-01-02T12:00:00Z","#,
                r#""updated_by":1,"updated_at":"2026-01-02T12:00:00Z","deleted_by":null,"deleted_at":null,"#,
                r#""postings":[{"id":5,"account_id":6,"#,
                r#""account_place":[{"name":"Equity","owner":null},{"name":"Opening Balances","owner":null}],"#,
                r#""amount":-800000,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0},"#,
                r#"{"id":6,"account_id":29,"#,
                r#""account_place":[{"name":"Assets","owner":null},{"name":"Savings","owner":null},{"name":"Emergency fund","owner":1}],"#,
                r#""amount":800000,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0}]}"#,
            ),
        ),
        (
            5,
            concat!(
                r#"{"layout":1,"id":5,"date":"2026-01-01","payee":"Market","memo":"Two bags","origin":"opening_balance","#,
                r#""version":4,"created_by":2,"created_at":"2026-01-02T12:00:00Z","#,
                r#""updated_by":1,"updated_at":"2026-02-03T09:15:00Z","deleted_by":2,"deleted_at":"2026-03-04T10:20:30Z","#,
                r#""postings":[{"id":9,"account_id":6,"#,
                r#""account_place":[{"name":"Equity","owner":null},{"name":"Opening Balances","owner":null}],"#,
                r#""amount":64025,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0},"#,
                r#"{"id":10,"account_id":12,"#,
                r#""account_place":[{"name":"Liabilities","owner":null},{"name":"Credit card","owner":2}],"#,
                r#""amount":-64025,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0}]}"#,
            ),
        ),
    ] {
        assert_fields_are_the_stored_columns(&storage, entry).await;
        assert_eq!(
            document(&storage, entry).await,
            expected,
            "the document of entry {entry}"
        );
    }
    storage.close().await;
}

/// The tables of the database at `path`, in name order: a schema question in unchecked SQL, a
/// literal (decision 57).
async fn table_names(path: &Path) -> Vec<String> {
    let mut conn = raw_connection(path, true).await;
    let names =
        sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .fetch_all(&mut conn)
            .await
            .unwrap_or_else(|error| {
                panic!("cannot list the tables of {}: {error}", path.display())
            });
    conn.close()
        .await
        .unwrap_or_else(|error| panic!("cannot close {}: {error}", path.display()));
    names
}

/// The 0.2.0 book updated: 0003 makes six tables, and all but the history hold no row; no posting
/// holds a bank date, an import's row or a fingerprint and none expects its other half; the book
/// has no time for Start here.
///
/// Proves: SPEC decision 285: after the update of the 0.2.0 book no row stands in import_profiles, imports, import_rows, rules or whose_picks, the new columns of postings hold NULL and 0, and the book has no Start here time
#[tokio::test]
async fn the_update_leaves_every_other_new_table_and_column_empty() {
    let (_dir, path) = fixture_copy("0.2.0");
    let before = table_names(&path).await;
    let storage = update(&path).await;
    let new: Vec<String> = table_names(&path)
        .await
        .into_iter()
        .filter(|table| !before.contains(table))
        .collect();
    assert_eq!(new, NEW_TABLES, "the tables of 0003");
    for table in new {
        let rows = number(&storage, &format!("SELECT COUNT(*) FROM {table}")).await;
        let expected = if table == "change_log" { 6 } else { 0 };
        assert_eq!(rows, expected, "the rows of {table}");
    }
    assert_eq!(
        number(
            &storage,
            "SELECT COUNT(*) FROM postings WHERE bank_date IS NULL AND import_row_id IS NULL AND fingerprint IS NULL AND expects_mirror = 0"
        )
        .await,
        12,
        "the postings whose new columns are empty"
    );
    assert_eq!(
        number(&storage, "SELECT COUNT(*) FROM postings").await,
        12,
        "the postings"
    );
    assert_eq!(
        number(
            &storage,
            "SELECT COUNT(*) FROM book WHERE start_here_done_at IS NULL"
        )
        .await,
        1,
        "the book without a Start here time"
    );
    storage.close().await;
}

/// Each table of the database at `path` with its columns: a schema question in unchecked SQL
/// (decision 57).
async fn columns_of_every_table(path: &Path) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    for table in table_names(path).await {
        let mut conn = raw_connection(path, true).await;
        let columns = sqlx::query_scalar("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .bind(&table)
            .fetch_all(&mut conn)
            .await
            .unwrap_or_else(|error| panic!("cannot list the columns of {table}: {error}"));
        conn.close()
            .await
            .unwrap_or_else(|error| panic!("cannot close {}: {error}", path.display()));
        found.push((table, columns));
    }
    found
}

/// Every row of `tables`, each value of the columns named as SQLite's `quote` writes it, which
/// tells a number from a text and a NULL from both; of sqlx's bookkeeping, the rows of the changes
/// the 0.2.0 book records.
async fn rows_of(path: &Path, tables: &[(String, Vec<String>)]) -> Vec<String> {
    let mut conn = raw_connection(path, true).await;
    let mut found = Vec::new();
    for (table, columns) in tables {
        let values: Vec<String> = columns
            .iter()
            .map(|column| format!("'{column}=' || quote({column})"))
            .collect();
        let narrowed = if table == "_sqlx_migrations" {
            "WHERE version <= 2"
        } else {
            ""
        };
        let sql = format!(
            "SELECT '{table} ' || {} FROM {table} {narrowed} ORDER BY rowid",
            values.join(" || ' ' || ")
        );
        let rows: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sql.clone()))
            .fetch_all(&mut conn)
            .await
            .unwrap_or_else(|error| panic!("cannot execute `{sql}`: {error}"));
        found.extend(rows);
    }
    conn.close()
        .await
        .unwrap_or_else(|error| panic!("cannot close {}: {error}", path.display()));
    found
}

/// The 0.2.0 book, with a session, an edited entry and a removed one besides, Alex deactivated, an
/// account whose name SQLite's own small letters would fold otherwise (Épargne), and an owner that
/// a damaged book stores for a category and for an account under Equity: every value of every
/// column of every table it had, SQLite's own counters and the records of changes 1 and 2 among
/// them, is the same after the update as before it.
///
/// Proves: SPEC decisions 155 and 285: every value of every table of the 0.2.0 book is the same after the update as before it
#[tokio::test]
async fn the_update_changes_no_row_that_was_in_the_book() {
    let (_dir, path) = book_with(
        false,
        &[
            &format!(
                "INSERT INTO sessions (id, token_hash, user_id, created_at, last_seen_at, expires_at) VALUES (1, '{}', 2, '{SEEDED}', '{EDITED}', '{REMOVED}')",
                "0a".repeat(32)
            ),
            &format!(
                "UPDATE transactions SET payee = 'Market', memo = 'Two bags', version = 2, updated_by = 2, updated_at = '{EDITED}' WHERE id = 1"
            ),
            &format!(
                "UPDATE transactions SET version = 2, deleted_by = 2, deleted_at = '{REMOVED}' WHERE id = 6"
            ),
            &format!("UPDATE users SET disabled_by = 1, disabled_at = '{REMOVED}' WHERE id = 2"),
            "UPDATE accounts SET name = 'Épargne', name_folded = 'épargne' WHERE name = 'Savings'",
            "UPDATE accounts SET owner_user_id = 2 WHERE name IN ('Pets', 'Opening Balances')",
        ],
    )
    .await;
    let tables = columns_of_every_table(&path).await;
    let names: Vec<&str> = tables.iter().map(|(table, _)| table.as_str()).collect();
    assert_eq!(
        names,
        [
            "_sqlx_migrations",
            "accounts",
            "book",
            "postings",
            "sessions",
            "sqlite_sequence",
            "transactions",
            "users",
        ],
        "the tables of the 0.2.0 book"
    );
    let before = rows_of(&path, &tables).await;
    for table in names {
        assert!(
            before
                .iter()
                .any(|row| row.starts_with(&format!("{table} "))),
            "no row of {table} to compare"
        );
    }
    for (table, planted) in [
        ("accounts ", " name='Épargne' name_folded='épargne'"),
        ("accounts ", " name='Pets'"),
        ("accounts ", " name='Opening Balances'"),
        ("users ", " disabled_by=1"),
    ] {
        assert!(
            before
                .iter()
                .any(|row| row.starts_with(table) && row.contains(planted)),
            "no row of {table}holds{planted}"
        );
    }
    update(&path).await.close().await;
    assert_eq!(
        rows_of(&path, &tables).await,
        before,
        "the rows after the update"
    );
}

/// Every table, index and trigger of the database at `path` with its SQL, and the numbers of the
/// changes its bookkeeping records: a schema question and migration bookkeeping in unchecked SQL
/// (decision 57).
async fn objects_and_versions(path: &Path) -> (Vec<String>, Vec<i64>) {
    let mut conn = raw_connection(path, true).await;
    let objects = sqlx::query_scalar(
        "SELECT type || ' ' || name || ' ' || tbl_name || ': ' || coalesce(sql, '') FROM sqlite_schema ORDER BY type, name",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap_or_else(|error| panic!("cannot read the schema of {}: {error}", path.display()));
    let versions = sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
        .fetch_all(&mut conn)
        .await
        .unwrap_or_else(|error| {
            panic!("cannot read the bookkeeping of {}: {error}", path.display())
        });
    conn.close()
        .await
        .unwrap_or_else(|error| panic!("cannot close {}: {error}", path.display()));
    (objects, versions)
}

/// Four 0.2.0 books, each with one row that breaks a CHECK of its own table, planted with SQLite's
/// checks switched off, since no version of Nage writes one: a side with the amount 0 and a book of
/// 9 minor digits, which SQLite finds when 0003 adds a column to their STRICT tables, and an entry
/// of version 0 and one last set on a day that does not exist, whose first lines the history's own
/// rules refuse, the time neither mended nor replaced by another. Each update fails at the change
/// 0003; afterwards the database holds the tables, columns and indexes it held, letter for letter,
/// so nothing of 0003, every row it held, the broken one among them, and the records of changes 1
/// and 2 alone.
///
/// Proves: SPEC decisions 155, 283 and 291: a 0.2.0 book with a side of 0, one whose book row has 9 minor digits, one with an entry of version 0 and one with an entry last changed on a day that does not exist are each refused as a failed change 0003, and afterwards hold every table, column, index and row they held, at version 2, with nothing of 0003
#[tokio::test]
async fn a_row_that_breaks_a_check_stops_the_update_whole() {
    let books = [
        (
            "a side of 0",
            "UPDATE postings SET amount = 0 WHERE id = 1",
            ("postings ", " amount=0"),
            "CHECK constraint failed",
        ),
        (
            "a book of 9 minor digits",
            "UPDATE book SET minor_digits = 9",
            ("book ", " minor_digits=9"),
            "CHECK constraint failed",
        ),
        (
            "an entry of version 0",
            "UPDATE transactions SET version = 0 WHERE id = 1",
            ("transactions ", " version=0"),
            "CHECK constraint failed: change_log_version_is_positive",
        ),
        (
            "an entry last set on 30 February",
            "UPDATE transactions SET updated_at = '2026-02-30T09:15:00Z' WHERE id = 1",
            ("transactions ", " updated_at='2026-02-30T09:15:00Z'"),
            "CHECK constraint failed: change_log_changed_at_is_a_timestamp",
        ),
    ];
    for (label, damage, (table, broken), words) in books {
        let (_dir, path) =
            book_with(false, &["PRAGMA ignore_check_constraints = ON", damage]).await;
        let tables = columns_of_every_table(&path).await;
        let rows = rows_of(&path, &tables).await;
        assert_eq!(
            rows.iter()
                .filter(|row| row.starts_with(table) && row.contains(broken))
                .count(),
            1,
            "the rows of the book with {label} that break a rule"
        );
        let (objects, versions) = objects_and_versions(&path).await;
        assert_eq!(versions, [1, 2], "the version of the book with {label}");

        let storage = Storage::open(&path, &StorageOptions::default())
            .await
            .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
        let result = storage.migrate().await;
        storage.close().await;
        match result {
            Err(storage::Error::Migrate(MigrateError::ExecuteMigration(source, version))) => {
                assert_eq!(version, 3, "the change that failed on {label}: {source}");
                assert_eq!(
                    source
                        .as_database_error()
                        .map(|database| database.message().to_owned())
                        .as_deref(),
                    Some(words),
                    "SQLite's words for {label}"
                );
            }
            Err(other) => panic!("the update of {label} failed with {other:?}, not at a change"),
            Ok(report) => panic!("the update of {label} was accepted: {report:?}"),
        }

        assert_eq!(
            objects_and_versions(&path).await,
            (objects, versions),
            "the schema and the version of the book with {label} after the refusal"
        );
        assert_eq!(
            columns_of_every_table(&path).await,
            tables,
            "the columns of the book with {label} after the refusal"
        );
        assert_eq!(
            rows_of(&path, &tables).await,
            rows,
            "the rows of the book with {label} after the refusal"
        );
    }
}
