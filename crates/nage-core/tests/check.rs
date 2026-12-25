//! `nage check`'s core (SPEC 5.2, W15, 10.3's check row, decision 97): "not initialized" on a
//! fresh database, nothing on a sound chart, and one corruption per Check-marked invariant and
//! per query, planted with unchecked SQL, either through the storage's write transaction (the
//! transactions and postings the schema accepts, and one uncommitted rename) or through one
//! plain SQLite connection of the test's own (foreign keys on, except for a dangling reference;
//! check constraints ignored or a trigger dropped where the schema would refuse the corruption;
//! decision 98), and the foreign-key line. The sound transactions beside the corruptions are
//! written by `create_transaction` and `create_opening_balance` (decision 104); the deleted
//! ones are still planted, until the soft delete of milestone 4 slice 2. A planted entry has its
//! history line, unless the missing line is what a test proves (decision 284).

mod common;

use nage_core::accounts::{AccountError, AccountId, NewAccount, create_account, resolve};
use nage_core::check::{self, Invariant, Outcome, Violation};
use nage_core::full_name;
use nage_core::storage::{Storage, StorageOptions, WriteTransaction};
use nage_core::test_support::{fixture_copy, migrate, open_migrated};
use nage_core::transactions::{
    OpeningBalanceEdit, TransactionId, edit_opening_balance, remove_opening_balance,
};
use nage_core::users::UserId;

use common::{
    LATER_TEXT, NOW_TEXT, account_named, begin, check_report, commit, corrupt, exec,
    insert_transaction, insert_unlogged, labels, later, member, money, now, open_balance, post,
    raw_connection, reader, seeded, today,
};

/// Asserts that `report` holds exactly the labels `expected`, in order, and that each detail
/// holds its `needle`.
#[track_caller]
fn assert_violations(report: &check::Report, expected: &[(&str, &str)]) {
    let found: Vec<(&str, &str)> = report
        .violations()
        .iter()
        .map(|violation| (violation.label(), violation.detail.as_str()))
        .collect();
    assert_eq!(
        labels(report),
        expected.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
        "the labels of {found:?}"
    );
    for ((label, needle), violation) in expected.iter().zip(report.violations()) {
        assert!(
            violation.detail.contains(needle),
            "{label}'s detail does not hold {needle:?}: {}",
            violation.detail
        );
    }
}

/// A fresh, migrated database has no book row: the report is `NotInitialized`, knows eleven
/// invariants, holds no violation and counts as sound (the binary words it, decision 157).
///
/// Proves: SPEC 5.2 ("not initialized" on a database with no book row), decision 97.
#[tokio::test]
async fn a_fresh_database_is_not_initialized() {
    let (_dir, storage) = open_migrated().await;
    let report = check_report(&storage).await;
    assert_eq!(report.outcome, Outcome::NotInitialized);
    assert_eq!(report.invariants, 11);
    assert!(report.violations().is_empty());
    assert!(report.is_sound());
    storage.close().await;
}

/// The standard setup, with and without the starter chart, passes every invariant: the outcome
/// is `Checked` with no violation, the report counts as sound and knows eleven invariants; the run
/// also works inside a write transaction, where it sees that transaction's own rows.
///
/// Proves: W15 (check over a sound book), INV-8, INV-11 (the system accounts as setup writes
/// them), decision 97.
#[tokio::test]
async fn a_sound_chart_reports_nothing() {
    for starter_chart in [true, false] {
        let (_dir, storage, _initialized) = seeded(starter_chart).await;
        let report = check_report(&storage).await;
        assert_eq!(
            report.outcome,
            Outcome::Checked {
                violations: Vec::new()
            },
            "starter chart {starter_chart}"
        );
        assert!(report.is_sound());
        assert_eq!(report.invariants, 11);
        let mut tx = begin(&storage, "an uncommitted corruption").await;
        sqlx::query("UPDATE accounts SET name = 'Food:Fruit', name_folded = 'food:fruit' WHERE system_key = 'uncategorized'")
            .execute(&mut *tx)
            .await
            .unwrap_or_else(|error| panic!("cannot rename inside the transaction: {error}"));
        let inside = check::run(&mut tx)
            .await
            .unwrap_or_else(|error| panic!("check inside a write transaction failed: {error}"));
        assert_eq!(
            labels(&inside),
            ["INV-10"],
            "the run sees the transaction's own rows"
        );
        common::roll_back(tx, "an uncommitted corruption").await;
        storage.close().await;
    }
}

/// INV-1: a transaction whose postings do not sum to zero is reported with its id and what its
/// postings sum to, live or deleted; a transaction whose postings are all removed sums to zero and is INV-2's alone
/// (fewer than two postings); the sum of a live unbalanced transaction also breaks INV-4, a
/// deleted one does not.
///
/// Proves: INV-1 (Check half), INV-2 (Check half: a transaction without postings), INV-4
/// (Check half), decision 97.
#[tokio::test]
async fn inv1_and_inv4_find_unbalanced_transactions() {
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "unbalanced").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let live = insert_transaction(
        &mut tx,
        "2026-01-01",
        "manual",
        false,
        NOW_TEXT,
        &[(checking, 100), (salary, -50)],
    )
    .await;
    let deleted = insert_transaction(
        &mut tx,
        "2026-01-02",
        "manual",
        true,
        NOW_TEXT,
        &[(checking, 7), (salary, -70)],
    )
    .await;
    let balanced = post(
        &mut tx,
        admin,
        now(),
        "2026-01-03",
        &[(checking, 10), (salary, -10)],
    )
    .await
    .id;
    commit(tx, "unbalanced").await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            (
                "INV-1",
                &format!("transaction {live}: its postings sum to 50, not 0"),
            ),
            (
                "INV-1",
                &format!("transaction {deleted}: its postings sum to -63, not 0"),
            ),
            ("INV-4", "50"),
        ],
    );
    assert!(
        !report.violations().iter().any(|violation| violation
            .detail
            .contains(&format!("transaction {balanced}"))),
        "the balanced transaction is reported"
    );
    assert_eq!(report.violations().len(), 3);
    corrupt(
        &dir.db_path(),
        false,
        &[&format!(
            "DELETE FROM postings WHERE transaction_id = {deleted}"
        )],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-1", &format!("transaction {live}")),
            ("INV-2", &format!("transaction {deleted}")),
            ("INV-4", "50"),
        ],
    );
    storage.close().await;
}

/// INV-2: a transaction with one posting and a posting with amount zero (planted with the
/// check constraints ignored) are reported; the transaction is a live opening balance, so INV-13
/// reports it too, by its one posting, not 2.
///
/// Proves: INV-2 (Check half), INV-13 (Check half: an opening balance with one posting), decision 97.
#[tokio::test]
async fn inv2_finds_too_few_postings_and_zero_amounts() {
    let (dir, storage, _initialized) = seeded(true).await;
    let mut tx = begin(&storage, "shape").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let lone = insert_transaction(
        &mut tx,
        "2026-01-01",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(checking, 5)],
    )
    .await;
    commit(tx, "shape").await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            "PRAGMA ignore_check_constraints = ON",
            &format!("UPDATE postings SET amount = 0 WHERE transaction_id = {lone}"),
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-2", &format!("transaction {lone} has 1 posting")),
            ("INV-2", "amount 0"),
            (
                "INV-13",
                &format!("transaction {lone}: an opening balance has 1 posting(s), not 2"),
            ),
        ],
    );
    storage.close().await;
}

