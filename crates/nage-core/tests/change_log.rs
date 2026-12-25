//! The history of every entry as the core writes it (decisions 218, 243, 261 and 283): the line
//! each write leaves and the writes that leave none, the names and the persons of a place as they
//! were, and the update's first lines beside the core's own. Every entry is written through the
//! core's operations, but for the entries planted to prove the plants' helper and the import
//! columns, which no operation writes yet; those plants, an owner planted on a category, a line in a
//! write's way, the history emptied for the update's own statement, that statement and a PRAGMA are
//! the file's unchecked SQL (decision 57), and the history is read by a checked query.

mod common;

use std::collections::BTreeMap;

use nage_core::accounts::{self, AccountError, AccountId, NewAccount};
use nage_core::change_log::{self, How, Line, PlacePart};
use nage_core::check;
use nage_core::money::Money;
use nage_core::storage::{MIGRATOR, Storage, WriteTransaction};
use nage_core::test_support::{self, TestDir, record_planted};
use nage_core::timestamp::Timestamp;
use nage_core::transactions::{
    self, NewOpeningBalance, OpeningBalance, OpeningBalanceEdit, OpeningBalanceError, OpeningForm,
    OpeningNamed, OpeningSaved, Origin, Transaction, TransactionError, TransactionId,
};
use nage_core::users::UserId;
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::TestCaseError;
use sqlx::{AssertSqlSafe, SqliteConnection};

use common::{
    LATER_TEXT, NOW_TEXT, TOMORROW_TEXT, account_named, after, assert_sound, begin, block_on,
    check_report, commit, corrupt, date, exec, insert_unlogged, labels, later, ledger_rows, member,
    money, new_transaction, now, open_balance, post, reader, refusal, roll_back, seeded,
    sqlite_code, today,
};

/// SQLite's extended code of a second row in a unique index.
const UNIQUE: i32 = 2067;

/// 2^53 + 1, the first whole number a float cannot hold.
const PAST_A_FLOAT: i64 = 9_007_199_254_740_993;

/// A row of `change_log` as stored: id, entry, version, how, who, when and the document's text.
type Row = (i64, i64, i64, String, i64, String, Option<String>);

/// The standard book with the starter chart and two people: the admin (user 1) and alex (user 2).
async fn book() -> (TestDir, Storage, UserId, UserId) {
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "a second user").await;
    let alex = member(&mut tx, admin, "alex").await;
    commit(tx, "a second user").await;
    (dir, storage, admin, alex)
}

/// Every row of the history as stored, in the order the rows were written. A checked query.
async fn history(conn: &mut SqliteConnection) -> Vec<Row> {
    sqlx::query!(
        r#"SELECT id AS "id!: i64", transaction_id AS "transaction_id!: i64", version AS "version!: i64", how AS "how!: String", changed_by AS "changed_by!: i64", changed_at AS "changed_at!: String", document AS "document: String" FROM change_log ORDER BY id"#
    )
    .fetch_all(conn)
    .await
    .unwrap_or_else(|error| panic!("cannot read the history: {error}"))
    .into_iter()
    .map(|row| {
        (
            row.id,
            row.transaction_id,
            row.version,
            row.how,
            row.changed_by,
            row.changed_at,
            row.document,
        )
    })
    .collect()
}

/// A line as [`last_lines`] gives it: entry, version, how, who, when and the document's text.
type LastLine = (i64, i64, String, i64, String, String);

/// The line of the highest version of each entry the history holds, by the entries' numbers; each
/// must have a document.
async fn last_lines(conn: &mut SqliteConnection) -> Vec<LastLine> {
    let mut last: BTreeMap<i64, LastLine> = BTreeMap::new();
    for (_, id, version, how, by, at, document) in history(conn).await {
        let document = document
            .unwrap_or_else(|| panic!("the line of entry {id} at version {version} is empty"));
        if last.get(&id).is_none_or(|line| line.1 < version) {
            last.insert(id, (id, version, how, by, at, document));
        }
    }
    last.into_values().collect()
}

/// Every line of the entry `id`, each of which must read.
async fn lines(conn: &mut SqliteConnection, id: TransactionId) -> Vec<Line> {
    change_log::lines(conn, id)
        .await
        .unwrap_or_else(|error| panic!("cannot read the lines of entry {id}: {error}"))
}

/// The entry `id` as the core reads it now, which must exist.
async fn entry(conn: &mut SqliteConnection, id: TransactionId) -> Transaction {
    transactions::transaction(conn, id)
        .await
        .unwrap_or_else(|error| panic!("cannot read entry {id}: {error}"))
        .unwrap_or_else(|| panic!("no entry {id}"))
}

/// Asserts that the write that has just left `written` behind also left one line and no other: the
/// history holds one row more than `before`, whose rows all stand as they were, and the entry's
/// last line is of its version, `how`, `by`, at `at`, and reads back equal to `written`, which is
/// the entry as stored. Returns that line.
async fn assert_one_more_line(
    conn: &mut SqliteConnection,
    before: &[Row],
    written: &Transaction,
    (version, how, by, at): (i64, How, UserId, Timestamp),
) -> Line {
    let rows = history(conn).await;
    assert_eq!(rows.len(), before.len() + 1, "the lines after the write");
    assert_eq!(
        &rows[..before.len()],
        before,
        "the lines that were there before the write"
    );
    assert_eq!(
        &entry(conn, written.id).await,
        written,
        "the entry as stored"
    );
    assert_eq!(written.version, version, "the version the write gave");
    let line = lines(conn, written.id)
        .await
        .pop()
        .unwrap_or_else(|| panic!("entry {} has no line", written.id));
    assert_eq!(
        (
            line.transaction,
            line.version,
            line.how,
            line.changed_by,
            line.changed_at
        ),
        (written.id, version, how, by, at),
        "the line's entry, version, how, who and when"
    );
    assert_eq!(
        &line.document.transaction(),
        written,
        "the entry the line holds"
    );
    line
}

/// Changes the opening balance `saved` to `on` and `natural` by `by` at `at`, which must be taken.
async fn edit(
    tx: &mut WriteTransaction,
    by: UserId,
    at: Timestamp,
    saved: OpeningBalance,
    on: &str,
    natural: i64,
) -> OpeningBalance {
    try_edit(tx, by, at, saved, on, natural)
        .await
        .unwrap_or_else(|error| panic!("cannot change entry {}: {error}", saved.id))
}

/// What [`edit`] asks for, taken or refused.
async fn try_edit(
    tx: &mut WriteTransaction,
    by: UserId,
    at: Timestamp,
    saved: OpeningBalance,
    on: &str,
    natural: i64,
) -> Result<OpeningBalance, OpeningBalanceError> {
    transactions::edit_opening_balance(
        tx,
        by,
        at,
        today(),
        &OpeningBalanceEdit {
            id: saved.id,
            expected_version: saved.version,
            date: date(on),
            amount: money(natural),
        },
    )
    .await
}

