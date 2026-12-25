//! The history of every entry as the core reads it back (decisions 261 and 283): the lines of an
//! entry in the order of its versions, one line by its version, every field of a document as
//! stored, every refusal of a line that cannot be read, and the 0.2.0 book read back from the
//! first lines the update wrote. A line is planted with unchecked SQL assembled from test
//! constants, as decision 57 allows for corruption tests.

mod common;

use std::error::Error as _;

use nage_core::accounts::{self, AccountId};
use nage_core::change_log::{
    self, ChangeLogError, Document, DocumentPosting, How, LAYOUT, Line, PlacePart, UnknownHow,
    Unreadable,
};
use nage_core::money::Money;
use nage_core::storage::{Storage, StorageOptions};
use nage_core::test_support::{TestDir, fixture_copy, migrate};
use nage_core::timestamp::Timestamp;
use nage_core::transactions::{self, Origin, Posting, PostingId, Transaction, TransactionId};
use nage_core::users::UserId;
use serde_json::{Value, json};
use sqlx::{Connection as _, SqliteConnection};

use common::{
    LATER_TEXT, begin, commit, date, exec, later, member, raw_connection, reader, roll_back, seeded,
};

/// The entry and the version of the line most tests plant.
const ENTRY: TransactionId = TransactionId(14);
const VERSION: i64 = 3;

/// A document of layout 1 of [`ENTRY`] at [`VERSION`] with every field filled, no two of one kind
/// alike: the smallest and the largest amount, both answers of `expects_mirror`, a memo with a
/// quote, a backslash, a line's end and a letter outside ASCII, and fingerprints that are no hash.
/// Its persons and instants are none of its line's own ([`holding`]: user 2 at [`LATER_TEXT`]).
const FULL: &str = concat!(
    r#"{"layout":1,"id":14,"date":"2026-11-08","payee":"Market","memo":"Two \"bags\" \\ caf\u00e9\n","#,
    r#""origin":"import","version":3,"created_by":1,"created_at":"2026-11-09T12:00:00Z","#,
    r#""updated_by":4,"updated_at":"2026-11-10T09:45:30Z","#,
    r#""deleted_by":3,"deleted_at":"2026-11-11T07:15:45Z","#,
    r#""postings":[{"id":27,"account_id":9,"#,
    r#""account_place":[{"name":"Assets","owner":null},{"name":"Savings","owner":2},{"name":"Emergency fund","owner":1}],"#,
    r#""amount":-9223372036854775808,"bank_date":"2026-11-07","import_row_id":5,"#,
    r#""fingerprint":"As it is Stored ","expects_mirror":1},"#,
    r#"{"id":28,"account_id":8,"#,
    r#""account_place":[{"name":"Expenses","owner":null},{"name":"Food","owner":null}],"#,
    r#""amount":9223372036854775807,"bank_date":"2026-11-06","import_row_id":6,"#,
    r#""fingerprint":"0a0b","expects_mirror":0}]}"#,
);

/// The instant written `text`, which must be one.
fn at(text: &str) -> Timestamp {
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?}: {error}"))
}

/// A part of a place.
fn part(name: &str, owner: Option<i64>) -> PlacePart {
    PlacePart {
        name: name.to_owned(),
        owner: owner.map(UserId),
    }
}

/// What [`FULL`] holds, in the core's own types.
fn full() -> Document {
    Document {
        id: ENTRY,
        date: date("2026-11-08"),
        payee: String::from("Market"),
        memo: String::from("Two \"bags\" \\ caf\u{e9}\n"),
        origin: Origin::Import,
        version: VERSION,
        created_by: UserId(1),
        created_at: at("2026-11-09T12:00:00Z"),
        updated_by: UserId(4),
        updated_at: at("2026-11-10T09:45:30Z"),
        deleted_by: Some(UserId(3)),
        deleted_at: Some(at("2026-11-11T07:15:45Z")),
        postings: vec![
            DocumentPosting {
                id: PostingId(27),
                account: AccountId(9),
                account_place: Some(vec![
                    part("Assets", None),
                    part("Savings", Some(2)),
                    part("Emergency fund", Some(1)),
                ]),
                amount: Money::from_minor(i64::MIN),
                bank_date: Some(date("2026-11-07")),
                import_row_id: Some(5),
                fingerprint: Some(String::from("As it is Stored ")),
                expects_mirror: true,
            },
            DocumentPosting {
                id: PostingId(28),
                account: AccountId(8),
                account_place: Some(vec![part("Expenses", None), part("Food", None)]),
                amount: Money::from_minor(i64::MAX),
                bank_date: Some(date("2026-11-06")),
                import_row_id: Some(6),
                fingerprint: Some(String::from("0a0b")),
                expects_mirror: false,
            },
        ],
    }
}

/// [`FULL`] as JSON, for a test to change.
fn full_json() -> Value {
    serde_json::from_str(FULL).unwrap_or_else(|error| panic!("the full document: {error}"))
}

/// [`FULL`] with `value` in the place of what stands at the JSON pointer `pointer`.
fn with(pointer: &str, value: Value) -> String {
    let mut document = full_json();
    *document
        .pointer_mut(pointer)
        .unwrap_or_else(|| panic!("the full document holds nothing at {pointer}")) = value;
    document.to_string()
}

/// [`FULL`] with its one `from` written `to`, for what a JSON value of this test cannot hold.
fn rewritten(from: &str, to: &str) -> String {
    assert_eq!(FULL.matches(from).count(), 1, "{from} in the full document");
    FULL.replace(from, to)
}

/// [`FULL`] as the document of the entry `id` at `version`, its payee naming both.
fn document_of(id: i64, version: i64) -> String {
    let mut document = full_json();
    document["id"] = json!(id);
    document["version"] = json!(version);
    document["payee"] = json!(format!("Market {id}, {version}"));
    document.to_string()
}