/// INV-8: a deleted root (four left; also a missing key for INV-11), a sixth root, a root
/// without its kind's key (also INV-11), and a posting on a root are each reported.
///
/// Proves: INV-8 (Check half), INV-11 (Check half: a missing key), decision 97.
#[tokio::test]
async fn inv8_finds_wrong_roots_and_postings_on_roots() {
    let (dir, storage, _initialized) = seeded(false).await;
    corrupt(
        &dir.db_path(),
        false,
        &["DELETE FROM accounts WHERE system_key = 'income'"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-8", "4 roots"),
            ("INV-8", "no root of kind income"),
            ("INV-11", "the system account income is missing"),
        ],
    );
    storage.close().await;

    let (dir, storage, _initialized) = seeded(false).await;
    corrupt(
        &dir.db_path(),
        false,
        &[&format!(
            "INSERT INTO accounts (name, name_folded, parent_id, kind, system_key, owner_user_id, is_balance_only, archived_at, created_by, created_at, updated_by, updated_at) VALUES ('Stray', 'stray', NULL, 'asset', NULL, NULL, 0, NULL, 1, '{NOW_TEXT}', 1, '{NOW_TEXT}')"
        )],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[("INV-8", "6 roots"), ("INV-8", "Stray")]);
    storage.close().await;

    let (dir, storage, _initialized) = seeded(false).await;
    corrupt(
        &dir.db_path(),
        false,
        &["UPDATE accounts SET system_key = NULL WHERE system_key = 'assets'"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-8", "(Assets) has no system key, not the key assets"),
            ("INV-11", "the system account assets is missing"),
        ],
    );
    storage.close().await;

    let (_dir, storage, _initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a posting on a root").await;
    let assets = account_named(&mut tx, "Assets").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let on_root = insert_transaction(
        &mut tx,
        "2026-01-01",
        "manual",
        false,
        NOW_TEXT,
        &[(assets, 100), (salary, -100)],
    )
    .await;
    commit(tx, "a posting on a root").await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[("INV-8", &format!("transaction {on_root}"))]);
    storage.close().await;
}

/// INV-9: a child whose kind differs from its parent's (planted after dropping the kind
/// triggers), a chain seven and eight segments deep, each named by its full path from the root
/// down and its depth, and a cycle of two accounts that never reaches a root are each reported,
/// a cycle's account named by eight names going round it.
///
/// Proves: INV-9 (Check half), decision 97 (an account is named with its full name).
#[tokio::test]
async fn inv9_finds_kind_mismatches_depth_and_cycles() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            "DROP TRIGGER accounts_kind_matches_parent_on_insert",
            "DROP TRIGGER accounts_kind_matches_parent_on_move",
            "DROP TRIGGER accounts_kind_never_changes",
            "UPDATE accounts SET kind = 'income' WHERE name = 'Groceries'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[("INV-9", "Groceries")]);
    storage.close().await;

    let (dir, storage, _initialized) = seeded(true).await;
    let mut statements = Vec::new();
    let mut parent = String::from("(SELECT id FROM accounts WHERE name = 'Groceries')");
    for name in ["Three", "Four", "Five", "Six", "Seven", "Eight"] {
        statements.push(format!(
            "INSERT INTO accounts (name, name_folded, parent_id, kind, system_key, owner_user_id, is_balance_only, archived_at, created_by, created_at, updated_by, updated_at) VALUES ('{name}', '{}', {parent}, 'expense', NULL, NULL, 0, NULL, 1, '{NOW_TEXT}', 1, '{NOW_TEXT}')",
            name.to_lowercase()
        ));
        parent = format!("(SELECT id FROM accounts WHERE name = '{name}')");
    }
    let statements: Vec<&str> = statements.iter().map(String::as_str).collect();
    corrupt(&dir.db_path(), false, &statements).await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[("INV-9", "Seven"), ("INV-9", "Eight")]);
    assert!(
        report.violations()[0].detail.contains("depth 7"),
        "the detail does not name the depth: {}",
        report.violations()[0].detail
    );
    assert!(
        report.violations()[0]
            .detail
            .contains("(Expenses:Groceries:Three:Four:Five:Six:Seven)"),
        "the detail does not name the full path from the root down: {}",
        report.violations()[0].detail
    );
    assert!(
        report.violations()[1]
            .detail
            .ends_with("(Expenses:Groceries:Three:Four:Five:Six:Seven:Eight): depth 8 exceeds 6"),
        "an account eight segments deep is not reported by its depth: {}",
        report.violations()[1].detail
    );
    storage.close().await;

    let (dir, storage, _initialized) = seeded(true).await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE name = 'Dining') WHERE name = 'Groceries'",
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE name = 'Groceries') WHERE name = 'Dining'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[("INV-9", "Groceries"), ("INV-9", "Dining")]);
    assert!(
        report
            .violations()
            .iter()
            .all(|violation| violation.detail.contains("no root")),
        "a cycle's detail does not say that no root is reached: {:?}",
        report.violations()
    );
    // The name of an account in a cycle stops a few steps past the depth limit: eight names,
    // going round the cycle, never more.
    for violation in report.violations() {
        let path = violation
            .detail
            .split_once(" (")
            .and_then(|(_, rest)| rest.split_once("): "))
            .map_or("", |(path, _)| path);
        assert_eq!(
            path.split(':').count(),
            8,
            "the names of a cycle's account: {}",
            violation.detail
        );
    }
    storage.close().await;
}

/// INV-10: a name with a colon, a name whose colon shows only after NFKC (a fullwidth colon,
/// its stored fold the fold recomputed now, so that the colon line alone reports it), a stored
/// fold that differs from the fold recomputed now, and two siblings whose recomputed folds
/// collide (their stored folds planted apart) are each reported; two roots whose recomputed
/// folds collide are reported by a collision line of their own, beside the stale fold that the
/// roots' unique index forces on one of them.
///
/// Proves: INV-10 (Check half), decision 95 (the fold recomputed), decision 97.
#[tokio::test]
async fn inv10_finds_colons_stale_folds_and_colliding_names() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            "UPDATE accounts SET name = 'Food:Fruit', name_folded = 'food:fruit' WHERE name = 'Groceries'",
            "UPDATE accounts SET name_folded = 'stale' WHERE name = 'Dining'",
            "UPDATE accounts SET name = 'HOUSING', name_folded = 'housing-2' WHERE name = 'Utilities'",
            "UPDATE accounts SET name = 'Fees\u{FF1A}Bank', name_folded = 'fees:bank' \
             WHERE name = 'Fees'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-10", "Food:Fruit"),
            ("INV-10", "Dining"),
            ("INV-10", "HOUSING"),
            ("INV-10", "Fees\u{FF1A}Bank"),
            ("INV-10", "Housing"),
        ],
    );
    assert!(
        report.violations()[1].detail.contains("stale"),
        "the stale fold is not named: {}",
        report.violations()[1].detail
    );
    assert!(
        report.violations()[3]
            .detail
            .contains("has a colon in its name"),
        "the fullwidth colon is not reported as a colon: {}",
        report.violations()[3].detail
    );
    storage.close().await;

    let (dir, storage, _initialized) = seeded(false).await;
    corrupt(&dir.db_path(), false, &["UPDATE accounts SET name = 'INCOME', name_folded = 'income-2' WHERE system_key = 'expenses'"]).await;
    let report = check_report(&storage).await;
    assert!(
        labels(&report).contains(&"INV-10"),
        "two roots folding alike are not reported: {:?}",
        report.violations()
    );
    assert!(
        report
            .violations()
            .iter()
            .any(|violation| violation.label() == "INV-10"
                && violation.detail.contains("fold alike")
                && violation.detail.contains("INCOME")),
        "the two roots folding alike have no collision line: {:?}",
        report.violations()
    );
    storage.close().await;
}

/// Creates `name` under `parent` for `owner` (`None` is joint) by `by`.
async fn create(
    tx: &mut WriteTransaction,
    by: UserId,
    name: &str,
    parent: AccountId,
    owner: Option<UserId>,
) -> AccountId {
    let new = NewAccount {
        name: String::from(name),
        parent,
        owner,
    };
    create_account(tx, by, now(), &new)
        .await
        .unwrap_or_else(|error| panic!("cannot create {name}: {error}"))
        .id
}