/// Creates the account `name` inside `parent`.
async fn account(
    tx: &mut WriteTransaction,
    by: UserId,
    name: &str,
    parent: AccountId,
) -> AccountId {
    accounts::create_account(
        tx,
        by,
        now(),
        &NewAccount {
            name: name.to_owned(),
            parent,
            owner: None,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create {name}: {error}"))
    .id
}

/// Renames the account `id` to `name`.
async fn rename(tx: &mut WriteTransaction, by: UserId, id: AccountId, name: &str) {
    accounts::rename_account(tx, by, later(), id, name)
        .await
        .unwrap_or_else(|error| panic!("cannot rename account {id} to {name}: {error}"));
}

/// Gives the account `id` to `owner`, or makes it joint.
async fn give(tx: &mut WriteTransaction, by: UserId, id: AccountId, owner: Option<UserId>) {
    accounts::set_owner(tx, by, later(), id, owner)
        .await
        .unwrap_or_else(|error| panic!("cannot give account {id} to {owner:?}: {error}"));
}

/// The parts of a place, each a name and whose it is.
fn place(parts: &[(&str, Option<UserId>)]) -> Option<Vec<PlacePart>> {
    Some(
        parts
            .iter()
            .map(|(name, owner)| PlacePart {
                name: (*name).to_owned(),
                owner: *owner,
            })
            .collect(),
    )
}

/// The place that `line` holds for its side on `account`, which must be there.
fn place_in(line: &Line, account: AccountId) -> Option<Vec<PlacePart>> {
    line.document
        .postings
        .iter()
        .find(|side| side.account == account)
        .unwrap_or_else(|| panic!("no side on account {account} in {line:?}"))
        .account_place
        .clone()
}

/// The places of `account` in every line of the entry `id`, by version.
async fn places(
    conn: &mut SqliteConnection,
    id: TransactionId,
    account: AccountId,
) -> Vec<Option<Vec<PlacePart>>> {
    lines(conn, id)
        .await
        .iter()
        .map(|line| place_in(line, account))
        .collect()
}

/// An entry of three sides made by alex, then one of two made by the admin a day earlier, whose
/// amount is past what a float holds exactly and reads back to the last unit: each leaves its own
/// one line, and the first line stays as it was. A side's import columns, which
/// nothing writes yet, are empty. The writes run while SQLite answers a question that names no order
/// backwards, so that the sides stand by their numbers only because the core asks for it.
///
/// Proves: SPEC decisions 218, 243 and 283: the general create leaves exactly one line, version 1, created, by the acting person at the instant, which reads back equal to the entry
#[tokio::test]
async fn making_an_entry_leaves_its_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "two entries").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let dining = account_named(&mut tx, "Expenses:Dining").await;
    assert_eq!(history(&mut tx).await, [], "the history of a new book");
    exec(&mut tx, &["PRAGMA reverse_unordered_selects = ON"]).await;

    let split = post(
        &mut tx,
        alex,
        later(),
        "2026-03-10",
        &[(groceries, 4_500), (checking, -10_500), (dining, 6_000)],
    )
    .await;
    let made = (1, How::Created, alex, later());
    let line = assert_one_more_line(&mut tx, &[], &split, made).await;
    assert_eq!(line.document.origin, Origin::Manual, "the origin");
    assert_eq!(
        line.document
            .postings
            .iter()
            .map(|side| (side.account, side.amount))
            .collect::<Vec<_>>(),
        [
            (groceries, money(4_500)),
            (checking, money(-10_500)),
            (dining, money(6_000))
        ],
        "the sides in the order of their numbers"
    );
    for side in &line.document.postings {
        assert_eq!(
            (
                side.bank_date,
                side.import_row_id,
                side.fingerprint.as_deref(),
                side.expects_mirror
            ),
            (None, None, None, false),
            "the import columns of side {}",
            side.id
        );
    }

    let before = history(&mut tx).await;
    let second = post(
        &mut tx,
        admin,
        now(),
        "2026-03-11",
        &[(checking, -PAST_A_FLOAT), (dining, PAST_A_FLOAT)],
    )
    .await;
    let made = (1, How::Created, admin, now());
    assert_one_more_line(&mut tx, &before, &second, made).await;
    assert_sound(&mut tx, "two entries").await;
    commit(tx, "two entries").await;
    storage.close().await;
}

/// An opening balance on an account under Assets by alex, then one under Liabilities by the admin:
/// each leaves its own one line.
///
/// Proves: SPEC decisions 218, 243 and 283: a new opening balance leaves exactly one line, version 1, created, by the acting person at the instant, which reads back equal to the entry
#[tokio::test]
async fn making_an_opening_balance_leaves_its_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "opening balances").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    for (by, at, on, natural, stored) in [
        (alex, later(), savings, 125_000, 125_000),
        (admin, now(), card, 80_000, -80_000),
    ] {
        let before = history(&mut tx).await;
        let saved = open_balance(&mut tx, by, at, on, "2025-12-31", natural).await;
        let written = entry(&mut tx, saved.id).await;
        let made = (1, How::Created, by, at);
        let line = assert_one_more_line(&mut tx, &before, &written, made).await;
        assert_eq!(line.document.origin, Origin::OpeningBalance, "the origin");
        assert_eq!(line.document.date, date("2025-12-31"), "the date");
        assert_eq!(
            line.document
                .postings
                .iter()
                .map(|side| (side.account, side.amount))
                .collect::<Vec<_>>(),
            [(opening, money(-stored)), (on, money(stored))],
            "both sides"
        );
    }
    assert_sound(&mut tx, "opening balances").await;
    commit(tx, "opening balances").await;
    storage.close().await;
}

/// The admin's opening balance, its day changed by alex: a second line beside the first, whose
/// document has the new day, the same amounts and still the admin as its maker.
///
/// Proves: SPEC decisions 218, 243 and 283: a change of the date alone leaves exactly one more line, at the version it gave, edited, by who changed it and when, which reads back equal to the entry
#[tokio::test]
async fn changing_an_opening_balances_date_leaves_its_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "a changed day").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 125_000).await;
    let before = history(&mut tx).await;
    edit(&mut tx, alex, later(), saved, "2026-01-15", 125_000).await;
    let written = entry(&mut tx, saved.id).await;
    let changed = (2, How::Edited, alex, later());
    let line = assert_one_more_line(&mut tx, &before, &written, changed).await;
    assert_eq!(line.document.date, date("2026-01-15"), "the new day");
    assert_eq!(
        (line.document.created_by, line.document.created_at),
        (admin, now()),
        "who made the entry"
    );
    let all = lines(&mut tx, saved.id).await;
    assert_eq!(
        (all[0].how, all[0].changed_by, all[0].document.date),
        (How::Created, admin, date("2025-12-31")),
        "the first line"
    );
    assert_eq!(
        all[0]
            .document
            .postings
            .iter()
            .map(|side| side.amount)
            .collect::<Vec<_>>(),
        line.document
            .postings
            .iter()
            .map(|side| side.amount)
            .collect::<Vec<_>>(),
        "the amounts of both lines"
    );
    assert_sound(&mut tx, "a changed day").await;
    commit(tx, "a changed day").await;
    storage.close().await;
}