/// A row of `change_log` to plant.
struct Stored {
    entry: i64,
    version: i64,
    how: &'static str,
    changed_at: &'static str,
    document: Option<Vec<u8>>,
}

/// The line of [`ENTRY`] at [`VERSION`] with `document`, its own columns in order.
fn holding(document: impl Into<Vec<u8>>) -> Stored {
    Stored {
        entry: ENTRY.0,
        version: VERSION,
        how: "edited",
        changed_at: LATER_TEXT,
        document: Some(document.into()),
    }
}

/// The line of the entry `entry` at `version` with a document of its own ([`document_of`]).
fn line_of(entry: i64, version: i64) -> Stored {
    Stored {
        entry,
        version,
        ..holding(document_of(entry, version))
    }
}

/// Plants `stored` by user 2.
async fn plant(conn: &mut SqliteConnection, stored: &Stored) {
    sqlx::query(
        "INSERT INTO change_log (transaction_id, version, how, changed_by, changed_at, document) VALUES (?1, ?2, ?3, 2, ?4, CAST(?5 AS TEXT))",
    )
    .bind(stored.entry)
    .bind(stored.version)
    .bind(stored.how)
    .bind(stored.changed_at)
    .bind(stored.document.as_deref())
    .execute(conn)
    .await
    .unwrap_or_else(|error| {
        panic!(
            "cannot plant the line of entry {} at version {}: {error}",
            stored.entry, stored.version
        )
    });
}

/// A book with no entry and two users, 1 and 2.
async fn book() -> (TestDir, Storage) {
    let (dir, storage, initialized) = seeded(false).await;
    let mut tx = begin(&storage, "a second user").await;
    let alex = member(&mut tx, initialized.admin.id, "alex").await;
    assert_eq!(alex, UserId(2), "the second user");
    commit(tx, "a second user").await;
    (dir, storage)
}

/// A copy of the 0.2.0 book, updated.
async fn updated_book() -> (TestDir, Storage) {
    let (dir, path) = fixture_copy("0.2.0");
    let storage = Storage::open(&path, &StorageOptions::default())
        .await
        .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
    migrate(&storage).await;
    (dir, storage)
}

/// Every line of `id`, each of which must read.
async fn lines(conn: &mut SqliteConnection, id: i64) -> Vec<Line> {
    change_log::lines(conn, TransactionId(id))
        .await
        .unwrap_or_else(|error| panic!("cannot read the lines of entry {id}: {error}"))
}

/// The line of `id` at `version`, which must read when there is one.
async fn line(conn: &mut SqliteConnection, id: i64, version: i64) -> Option<Line> {
    change_log::line(conn, TransactionId(id), version)
        .await
        .unwrap_or_else(|error| panic!("cannot read entry {id} at version {version}: {error}"))
}

/// The entry `id` as the core reads it now.
async fn entry(conn: &mut SqliteConnection, id: i64) -> Option<Transaction> {
    transactions::transaction(conn, TransactionId(id))
        .await
        .unwrap_or_else(|error| panic!("cannot read entry {id}: {error}"))
}

/// What both reading functions make of `stored`, planted alone and taken back: the same line or the
/// same refusal.
async fn read(storage: &Storage, stored: &Stored) -> Result<Line, ChangeLogError> {
    let mut tx = begin(storage, "a planted line").await;
    plant(&mut tx, stored).await;
    let id = TransactionId(stored.entry);
    let one = change_log::line(&mut tx, id, stored.version).await;
    let all = change_log::lines(&mut tx, id).await;
    roll_back(tx, "a planted line").await;
    match (one, all) {
        (Ok(Some(one)), Ok(all)) => {
            assert_eq!(
                all.as_slice(),
                std::slice::from_ref(&one),
                "the lines against the one line"
            );
            Ok(one)
        }
        (Err(one), Err(all)) => {
            assert_eq!(
                format!("{one:?}"),
                format!("{all:?}"),
                "the two functions' refusals"
            );
            Err(one)
        }
        (one, all) => panic!("the two functions disagree: {one:?} against {all:?}"),
    }
}

/// What a line that holds `document`, which must read, gives.
async fn document_read(storage: &Storage, document: String) -> Document {
    read(storage, &holding(document))
        .await
        .unwrap_or_else(|error| panic!("the line does not read: {error}"))
        .document
}

/// Why `stored`, the line of [`ENTRY`] at [`VERSION`], is refused: by both functions, as a refusal
/// that names the entry and the version, in its own words, with no database error behind it.
async fn why(storage: &Storage, stored: &Stored, label: &str) -> Unreadable {
    let error = match read(storage, stored).await {
        Ok(line) => panic!("{label} was read: {line:?}"),
        Err(error) => error,
    };
    let text = error.to_string();
    assert!(error.source().is_none(), "{label} has a cause: {error:?}");
    let ChangeLogError::Unreadable {
        transaction,
        version,
        why,
    } = error
    else {
        panic!("{label} is no refusal of a line: {error:?}");
    };
    assert_eq!(
        (transaction, version),
        (ENTRY, VERSION),
        "the line named by {label}"
    );
    assert_eq!(
        text,
        format!("the history line of transaction 14 for version 3 cannot be read: {why}"),
        "the words of {label}"
    );
    why
}

/// The parser's own words for a line that holds `document`, which must be refused as no document
/// of layout 1.
async fn shape(storage: &Storage, document: impl Into<Vec<u8>>, label: &str) -> String {
    match why(storage, &holding(document), label).await {
        Unreadable::Shape { reason } => {
            assert_eq!(
                Unreadable::Shape {
                    reason: reason.clone()
                }
                .to_string(),
                format!("its document does not read: {reason}"),
                "the words of {label}"
            );
            reason
        }
        other => panic!("{label} was refused as {other:?}"),
    }
}