/// INV-10 by owner: in books whose accounts are given one name by hand, two of sam's are reported in
/// one line with sam in each member and so are three, two joint ones, one of them archived, in the
/// line as it always was, and sam's beside alex's or beside a joint one not at all. Two accounts under Equity, one with an owner by hand, two
/// categories, each with another person by hand, a built-in account with an owner by hand beside its
/// namesake, and the section Assets with one beside a section renamed to it are judged as having
/// none, their lines still writing the person stored.
///
/// Proves: INV-10 (Check half), SPEC decisions 288 and 289: of pairs planted in one place, two of one person are reported in one line with each member's person, two joint ones in the line as before, letter for letter, and two people's or a person's beside a joint one are not reported; a category and an account under Equity that a damaged book has given an owner are judged as having none and reported beside their namesakes
#[tokio::test]
async fn inv10_is_judged_by_owner_and_names_each_person() {
    let (dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "accounts to be named alike").await;
    let sam = member(&mut tx, admin, "sam").await;
    let alex = member(&mut tx, admin, "alex").await;
    let assets = account_named(&mut tx, "Assets").await;
    let equity = account_named(&mut tx, "Equity").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let liabilities = account_named(&mut tx, "Liabilities").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let sams = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    let sams_second = create(&mut tx, admin, "One", assets, Some(sam)).await;
    let joint = create(&mut tx, admin, "Kitty", assets, None).await;
    let joint_second = create(&mut tx, admin, "Two", assets, None).await;
    // Beside the pairs, one of another owner each, and two people's of one name.
    create(&mut tx, admin, "Chequing", assets, Some(alex)).await;
    create(&mut tx, admin, "Chequing", assets, None).await;
    create(&mut tx, admin, "Kitty", assets, Some(sam)).await;
    let reserve = create(&mut tx, admin, "Reserve", equity, None).await;
    let reserve_second = create(&mut tx, admin, "Three", equity, None).await;
    let built_in_twin = create(&mut tx, admin, "Four", equity, None).await;
    let food = create(&mut tx, admin, "Food", expenses, None).await;
    let food_second = create(&mut tx, admin, "Five", expenses, None).await;
    let jar = create(&mut tx, admin, "Jar", assets, Some(sam)).await;
    let jar_second = create(&mut tx, admin, "Six", assets, Some(sam)).await;
    let jar_third = create(&mut tx, admin, "Seven", assets, Some(sam)).await;
    commit(tx, "accounts to be named alike").await;
    assert_eq!(printed(&check_report(&storage).await), [""; 0], "as made");
    let named = |id: AccountId, name: &str| {
        format!(
            "UPDATE accounts SET name = '{name}', name_folded = '{}' WHERE id = {id}",
            name.to_lowercase()
        )
    };
    let owned = |id: AccountId, owner: UserId| {
        format!("UPDATE accounts SET owner_user_id = {owner} WHERE id = {id}")
    };
    let statements = [
        String::from("DROP INDEX accounts_parent_owner_name_folded"),
        String::from("DROP INDEX accounts_parent_name_folded_joint"),
        named(sams_second, "chequing"),
        named(jar_second, "jar"),
        named(jar_third, "JAR"),
        named(joint_second, "KITTY"),
        format!("UPDATE accounts SET archived_at = '{LATER_TEXT}' WHERE id = {joint_second}"),
        named(reserve_second, "reserve"),
        owned(reserve_second, alex),
        named(built_in_twin, "opening balances"),
        owned(opening, sam),
        named(food_second, "FOOD"),
        owned(food, sam),
        owned(food_second, alex),
    ];
    let statements: Vec<&str> = statements.iter().map(String::as_str).collect();
    corrupt(&dir.db_path(), false, &statements).await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        [
            format!(
                "INV-10 accounts {sams} (Chequing · sam) and {sams_second} (chequing · sam) fold alike as \"chequing\""
            ),
            format!(
                "INV-10 accounts {jar} (Jar · sam) and {jar_second} (jar · sam) and {jar_third} (JAR · sam) fold alike as \"jar\""
            ),
            format!(
                "INV-10 accounts {joint} (Kitty) and {joint_second} (KITTY) fold alike as \"kitty\""
            ),
            format!(
                "INV-10 accounts {opening} (Opening Balances · sam) and {built_in_twin} (opening balances) fold alike as \"opening balances\""
            ),
            format!(
                "INV-10 accounts {reserve} (Reserve) and {reserve_second} (reserve · alex) fold alike as \"reserve\""
            ),
            format!(
                "INV-10 accounts {food} (Food · sam) and {food_second} (FOOD · alex) fold alike as \"food\""
            ),
        ]
    );

    // The two sections whose accounts may have an owner are built in and have none themselves. The
    // stored fold, which the index of the roots compares, stays another.
    corrupt(
        &dir.db_path(),
        false,
        &[
            &owned(assets, sam),
            &format!(
                "UPDATE accounts SET name = 'ASSETS', name_folded = 'assets-2' WHERE id = {liabilities}"
            ),
        ],
    )
    .await;
    let alike = format!(
        "INV-10 accounts {assets} (Assets · sam) and {liabilities} (ASSETS) fold alike as \"assets\""
    );
    let lines = printed(&check_report(&storage).await);
    assert!(lines.contains(&alike), "no line `{alike}` in {lines:?}");
    storage.close().await;
}

/// A fault of each rule that names an account by its full name, planted on sam's Coins inside
/// alex's Wallet: a kind other than its parent's (INV-9), a stale fold and a colon (INV-10), an
/// archive with a balance, before a later entry, and of the account that holds it (INV-12), a second
/// opening balance (INV-13) and a last change by nobody (INV-26). Each line, whole, has both persons.
///
/// Proves: SPEC decision 289: a planted fault of INV-9, INV-10, INV-12, INV-13 and INV-26 on a person's account inside another person's each names it by its full name with both persons, letter for letter
#[tokio::test]
async fn a_line_that_names_an_account_writes_each_parts_person() {
    let (dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "sam's Coins inside alex's Wallet").await;
    let sam = member(&mut tx, admin, "sam").await;
    let alex = member(&mut tx, admin, "alex").await;
    let assets = account_named(&mut tx, "Assets").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(alex)).await;
    let coins = create(&mut tx, admin, "Coins", wallet, Some(sam)).await;
    let first = open_balance(&mut tx, admin, later(), coins, "2025-12-31", 500).await;
    assert_eq!(first.id, TransactionId(1), "the entry's number");
    commit(tx, "sam's Coins inside alex's Wallet").await;
    assert_eq!(printed(&check_report(&storage).await), [""; 0], "as made");

    let full = "Assets:Wallet · alex:Coins · sam";
    let set = |id: AccountId, what: &str| format!("UPDATE accounts SET {what} WHERE id = {id}");
    for (plant, mend, lines) in [
        (
            set(coins, "kind = 'liability'"),
            set(coins, "kind = 'asset'"),
            vec![format!(
                "INV-9 account {coins} ({full}): kind liability differs from its parent's asset"
            )],
        ),
        (
            set(coins, "name_folded = 'stale'"),
            set(coins, "name_folded = 'coins'"),
            vec![format!(
                "INV-10 account {coins} ({full}): the stored fold \"stale\" differs from \"coins\""
            )],
        ),
        (
            set(coins, "name = 'Co:ins', name_folded = 'co:ins'"),
            set(coins, "name = 'Coins', name_folded = 'coins'"),
            vec![format!(
                "INV-10 account {coins} (Assets:Wallet · alex:Co:ins · sam) has a colon in its name"
            )],
        ),
        (
            set(coins, &format!("archived_at = '{NOW_TEXT}'")),
            set(coins, "archived_at = NULL"),
            vec![
                format!("INV-12 account {coins} ({full}) is archived with a live balance of 500"),
                format!(
                    "INV-12 transaction 1 touches account {coins} ({full}) and was created at {LATER_TEXT}, after its archive at {NOW_TEXT}"
                ),
            ],
        ),
        (
            set(wallet, &format!("archived_at = '{NOW_TEXT}'")),
            set(wallet, "archived_at = NULL"),
            vec![format!(
                "INV-12 account {coins} ({full}) is live under an archived parent"
            )],
        ),
        (
            set(coins, "updated_by = 99"),
            set(coins, "updated_by = 1"),
            vec![
                format!(
                    "INV-26 account {coins} ({full}): created_by 1 or updated_by 99 names no user"
                ),
                format!("FK accounts row {coins} references a missing users row"),
            ],
        ),
    ] {
        let mut statements = vec!["DROP TRIGGER IF EXISTS accounts_kind_never_changes"];
        statements.push(&plant);
        corrupt(&dir.db_path(), true, &statements).await;
        assert_eq!(printed(&check_report(&storage).await), lines, "`{plant}`");
        corrupt(&dir.db_path(), true, &[&mend]).await;
    }

    let mut tx = begin(&storage, "a second opening balance").await;
    let second = insert_transaction(
        &mut tx,
        "2025-12-30",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(coins, 1), (opening, -1)],
    )
    .await;
    commit(tx, "a second opening balance").await;
    assert_eq!(
        printed(&check_report(&storage).await),
        [format!(
            "INV-13 transaction {second}: a second opening balance for account {coins} ({full})"
        )]
    );
    storage.close().await;
}