/// An amount owed on the card changed by alex on the same day: the second line holds the new amount
/// on both sides, the account's and the other's, and the first line the old one on both.
///
/// Proves: SPEC decisions 218, 243 and 283: a change of the amount alone leaves exactly one more line, at the version it gave, edited, whose document holds both sides as they stand after the change
#[tokio::test]
async fn changing_an_opening_balances_amount_leaves_its_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "a changed amount").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let saved = open_balance(&mut tx, admin, now(), card, "2025-12-31", 80_000).await;
    let before = history(&mut tx).await;
    edit(&mut tx, alex, later(), saved, "2025-12-31", 90_500).await;
    let written = entry(&mut tx, saved.id).await;
    let changed = (2, How::Edited, alex, later());
    assert_one_more_line(&mut tx, &before, &written, changed).await;
    let amounts: Vec<Vec<(AccountId, Money)>> = lines(&mut tx, saved.id)
        .await
        .iter()
        .map(|line| {
            line.document
                .postings
                .iter()
                .map(|side| (side.account, side.amount))
                .collect()
        })
        .collect();
    assert_eq!(
        amounts,
        [
            [(opening, money(80_000)), (card, money(-80_000))],
            [(opening, money(90_500)), (card, money(-90_500))]
        ],
        "both sides in both lines"
    );
    assert_sound(&mut tx, "a changed amount").await;
    commit(tx, "a changed amount").await;
    storage.close().await;
}

/// The admin's opening balance, changed by the admin and then removed by alex: the third line is
/// alex's, at the time of the removal, though the entry's updated pair still names the admin; it
/// reads back as the removed entry.
///
/// Proves: SPEC decisions 100, 218, 243 and 283: a removal leaves exactly one more line, removed, by who removed it and when and not by who last changed it, which reads back equal to the removed entry
#[tokio::test]
async fn removing_an_opening_balance_leaves_its_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "a removal").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 125_000).await;
    edit(&mut tx, admin, after(60), saved, "2025-12-31", 126_000).await;
    let before = history(&mut tx).await;
    let removed = transactions::remove_opening_balance(&mut tx, alex, later(), saved.id, 2)
        .await
        .unwrap_or_else(|error| panic!("cannot remove the opening balance: {error}"));
    let gone = (3, How::Removed, alex, later());
    let line = assert_one_more_line(&mut tx, &before, &removed, gone).await;
    assert_eq!(
        (line.document.updated_by, line.document.updated_at),
        (admin, after(60)),
        "the updated pair in the line"
    );
    assert_eq!(
        (line.document.deleted_by, line.document.deleted_at),
        (Some(alex), Some(later())),
        "the deleted pair in the line"
    );
    assert_eq!(
        lines(&mut tx, saved.id)
            .await
            .iter()
            .map(|line| (line.version, line.how))
            .collect::<Vec<_>>(),
        [(1, How::Created), (2, How::Edited), (3, How::Removed)],
        "the entry's lines"
    );
    assert_sound(&mut tx, "a removal").await;
    commit(tx, "a removal").await;
    storage.close().await;
}

/// The saved day and amount saved again by another person later, at the version saved, at a stale
/// one and through the form: the entry keeps its version and its stamps, and the history its one
/// line.
///
/// Proves: SPEC decisions 100 and 283: an edit whose date and amount are what is saved writes no line and raises no version
#[tokio::test]
async fn a_save_that_changes_nothing_leaves_no_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "the same again").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 125_000).await;
    let before = history(&mut tx).await;
    assert_eq!(before.len(), 1, "the line of the create");
    let stored = entry(&mut tx, saved.id).await;
    for version in [1, 7] {
        let named = OpeningBalance { version, ..saved };
        let same = edit(&mut tx, alex, later(), named, "2025-12-31", 125_000).await;
        assert_eq!(same, saved, "what the save at version {version} returned");
    }
    let form = OpeningForm {
        date: String::from("2025-12-31"),
        amount: String::from("1250.00"),
        below_zero: false,
        named: OpeningNamed::Entry {
            id: Some(saved.id),
            version: Some(1),
        },
    };
    let done =
        transactions::save_opening_balance_form(&mut tx, alex, later(), today(), savings, &form)
            .await
            .unwrap_or_else(|error| panic!("the form was refused: {error:?}"));
    assert_eq!(done, OpeningSaved::Nothing, "what the form did");
    assert_eq!(entry(&mut tx, saved.id).await, stored, "the entry");
    assert_eq!(history(&mut tx).await, before, "the history");
    assert_sound(&mut tx, "the same again").await;
    commit(tx, "the same again").await;
    storage.close().await;
}