/// Asserts that `reason`, the parser's words, begins with `start`.
#[track_caller]
fn assert_begins(reason: &str, start: &str, label: &str) {
    assert!(reason.starts_with(start), "{label}: {reason}");
}

/// Versions 10, 1 and 2 of entry 14, stored in that order between two lines of entry 15: each
/// entry's own lines by version, as numbers and not as texts, also when SQLite answers a question
/// that names no order backwards; an entry that never was has none.
///
/// Proves: SPEC decisions 261 and 283: every line of one entry in version order whatever the order they were stored in, none of another entry, and none for an entry that never was
#[tokio::test]
async fn the_lines_of_an_entry_are_read_in_the_order_of_their_versions() {
    let (dir, storage) = book().await;
    let mut tx = begin(&storage, "the lines").await;
    for (id, version) in [(14, 10), (15, 2), (14, 1), (15, 1), (14, 2)] {
        plant(&mut tx, &line_of(id, version)).await;
    }
    commit(tx, "the lines").await;

    for backwards in ["OFF", "ON"] {
        let mut conn = raw_connection(&dir.db_path(), true).await;
        exec(
            &mut conn,
            &[&format!("PRAGMA reverse_unordered_selects = {backwards}")],
        )
        .await;
        for (id, versions) in [(14, vec![1, 2, 10]), (15, vec![1, 2]), (99, vec![])] {
            let found: Vec<(i64, i64, String)> = lines(&mut conn, id)
                .await
                .into_iter()
                .map(|line| (line.transaction.0, line.version, line.document.payee))
                .collect();
            let expected: Vec<(i64, i64, String)> = versions
                .into_iter()
                .map(|version| (id, version, format!("Market {id}, {version}")))
                .collect();
            assert_eq!(
                found, expected,
                "the lines of entry {id}, backwards {backwards}"
            );
        }
        conn.close()
            .await
            .unwrap_or_else(|error| panic!("cannot close the connection: {error}"));
    }
    storage.close().await;
}

/// Three lines of entry 14 and one of entry 15: each is read by its version and is the one the list
/// holds; a version the entry never had, a version only the other entry has and an entry that never
/// was give none.
///
/// Proves: SPEC decisions 261 and 283: the line of one entry at one version, equal to what the list gives, and none for a version or an entry that has none
#[tokio::test]
async fn one_line_is_read_by_its_version() {
    let (_dir, storage) = book().await;
    let mut tx = begin(&storage, "the lines").await;
    for (id, version) in [(14, 3), (14, 1), (15, 4), (14, 2)] {
        plant(&mut tx, &line_of(id, version)).await;
    }
    commit(tx, "the lines").await;

    let mut conn = reader(&storage).await;
    let all = lines(&mut conn, 14).await;
    assert_eq!(all.len(), 3, "the lines of entry 14");
    for (listed, version) in all.into_iter().zip(1..) {
        let one = line(&mut conn, 14, version)
            .await
            .unwrap_or_else(|| panic!("entry 14 has no line at version {version}"));
        assert_eq!(one.version, version, "the version read");
        assert_eq!(
            one.document.payee,
            format!("Market 14, {version}"),
            "the document read"
        );
        assert_eq!(one, listed, "the line at version {version}");
    }
    for (id, version) in [(14, 4), (14, 0), (15, 3), (99, 1)] {
        assert_eq!(
            line(&mut conn, id, version).await,
            None,
            "entry {id} at version {version}"
        );
    }
    drop(conn);
    storage.close().await;
}

/// Entry 3 of the updated 0.2.0 book, given a second line and then deleted with its sides: the core
/// finds no entry any more, and both lines read, the first as the entry it was.
///
/// Proves: SPEC decision 261: an entry whose rows were deleted keeps its lines, each read back as the entry it holds
#[tokio::test]
async fn the_lines_of_an_entry_that_is_gone_still_read() {
    let (_dir, storage) = updated_book().await;
    let mut tx = begin(&storage, "an entry deleted").await;
    let before = entry(&mut tx, 3)
        .await
        .unwrap_or_else(|| panic!("the book has no entry 3"));
    plant(&mut tx, &line_of(3, 2)).await;
    exec(
        &mut tx,
        &[
            "DELETE FROM postings WHERE transaction_id = 3",
            "DELETE FROM transactions WHERE id = 3",
        ],
    )
    .await;
    assert_eq!(entry(&mut tx, 3).await, None, "the entry after the delete");

    let found = lines(&mut tx, 3).await;
    assert_eq!(found.len(), 2, "the lines of the entry that is gone");
    assert_eq!(found[0].version, 1, "the first line");
    assert_eq!(found[0].document.transaction(), before, "the first line");
    assert_eq!(found[1].version, 2, "the second line");
    assert_eq!(
        found[1].document,
        Document {
            id: TransactionId(3),
            version: 2,
            payee: String::from("Market 3, 2"),
            ..full()
        },
        "the second line"
    );
    for listed in found {
        assert_eq!(
            line(&mut tx, 3, listed.version).await,
            Some(listed),
            "one line of the entry that is gone"
        );
    }
    roll_back(tx, "an entry deleted").await;
    storage.close().await;
}