/// An owner whose row was deleted by hand: the line that names the account writes the word user and
/// the number after the dot, INV-10's line for two of them too, which leaves out the joint one of
/// the same name, and the check goes on to SQLite's foreign-key lines. The full name read from the
/// chart has the same words, and the two stand after the joint one, though it was made last.
///
/// Proves: SPEC decision 289: in a damaged book a line names an account whose owner's row is gone with user and the number after the dot, and the check still runs to its foreign-key lines
#[tokio::test]
async fn an_owner_whose_row_is_missing_is_written_by_number() {
    let (dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "an owner to delete").await;
    let sam = member(&mut tx, admin, "sam").await;
    let assets = account_named(&mut tx, "Assets").await;
    let first = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    let second = create(&mut tx, admin, "Savings", assets, Some(sam)).await;
    create(&mut tx, admin, "Chequing", assets, None).await;
    commit(tx, "an owner to delete").await;
    corrupt(
        &dir.db_path(),
        true,
        &[
            &format!("DELETE FROM users WHERE id = {sam}"),
            &format!("UPDATE accounts SET name = 'chequing' WHERE id = {second}"),
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        [
            format!(
                "INV-10 account {second} (Assets:chequing · user {sam}): the stored fold \"savings\" differs from \"chequing\""
            ),
            format!(
                "INV-10 accounts {first} (Chequing · user {sam}) and {second} (chequing · user {sam}) fold alike as \"chequing\""
            ),
            format!("FK accounts row {first} references a missing users row"),
            format!("FK accounts row {second} references a missing users row"),
        ]
    );
    let mut conn = reader(&storage).await;
    let written = full_name::of(&mut conn, first)
        .await
        .unwrap_or_else(|error| panic!("cannot name account {first}: {error}"));
    assert_eq!(written, format!("Assets:Chequing · user {sam}"));
    match resolve(&mut conn, "Assets:Chequing").await {
        Err(AccountError::NameShared { candidates, .. }) => assert_eq!(
            candidates,
            [
                String::from("Assets:Chequing · Joint"),
                format!("Assets:Chequing · user {sam}"),
                format!("Assets:chequing · user {sam}"),
            ],
            "the joint one first, though it was made last"
        ),
        other => panic!("Assets:Chequing was not refused as shared: {other:?}"),
    }
    drop(conn);
    storage.close().await;
}

/// INV-11: an archived system account, a system account under a parent other than its root,
/// a renamed root, and a deleted system account are each reported.
///
/// Proves: INV-11 (Check half), decision 97.
#[tokio::test]
async fn inv11_finds_archived_moved_renamed_and_missing_system_accounts() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            &format!("UPDATE accounts SET archived_at = '{LATER_TEXT}' WHERE system_key = 'valuation_changes'"),
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE name = 'Groceries') WHERE system_key = 'uncategorized'",
            "UPDATE accounts SET name = 'Spending', name_folded = 'spending' WHERE system_key = 'expenses'",
            "DELETE FROM accounts WHERE system_key = 'opening_balances'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-11", "expenses"),
            ("INV-11", "the system account opening_balances is missing"),
            ("INV-11", "valuation_changes"),
            ("INV-11", "uncategorized"),
        ],
    );
    assert!(
        report.violations()[0].detail.contains("Spending"),
        "the renamed root's name is not shown: {}",
        report.violations()[0].detail
    );
    storage.close().await;
}

/// INV-12: an archived account under Assets whose live postings do not sum to zero, a live child
/// of an archived parent, and a transaction created later than the archive instant that touches
/// the archived account are each reported, a deleted such transaction too, whose posting stays
/// out of the archived account's live balance; a transaction created in the same second as the
/// archive is not, and neither is an archived category whose live postings do not sum to zero
/// (INV-12 as milestone 3 slice 0 narrows it).
///
/// Proves: INV-12 (Check half: the balance over live postings under Assets and Liabilities
/// only, the later touch live or deleted), decision 97 (the same second passes).
#[tokio::test]
async fn inv12_finds_broken_archives() {
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "archives").await;
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    let fees = account_named(&mut tx, "Expenses:Fees").await;
    let travel = account_named(&mut tx, "Expenses:Travel").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let unbalanced_archive = post(
        &mut tx,
        admin,
        now(),
        "2026-01-01",
        &[(gifts, 2_500), (savings, -2_500)],
    )
    .await
    .id;
    let same_second = post(
        &mut tx,
        admin,
        now(),
        "2026-01-02",
        &[(fees, 100), (checking, -100)],
    )
    .await
    .id;
    let later_touch = post(
        &mut tx,
        admin,
        later(),
        "2026-01-03",
        &[(fees, -100), (checking, 100)],
    )
    .await
    .id;
    let deleted_touch = insert_transaction(
        &mut tx,
        "2026-01-04",
        "manual",
        true,
        LATER_TEXT,
        &[(travel, 300), (checking, -300)],
    )
    .await;
    commit(tx, "archives").await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            &format!("UPDATE accounts SET archived_at = '{NOW_TEXT}' WHERE id IN ({}, {}, {}, {})", gifts.0, fees.0, travel.0, savings.0),
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE name = 'Travel') WHERE name = 'Dining'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-12", "Savings"),
            ("INV-12", "Dining"),
            ("INV-12", &format!("transaction {later_touch}")),
            ("INV-12", &format!("transaction {deleted_touch} touches")),
        ],
    );
    assert!(
        report.violations()[3].detail.contains("Travel"),
        "the deleted transaction's line does not name the archived account: {}",
        report.violations()[3].detail
    );
    assert!(
        !report
            .violations()
            .iter()
            .any(|violation| violation.detail.contains("Travel")
                && violation.detail.contains("live balance")),
        "a deleted transaction's posting counts in the archived account's balance: {:?}",
        report.violations()
    );
    assert!(
        !report.violations().iter().any(|violation| violation
            .detail
            .contains(&format!("transaction {same_second}"))),
        "a transaction created in the same second as the archive is reported"
    );
    assert!(
        !report.violations().iter().any(|violation| violation
            .detail
            .contains(&format!("transaction {unbalanced_archive}"))),
        "the balance violation names the transaction instead of the account"
    );
    assert!(
        !report
            .violations()
            .iter()
            .any(|violation| violation.detail.contains("Gifts")),
        "an archived category is reported for its sum: {:?}",
        report.violations()
    );
    storage.close().await;
}