/// Creates that do not balance, that move nothing or that name no account, a second opening balance
/// and one of zero, changes at a stale version and to a day after today, and a removal at a stale
/// version: each is refused, and with the transaction kept the ledger and the history are as they
/// were.
///
/// Proves: SPEC decision 283: a refused create, a refused opening balance, a stale edit and a stale removal leave the history as it was
#[tokio::test]
async fn a_refused_write_leaves_no_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "refusals").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 125_000).await;
    let saved = edit(&mut tx, admin, now(), saved, "2025-12-31", 126_000).await;
    let before = history(&mut tx).await;
    assert_eq!(before.len(), 2, "the lines of the create and the edit");
    let rows = ledger_rows(&mut tx).await;
    let stored = entry(&mut tx, saved.id).await;

    for (label, postings) in [
        ("an unbalanced entry", [(checking, 100), (salary, -99)]),
        ("an entry of zero", [(checking, 0), (salary, 0)]),
        (
            "an entry on no account",
            [(checking, 100), (AccountId(999), -100)],
        ),
    ] {
        let new = new_transaction("2026-01-05", &postings);
        let error = refusal(
            transactions::create_transaction(&mut tx, alex, later(), &new).await,
            label,
        );
        assert!(
            !matches!(error, TransactionError::Database(_)),
            "{label} was refused by the database: {error:?}"
        );
    }
    for (label, account, natural) in [
        ("a second opening balance", savings, 5),
        ("an opening balance of zero", checking, 0),
    ] {
        let new = NewOpeningBalance {
            account,
            date: date("2025-12-31"),
            amount: money(natural),
        };
        let error = refusal(
            transactions::create_opening_balance(&mut tx, alex, later(), today(), &new).await,
            label,
        );
        assert!(
            !matches!(error, OpeningBalanceError::Database(_)),
            "{label} was refused by the database: {error:?}"
        );
    }
    let stale = OpeningBalance {
        version: 1,
        ..saved
    };
    let error = refusal(
        try_edit(&mut tx, alex, later(), stale, "2025-12-30", 5).await,
        "a stale edit",
    );
    assert!(
        matches!(error, OpeningBalanceError::Stale { .. }),
        "the stale edit's refusal: {error:?}"
    );
    let error = refusal(
        try_edit(&mut tx, alex, later(), saved, TOMORROW_TEXT, 5).await,
        "an edit to a day after today",
    );
    assert!(
        matches!(error, OpeningBalanceError::DateAfterToday { .. }),
        "the later day's refusal: {error:?}"
    );
    let error = refusal(
        transactions::remove_opening_balance(&mut tx, alex, later(), saved.id, 1).await,
        "a stale removal",
    );
    assert!(
        matches!(error, OpeningBalanceError::RemoveStale { .. }),
        "the stale removal's refusal: {error:?}"
    );

    assert_eq!(history(&mut tx).await, before, "the history");
    assert_eq!(ledger_rows(&mut tx).await, rows, "the ledger's rows");
    assert_eq!(entry(&mut tx, saved.id).await, stored, "the entry");
    assert_sound(&mut tx, "refusals").await;
    commit(tx, "refusals").await;
    storage.close().await;
}

/// The writes of [`attempt`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    Entry,
    Opening,
    Edit,
    Removal,
}

const WRITES: [Write; 4] = [Write::Entry, Write::Opening, Write::Edit, Write::Removal];

/// Tries `write` by `by` at [`later`]: a new entry, an opening balance on Checking, or a change or
/// the removal of `saved`. The database's error when it failed on one; any other refusal fails the
/// test.
async fn attempt(
    tx: &mut WriteTransaction,
    write: Write,
    by: UserId,
    saved: OpeningBalance,
) -> Result<(), sqlx::Error> {
    let checking = account_named(tx, "Assets:Checking").await;
    let salary = account_named(tx, "Income:Salary").await;
    let refused = match write {
        Write::Entry => {
            let new = new_transaction("2026-01-05", &[(checking, 100), (salary, -100)]);
            match transactions::create_transaction(tx, by, later(), &new).await {
                Ok(_) => return Ok(()),
                Err(TransactionError::Database(error)) => return Err(error),
                Err(error) => error.to_string(),
            }
        }
        Write::Opening | Write::Edit | Write::Removal => {
            let done = match write {
                Write::Opening => {
                    let new = NewOpeningBalance {
                        account: checking,
                        date: date("2025-12-31"),
                        amount: money(700),
                    };
                    transactions::create_opening_balance(tx, by, later(), today(), &new)
                        .await
                        .map(|_| ())
                }
                Write::Edit => try_edit(tx, by, later(), saved, "2025-12-30", 700)
                    .await
                    .map(|_| ()),
                _ => transactions::remove_opening_balance(tx, by, later(), saved.id, saved.version)
                    .await
                    .map(|_| ()),
            };
            match done {
                Ok(()) => return Ok(()),
                Err(OpeningBalanceError::Database(error)) => return Err(error),
                Err(error) => error.to_string(),
            }
        }
    };
    panic!("{write:?} was refused: {refused}")
}

/// Each of the four writes, its transaction rolled back: the write's own transaction sees its line,
/// a reader beside it does not, and after the rollback nobody does.
///
/// Proves: INV-28, SPEC decision 283: the line stands in the write's own transaction, so a write that is rolled back takes its line with it
#[tokio::test]
async fn a_write_rolled_back_leaves_no_line() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "an opening balance").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 125_000).await;
    let before = history(&mut tx).await;
    let stored = entry(&mut tx, saved.id).await;
    commit(tx, "an opening balance").await;

    let mut conn = reader(&storage).await;
    for write in WRITES {
        let label = format!("{write:?}");
        let mut tx = begin(&storage, &label).await;
        attempt(&mut tx, write, alex, saved)
            .await
            .unwrap_or_else(|error| panic!("{label} failed: {error}"));
        assert_eq!(
            history(&mut tx).await.len(),
            2,
            "the lines {label} sees in its own transaction"
        );
        assert_eq!(
            history(&mut conn).await,
            before,
            "the history beside {label}, not committed"
        );
        roll_back(tx, &label).await;
        assert_eq!(
            history(&mut conn).await,
            before,
            "the history after {label} was rolled back"
        );
        assert_eq!(
            entry(&mut conn, saved.id).await,
            stored,
            "the entry after {label} was rolled back"
        );
    }
    drop(conn);
    storage.close().await;
}

/// Each of the four writes with a line planted in its way (the next entry's version 1, the saved
/// entry's version 2) fails on the history's unique index; and with a trigger that lets no line
/// through and raises no error, each fails too, since its one line was not written. After each
/// rollback the entry, the ledger and the history are as they were; with the way clear, each
/// goes through.
///
/// Proves: INV-28, SPEC decision 283: with a line planted in the way of the next version, a create, an edit and a removal each fail, and after the rollback the entry and the history are as they were
#[tokio::test]
async fn a_line_that_cannot_be_written_fails_the_write_and_leaves_nothing() {
    let (dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "an opening balance").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 125_000).await;
    assert_eq!(saved.id, TransactionId(1), "the first entry's number");
    commit(tx, "an opening balance").await;

    let in_the_way = format!(
        "INSERT INTO change_log (transaction_id, version, how, changed_by, changed_at, document) VALUES (1, 2, 'edited', 1, '{NOW_TEXT}', '{{}}'), (2, 1, 'created', 1, '{NOW_TEXT}', '{{}}')"
    );
    let swallowed =
        "CREATE TRIGGER no_line BEFORE INSERT ON change_log BEGIN SELECT RAISE(IGNORE); END";
    let steps: [(&str, &[&str]); 3] = [
        ("a line in the way", &[&in_the_way]),
        (
            "a line that is not written",
            &["DELETE FROM change_log WHERE document = '{}'", swallowed],
        ),
        ("the way clear", &["DROP TRIGGER no_line"]),
    ];
    for (step, (label, statements)) in steps.into_iter().enumerate() {
        corrupt(&dir.db_path(), false, statements).await;
        let mut conn = reader(&storage).await;
        let before = history(&mut conn).await;
        let rows = ledger_rows(&mut conn).await;
        let stored = entry(&mut conn, saved.id).await;
        for write in WRITES {
            let mut tx = begin(&storage, label).await;
            let done = attempt(&mut tx, write, alex, saved).await;
            roll_back(tx, label).await;
            match (step, done) {
                (0, Err(error)) => assert_eq!(
                    sqlite_code(&error),
                    Some(UNIQUE),
                    "{write:?} with {label}: {error}"
                ),
                (1, Err(sqlx::Error::RowNotFound)) | (2, Ok(())) => {}
                (_, done) => panic!("{write:?} with {label}: {done:?}"),
            }
            assert_eq!(
                history(&mut conn).await,
                before,
                "the history after {write:?} with {label}"
            );
            assert_eq!(
                ledger_rows(&mut conn).await,
                rows,
                "the ledger's rows after {write:?} with {label}"
            );
            assert_eq!(
                entry(&mut conn, saved.id).await,
                stored,
                "the entry after {write:?} with {label}"
            );
        }
        drop(conn);
    }
    storage.close().await;
}