/// The line of [`FULL`]: its own columns, and every field of the document, no two of one kind
/// alike; and the entry it gives has the same fields but the places and the import columns. An
/// amount that no float holds reads exactly too, a payee keeps the white space at its ends, and an
/// entry without sides reads as one.
///
/// Proves: SPEC decision 283, INV-3: a planted document with every field filled, the four import columns included, reads into the core's own types, a fingerprint as the text stored, the smallest and the largest amount exactly
#[tokio::test]
async fn every_field_of_a_document_reads_back_as_stored() {
    let (_dir, storage) = book().await;
    let line = read(&storage, &holding(FULL))
        .await
        .unwrap_or_else(|error| panic!("the full line does not read: {error}"));
    assert_eq!(
        line,
        Line {
            transaction: ENTRY,
            version: VERSION,
            how: How::Edited,
            changed_by: UserId(2),
            changed_at: later(),
            document: full(),
        },
        "the full line"
    );
    assert_eq!(
        line.document.transaction(),
        Transaction {
            id: ENTRY,
            date: date("2026-11-08"),
            payee: String::from("Market"),
            memo: String::from("Two \"bags\" \\ caf\u{e9}\n"),
            origin: Origin::Import,
            version: VERSION,
            created_by: UserId(1),
            created_at: at("2026-11-09T12:00:00Z"),
            updated_by: UserId(4),
            updated_at: at("2026-11-10T09:45:30Z"),
            deleted_by: Some(UserId(3)),
            deleted_at: Some(at("2026-11-11T07:15:45Z")),
            postings: vec![
                Posting {
                    id: PostingId(27),
                    account: AccountId(9),
                    amount: Money::from_minor(i64::MIN),
                },
                Posting {
                    id: PostingId(28),
                    account: AccountId(8),
                    amount: Money::from_minor(i64::MAX),
                },
            ],
        },
        "the entry of the full line"
    );

    // 2^53 + 1, the first whole number a float cannot hold; the two ends survive one.
    let odd = 9_007_199_254_740_993_i64;
    let document = document_read(&storage, with("/postings/0/amount", json!(odd))).await;
    assert_eq!(
        document.postings[0].amount,
        Money::from_minor(odd),
        "an amount no float holds"
    );

    let payee = "\t The \"corner\" shop ";
    let document = document_read(&storage, with("/payee", json!(payee))).await;
    assert_eq!(document.payee, payee, "a payee with a space at each end");

    let document = document_read(&storage, with("/postings", json!([]))).await;
    assert_eq!(
        document,
        Document {
            postings: Vec::new(),
            ..full()
        },
        "an entry without sides, as the update writes one"
    );
    storage.close().await;
}

/// A place of one part, and one of four whose names are odd and in no alphabetical order, one with
/// white space at both ends, whose owners come first, last and not at all.
///
/// Proves: SPEC decision 283: an account_place reads back as its parts in their order, each with its name, and with its owner's number or none
#[tokio::test]
async fn a_place_reads_back_with_and_without_owners() {
    let (_dir, storage) = book().await;
    for place in [
        vec![part("Assets", None)],
        vec![
            part(" Savings\t", Some(2)),
            part("", None),
            part("Joint \"rainy\" \\ days: null", None),
            part("Assets", Some(1)),
        ],
    ] {
        let stored: Vec<Value> = place
            .iter()
            .map(|part| json!({"name": part.name, "owner": part.owner.map(|owner| owner.0)}))
            .collect();
        let document = document_read(
            &storage,
            with("/postings/0/account_place", Value::Array(stored)),
        )
        .await;
        assert_eq!(
            document.postings[0].account_place,
            Some(place),
            "the place of the first side"
        );
        assert_eq!(
            document.postings[1],
            full().postings[1],
            "the side beside it"
        );
    }
    storage.close().await;
}

/// The first side of [`FULL`] without a place: only its place is gone. An empty place stays an
/// empty list, and every other value that may be null reads as none, one at a time.
///
/// Proves: SPEC decision 283: a side whose account_place is null reads back without a place, its other fields as stored, and is no refusal
#[tokio::test]
async fn a_place_of_null_reads_back_as_none() {
    let (_dir, storage) = book().await;
    let mut expected = full();
    expected.postings[0].account_place = None;
    let document = document_read(&storage, with("/postings/0/account_place", Value::Null)).await;
    assert_eq!(document, expected, "a place of null");

    expected.postings[0].account_place = Some(Vec::new());
    let document = document_read(&storage, with("/postings/0/account_place", json!([]))).await;
    assert_eq!(document, expected, "an empty place");

    let mut expected = full();
    expected.postings[0].bank_date = None;
    let document = document_read(&storage, with("/postings/0/bank_date", Value::Null)).await;
    assert_eq!(document, expected, "a bank date of null");

    let mut expected = full();
    expected.postings[0].import_row_id = None;
    let document = document_read(&storage, with("/postings/0/import_row_id", Value::Null)).await;
    assert_eq!(document, expected, "an import's row of null");

    let mut expected = full();
    expected.postings[0].fingerprint = None;
    let document = document_read(&storage, with("/postings/0/fingerprint", Value::Null)).await;
    assert_eq!(document, expected, "a fingerprint of null");
    storage.close().await;
}