/// INV-12 as milestone 3 slice 0 narrows it: an archived account under Assets and one under
/// Liabilities whose live postings do not sum to zero, their archive planted, are each reported
/// with what their postings sum to.
///
/// Proves: INV-12 Check half as narrowed: a planted archived account under Assets, and one under Liabilities, whose live entries do not sum to zero are still reported
#[tokio::test]
async fn check_reports_an_archived_asset_account_not_at_zero() {
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "accounts not at zero").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-01",
        &[(savings, 2_500), (salary, -2_500)],
    )
    .await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-02",
        &[(groceries, 700), (card, -700)],
    )
    .await;
    commit(tx, "accounts not at zero").await;
    corrupt(
        &dir.db_path(),
        false,
        &[&format!(
            "UPDATE accounts SET archived_at = '{NOW_TEXT}' WHERE id IN ({}, {})",
            savings.0, card.0
        )],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[("INV-12", "Savings"), ("INV-12", "Credit Card")]);
    for (violation, total) in report.violations().iter().zip(["2500", "-700"]) {
        assert!(
            violation
                .detail
                .ends_with(&format!("is archived with a live balance of {total}")),
            "the sum is not named: {}",
            violation.detail
        );
    }
    storage.close().await;
}

/// INV-12 as milestone 3 slice 0 narrows it: an archived category that holds entries and an
/// account made under Equity through the core with entries on it, their archive planted, are not
/// reported for what their postings sum to, while a live account inside the archived category
/// and a transaction created after the archive that touches the Equity account are.
///
/// Proves: INV-12 Check half as narrowed: an archived category that holds entries, and an archived account made under Equity through the core with entries on it, are not reported for their sum, while the other two INV-12 lines still hold for them
#[tokio::test]
async fn check_reports_an_archived_category_for_a_live_child_or_a_later_entry_but_not_for_its_sum()
{
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "used categories").await;
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let equity = account_named(&mut tx, "Equity").await;
    let reserve = create_account(
        &mut tx,
        admin,
        now(),
        &NewAccount {
            name: String::from("Reserve"),
            parent: equity,
            owner: None,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create Reserve under Equity: {error}"))
    .id;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-01",
        &[(checking, 10_000), (salary, -10_000)],
    )
    .await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-02",
        &[(gifts, 2_500), (checking, -2_500)],
    )
    .await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-03",
        &[(reserve, 1_000), (checking, -1_000)],
    )
    .await;
    commit(tx, "used categories").await;
    corrupt(
        &dir.db_path(),
        false,
        &[&format!(
            "UPDATE accounts SET archived_at = '{NOW_TEXT}' WHERE id IN ({}, {}, {})",
            gifts.0, salary.0, reserve.0
        )],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(&report, &[]);
    let mut tx = begin(&storage, "a later entry").await;
    let later_touch = insert_transaction(
        &mut tx,
        "2026-01-04",
        "manual",
        false,
        LATER_TEXT,
        &[(reserve, 300), (checking, -300)],
    )
    .await;
    commit(tx, "a later entry").await;
    corrupt(
        &dir.db_path(),
        false,
        &["UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE name = 'Gifts') WHERE name = 'Dining'"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-12", "Dining"),
            ("INV-12", &format!("transaction {later_touch} touches")),
        ],
    );
    assert!(
        report.violations()[1].detail.contains("Reserve"),
        "the later entry's line does not name Reserve: {}",
        report.violations()[1].detail
    );
    assert!(
        !report
            .violations()
            .iter()
            .any(|violation| violation.detail.contains("live balance")),
        "an archived category or Equity account is reported for its sum: {:?}",
        report.violations()
    );
    storage.close().await;
}

/// INV-13: a live opening-balance transaction with three postings, one whose two postings miss
/// `Equity:Opening Balances`, one on an expense account, and a second one for the same account
/// are each reported; a correct one on an Assets account and a correct one on a Liabilities
/// account, both written by `create_opening_balance` before the corruptions are planted, and a
/// deleted broken one are not.
///
/// Proves: INV-13 (Check half: live opening balances only, on Assets or Liabilities accounts;
/// the entries `create_opening_balance` writes pass), decisions 97 and 104.
#[tokio::test]
async fn inv13_finds_broken_opening_balances() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "opening balances").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let correct = open_balance(&mut tx, admin, now(), checking, "2025-12-31", 125_000)
        .await
        .id
        .0;
    let card_opening = open_balance(&mut tx, admin, now(), card, "2025-12-31", 80_000)
        .await
        .id
        .0;
    let three = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(savings, 100), (cash, 100), (opening, -200)],
    )
    .await;
    let no_equity = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(card, -500), (salary, 500)],
    )
    .await;
    let on_expense = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(groceries, 900), (opening, -900)],
    )
    .await;
    let second = insert_transaction(
        &mut tx,
        "2025-12-30",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(checking, 1), (opening, -1)],
    )
    .await;
    let deleted = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        true,
        NOW_TEXT,
        &[(cash, 5), (salary, -5)],
    )
    .await;
    commit(tx, "opening balances").await;
    let report = check_report(&storage).await;
    let details: Vec<&str> = report
        .violations()
        .iter()
        .map(|violation| violation.detail.as_str())
        .collect();
    assert!(
        labels(&report).iter().all(|label| *label == "INV-13"),
        "other labels: {:?}",
        labels(&report)
    );
    assert_eq!(report.violations().len(), 4, "{details:?}");
    for (id, needle) in [
        (three, "3 posting(s)"),
        (no_equity, "Opening Balances"),
        (on_expense, "Groceries"),
        (second, "second opening balance"),
    ] {
        assert!(
            details
                .iter()
                .any(|detail| detail.contains(&format!("transaction {id}"))
                    && detail.contains(needle)),
            "transaction {id} with {needle:?} is not among {details:?}"
        );
    }
    for id in [correct, card_opening, deleted] {
        assert!(
            !details
                .iter()
                .any(|detail| detail.contains(&format!("transaction {id}"))),
            "transaction {id} is reported: {details:?}"
        );
    }
    storage.close().await;
}

/// INV-26: a second user without a creator is reported although it is an admin like the first
/// (the first admin, the lowest id, is not), and so are an account and a transaction whose
/// stamps name no user (planted with foreign keys off), which the foreign-key line reports too. The
/// transaction's last change names nobody, so no history line can stand for it and INV-29 reports
/// it as well.
///
/// Proves: INV-26 (Check half), decision 97 (the first admin is the lowest id; the `FK` line),
/// decision 284 (an entry whose last change names nobody has INV-29's line beside INV-26's).
#[tokio::test]
async fn inv26_finds_creator_less_users_and_dangling_stamps() {
    let (dir, storage, _initialized) = seeded(false).await;
    corrupt(
        &dir.db_path(),
        true,
        &[
            &format!(
                "INSERT INTO users (username, username_folded, display_name, password_hash, \
                 is_admin, created_by, created_at, updated_by, updated_at, disabled_by, \
                 disabled_at) VALUES ('orphan', 'orphan', 'Orphan', 'hash', 1, NULL, \
                 '{LATER_TEXT}', NULL, NULL, NULL, NULL)"
            ),
            "UPDATE accounts SET updated_by = 99 WHERE system_key = 'uncategorized'",
            &format!("INSERT INTO transactions (date, payee, memo, origin, version, created_by, created_at, updated_by, updated_at, deleted_by, deleted_at) VALUES ('2026-01-01', '', '', 'manual', 1, 98, '{NOW_TEXT}', 98, '{NOW_TEXT}', NULL, NULL)"),
            "INSERT INTO postings (transaction_id, account_id, amount) VALUES ((SELECT max(id) FROM transactions), (SELECT id FROM accounts WHERE system_key = 'uncategorized'), 1)",
            "INSERT INTO postings (transaction_id, account_id, amount) VALUES ((SELECT max(id) FROM transactions), (SELECT id FROM accounts WHERE system_key = 'opening_balances'), -1)",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-26", "user 2"),
            ("INV-26", "Uncategorized"),
            ("INV-26", "transaction 1"),
            ("INV-29", "transaction 1: no history line for version 1"),
            ("FK", "accounts row"),
            ("FK", "transactions row 1"),
            ("FK", "transactions row 1"),
        ],
    );
    assert!(
        report.violations()[0].detail.contains("no creator"),
        "{}",
        report.violations()[0].detail
    );
    storage.close().await;
}