/// Savings with an opening balance, changed, then renamed, then changed again and removed: the two
/// lines before the rename keep Savings, the two after it say Rainy days.
///
/// Proves: SPEC decision 283: an account renamed between two edits stands under its old name in the earlier line and under its new one in the later
#[tokio::test]
async fn each_line_keeps_the_name_an_account_had() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "a rename").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 100).await;
    let saved = edit(&mut tx, alex, after(60), saved, "2025-12-31", 200).await;
    let before = history(&mut tx).await;
    rename(&mut tx, admin, savings, "Rainy days").await;
    assert_eq!(
        history(&mut tx).await,
        before,
        "a rename writes no line and changes none"
    );
    let saved = edit(&mut tx, alex, later(), saved, "2025-12-31", 300).await;
    transactions::remove_opening_balance(&mut tx, alex, later(), saved.id, saved.version)
        .await
        .unwrap_or_else(|error| panic!("cannot remove the opening balance: {error}"));
    let old = place(&[("Assets", None), ("Savings", None)]);
    let new = place(&[("Assets", None), ("Rainy days", None)]);
    assert_eq!(
        places(&mut tx, saved.id, savings).await,
        [old.clone(), old, new.clone(), new],
        "the account's place, version by version"
    );
    assert_eq!(
        history(&mut tx).await[..2],
        before[..],
        "the lines written before the rename"
    );
    assert_sound(&mut tx, "a rename").await;
    commit(tx, "a rename").await;
    storage.close().await;
}

/// The admin's Savings given to alex and then made joint, the opening balance changed after each:
/// each line keeps whose the account was, and the other parts are nobody's throughout.
///
/// Proves: SPEC decision 283: an account given to another person between two edits stands with its old owner's number in the earlier line and with its new one's in the later
#[tokio::test]
async fn each_line_keeps_whose_an_account_was() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "an account handed over").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    give(&mut tx, admin, savings, Some(admin)).await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 100).await;
    let saved = edit(&mut tx, admin, after(60), saved, "2025-12-31", 200).await;
    give(&mut tx, admin, savings, Some(alex)).await;
    let saved = edit(&mut tx, admin, after(120), saved, "2025-12-31", 300).await;
    give(&mut tx, admin, savings, None).await;
    let saved = edit(&mut tx, admin, after(180), saved, "2025-12-31", 400).await;
    let whose = |owner| place(&[("Assets", None), ("Savings", owner)]);
    assert_eq!(
        places(&mut tx, saved.id, savings).await,
        [
            whose(Some(admin)),
            whose(Some(admin)),
            whose(Some(alex)),
            whose(None)
        ],
        "whose the account was, version by version"
    );
    assert_eq!(
        places(&mut tx, saved.id, opening).await,
        vec![place(&[("Equity", None), ("Opening Balances", None)]); 4],
        "the other side's place"
    );
    assert_sound(&mut tx, "an account handed over").await;
    commit(tx, "an account handed over").await;
    storage.close().await;
}

/// Box inside Vault inside Savings, Vault alex's; then Vault moved with Box inside it into Bank, an
/// account made after both, so that the place is in no order of the accounts' numbers: the first
/// line keeps the old place, the second has the new one, each from the root down.
///
/// Proves: SPEC decision 283: account_place of an account three deep holds its parts in order from the root, also after the account was moved, each line the place of its moment
#[tokio::test]
async fn a_line_holds_a_nested_accounts_place_from_the_root_down() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "a nested account").await;
    let assets = account_named(&mut tx, "Assets").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let vault = account(&mut tx, admin, "Vault", savings).await;
    let inner = account(&mut tx, admin, "Box", vault).await;
    let bank = account(&mut tx, admin, "Bank", assets).await;
    assert!(
        vault < inner && inner < bank,
        "the accounts' numbers: {vault}, {inner}, {bank}"
    );
    give(&mut tx, admin, vault, Some(alex)).await;
    let saved = open_balance(&mut tx, admin, now(), inner, "2025-12-31", 100).await;
    accounts::move_account(&mut tx, admin, later(), vault, bank)
        .await
        .unwrap_or_else(|error| panic!("cannot move Vault: {error}"));
    edit(&mut tx, admin, later(), saved, "2025-12-31", 200).await;
    assert_eq!(
        places(&mut tx, saved.id, inner).await,
        [
            place(&[
                ("Assets", None),
                ("Savings", None),
                ("Vault", Some(alex)),
                ("Box", None)
            ]),
            place(&[
                ("Assets", None),
                ("Bank", None),
                ("Vault", Some(alex)),
                ("Box", None)
            ]),
        ],
        "the place before and after the move"
    );
    assert_sound(&mut tx, "a nested account").await;
    commit(tx, "a nested account").await;
    storage.close().await;
}

/// Savings named with quotes and a backslash, then with a text that reads as JSON itself, a list and
/// a null, the opening balance changed under each: every line gives the name as it was typed.
///
/// Proves: SPEC decision 283: an account name with a quote and a backslash, in a line written by the core, reads back as the same text
#[tokio::test]
async fn an_odd_account_name_reads_back_the_same() {
    let (_dir, storage, admin, _alex) = book().await;
    let mut tx = begin(&storage, "odd names").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let mut saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 1).await;
    let names = [r#"Sam's "rainy" \ day\n"#, r#"["a","b"]"#, "null"];
    let mut expected = vec![place(&[("Assets", None), ("Savings", None)])];
    for (name, natural) in names.into_iter().zip(2..) {
        rename(&mut tx, admin, savings, name).await;
        saved = edit(&mut tx, admin, later(), saved, "2025-12-31", natural).await;
        expected.push(place(&[("Assets", None), (name, None)]));
    }
    assert_eq!(
        places(&mut tx, saved.id, savings).await,
        expected,
        "the names, version by version"
    );
    assert_sound(&mut tx, "odd names").await;
    commit(tx, "odd names").await;
    storage.close().await;
}