/// The four keys in their order, printed, parsed and read from a line; a text that is nearly one of
/// them, or a later slice's, is refused with the text quoted.
///
/// Proves: SPEC decision 283: the four keys created, edited, removed and at_update print and parse as stored, and any other text is refused, naming it
#[tokio::test]
async fn the_keys_of_how_print_and_parse_as_stored() {
    let keys = [
        (How::Created, "created"),
        (How::Edited, "edited"),
        (How::Removed, "removed"),
        (How::AtUpdate, "at_update"),
    ];
    assert_eq!(How::ALL, keys.map(|(how, _)| how), "the four keys");
    let (_dir, storage) = book().await;
    for (how, key) in keys {
        assert_eq!(how.as_str(), key, "the key of {how:?}");
        assert_eq!(how.to_string(), key, "{how:?} printed");
        assert_eq!(key.parse(), Ok(how), "{key} parsed");
        let stored = Stored {
            how: key,
            ..holding(FULL)
        };
        let line = read(&storage, &stored)
            .await
            .unwrap_or_else(|error| panic!("a line with the key {key} does not read: {error}"));
        assert_eq!(line.how, how, "{key} read from a line");
    }
    storage.close().await;
    for (text, words) in [
        ("merged", r#"unknown kind of change "merged""#),
        ("", r#"unknown kind of change """#),
        ("Created", r#"unknown kind of change "Created""#),
        ("edited ", r#"unknown kind of change "edited ""#),
        ("at update", r#"unknown kind of change "at update""#),
        ("a\"b\n", r#"unknown kind of change "a\"b\n""#),
    ] {
        let error = text
            .parse::<How>()
            .expect_err("a text that is none of the four keys");
        assert_eq!(error, UnknownHow(text.to_owned()), "the text named");
        assert_eq!(error.to_string(), words, "the words of the refusal");
    }
}

/// Documents of another layout, whatever they hold beside it: nothing else, all of layout 1, a
/// document of another entry with fields and values of its own, a number no type of the core
/// takes. And of two lines of one entry only the one that does not read is refused: the list names
/// it, and the other is still read by its version. Of two that do not read, the list names the
/// first.
///
/// Proves: SPEC decision 283: a document of layout 2, valid JSON whatever else it holds, is refused by its layout, naming the entry and the version, through both reading functions
#[tokio::test]
async fn a_line_of_another_layout_is_refused() {
    assert_eq!(LAYOUT, 1, "the layout this version reads");
    let (_dir, storage) = book().await;
    for (document, found) in [
        (String::from(r#"{"layout":2}"#), 2),
        (rewritten(r#""layout":1"#, r#""layout":2"#), 2),
        (
            String::from(r#"{"id":7,"sides":[{"n":1e999}],"date":14,"version":null,"layout":2}"#),
            2,
        ),
        (rewritten(r#""layout":1"#, r#""layout":0"#), 0),
        (rewritten(r#""layout":1"#, r#""layout":-1"#), -1),
    ] {
        let why = why(&storage, &holding(document.clone()), &document).await;
        assert_eq!(why, Unreadable::Layout { found }, "{document}");
        assert_eq!(
            why.to_string(),
            format!("its layout is {found}, not 1"),
            "the words of layout {found}"
        );
    }

    let mut tx = begin(&storage, "two lines").await;
    plant(&mut tx, &line_of(14, 2)).await;
    plant(&mut tx, &holding(r#"{"layout":2}"#)).await;
    let error = change_log::lines(&mut tx, ENTRY)
        .await
        .expect_err("the lines, one of which does not read");
    assert_eq!(
        error.to_string(),
        "the history line of transaction 14 for version 3 cannot be read: its layout is 2, not 1",
        "the list's refusal"
    );
    assert!(
        line(&mut tx, 14, 2).await.is_some(),
        "the line beside the one that does not read"
    );
    roll_back(tx, "two lines").await;

    let mut tx = begin(&storage, "two damaged lines").await;
    let empty = Stored {
        version: 2,
        document: None,
        ..holding(FULL)
    };
    plant(&mut tx, &empty).await;
    plant(&mut tx, &holding(r#"{"layout":2}"#)).await;
    let error = change_log::lines(&mut tx, ENTRY)
        .await
        .expect_err("the lines, neither of which reads");
    assert_eq!(
        error.to_string(),
        "the history line of transaction 14 for version 2 cannot be read: it is empty",
        "the refusal of the first of two"
    );
    roll_back(tx, "two damaged lines").await;
    storage.close().await;
}

/// Each field of the entry, of either side and of a place's first and last part, taken out alone; a
/// layout that is no whole number; and a list where an object belongs, though its values stand in
/// the fields' order.
///
/// Proves: SPEC decision 283: a document that lacks any one field of layout 1, the layout, a side's fields and those of a part of a place included, is refused, naming the entry and the version, an optional value being null and never absent
#[tokio::test]
async fn a_line_with_a_missing_field_is_refused() {
    let (_dir, storage) = book().await;
    for (pointer, fields) in [
        ("", 14),
        ("/postings/0", 8),
        ("/postings/1", 8),
        ("/postings/0/account_place/0", 2),
        ("/postings/0/account_place/2", 2),
    ] {
        let object = |document: &mut Value| {
            document
                .pointer_mut(pointer)
                .and_then(Value::as_object_mut)
                .unwrap_or_else(|| panic!("the full document holds no object at {pointer:?}"))
                .clone()
        };
        let whole = object(&mut full_json());
        assert_eq!(whole.len(), fields, "the fields at {pointer:?}");
        for field in whole.keys() {
            let mut lacking = whole.clone();
            lacking.remove(field);
            let label = format!("{pointer:?} without {field}");
            let reason = shape(&storage, with(pointer, Value::Object(lacking)), &label).await;
            assert_begins(&reason, &format!("missing field `{field}`"), &label);
        }
    }

    for layout in ["null", "\"1\"", "1.0"] {
        let label = format!("a layout of {layout}");
        let document = rewritten(r#""layout":1"#, &format!(r#""layout":{layout}"#));
        let reason = shape(&storage, document, &label).await;
        assert_begins(&reason, "invalid type: ", &label);
    }

    let place = json!([["Assets", null], ["Savings", 2]]);
    let side = json!([27, 9, null, 100, null, null, null, 0]);
    let whole = json!([
        1,
        14,
        "2026-11-08",
        "",
        "",
        "manual",
        3,
        1,
        LATER_TEXT,
        1,
        LATER_TEXT,
        null,
        null,
        []
    ]);
    for (label, document) in [
        (
            "a part that is a list",
            with("/postings/0/account_place", place),
        ),
        ("a side that is a list", with("/postings/0", side)),
        ("a document that is a list", whole.to_string()),
    ] {
        let reason = shape(&storage, document, label).await;
        assert_begins(&reason, "invalid type: sequence", label);
    }
    storage.close().await;
}

/// One field more on the entry, on either side and on a part of a place, empty or not; and a field
/// that stands there twice, which would leave the reader to guess.
///
/// Proves: SPEC decision 283: a document with one field more, on the entry, on a side or on a part of a place, is refused, naming the entry and the version
#[tokio::test]
async fn a_line_with_an_unknown_field_is_refused() {
    let (_dir, storage) = book().await;
    for pointer in [
        "",
        "/postings/0",
        "/postings/1",
        "/postings/0/account_place/0",
        "/postings/0/account_place/2",
    ] {
        for value in [json!("Holiday"), Value::Null] {
            let label = format!("{pointer:?} with a tag of {value}");
            let mut document = full_json();
            let object = document
                .pointer_mut(pointer)
                .and_then(Value::as_object_mut)
                .unwrap_or_else(|| panic!("the full document holds no object at {pointer:?}"));
            object.insert(String::from("tag"), value);
            let reason = shape(&storage, document.to_string(), &label).await;
            assert_begins(&reason, "unknown field `tag`", &label);
        }
    }
    for (from, to, field) in [
        (
            r#""payee":"Market""#,
            r#""payee":"Market","payee":"Shop""#,
            "payee",
        ),
        (r#""layout":1"#, r#""layout":1,"layout":1"#, "layout"),
        (
            r#""import_row_id":5"#,
            r#""import_row_id":5,"import_row_id":null"#,
            "import_row_id",
        ),
        (
            r#"{"name":"Savings","owner":2}"#,
            r#"{"name":"Savings","owner":2,"owner":1}"#,
            "owner",
        ),
    ] {
        let label = format!("{field} twice");
        let reason = shape(&storage, rewritten(from, to), &label).await;
        assert_begins(&reason, &format!("duplicate field `{field}`"), &label);
    }
    storage.close().await;
}

/// The line of entry 14 at version 3 with a document of another entry, of another version and of
/// both.
///
/// Proves: SPEC decision 283: a document that names another entry, or another version, than its line is refused, naming the line's entry and version and the document's
#[tokio::test]
async fn a_line_whose_document_is_of_another_version_is_refused() {
    let (_dir, storage) = book().await;
    for (id, version, words) in [
        (7, 3, "its document is of transaction 7 at version 3"),
        (14, 2, "its document is of transaction 14 at version 2"),
        (7, 1, "its document is of transaction 7 at version 1"),
    ] {
        let why = why(&storage, &holding(document_of(id, version)), words).await;
        assert_eq!(
            why,
            Unreadable::OtherVersion {
                transaction: TransactionId(id),
                version,
            },
            "the document named"
        );
        assert_eq!(why.to_string(), words, "the words of the refusal");
    }
    storage.close().await;
}

/// A remover without a time and a time without a remover are refused; neither is an entry that was
/// not removed.
///
/// Proves: SPEC decision 283: a document with deleted_by and no deleted_at, and one with deleted_at and no deleted_by, are each refused, naming the entry and the version
#[tokio::test]
async fn a_line_with_half_a_removal_is_refused() {
    let (_dir, storage) = book().await;
    for empty in ["/deleted_at", "/deleted_by"] {
        let why = why(&storage, &holding(with(empty, Value::Null)), empty).await;
        assert_eq!(why, Unreadable::HalfRemoved, "{empty} empty");
        assert_eq!(
            why.to_string(),
            "its document has one of deleted_by and deleted_at without the other",
            "the words of the refusal"
        );
    }
    let mut live = full_json();
    live["deleted_by"] = Value::Null;
    live["deleted_at"] = Value::Null;
    assert_eq!(
        document_read(&storage, live.to_string()).await,
        Document {
            deleted_by: None,
            deleted_at: None,
            ..full()
        },
        "an entry that was not removed"
    );
    storage.close().await;
}

/// The last second before the core's range and the first after it, both of which the schema takes,
/// while the two ends of the range read. A failure of the database itself, here a history whose
/// table is gone, is an error of both reading functions, never an empty history or a version that
/// never was, and keeps its own words and its cause.
///
/// Proves: SPEC decision 283: a line whose changed_at the schema takes and the core's type refuses is a refusal naming the entry, the version, the column and its value, never a database error
#[tokio::test]
async fn a_line_with_a_column_out_of_range_is_refused() {
    let (_dir, storage) = book().await;
    for (changed_at, words) in [
        (
            "2019-12-31T23:59:59Z",
            r#"changed_at is "2019-12-31T23:59:59Z""#,
        ),
        (
            "2200-01-01T00:00:00Z",
            r#"changed_at is "2200-01-01T00:00:00Z""#,
        ),
    ] {
        let stored = Stored {
            changed_at,
            ..holding(FULL)
        };
        let why = why(&storage, &stored, changed_at).await;
        assert_eq!(
            why,
            Unreadable::Value {
                field: "changed_at",
                value: changed_at.to_owned(),
            },
            "the column named"
        );
        assert_eq!(why.to_string(), words, "the words of the refusal");
    }
    for (changed_at, instant) in [
        ("2020-01-01T00:00:00Z", Timestamp::MIN),
        ("2199-12-31T23:59:59Z", Timestamp::MAX),
    ] {
        let stored = Stored {
            changed_at,
            ..holding(FULL)
        };
        let line = read(&storage, &stored)
            .await
            .unwrap_or_else(|error| panic!("a line of {changed_at} does not read: {error}"));
        assert_eq!(line.changed_at, instant, "{changed_at}");
    }

    let mut tx = begin(&storage, "a history that is gone").await;
    exec(&mut tx, &["DROP TABLE change_log"]).await;
    for (function, error) in [
        (
            "lines",
            change_log::lines(&mut tx, ENTRY)
                .await
                .expect_err("the lines of a history that is gone"),
        ),
        (
            "line",
            change_log::line(&mut tx, ENTRY, VERSION)
                .await
                .expect_err("a line of a history that is gone"),
        ),
    ] {
        assert!(
            matches!(error, ChangeLogError::Database(_)),
            "{function} without the table: {error:?}"
        );
    }
    roll_back(tx, "a history that is gone").await;
    storage.close().await;

    let failure = ChangeLogError::from(sqlx::Error::PoolClosed);
    assert_eq!(
        failure.to_string(),
        format!("database error: {}", sqlx::Error::PoolClosed),
        "the words of a database failure"
    );
    assert!(
        failure
            .source()
            .and_then(|source| source.downcast_ref::<sqlx::Error>())
            .is_some_and(|source| matches!(source, sqlx::Error::PoolClosed)),
        "the cause of a database failure"
    );
}

/// Every field of a document that has a range, once outside it: refused by its own name and value,
/// a value with a quote and a line's end written on one line. And what is no whole number of 64
/// bits, no text or no JSON value the field takes, a null in each field that may not be null and a
/// value of another type in each that may among them: refused in the parser's words.
///
/// Proves: SPEC decision 283, INV-3: a day that is no date, an instant out of range, an unknown origin, an amount past 64 bits or not whole and a yes or no that is neither 0 nor 1 are each refused, naming the entry and the version
#[tokio::test]
async fn a_line_with_a_value_out_of_range_is_refused() {
    let (_dir, storage) = book().await;
    for (pointer, value, field, words) in [
        (
            "/date",
            json!("2026-02-29"),
            "date",
            r#"date is "2026-02-29""#,
        ),
        (
            "/date",
            json!("1899-12-31"),
            "date",
            r#"date is "1899-12-31""#,
        ),
        ("/date", json!(""), "date", r#"date is """#),
        ("/origin", json!("gift"), "origin", r#"origin is "gift""#),
        (
            "/origin",
            json!("a \"gift\" \\\n"),
            "origin",
            r#"origin is "a \"gift\" \\\n""#,
        ),
        (
            "/created_at",
            json!("2019-12-31T23:59:59Z"),
            "created_at",
            r#"created_at is "2019-12-31T23:59:59Z""#,
        ),
        (
            "/updated_at",
            json!("2026-11-10 08:30:00"),
            "updated_at",
            r#"updated_at is "2026-11-10 08:30:00""#,
        ),
        (
            "/deleted_at",
            json!("2200-01-01T00:00:00Z"),
            "deleted_at",
            r#"deleted_at is "2200-01-01T00:00:00Z""#,
        ),
        (
            "/postings/0/bank_date",
            json!("2026-11-31"),
            "bank_date",
            r#"bank_date is "2026-11-31""#,
        ),
        (
            "/postings/1/bank_date",
            json!("2200-01-01"),
            "bank_date",
            r#"bank_date is "2200-01-01""#,
        ),
        (
            "/postings/0/expects_mirror",
            json!(2),
            "expects_mirror",
            r#"expects_mirror is "2""#,
        ),
        (
            "/postings/1/expects_mirror",
            json!(-1),
            "expects_mirror",
            r#"expects_mirror is "-1""#,
        ),
    ] {
        let why = why(&storage, &holding(with(pointer, value)), words).await;
        assert!(
            matches!(&why, Unreadable::Value { field: named, .. } if *named == field),
            "{pointer}: {why:?}"
        );
        assert_eq!(why.to_string(), words, "the words of {pointer}");
    }

    let smallest = r#""amount":-9223372036854775808"#;
    for (from, to, start) in [
        (
            smallest,
            r#""amount":-9223372036854775809"#,
            "invalid type: floating point",
        ),
        (
            smallest,
            r#""amount":9223372036854775808"#,
            "invalid value: integer `9223372036854775808`",
        ),
        (
            smallest,
            r#""amount":12.5"#,
            "invalid type: floating point `12.5`",
        ),
        (
            smallest,
            r#""amount":100.0"#,
            "invalid type: floating point `100.0`",
        ),
        (
            smallest,
            r#""amount":"100""#,
            r#"invalid type: string "100""#,
        ),
        (smallest, r#""amount":null"#, "invalid type: null"),
        (
            r#""expects_mirror":1"#,
            r#""expects_mirror":true"#,
            "invalid type: boolean `true`",
        ),
        (
            r#""payee":"Market""#,
            r#""payee":null"#,
            "invalid type: null",
        ),
    ] {
        let reason = shape(&storage, rewritten(from, to), to).await;
        assert_begins(&reason, start, to);
    }

    for pointer in [
        "/id",
        "/date",
        "/payee",
        "/memo",
        "/origin",
        "/version",
        "/created_by",
        "/created_at",
        "/updated_by",
        "/updated_at",
        "/postings",
        "/postings/0",
        "/postings/0/id",
        "/postings/0/account_id",
        "/postings/0/account_place/0",
        "/postings/0/account_place/0/name",
        "/postings/0/amount",
        "/postings/0/expects_mirror",
    ] {
        let label = format!("{pointer} of null");
        let reason = shape(&storage, with(pointer, Value::Null), &label).await;
        assert_begins(&reason, "invalid type: null", &label);
    }
    for (pointer, value, start) in [
        ("/deleted_by", json!("3"), r#"invalid type: string "3""#),
        ("/deleted_at", json!(3), "invalid type: integer `3`"),
        (
            "/postings/0/account_place",
            json!("Savings"),
            r#"invalid type: string "Savings""#,
        ),
        (
            "/postings/0/account_place/1/owner",
            json!("2"),
            r#"invalid type: string "2""#,
        ),
        (
            "/postings/0/account_place/1/owner",
            json!(2.5),
            "invalid type: floating point `2.5`",
        ),
        (
            "/postings/0/bank_date",
            json!(3),
            "invalid type: integer `3`",
        ),
        (
            "/postings/0/import_row_id",
            json!("5"),
            r#"invalid type: string "5""#,
        ),
        (
            "/postings/0/import_row_id",
            json!(2.5),
            "invalid type: floating point `2.5`",
        ),
        (
            "/postings/0/fingerprint",
            json!(3),
            "invalid type: integer `3`",
        ),
    ] {
        let label = format!("{pointer} of {value}");
        let reason = shape(&storage, with(pointer, value), &label).await;
        assert_begins(&reason, start, &label);
    }

    // A text whose bytes are no UTF-8, which SQLite stores and takes for JSON all the same.
    let mut broken = FULL.as_bytes().to_vec();
    let payee = FULL
        .find("Market")
        .unwrap_or_else(|| panic!("the full document has no payee"));
    broken[payee] = 0xff;
    let reason = shape(&storage, broken, "a payee that is no text").await;
    assert_begins(
        &reason,
        "invalid unicode code point",
        "a payee that is no text",
    );
    storage.close().await;
}

/// A line whose key the schema's form admits and no slice so far writes: named as such before its
/// document is looked at, so also when that is of a later layout or not there.
///
/// Proves: SPEC decision 283: a line whose how is a key this version does not know is refused, naming the entry, the version and the key
#[tokio::test]
async fn a_line_with_an_unknown_key_is_refused() {
    let (_dir, storage) = book().await;
    for (document, label) in [
        (Some(FULL), "an unknown key"),
        (
            Some(r#"{"layout":2}"#),
            "an unknown key with a later layout",
        ),
        (None, "an unknown key without a document"),
    ] {
        let stored = Stored {
            how: "merged",
            document: document.map(|text| text.as_bytes().to_vec()),
            ..holding(FULL)
        };
        let why = why(&storage, &stored, label).await;
        assert_eq!(
            why,
            Unreadable::UnknownHow(UnknownHow(String::from("merged"))),
            "the key named by {label}"
        );
        assert_eq!(
            why.to_string(),
            r#"unknown kind of change "merged""#,
            "the words of {label}"
        );
    }
    storage.close().await;
}

/// A line whose document is NULL, which the schema admits, and one whose document is JSON's null,
/// which is a document that does not read and no empty line.
///
/// Proves: SPEC decision 283: a line without a document is a refusal of its own that names the entry and the version, never a panic and never an empty entry
#[tokio::test]
async fn a_line_without_a_document_is_refused() {
    let (_dir, storage) = book().await;
    let stored = Stored {
        document: None,
        ..holding(FULL)
    };
    let why = why(&storage, &stored, "a line without a document").await;
    assert_eq!(why, Unreadable::NoDocument, "the refusal");
    assert_eq!(why.to_string(), "it is empty", "the words of the refusal");
    let reason = shape(&storage, "null", "a document of null").await;
    assert_begins(&reason, "invalid type: null", "a document of null");
    storage.close().await;
}

/// The place of the account `id` as the chart holds it now, from its root down.
async fn place(conn: &mut SqliteConnection, id: AccountId) -> Vec<PlacePart> {
    let mut parts = Vec::new();
    let mut next = Some(id);
    while let Some(id) = next {
        let account = accounts::account(&mut *conn, id)
            .await
            .unwrap_or_else(|error| panic!("cannot read account {id}: {error}"))
            .unwrap_or_else(|| panic!("no account {id}"));
        parts.push(PlacePart {
            name: account.name,
            owner: account.owner_user_id,
        });
        next = account.parent_id;
    }
    parts.reverse();
    parts
}

/// The six entries of the 0.2.0 book after the update: each has one line, for its version, by who
/// last set it, which gives the entry as the core reads it from its rows, each side with its
/// account's place and with the import columns empty.
///
/// Proves: SPEC decisions 261 and 283: each of the six entries of the updated 0.2.0 book reads back from its first line equal to the entry as the core reads it
#[tokio::test]
async fn the_updated_0_2_0_book_reads_back_from_its_first_lines() {
    let (_dir, storage) = updated_book().await;
    let mut conn = reader(&storage).await;
    for id in 1..=6 {
        let stored = entry(&mut conn, id)
            .await
            .unwrap_or_else(|| panic!("the book has no entry {id}"));
        let found = lines(&mut conn, id).await;
        let [first] = found.as_slice() else {
            panic!("entry {id} has the lines {found:?}");
        };
        assert_eq!(first.document.transaction(), stored, "entry {id}");
        assert_eq!(
            (
                first.transaction,
                first.version,
                first.how,
                first.changed_by,
                first.changed_at
            ),
            (
                stored.id,
                stored.version,
                How::AtUpdate,
                stored.updated_by,
                stored.updated_at
            ),
            "the line of entry {id}"
        );
        assert_eq!(
            first.document.postings.len(),
            2,
            "the sides of entry {id}'s line"
        );
        for side in &first.document.postings {
            let expected = DocumentPosting {
                id: side.id,
                account: side.account,
                account_place: Some(place(&mut conn, side.account).await),
                amount: side.amount,
                bank_date: None,
                import_row_id: None,
                fingerprint: None,
                expects_mirror: false,
            };
            assert_eq!(side, &expected, "side {} of entry {id}", side.id);
        }
    }
    assert_eq!(entry(&mut conn, 7).await, None, "a seventh entry");
    drop(conn);
    storage.close().await;
}