/// The statements that drop the three kind triggers, so that a corruption may give an account a
/// kind its parent does not have, or change a kind (decision 98).
const DROP_KIND_TRIGGERS: [&str; 3] = [
    "DROP TRIGGER accounts_kind_matches_parent_on_insert",
    "DROP TRIGGER accounts_kind_matches_parent_on_move",
    "DROP TRIGGER accounts_kind_never_changes",
];

/// Plants `statements` after the kind triggers are dropped and the check constraints ignored, on
/// the database of `dir`, foreign keys off when `fk_off`.
async fn corrupt_freely(dir: &nage_core::test_support::TestDir, fk_off: bool, statements: &[&str]) {
    let mut all: Vec<&str> = vec!["PRAGMA ignore_check_constraints = ON"];
    all.extend(DROP_KIND_TRIGGERS);
    all.extend(statements);
    corrupt(&dir.db_path(), fk_off, &all).await;
}

/// INV-9: an account whose parent does not exist (planted with foreign keys off) is reported as
/// an orphan, naming the missing parent, beside the line that its chain reaches no root and the
/// foreign-key line of its dangling reference.
///
/// Proves: INV-9 (Check half: no orphan), inherited gap s3-check-six
#[tokio::test]
async fn inv9_a_parent_that_does_not_exist_is_reported() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt_freely(
        &dir,
        true,
        &["UPDATE accounts SET parent_id = 999 WHERE name = 'Groceries'"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-9", "(Groceries): its parent 999 does not exist"),
            ("INV-9", "(Groceries): no root is reached"),
            ("FK", "accounts row"),
        ],
    );
    storage.close().await;
}

/// INV-11: one system key held by two accounts (planted after the unique index on the key is
/// dropped) is reported once, with the number of holders.
///
/// Proves: INV-11 (Check half: each key held once), inherited gap s3-check-six
#[tokio::test]
async fn inv11_a_key_held_twice_is_reported() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt_freely(
        &dir,
        false,
        &[
            "DROP INDEX accounts_system_key",
            "UPDATE accounts SET system_key = 'uncategorized' WHERE name = 'Groceries'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[(
            "INV-11",
            "the system key uncategorized is held by 2 accounts",
        )],
    );
    storage.close().await;
}

/// INV-11: a system account whose kind is not its key's (Uncategorized made an income account,
/// planted after the kind triggers are dropped) is reported, beside INV-9's line for the kind
/// that differs from its parent's.
///
/// Proves: INV-11 (Check half: each holder of its key's kind), inherited gap s3-check-six
#[tokio::test]
async fn inv11_a_system_account_of_the_wrong_kind_is_reported() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt_freely(
        &dir,
        false,
        &["UPDATE accounts SET kind = 'income' WHERE system_key = 'uncategorized'"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-9", "(Expenses:Uncategorized): kind income"),
            (
                "INV-11",
                "the system account uncategorized (Uncategorized) has kind income",
            ),
        ],
    );
    storage.close().await;
}

/// INV-11: a root given a parent (the Income root moved under the Expenses root, planted after
/// the kind triggers are dropped) is reported as a root with a parent, beside INV-8's lines for
/// the four roots left and the kind without a root and INV-9's line for its kind.
///
/// Proves: INV-11 (Check half: a root's holder has no parent), inherited gap s3-check-six
#[tokio::test]
async fn inv11_a_root_with_a_parent_is_reported() {
    let (dir, storage, _initialized) = seeded(true).await;
    corrupt_freely(
        &dir,
        false,
        &[
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE system_key = 'expenses') WHERE system_key = 'income'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-8", "4 roots, not 5"),
            ("INV-8", "no root of kind income"),
            ("INV-9", "(Expenses:Income): kind income"),
            ("INV-11", "the root income (Income) has a parent"),
        ],
    );
    storage.close().await;
}

/// INV-13: a live opening balance whose two postings are both on `Equity:Opening Balances` is
/// reported as such.
///
/// Proves: INV-13 (Check half: one leg on Equity:Opening Balances and one on an account), inherited gap s3-check-six
#[tokio::test]
async fn inv13_both_legs_on_opening_balances_are_reported() {
    let (_dir, storage, _initialized) = seeded(true).await;
    let mut tx = begin(&storage, "both legs on Opening Balances").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let both = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(opening, 100), (opening, -100)],
    )
    .await;
    commit(tx, "both legs on Opening Balances").await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[(
            "INV-13",
            &format!("transaction {both}: both postings are on Equity:Opening Balances"),
        )],
    );
    storage.close().await;
}

/// INV-13: a live opening balance whose other leg names an account that does not exist (its
/// posting moved to account 999 with foreign keys off) is reported with that id, beside the
/// foreign-key line of the posting.
///
/// Proves: INV-13 (Check half: the account leg exists), inherited gap s3-check-six
#[tokio::test]
async fn inv13_a_leg_on_an_unknown_account_is_reported() {
    let (dir, storage, _initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a leg on an unknown account").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let unknown = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(checking, 100), (opening, -100)],
    )
    .await;
    commit(tx, "a leg on an unknown account").await;
    corrupt(
        &dir.db_path(),
        true,
        &[&format!(
            "UPDATE postings SET account_id = 999 WHERE transaction_id = {unknown} AND amount = 100"
        )],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            (
                "INV-13",
                &format!("transaction {unknown}: the other posting is on the unknown account 999"),
            ),
            ("FK", "postings row"),
        ],
    );
    storage.close().await;
}

/// INV-13: a live opening balance on the Assets root against `Equity:Opening Balances` is
/// reported as not on a non-root account, beside INV-8's line for a posting on a root.
///
/// Proves: INV-13 (Check half: a non-root account), inherited gap s3-check-final-four (final-r1-3)
#[tokio::test]
async fn inv13_a_leg_on_the_assets_root_is_reported() {
    let (_dir, storage, _initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a leg on the Assets root").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let assets = account_named(&mut tx, "Assets").await;
    let on_root = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(assets, 500), (opening, -500)],
    )
    .await;
    commit(tx, "a leg on the Assets root").await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-8", &format!("transaction {on_root}: posting")),
            (
                "INV-13",
                &format!(
                    "transaction {on_root}: the other posting is on account {} (Assets), not a non-root Assets or Liabilities account",
                    assets.0
                ),
            ),
        ],
    );
    storage.close().await;
}

/// INV-8: two roots whose keys are swapped (Assets holding `liabilities` and Liabilities holding
/// `assets`) are each reported with the key they have and the key of their kind, beside INV-11's
/// lines for the two keys whose holders have the wrong kind and the wrong name.
///
/// Proves: INV-8 (Check half: each root with its kind's key), inherited gap s3-check-final-four (final-r1-6)
#[tokio::test]
async fn inv8_roots_with_their_keys_swapped_are_reported() {
    let (dir, storage, _initialized) = seeded(false).await;
    corrupt_freely(
        &dir,
        false,
        &[
            "UPDATE accounts SET system_key = NULL WHERE system_key = 'assets'",
            "UPDATE accounts SET system_key = 'assets' WHERE system_key = 'liabilities'",
            "UPDATE accounts SET system_key = 'liabilities' WHERE name = 'Assets' AND parent_id IS NULL",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            (
                "INV-8",
                "(Assets) has the key liabilities, not the key assets",
            ),
            (
                "INV-8",
                "(Liabilities) has the key assets, not the key liabilities",
            ),
            ("INV-11", "the system account assets (Liabilities) has kind"),
            ("INV-11", "the root assets is named \"Liabilities\""),
            ("INV-11", "the system account liabilities (Assets) has kind"),
            ("INV-11", "the root liabilities is named \"Assets\""),
        ],
    );
    storage.close().await;
}