/// A live entry and a removed one planted by raw SQL, each with a payee, a memo and stamps of
/// different people: the check names both until the helper has written their lines, each with the
/// key it was given and by whoever last set the entry; then it names none. Asked for an entry that
/// is not there, the helper fails the test that asked.
///
/// Proves: SPEC decision 284: the line test_support's helper writes for an entry planted by raw SQL reads back equal to that entry, and the check then has no INV-29 line for it
#[tokio::test]
async fn a_planted_entrys_line_reads_back_as_that_entry() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "planted entries").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let mut planted = Vec::new();
    for deleted in [false, true] {
        let id = insert_unlogged(
            &mut tx,
            "2026-01-05",
            "manual",
            deleted,
            NOW_TEXT,
            &[(checking, 100), (salary, -100)],
        )
        .await;
        planted.push(TransactionId(id));
    }
    exec(
        &mut tx,
        &[&format!(
            "UPDATE transactions SET version = 3, payee = 'Market', memo = 'Two bags', updated_by = 2, updated_at = '{LATER_TEXT}'"
        )],
    )
    .await;
    let unlogged = check::run(&mut tx)
        .await
        .unwrap_or_else(|error| panic!("the check failed: {error}"));
    assert_eq!(
        labels(&unlogged),
        ["INV-29", "INV-29"],
        "the check before the lines were written"
    );

    for (id, how, by, at) in [
        (planted[0], How::Edited, alex, later()),
        (planted[1], How::Removed, admin, now()),
    ] {
        let before = history(&mut tx).await;
        let stored = entry(&mut tx, id).await;
        record_planted(&mut tx, id, how).await;
        assert_one_more_line(&mut tx, &before, &stored, (3, how, by, at)).await;
    }
    assert_sound(&mut tx, "planted entries").await;
    commit(tx, "planted entries").await;

    let mut tx = begin(&storage, "an entry that is not there").await;
    let failed = tokio::spawn(async move {
        record_planted(&mut tx, TransactionId(999), How::Created).await;
    })
    .await;
    assert!(
        failed.is_err_and(|error| error.is_panic()),
        "the helper wrote no line and said nothing"
    );
    storage.close().await;
}

/// The admin's opening balance on Savings, given to alex and then changed by alex: the stored text
/// of both lines' documents.
///
/// Proves: SPEC decision 283: the stored text of a core write's document at fixed instants, letter for letter in layout 1
#[tokio::test]
async fn the_cores_document_is_pinned_letter_for_letter() {
    let (_dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "the pinned document").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let saved = open_balance(&mut tx, admin, now(), savings, "2025-12-31", 800_000).await;
    give(&mut tx, admin, savings, Some(alex)).await;
    edit(&mut tx, alex, later(), saved, "2026-01-01", -1_234_567).await;
    let documents: Vec<Option<String>> = history(&mut tx)
        .await
        .into_iter()
        .map(|(_, _, _, _, _, _, document)| document)
        .collect();
    assert_eq!(
        documents,
        [
            Some(String::from(concat!(
                r#"{"layout":1,"id":1,"date":"2025-12-31","payee":"","memo":"","origin":"opening_balance","#,
                r#""version":1,"created_by":1,"created_at":"2026-11-09T12:00:00Z","#,
                r#""updated_by":1,"updated_at":"2026-11-09T12:00:00Z","deleted_by":null,"deleted_at":null,"#,
                r#""postings":[{"id":1,"account_id":6,"#,
                r#""account_place":[{"name":"Equity","owner":null},{"name":"Opening Balances","owner":null}],"#,
                r#""amount":-800000,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0},"#,
                r#"{"id":2,"account_id":10,"#,
                r#""account_place":[{"name":"Assets","owner":null},{"name":"Savings","owner":null}],"#,
                r#""amount":800000,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0}]}"#,
            ))),
            Some(String::from(concat!(
                r#"{"layout":1,"id":1,"date":"2026-01-01","payee":"","memo":"","origin":"opening_balance","#,
                r#""version":2,"created_by":1,"created_at":"2026-11-09T12:00:00Z","#,
                r#""updated_by":2,"updated_at":"2026-11-10T08:30:00Z","deleted_by":null,"deleted_at":null,"#,
                r#""postings":[{"id":1,"account_id":6,"#,
                r#""account_place":[{"name":"Equity","owner":null},{"name":"Opening Balances","owner":null}],"#,
                r#""amount":1234567,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0},"#,
                r#"{"id":2,"account_id":10,"#,
                r#""account_place":[{"name":"Assets","owner":null},{"name":"Savings","owner":2}],"#,
                r#""amount":-1234567,"bank_date":null,"import_row_id":null,"fingerprint":null,"expects_mirror":0}]}"#,
            ))),
        ],
        "the two documents"
    );
    commit(tx, "the pinned document").await;
    storage.close().await;
}

/// The last statement of migration 0003, which writes the first lines.
fn first_lines_statement() -> String {
    let migration = MIGRATOR
        .iter()
        .find(|migration| migration.version == 3)
        .unwrap_or_else(|| panic!("no migration 3"));
    let sql: &str = migration.sql.as_ref();
    let start = sql
        .rfind("INSERT INTO change_log")
        .unwrap_or_else(|| panic!("migration 3 writes no history line"));
    sql[start..].to_owned()
}