/// INV-11: a system account under another system account of its kind (Valuation Changes moved
/// under Opening Balances, both equity) is reported as not under its root.
///
/// Proves: INV-11 (Check half: the three non-roots under the root of their kind), inherited gap s3-check-final-four (final-r2-3)
#[tokio::test]
async fn inv11_a_system_account_under_another_system_account_is_reported() {
    let (dir, storage, _initialized) = seeded(false).await;
    corrupt_freely(
        &dir,
        false,
        &[
            "UPDATE accounts SET parent_id = (SELECT id FROM accounts WHERE system_key = 'opening_balances') WHERE system_key = 'valuation_changes'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[(
            "INV-11",
            "the system account valuation_changes (Valuation Changes) is not under its root equity",
        )],
    );
    storage.close().await;
}

/// INV-13: a live opening balance on an income account (Salary) against `Equity:Opening
/// Balances` is reported as not on an Assets or Liabilities account.
///
/// Proves: INV-13 (Check half: only Assets or Liabilities accounts), inherited gap s3-check-final-four (final-r2-4)
#[tokio::test]
async fn inv13_a_leg_on_salary_is_reported() {
    let (_dir, storage, _initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a leg on Salary").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let on_salary = insert_transaction(
        &mut tx,
        "2025-12-31",
        "opening_balance",
        false,
        NOW_TEXT,
        &[(salary, -500), (opening, 500)],
    )
    .await;
    commit(tx, "a leg on Salary").await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[(
            "INV-13",
            &format!(
                "transaction {on_salary}: the other posting is on account {} (Income:Salary), not a non-root Assets or Liabilities account",
                salary.0
            ),
        )],
    );
    storage.close().await;
}

/// The foreign-key line: a posting on an account that does not exist (planted with foreign keys
/// off) is reported as `FK postings row <id> references a missing accounts row`; with dangling rows
/// in three tables, the lines come sorted by table, whatever order SQLite lists them in.
///
/// Proves: decision 97 (the foreign-key line).
#[tokio::test]
async fn the_foreign_key_line_names_the_dangling_row() {
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "a dangling posting").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-01",
        &[(checking, 10), (salary, -10)],
    )
    .await;
    commit(tx, "a dangling posting").await;
    corrupt(
        &dir.db_path(),
        true,
        &["UPDATE postings SET account_id = 999 WHERE amount = 10"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[("FK", "postings row 1 references a missing accounts row")],
    );
    assert_eq!(report.violations()[0].invariant, None);
    assert_eq!(
        report.violations()[0].to_string(),
        "FK postings row 1 references a missing accounts row"
    );
    assert_eq!(report.violations().len(), 1);
    let mut conn = reader(&storage).await;
    let direct = check::run(&mut conn)
        .await
        .unwrap_or_else(|error| panic!("check on a pool connection failed: {error}"));
    assert_eq!(
        direct, report,
        "the same report on a plain reader connection"
    );
    drop(conn);

    // Dangling rows in three tables, which SQLite lists in its own order of the tables (the order
    // they were created in, users first): the lines come sorted by table, then row.
    corrupt(
        &dir.db_path(),
        true,
        &[
            "UPDATE users SET created_by = 97 WHERE id = 1",
            "UPDATE accounts SET updated_by = 99 WHERE system_key = 'uncategorized'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    let tables: Vec<&str> = report
        .violations()
        .iter()
        .filter(|violation| violation.invariant.is_none())
        .filter_map(|violation| violation.detail.split_whitespace().next())
        .collect();
    assert_eq!(
        tables,
        ["accounts", "postings", "users"],
        "the tables of the foreign-key lines, in order: {:?}",
        report.violations()
    );
    storage.close().await;
}

/// The lines of `report`, whole.
fn printed(report: &check::Report) -> Vec<String> {
    report
        .violations()
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// A book with the starter chart and three entries made through the core, by the admin: entry 1 a
/// paycheck, entry 2 an opening balance on Savings changed once (version 2), entry 3 one on Cash
/// changed and then removed (version 3). Each of its versions has its history line.
async fn three_entries() -> (nage_core::test_support::TestDir, Storage) {
    let (dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "three entries").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let paycheck = post(
        &mut tx,
        admin,
        now(),
        "2026-01-01",
        &[(checking, 10), (salary, -10)],
    )
    .await;
    assert_eq!(paycheck.id, TransactionId(1), "the paycheck's number");
    for (name, number) in [("Assets:Savings", 2), ("Assets:Cash", 3)] {
        let account = account_named(&mut tx, name).await;
        let saved = open_balance(&mut tx, admin, now(), account, "2025-12-31", 500).await;
        assert_eq!(saved.id, TransactionId(number), "the number of {name}'s");
        let edit = OpeningBalanceEdit {
            id: saved.id,
            expected_version: 1,
            date: saved.date,
            amount: money(600),
        };
        edit_opening_balance(&mut tx, admin, later(), today(), &edit)
            .await
            .unwrap_or_else(|error| panic!("cannot change {name}'s opening balance: {error}"));
    }
    remove_opening_balance(&mut tx, admin, later(), TransactionId(3), 2)
        .await
        .unwrap_or_else(|error| panic!("cannot remove Cash's opening balance: {error}"));
    commit(tx, "three entries").await;
    (dir, storage)
}

/// INV-29: beside three entries with their lines, one planted by raw SQL without a line: one line,
/// for that entry alone, letter for letter.
///
/// Proves: INV-29, SPEC decision 284: an entry planted without a line is reported once, the line letter for letter
#[tokio::test]
async fn inv29_an_entry_without_a_line_is_reported() {
    let (_dir, storage) = three_entries().await;
    let mut tx = begin(&storage, "an entry without a line").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let planted = insert_unlogged(
        &mut tx,
        "2026-01-02",
        "manual",
        false,
        NOW_TEXT,
        &[(checking, 5), (salary, -5)],
    )
    .await;
    assert_eq!(planted, 4, "the planted entry's number");
    commit(tx, "an entry without a line").await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        ["INV-29 transaction 4: no history line for version 1"]
    );
    assert_eq!(report.violations()[0].invariant, Some(Invariant::Inv29));
    assert!(!report.is_sound());
    storage.close().await;
}

/// INV-29: an entry with the lines of its versions 1 and 2, its version then raised to 4 by raw SQL:
/// reported once, with its current version, and nothing said of version 3. The same entry at version
/// 2 with a line for version 3 and none for version 2: a line of a later version is not its line, so
/// version 2 is reported. And on the 0.2.0 book after its update, whose entries have the update's
/// first lines: an entry raised past its line and one whose first line is emptied are reported like
/// any other.
///
/// Proves: INV-29, SPEC decision 284: an entry whose lines stop before its current version is reported with the current version
#[tokio::test]
async fn inv29_an_entry_with_a_line_for_an_older_version_only_is_reported() {
    let (dir, storage) = three_entries().await;
    corrupt(
        &dir.db_path(),
        false,
        &["UPDATE transactions SET version = 4 WHERE id = 2"],
    )
    .await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        ["INV-29 transaction 2: no history line for version 4"]
    );
    corrupt(
        &dir.db_path(),
        false,
        &[
            "UPDATE transactions SET version = 2 WHERE id = 2",
            "UPDATE change_log SET version = 3 WHERE transaction_id = 2 AND version = 2",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        ["INV-29 transaction 2: no history line for version 2"],
        "a line for a later version only"
    );
    storage.close().await;

    let (_dir, path) = fixture_copy("0.2.0");
    let storage = Storage::open(&path, &StorageOptions::default())
        .await
        .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
    migrate(&storage).await;
    let report = check_report(&storage).await;
    assert_eq!(printed(&report), [""; 0], "the updated book");
    corrupt(
        &path,
        false,
        &[
            "UPDATE transactions SET version = 2 WHERE id = 4",
            "UPDATE change_log SET document = NULL WHERE transaction_id = 5",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        [
            "INV-29 transaction 4: no history line for version 2",
            "INV-29 transaction 5: the history line for version 1 is empty"
        ],
        "entries older than the history"
    );
    storage.close().await;
}

/// INV-29: an entry whose line for its current version, 4, stands without a document, its older line
/// whole: one line in the words of an empty line, the entry's number and the version each in its
/// place.
///
/// Proves: INV-29, SPEC decision 284: a line for the current version without a document is reported with its own sentence, the history line for version N is empty, letter for letter, and not as a missing line
#[tokio::test]
async fn inv29_an_entry_whose_line_has_no_document_is_reported() {
    let (dir, storage) = three_entries().await;
    corrupt(
        &dir.db_path(),
        false,
        &[
            "UPDATE transactions SET version = 4 WHERE id = 2",
            "UPDATE change_log SET version = 4, document = NULL WHERE transaction_id = 2 AND version = 2",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_eq!(
        printed(&report),
        ["INV-29 transaction 2: the history line for version 4 is empty"]
    );
    storage.close().await;
}

/// INV-29: a removed entry whose removal has no line, and then an empty one: reported like a live
/// one, although its earlier versions have theirs.
///
/// Proves: INV-29, SPEC decision 284: no exemption for a removed entry
#[tokio::test]
async fn inv29_a_removed_entry_without_a_line_is_reported() {
    let (dir, storage) = three_entries().await;
    for (statement, line) in [
        (
            "UPDATE change_log SET document = NULL WHERE transaction_id = 3 AND version = 3",
            "INV-29 transaction 3: the history line for version 3 is empty",
        ),
        (
            "DELETE FROM change_log WHERE transaction_id = 3 AND version = 3",
            "INV-29 transaction 3: no history line for version 3",
        ),
    ] {
        corrupt(&dir.db_path(), false, &[statement]).await;
        let report = check_report(&storage).await;
        assert_eq!(printed(&report), [line], "after `{statement}`");
    }
    storage.close().await;
}

/// INV-29: two entries of three without their lines, first both missing, then the lower one's empty,
/// then the higher one's: two lines each time, the lower number first, whichever sentence each
/// has, also when SQLite answers a question that names no order backwards.
///
/// Proves: INV-29, SPEC decision 284: one line for each entry, in the order of the entries' numbers
#[tokio::test]
async fn inv29_two_entries_give_two_lines_in_the_order_of_their_numbers() {
    let empty = "UPDATE change_log SET document = NULL WHERE transaction_id";
    let missing = "DELETE FROM change_log WHERE transaction_id";
    for (first, third) in [(missing, missing), (empty, missing), (missing, empty)] {
        let (dir, storage) = three_entries().await;
        corrupt(
            &dir.db_path(),
            false,
            &[&format!("{first} = 1"), &format!("{third} = 3")],
        )
        .await;
        let words = |statement: &str, version: i64| {
            if statement == empty {
                format!("the history line for version {version} is empty")
            } else {
                format!("no history line for version {version}")
            }
        };
        let expected = [
            format!("INV-29 transaction 1: {}", words(first, 1)),
            format!("INV-29 transaction 3: {}", words(third, 3)),
        ];
        let report = check_report(&storage).await;
        assert_eq!(printed(&report), expected);

        let mut conn = raw_connection(&dir.db_path(), true).await;
        exec(&mut conn, &["PRAGMA reverse_unordered_selects = ON"]).await;
        let backwards = check::run(&mut conn)
            .await
            .unwrap_or_else(|error| panic!("the check read backwards failed: {error}"));
        assert_eq!(printed(&backwards), expected, "read backwards");
        drop(conn);
        storage.close().await;
    }
}

/// INV-29: the three entries with every line pass; and they still do with an older version's line
/// taken out, another's left empty, and lines of entries that are gone, one with a document and one
/// without. The check leaves the history as it found it.
///
/// Proves: INV-29, SPEC decision 284: a book in order gives no line, and neither does a missing line of an older version or a line whose entry is gone
#[tokio::test]
async fn inv29_asks_nothing_about_older_versions_or_entries_that_are_gone() {
    let (dir, storage) = three_entries().await;
    let report = check_report(&storage).await;
    assert_eq!(printed(&report), [""; 0], "the book in order");
    corrupt(
        &dir.db_path(),
        false,
        &[
            "DELETE FROM change_log WHERE transaction_id = 2 AND version = 1",
            "UPDATE change_log SET document = NULL WHERE transaction_id = 3 AND version = 1",
            &format!("INSERT INTO change_log (transaction_id, version, how, changed_by, changed_at, document) VALUES (98, 1, 'created', 1, '{NOW_TEXT}', '{{}}'), (99, 1, 'removed', 1, '{NOW_TEXT}', NULL)"),
        ],
    )
    .await;
    let mut conn = reader(&storage).await;
    let count = "SELECT COUNT(*), COUNT(document) FROM change_log";
    let before: (i64, i64) = sqlx::query_as(count)
        .fetch_one(&mut *conn)
        .await
        .unwrap_or_else(|error| panic!("cannot count the lines: {error}"));
    assert_eq!(before, (7, 5), "the lines planted");
    let report = check_report(&storage).await;
    assert_eq!(printed(&report), [""; 0], "the book with those lines");
    assert!(report.is_sound());
    let after: (i64, i64) = sqlx::query_as(count)
        .fetch_one(&mut *conn)
        .await
        .unwrap_or_else(|error| panic!("cannot count the lines: {error}"));
    assert_eq!(after, before, "the lines after the check");
    drop(conn);
    storage.close().await;
}

/// INV-29 is the last of the eleven rules: an account whose last change names nobody (INV-26 and a
/// foreign-key line) beside an entry without its line give three lines, INV-29's in the middle.
///
/// Proves: INV-29, SPEC decision 284: the eleventh and last rule of the check, its lines after INV-26's and before SQLite's foreign-key lines
#[tokio::test]
async fn inv29_stands_after_inv26_and_before_the_foreign_key_lines() {
    let (dir, storage) = three_entries().await;
    corrupt(
        &dir.db_path(),
        true,
        &[
            "DELETE FROM change_log WHERE transaction_id = 1",
            "UPDATE accounts SET updated_by = 99 WHERE system_key = 'uncategorized'",
        ],
    )
    .await;
    let report = check_report(&storage).await;
    assert_violations(
        &report,
        &[
            ("INV-26", "Uncategorized"),
            ("INV-29", "transaction 1: no history line for version 1"),
            ("FK", "accounts row"),
        ],
    );
    assert_eq!(report.invariants, 11, "the rules the check counts");
    assert_eq!(Invariant::ALL.len(), 11, "the rules");
    assert_eq!(Invariant::ALL.last(), Some(&Invariant::Inv29));
    storage.close().await;
}

/// The invariants print their ids, a violation prints as `<id> <detail>`, and the labels of the
/// eleven invariants are SPEC 9's.
///
/// Proves: W15 (violations by id), decision 97.
#[test]
fn violations_print_by_id() {
    assert_eq!(
        Invariant::ALL.map(Invariant::id),
        [
            "INV-1", "INV-2", "INV-4", "INV-8", "INV-9", "INV-10", "INV-11", "INV-12", "INV-13",
            "INV-26", "INV-29"
        ]
    );
    let violation = Violation {
        invariant: Some(Invariant::Inv9),
        detail: String::from("account 12 (Expenses:Food): depth 7 exceeds 6"),
    };
    assert_eq!(violation.label(), "INV-9");
    assert_eq!(
        violation.to_string(),
        "INV-9 account 12 (Expenses:Food): depth 7 exceeds 6"
    );
    assert_eq!(Invariant::Inv26.to_string(), "INV-26");
}