/// An entry made on a nested account of alex's, its amount past what a float holds exactly, an
/// opening balance changed after every column no operation writes was filled by hand (the payee, the
/// memo and the import columns), one removed by another person than its last editor, a damaged entry
/// with a side on an account that is gone, and an entry on an account six parts deep, the most the
/// rules allow, with an owner planted on the category Salary, which may have none: the core's last
/// line of each, that owner in Salary's place, then the history emptied and the migration's own
/// statement run over the same tables, which writes the same lines but for the key.
///
/// Proves: SPEC decision 283: for an entry made, one edited and one removed, the last statement of migration 0003 run over the same tables gives the core's line letter for letter, who and when included, but for the key
#[tokio::test]
async fn the_core_and_the_update_write_the_same_document() {
    let (dir, storage, admin, alex) = book().await;
    let mut tx = begin(&storage, "the entries").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    exec(
        &mut tx,
        &[&format!(
            "UPDATE accounts SET owner_user_id = {alex} WHERE id = {salary}"
        )],
    )
    .await;
    let vault = account(&mut tx, admin, r#"Alex's "vault" \"#, savings).await;
    give(&mut tx, admin, vault, Some(alex)).await;
    post(
        &mut tx,
        alex,
        now(),
        "2026-03-01",
        &[(vault, PAST_A_FLOAT), (salary, -PAST_A_FLOAT)],
    )
    .await;
    let edited = open_balance(&mut tx, admin, now(), checking, "2025-12-31", 100).await;
    let removed = open_balance(&mut tx, admin, now(), cash, "2025-12-31", 300).await;
    exec(
        &mut tx,
        &[
            &format!("INSERT INTO imports (id, account_id, file_name, file_sha256, imported_by, imported_at) VALUES (1, 9, 'november.csv', '{0}', 1, '{NOW_TEXT}')", "2".repeat(64)),
            "INSERT INTO import_rows (id, import_id, row_index, raw, outcome) VALUES (5, 1, 0, '[]', 'linked_manual')",
            &format!("UPDATE transactions SET payee = 'The \"Market\"', memo = 'Two\\bags' WHERE id = {}", edited.id),
            &format!("UPDATE postings SET bank_date = '2026-01-02', import_row_id = 5, fingerprint = '{}', expects_mirror = 1 WHERE transaction_id = {} AND account_id = {checking}", "3".repeat(64), edited.id),
        ],
    )
    .await;
    edit(&mut tx, alex, later(), edited, "2025-12-30", 200).await;
    let again = edit(&mut tx, admin, after(60), removed, "2025-12-30", 400).await;
    transactions::remove_opening_balance(&mut tx, alex, later(), removed.id, again.version)
        .await
        .unwrap_or_else(|error| panic!("cannot remove the opening balance: {error}"));
    let damaged = insert_unlogged(
        &mut tx,
        "2026-01-05",
        "manual",
        false,
        NOW_TEXT,
        &[(cash, 100), (salary, -100)],
    )
    .await;
    let mut deepest = vault;
    for name in ["Shelf", "Box", "Tin"] {
        deepest = account(&mut tx, admin, name, deepest).await;
    }
    post(
        &mut tx,
        alex,
        now(),
        "2026-03-02",
        &[(deepest, 700), (salary, -700)],
    )
    .await;
    commit(tx, "the entries").await;
    corrupt(
        &dir.db_path(),
        true,
        &[&format!(
            "UPDATE postings SET account_id = 999 WHERE transaction_id = {damaged} AND amount = 100"
        )],
    )
    .await;

    let mut tx = begin(&storage, "the two statements").await;
    record_planted(&mut tx, TransactionId(damaged), How::Created).await;
    let core = last_lines(&mut tx).await;
    assert_eq!(
        core.iter()
            .map(|(id, version, how, by, at, _)| (*id, *version, how.as_str(), *by, at.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, 1, "created", 2, NOW_TEXT),
            (2, 2, "edited", 2, LATER_TEXT),
            (3, 3, "removed", 2, LATER_TEXT),
            (4, 1, "created", 1, NOW_TEXT),
            (5, 1, "created", 2, NOW_TEXT),
        ],
        "the core's last lines"
    );
    assert!(
        core[3]
            .5
            .contains(r#""account_id":999,"account_place":null"#),
        "the damaged entry's document: {}",
        core[3].5
    );
    assert!(
        core[0]
            .5
            .contains(r#"[{"name":"Income","owner":null},{"name":"Salary","owner":2}]"#),
        "the place of a category with an owner: {}",
        core[0].5
    );
    let filled = &lines(&mut tx, edited.id).await[1].document;
    assert_eq!(
        (filled.payee.as_str(), filled.memo.as_str()),
        ("The \"Market\"", "Two\\bags"),
        "the payee and the memo in the core's line"
    );
    let side = &filled.postings[1];
    assert_eq!(
        (
            side.bank_date,
            side.import_row_id,
            side.fingerprint.as_deref(),
            side.expects_mirror
        ),
        (
            Some(date("2026-01-02")),
            Some(5),
            Some("3".repeat(64).as_str()),
            true
        ),
        "the import columns in the core's line"
    );

    exec(&mut tx, &["DELETE FROM change_log"]).await;
    sqlx::query(AssertSqlSafe(first_lines_statement()))
        .execute(&mut *tx)
        .await
        .unwrap_or_else(|error| panic!("the migration's last statement failed: {error}"));
    let update = last_lines(&mut tx).await;
    assert_eq!(
        history(&mut tx).await.len(),
        update.len(),
        "the update's lines, one for each entry"
    );
    let expected: Vec<LastLine> = core
        .into_iter()
        .map(|(id, version, _, by, at, document)| {
            (id, version, String::from("at_update"), by, at, document)
        })
        .collect();
    assert_eq!(update, expected, "the update's lines against the core's");
    roll_back(tx, "the two statements").await;
    storage.close().await;
}

/// One step of the property: a write of an entry, or a change of an account between two writes.
#[derive(Clone, Debug)]
enum Step {
    Entry {
        from: Index,
        to: Index,
        minor: i64,
    },
    Opening {
        account: Index,
        natural: i64,
    },
    Edit {
        account: Index,
        day: u8,
        natural: i64,
    },
    SameAgain {
        account: Index,
    },
    Remove {
        account: Index,
        stale: bool,
    },
    Rename {
        account: Index,
        name: String,
    },
    Give {
        account: Index,
        person: Index,
    },
}

/// The accounts the steps write on: three under Assets, one under Liabilities.
const PLACES: [&str; 4] = [
    "Assets:Checking",
    "Assets:Savings",
    "Assets:Cash",
    "Liabilities:Credit Card",
];

/// An amount other than zero.
fn amount() -> impl Strategy<Value = i64> {
    prop_oneof![1_i64..=1_000_000, -1_000_000_i64..=-1]
}

/// One random step, the writes of opening balances most often.
fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        2 => (any::<Index>(), any::<Index>(), amount())
            .prop_map(|(from, to, minor)| Step::Entry { from, to, minor }),
        4 => (any::<Index>(), amount())
            .prop_map(|(account, natural)| Step::Opening { account, natural }),
        4 => (any::<Index>(), 1_u8..=28, amount())
            .prop_map(|(account, day, natural)| Step::Edit { account, day, natural }),
        1 => any::<Index>().prop_map(|account| Step::SameAgain { account }),
        2 => (any::<Index>(), any::<bool>())
            .prop_map(|(account, stale)| Step::Remove { account, stale }),
        1 => (any::<Index>(), "[A-Z][a-z\"\\\\]{1,4}")
            .prop_map(|(account, name)| Step::Rename { account, name }),
        1 => (any::<Index>(), any::<Index>())
            .prop_map(|(account, person)| Step::Give { account, person }),
    ]
}

/// What a step wrote: the entry and how; `None` when it wrote none.
type Wrote = Option<(TransactionId, How)>;

/// The outcome of an opening balance's write: what it wrote, nothing for a refusal of the core's; a
/// failure of the database fails the case.
fn outcome(
    done: Result<TransactionId, OpeningBalanceError>,
    how: How,
    step: &Step,
) -> Result<Wrote, TestCaseError> {
    match done {
        Ok(id) => Ok(Some((id, how))),
        Err(OpeningBalanceError::Database(error)) => Err(TestCaseError::fail(format!(
            "{step:?} failed in the database: {error}"
        ))),
        Err(_) => Ok(None),
    }
}

/// Does `step` by `by` at `at`.
async fn take(
    tx: &mut WriteTransaction,
    step: &Step,
    accounts: &[AccountId],
    people: &[UserId],
    (by, at): (UserId, Timestamp),
) -> Result<Wrote, TestCaseError> {
    let pick = |index: &Index| accounts[index.index(accounts.len())];
    let account = match step {
        Step::Entry { from, to, minor } => {
            let new = new_transaction("2026-02-01", &[(pick(from), *minor), (pick(to), -*minor)]);
            return match transactions::create_transaction(tx, by, at, &new).await {
                Ok(made) => Ok(Some((made.id, How::Created))),
                Err(error) => Err(TestCaseError::fail(format!("{step:?} failed: {error}"))),
            };
        }
        Step::Opening { account, .. }
        | Step::Edit { account, .. }
        | Step::SameAgain { account }
        | Step::Remove { account, .. }
        | Step::Rename { account, .. }
        | Step::Give { account, .. } => pick(account),
    };
    let live = transactions::opening_balance(tx, account)
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot read an opening balance: {error}")))?;
    match (step, live) {
        (Step::Opening { natural, .. }, _) => {
            let new = NewOpeningBalance {
                account,
                date: date("2026-01-01"),
                amount: money(*natural),
            };
            let done = transactions::create_opening_balance(tx, by, at, today(), &new).await;
            outcome(done.map(|made| made.id), How::Created, step)
        }
        (Step::Edit { day, natural, .. }, Some(saved)) => {
            let on = format!("2026-01-{day:02}");
            let same = date(&on) == saved.date && money(*natural) == saved.amount;
            let done = try_edit(tx, by, at, saved, &on, *natural).await;
            let wrote = outcome(done.map(|entry| entry.id), How::Edited, step)?;
            Ok(wrote.filter(|_| !same))
        }
        (Step::SameAgain { .. }, Some(saved)) => {
            let done = try_edit(
                tx,
                by,
                at,
                saved,
                &saved.date.to_string(),
                saved.amount.minor(),
            )
            .await;
            outcome(done.map(|entry| entry.id), How::Edited, step).map(|_| None)
        }
        (Step::Remove { stale, .. }, Some(saved)) => {
            let version = saved.version + i64::from(*stale);
            let done = transactions::remove_opening_balance(tx, by, at, saved.id, version).await;
            outcome(done.map(|entry| entry.id), How::Removed, step)
        }
        (Step::Rename { name, .. }, _) => {
            // A name another account has is refused, which is as good: no entry is written.
            let _ = accounts::rename_account(tx, by, at, account, name).await;
            Ok(None)
        }
        (Step::Give { person, .. }, _) => {
            // A person who has an account of that name there already is refused (SPEC decision 288),
            // which is as good: no entry is written.
            let person = people[person.index(people.len())];
            match accounts::set_owner(tx, by, at, account, Some(person)).await {
                Ok(_) | Err(AccountError::NameTaken { .. }) => Ok(None),
                Err(error) => Err(TestCaseError::fail(format!("{step:?} failed: {error}"))),
            }
        }
        (_, None) => Ok(None),
        (Step::Entry { .. }, Some(_)) => unreachable!("an entry was written above"),
    }
}

/// Takes `steps`, each in a transaction of its own, kept or rolled back, by one person and then the
/// other, a minute apart; then the check passes and every entry's lines are exactly the writes that
/// were kept: numbered 1 to its version, each with its how, who and when and the entry as it stood.
async fn every_write_is_logged(steps: &[(Step, bool)]) -> Result<(), TestCaseError> {
    let (_dir, storage, admin, alex) = book().await;
    let people = [admin, alex];
    let mut conn = reader(&storage).await;
    let mut places = Vec::new();
    for name in PLACES {
        places.push(account_named(&mut conn, name).await);
    }
    let mut kept: BTreeMap<TransactionId, Vec<(How, UserId, Timestamp, Transaction)>> =
        BTreeMap::new();
    for ((step, keep), minute) in steps.iter().zip(1_i64..) {
        let by = people[usize::from(minute % 2 == 0)];
        let at = after(minute * 60);
        let mut tx = begin(&storage, "a step").await;
        let wrote = take(&mut tx, step, &places, &people, (by, at)).await?;
        if !keep {
            roll_back(tx, "a step").await;
            continue;
        }
        if let Some((id, how)) = wrote {
            let stored = entry(&mut tx, id).await;
            kept.entry(id).or_default().push((how, by, at, stored));
        }
        commit(tx, "a step").await;
    }

    let report = check_report(&storage).await;
    prop_assert!(report.is_sound(), "check: {:?}", report.violations());
    let mut count = 0;
    for (id, writes) in &kept {
        let lines = lines(&mut conn, *id).await;
        prop_assert_eq!(
            lines.iter().map(|line| line.version).collect::<Vec<_>>(),
            (1..=entry(&mut conn, *id).await.version).collect::<Vec<_>>(),
            "the versions of entry {}",
            id
        );
        let found: Vec<(How, UserId, Timestamp, Transaction)> = lines
            .iter()
            .map(|line| {
                (
                    line.how,
                    line.changed_by,
                    line.changed_at,
                    line.document.transaction(),
                )
            })
            .collect();
        prop_assert_eq!(&found, writes, "the lines of entry {}", id);
        count += lines.len();
    }
    prop_assert_eq!(
        history(&mut conn).await.len(),
        count,
        "the lines of the whole history"
    );
    drop(conn);
    storage.close().await;
    Ok(())
}

proptest! {
    #![proptest_config(test_support::proptest_config(file!()))]

    /// Random runs of the core's writes, some refused, some changing nothing and some rolled back,
    /// with accounts renamed and handed over between them: the check passes and each entry's lines
    /// are its versions from 1 on, no more and no fewer, each the entry as that write left it.
    ///
    /// Proves: INV-29, SPEC decision 283, as a property over generated books: after any run of the core's writes the check passes and the lines of every entry number its versions 1 to n
    #[test]
    fn every_run_of_writes_is_logged_version_by_version(
        steps in prop::collection::vec((step(), prop::bool::weighted(0.85)), 1..=16)
    ) {
        block_on(every_write_is_logged(&steps))?;
    }
}
