//! The property of SPEC 10.3's chart row (decision 98): random sequences of create, rename,
//! move, set-owner, archive and unarchive against a fresh database with the standard setup never
//! violate INV-8 to INV-11 (nor INV-12's tree half), every refusal is a domain refusal and
//! never a database error (the schema's constraints are never the first to refuse), and
//! `check` reports nothing at the end. proptest is synchronous, so each case runs on its own
//! current-thread runtime.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use nage_core::accounts::{
    self, Account, AccountError, AccountId, Kind, NewAccount, SystemKey, archive_account,
    archive_refusal, create_account, move_account, rename_account, set_owner, unarchive_account,
    unarchive_refusal,
};
use nage_core::balances::{self, KindBalance};
use nage_core::chart::{self, Kept, Place};
use nage_core::money::Money;
use nage_core::storage::Storage;
use nage_core::test_support;
use nage_core::transactions::{self, NewOpeningBalance};
use nage_core::users::{self, NewUser, UserId};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::TestCaseError;

use common::{
    begin, block_on, check_report, date, later, ledger_rows, new_transaction, reader, seeded, today,
};

/// One operation on the tree; indices are resolved against the accounts by id at replay time,
/// so every operation is total and the core does the refusing.
#[derive(Clone, Debug)]
enum Op {
    Create {
        parent: Index,
        name: String,
        owner: bool,
    },
    Rename {
        account: Index,
        name: String,
    },
    Move {
        account: Index,
        parent: Index,
    },
    SetOwner {
        account: Index,
        owner: bool,
    },
    Archive {
        account: Index,
    },
    Unarchive {
        account: Index,
    },
}

/// Names that collide in case, in white space, in compatibility characters and in the starter
/// chart, hold colons, or are empty, beside random short names.
const WORDS: &[&str] = &[
    "Cash",
    "cash",
    "CASH",
    "Bank",
    "bank",
    "Joint",
    "a:b",
    "x",
    "X",
    "",
    "Dining  Out",
    "Dining Out",
    "Caf\u{00E9}",
    "Cafe\u{0301}",
    "O\u{FB03}ce",
    "Office",
    "  Fees ",
    "Fees",
    "Other",
    "Groceries",
    "Stra\u{00DF}e",
    "STRASSE",
    "Food\u{FF1A}Fruit",
];

/// A name: a word from the list, a short random word, a word with a colon, or a short word
/// with white space around it.
fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => prop::sample::select(WORDS).prop_map(str::to_owned),
        2 => "[A-Za-z]{1,3}",
        1 => "[A-Za-z]{0,2}:[A-Za-z]{0,2}",
        1 => " ?[a-z]{1,2} ?",
    ]
}

/// One random operation, creations most often.
fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (any::<Index>(), name(), any::<bool>())
            .prop_map(|(parent, name, owner)| Op::Create { parent, name, owner }),
        2 => (any::<Index>(), name()).prop_map(|(account, name)| Op::Rename { account, name }),
        2 => (any::<Index>(), any::<Index>()).prop_map(|(account, parent)| Op::Move { account, parent }),
        1 => (any::<Index>(), any::<bool>()).prop_map(|(account, owner)| Op::SetOwner { account, owner }),
        1 => any::<Index>().prop_map(|account| Op::Archive { account }),
        1 => any::<Index>().prop_map(|account| Op::Unarchive { account }),
    ]
}

/// Every account, by id.
async fn load(storage: &Storage) -> Result<Vec<Account>, TestCaseError> {
    let mut conn = reader(storage).await;
    accounts::accounts(&mut conn)
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot load the accounts: {error}")))
}

/// Applies `op` in one write transaction, committed on success and dropped on a refusal: `None`
/// for a success, `Some(error)` for a domain refusal; a database error fails the case, since
/// the core must refuse before the schema does.
async fn apply(
    storage: &Storage,
    admin: UserId,
    accounts: &[Account],
    op: &Op,
) -> Result<Option<AccountError>, TestCaseError> {
    let pick = |index: &Index| accounts[index.index(accounts.len())].id;
    let mut tx = begin(storage, "an operation").await;
    let result = match op {
        Op::Create {
            parent,
            name,
            owner,
        } => {
            create_account(
                &mut tx,
                admin,
                later(),
                &NewAccount {
                    name: name.clone(),
                    parent: pick(parent),
                    owner: owner.then_some(admin),
                },
            )
            .await
        }
        Op::Rename { account, name } => {
            rename_account(&mut tx, admin, later(), pick(account), name).await
        }
        Op::Move { account, parent } => {
            move_account(&mut tx, admin, later(), pick(account), pick(parent)).await
        }
        Op::SetOwner { account, owner } => {
            set_owner(
                &mut tx,
                admin,
                later(),
                pick(account),
                owner.then_some(admin),
            )
            .await
        }
        Op::Archive { account } => archive_account(&mut tx, admin, later(), pick(account)).await,
        Op::Unarchive { account } => {
            unarchive_account(&mut tx, admin, later(), pick(account)).await
        }
    };
    match result {
        Ok(_) => {
            tx.commit()
                .await
                .map_err(|error| TestCaseError::fail(format!("cannot commit {op:?}: {error}")))?;
            Ok(None)
        }
        Err(AccountError::Database(error)) => Err(TestCaseError::fail(format!(
            "{op:?} was refused by the database, not by the core: {error}"
        ))),
        Err(refusal) => Ok(Some(refusal)),
    }
}

/// The oracle of INV-8 to INV-11 and INV-12's tree half over the loaded rows, independent of
/// `check`'s queries and of the fold (ASCII case-insensitivity is a necessary condition of
/// "ignoring case"): five roots, one per kind, each with its key and its name; every child's
/// kind equals its parent's and every parent chain reaches a root within six segments; no
/// colon in a name; no two siblings of one owner, and no two roots, whose names are equal ignoring
/// ASCII case, nobody being one owner and an account that may not have an owner counting as having
/// none (SPEC decision 288); the eight keys present once each, no system account archived, the three non-roots under their
/// root; no live child of an archived parent; every name stored normalized.
fn oracle(accounts: &[Account]) -> Result<(), TestCaseError> {
    let by_id: BTreeMap<AccountId, &Account> = accounts
        .iter()
        .map(|account| (account.id, account))
        .collect();
    let roots: Vec<&Account> = accounts
        .iter()
        .filter(|account| account.is_root())
        .collect();
    prop_assert_eq!(roots.len(), 5, "roots: {:?}", roots);
    for kind in Kind::ALL {
        let of_kind: Vec<&&Account> = roots.iter().filter(|root| root.kind == kind).collect();
        prop_assert_eq!(of_kind.len(), 1, "roots of kind {}: {:?}", kind, of_kind);
        prop_assert_eq!(of_kind[0].system_key, Some(kind.root_key()));
        prop_assert_eq!(of_kind[0].name.as_str(), kind.root_name());
    }
    for account in accounts {
        if let Some(parent_id) = account.parent_id {
            let parent = by_id
                .get(&parent_id)
                .ok_or_else(|| TestCaseError::fail(format!("{account:?} has no parent row")))?;
            prop_assert_eq!(account.kind, parent.kind, "the kind of {:?}", account);
            prop_assert!(
                !(parent.is_archived() && !account.is_archived()),
                "{:?} is live under the archived {:?}",
                account,
                parent
            );
        }
        let mut depth = 1;
        let mut cursor = account;
        while let Some(parent_id) = cursor.parent_id {
            depth += 1;
            prop_assert!(depth <= 6, "{:?} is deeper than six", account);
            cursor = by_id
                .get(&parent_id)
                .ok_or_else(|| TestCaseError::fail(format!("{cursor:?} has no parent row")))?;
        }
        prop_assert!(!account.name.contains(':'), "{:?} holds a colon", account);
        prop_assert_eq!(
            account.name.trim(),
            account.name.as_str(),
            "{:?} is not trimmed",
            account
        );
        prop_assert!(
            !account.name.contains("  "),
            "{:?} holds two spaces",
            account
        );
        prop_assert!(!account.name.is_empty(), "{:?} has an empty name", account);
        prop_assert!(
            !account.name.chars().any(char::is_control),
            "{:?} holds a control character",
            account
        );
    }
    let mut seen: BTreeSet<(Option<AccountId>, Option<UserId>, String)> = BTreeSet::new();
    for account in accounts {
        let may_have_owner = account.kind.allows_owner() && account.system_key.is_none();
        let owner = account.owner_user_id.filter(|_| may_have_owner);
        let key = (account.parent_id, owner, account.name.to_ascii_lowercase());
        prop_assert!(
            seen.insert(key),
            "{:?} shares its name with a sibling of the same owner ignoring ASCII case",
            account
        );
    }
    for key in SystemKey::ALL {
        let holders: Vec<&Account> = accounts
            .iter()
            .filter(|account| account.system_key == Some(key))
            .collect();
        prop_assert_eq!(holders.len(), 1, "holders of {}: {:?}", key, holders);
        let holder = holders[0];
        prop_assert!(!holder.is_archived(), "{:?} is archived", holder);
        prop_assert_eq!(holder.kind, key.kind());
        match key.parent_key() {
            None => prop_assert!(holder.is_root(), "{:?} is not a root", holder),
            Some(parent_key) => {
                let parent = holder
                    .parent_id
                    .and_then(|id| by_id.get(&id))
                    .ok_or_else(|| TestCaseError::fail(format!("{holder:?} has no parent")))?;
                prop_assert_eq!(
                    parent.system_key,
                    Some(parent_key),
                    "the parent of {:?}",
                    holder
                );
            }
        }
    }
    Ok(())
}

/// Replays `ops` on a fresh database with the standard setup, checking the oracle after every
/// operation and `check` at the end.
async fn replay(ops: &[Op]) -> Result<(), TestCaseError> {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut accepted = 0_usize;
    for (index, op) in ops.iter().enumerate() {
        let before = load(&storage).await?;
        let outcome = apply(&storage, admin, &before, op).await?;
        if outcome.is_none() {
            accepted += 1;
        }
        let after = load(&storage).await?;
        oracle(&after).map_err(|error| {
            TestCaseError::fail(format!(
                "after operation {index} ({op:?}, outcome {outcome:?}): {error}"
            ))
        })?;
        if outcome.is_some() {
            prop_assert_eq!(
                &after,
                &before,
                "a refused operation changed the tree: {:?}",
                op
            );
        }
    }
    let report = check_report(&storage).await;
    prop_assert!(
        report.is_sound(),
        "check after {} operations ({} accepted): {:?}",
        ops.len(),
        accepted,
        report.violations()
    );
    storage.close().await;
    Ok(())
}

proptest! {
    #![proptest_config(test_support::proptest_config(file!()))]

    /// Random trees of up to forty operations never violate INV-8 to INV-11 or INV-12's tree
    /// half, a refused operation leaves no trace once its transaction is dropped, no refusal
    /// comes from the database, and `check` reports nothing at the end.
    ///
    /// Proves: INV-8 (Core half: the five keyed roots), INV-9, INV-10, INV-11 (Core halves),
    /// INV-12 (Core half, the tree rules), SPEC 10.3 (the chart row's property), decision 98.
    #[test]
    fn random_trees_never_violate_inv_8_to_11(ops in prop::collection::vec(op(), 1..=40)) {
        block_on(replay(&ops))?;
    }

    /// Over random trees with random owners, two people with one display name among them and
    /// accounts named like their sections, no two different places of one pick list, the
    /// section's own first line included, get the same line: in the create form of each section
    /// and in the change form of every account.
    ///
    /// Proves: SPEC decision 265, first condition, as a property: over random trees and owners, accounts named like their section among them, two different places of one pick list never get the same line, the section's own first line included
    #[test]
    fn no_two_places_of_a_pick_list_read_alike(
        ops in prop::collection::vec(place_op(), 1..=25)
    ) {
        block_on(lines_stay_apart(&ops))?;
    }

    /// Over random trees with random owners, creating another account leaves the line of every
    /// place already listed as it was, in every create form's list and on every account's page.
    ///
    /// Proves: SPEC decision 265, second condition, as a property: creating another account leaves the line of every place already listed as it was
    #[test]
    fn no_place_line_changes_when_another_account_is_made(
        ops in prop::collection::vec(place_op(), 1..=20),
        parent in any::<Index>(),
        name in place_name(),
        owner in proptest::option::of(any::<Index>()),
    ) {
        block_on(lines_stay_put(&ops, &parent, &name, owner.as_ref()))?;
    }

    /// Over random trees of categories under Expenses and Income with random entries against an
    /// account under Assets, archiving one category with everything inside it leaves every
    /// account's own amount and roll-up, every section's sum and the count of transactions and
    /// postings as they were, and nage check reports nothing.
    ///
    /// Proves: INV-12 as narrowed and INV-4, as a property: archiving a used category leaves every posting, every balance and every section's sum as it was, and check reports nothing
    #[test]
    fn archiving_a_category_changes_no_posting_balance_or_sum(
        categories in prop::collection::vec((any::<Index>(), any::<bool>()), 1..=8),
        entries in prop::collection::vec((any::<Index>(), amount()), 0..=12),
        target in any::<Index>(),
    ) {
        block_on(archive_keeps_the_figures(&categories, &entries, &target))?;
    }

    /// Over random sequences of creations, moves, entries (a posting or an opening balance),
    /// archives and unarchives, each archive's and each unarchive's look returns nothing exactly
    /// when its operation then succeeds, and otherwise the very refusal it then returns; at the
    /// end the same holds for every account of the book.
    ///
    /// Proves: Milestone 3 slice 0 item 6, as a property: over random sequences of operations, entries (a posting or an opening balance) among them so that balances differ from zero, each look returns nothing exactly when its operation then succeeds, and otherwise the refusal it then returns
    #[test]
    fn the_archive_and_unarchive_looks_agree_with_the_operations(
        ops in prop::collection::vec(look_op(), 1..=25)
    ) {
        block_on(looks_agree(&ops))?;
    }
}

/// One operation on a tree with owners; indices are resolved at replay time, and an owner index
/// picks one of the three people, `None` being joint.
#[derive(Clone, Debug)]
enum PlaceOp {
    Create {
        parent: Index,
        name: String,
        owner: Option<Index>,
    },
    Move {
        account: Index,
        parent: Index,
    },
    SetOwner {
        account: Index,
        owner: Option<Index>,
    },
    Archive {
        account: Index,
    },
}

/// Names that repeat the sections' names in any case, the people's names, Joint, and a few
/// plain ones.
const PLACE_WORDS: &[&str] = &[
    "Assets",
    "assets",
    "ASSETS",
    "Liabilities",
    "liabilities",
    "Income",
    "Expenses",
    "Equity",
    "Cash",
    "cash",
    "Wallet",
    "Coins",
    "Sam",
    "Alex",
    "Joint",
    "x",
];

/// A name for a place: a word of [`PLACE_WORDS`] or a short random word.
fn place_name() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => prop::sample::select(PLACE_WORDS).prop_map(str::to_owned),
        1 => "[A-Za-z]{1,3}",
    ]
}

/// One random operation on a tree with owners, creations most often.
fn place_op() -> impl Strategy<Value = PlaceOp> {
    prop_oneof![
        5 => (any::<Index>(), place_name(), proptest::option::of(any::<Index>()))
            .prop_map(|(parent, name, owner)| PlaceOp::Create { parent, name, owner }),
        1 => (any::<Index>(), any::<Index>())
            .prop_map(|(account, parent)| PlaceOp::Move { account, parent }),
        1 => (any::<Index>(), proptest::option::of(any::<Index>()))
            .prop_map(|(account, owner)| PlaceOp::SetOwner { account, owner }),
        1 => any::<Index>().prop_map(|account| PlaceOp::Archive { account }),
    ]
}

/// A fresh book without the starter chart, with three people beside the admin: two whose display
/// name is Sam and one Alex. Returns the directory, the storage, the admin and the three.
async fn people_book() -> (test_support::TestDir, Storage, UserId, Vec<UserId>) {
    let (dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the people").await;
    let mut people = Vec::new();
    for (username, display_name) in [("sam", "Sam"), ("samuel", "Sam"), ("alex", "Alex")] {
        let user = users::create_user(
            &mut tx,
            Some(admin),
            later(),
            &NewUser {
                username: username.to_owned(),
                display_name: display_name.to_owned(),
                password_hash: String::from("hash"),
                is_admin: false,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("cannot create {username}: {error}"));
        people.push(user.id);
    }
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the people: {error}"));
    (dir, storage, admin, people)
}

/// Applies `op` by `admin` in one write transaction, committed on success and dropped on a
/// refusal; a database error fails the case.
async fn apply_place(
    storage: &Storage,
    admin: UserId,
    people: &[UserId],
    op: &PlaceOp,
) -> Result<(), TestCaseError> {
    let accounts = load(storage).await?;
    let pick = |index: &Index| accounts[index.index(accounts.len())].id;
    let owner_of = |owner: &Option<Index>| {
        owner
            .as_ref()
            .map(|index| people[index.index(people.len())])
    };
    let mut tx = begin(storage, "an operation").await;
    let result = match op {
        PlaceOp::Create {
            parent,
            name,
            owner,
        } => {
            create_account(
                &mut tx,
                admin,
                later(),
                &NewAccount {
                    name: name.clone(),
                    parent: pick(parent),
                    owner: owner_of(owner),
                },
            )
            .await
        }
        PlaceOp::Move { account, parent } => {
            move_account(&mut tx, admin, later(), pick(account), pick(parent)).await
        }
        PlaceOp::SetOwner { account, owner } => {
            set_owner(&mut tx, admin, later(), pick(account), owner_of(owner)).await
        }
        PlaceOp::Archive { account } => {
            archive_account(&mut tx, admin, later(), pick(account)).await
        }
    };
    match result {
        Ok(_) => tx
            .commit()
            .await
            .map_err(|error| TestCaseError::fail(format!("cannot commit {op:?}: {error}"))),
        Err(AccountError::Database(error)) => Err(TestCaseError::fail(format!(
            "{op:?} was refused by the database: {error}"
        ))),
        Err(_) => Ok(()),
    }
}

/// The kinds that have a create form on the pages.
const FORM_KINDS: [Kind; 4] = [Kind::Asset, Kind::Liability, Kind::Income, Kind::Expense];

/// Each list of `lists` (its section's line, then its places) is free of two different places with
/// the same line.
fn assert_apart(lists: &[(String, Place, Vec<Place>)]) -> Result<(), TestCaseError> {
    for (label, section, places) in lists {
        let mut seen: BTreeMap<&str, AccountId> = BTreeMap::new();
        for place in std::iter::once(section).chain(places.iter()) {
            if let Some(other) = seen.insert(place.line.as_str(), place.id) {
                prop_assert_eq!(
                    other,
                    place.id,
                    "two places of {} read {:?}: {:?}",
                    label,
                    place.line,
                    places
                );
            }
        }
    }
    Ok(())
}

/// Replays `ops` on [`people_book`] and checks that no list of a create form or of a change form
/// holds two places with the same line.
async fn lines_stay_apart(ops: &[PlaceOp]) -> Result<(), TestCaseError> {
    let (_dir, storage, admin, people) = people_book().await;
    for op in ops {
        apply_place(&storage, admin, &people, op).await?;
    }
    let accounts = load(&storage).await?;
    let mut conn = reader(&storage).await;
    let mut lists = Vec::new();
    for kind in FORM_KINDS {
        let form = chart::new_form(&mut conn, kind, Kept::default())
            .await
            .map_err(|error| TestCaseError::fail(format!("the {kind} form: {error}")))?;
        lists.push((format!("the {kind} form"), form.section, form.places));
    }
    for account in accounts.iter().filter(|account| !account.is_root()) {
        let form = chart::edit_form(&mut conn, account.id, Kept::default())
            .await
            .map_err(|error| TestCaseError::fail(format!("the form of {}: {error}", account.id)))?
            .ok_or_else(|| TestCaseError::fail(format!("{} has no form", account.id)))?;
        if let Some(places) = form.places {
            lists.push((format!("the form of {}", account.id), form.section, places));
        }
    }
    drop(conn);
    assert_apart(&lists)?;
    storage.close().await;
    Ok(())
}

/// Every line a page writes for an account as `storage` holds it now: each place's line in the
/// create forms' lists, and each account's place line on its page.
async fn every_line(
    storage: &Storage,
) -> Result<BTreeMap<(AccountId, bool), String>, TestCaseError> {
    let accounts = load(storage).await?;
    let mut conn = reader(storage).await;
    let mut lines = BTreeMap::new();
    for kind in FORM_KINDS {
        let form = chart::new_form(&mut conn, kind, Kept::default())
            .await
            .map_err(|error| TestCaseError::fail(format!("the {kind} form: {error}")))?;
        for place in std::iter::once(form.section).chain(form.places) {
            lines.insert((place.id, false), place.line);
        }
    }
    for account in accounts.iter().filter(|account| !account.is_root()) {
        let view = chart::account_view(&mut conn, today(), account.id)
            .await
            .map_err(|error| TestCaseError::fail(format!("the page of {}: {error}", account.id)))?
            .ok_or_else(|| TestCaseError::fail(format!("{} has no page", account.id)))?;
        lines.insert((account.id, true), view.place_line);
    }
    Ok(lines)
}

/// Replays `ops` on [`people_book`], reads every line, creates one more account inside the
/// account `parent` picks, named `name`, for the person `owner` picks, and checks that every line
/// read before reads the same after.
async fn lines_stay_put(
    ops: &[PlaceOp],
    parent: &Index,
    name: &str,
    owner: Option<&Index>,
) -> Result<(), TestCaseError> {
    let (_dir, storage, admin, people) = people_book().await;
    for op in ops {
        apply_place(&storage, admin, &people, op).await?;
    }
    let before = every_line(&storage).await?;
    let made = PlaceOp::Create {
        parent: *parent,
        name: name.to_owned(),
        owner: owner.copied(),
    };
    apply_place(&storage, admin, &people, &made).await?;
    let after = every_line(&storage).await?;
    for (key, line) in &before {
        prop_assert_eq!(
            after.get(key),
            Some(line),
            "the line of {:?} changed when another account was made ({:?})",
            key,
            made
        );
    }
    storage.close().await;
    Ok(())
}

/// An amount of an entry: a positive or a negative number of minor units, never zero.
fn amount() -> impl Strategy<Value = i64> {
    prop_oneof![1_i64..=1_000_000, -1_000_000_i64..=-1]
}

/// What an archive must leave as it found it: every account's own amount and roll-up over all
/// dates, the five sections' sums, and how many transactions and postings the book holds.
type Figures = (Vec<(AccountId, Money, Money)>, Vec<KindBalance>, (i64, i64));

/// The [`Figures`] of the book `storage` holds.
async fn figures(storage: &Storage) -> Result<Figures, TestCaseError> {
    let mut conn = reader(storage).await;
    let all = balances::balances_as_of(&mut conn, date("2199-12-31"))
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot read the balances: {error}")))?;
    let accounts = all
        .accounts
        .iter()
        .map(|balance| (balance.account.id, balance.own, balance.total))
        .collect();
    let rows = ledger_rows(&mut conn).await;
    Ok((accounts, all.kinds, rows))
}

/// Builds categories under Expenses and Income (each `(parent, income)` of `categories` inside
/// the section or an earlier category of the same section, the index picking), posts `entries`
/// (a category and an amount) against an account under Assets, then archives the category
/// `target` picks with everything inside it, the deepest first, and checks that the figures are
/// as they were and that nage check reports nothing.
async fn archive_keeps_the_figures(
    categories: &[(Index, bool)],
    entries: &[(Index, i64)],
    target: &Index,
) -> Result<(), TestCaseError> {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the categories").await;
    let assets = common::account_named(&mut tx, "Assets").await;
    let bank = create_account(
        &mut tx,
        admin,
        later(),
        &NewAccount {
            name: String::from("Bank"),
            parent: assets,
            owner: None,
        },
    )
    .await
    .map_err(|error| TestCaseError::fail(format!("cannot create Bank: {error}")))?
    .id;
    let mut made: Vec<(AccountId, bool)> = Vec::new();
    for (number, (parent, income)) in categories.iter().enumerate() {
        let root =
            common::account_named(&mut tx, if *income { "Income" } else { "Expenses" }).await;
        let candidates: Vec<AccountId> = std::iter::once(root)
            .chain(
                made.iter()
                    .filter(|(_, other)| other == income)
                    .map(|(id, _)| *id),
            )
            .collect();
        let created = create_account(
            &mut tx,
            admin,
            later(),
            &NewAccount {
                name: format!("C{number}"),
                parent: candidates[parent.index(candidates.len())],
                owner: None,
            },
        )
        .await;
        match created {
            Ok(account) => made.push((account.id, *income)),
            Err(AccountError::TooDeep { .. }) => {}
            Err(error) => return Err(TestCaseError::fail(format!("category {number}: {error}"))),
        }
    }
    for (category, minor) in entries {
        let (account, _) = made[category.index(made.len())];
        transactions::create_transaction(
            &mut tx,
            admin,
            later(),
            &new_transaction("2026-02-01", &[(account, *minor), (bank, -*minor)]),
        )
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot post {minor}: {error}")))?;
    }
    tx.commit()
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot commit the book: {error}")))?;
    let before = figures(&storage).await?;
    let (chosen, _) = made[target.index(made.len())];
    let accounts = load(&storage).await?;
    let mut order = vec![chosen];
    let mut cursor = 0;
    while cursor < order.len() {
        let holder = order[cursor];
        order.extend(
            accounts
                .iter()
                .filter(|account| account.parent_id == Some(holder))
                .map(|account| account.id),
        );
        cursor += 1;
    }
    let mut tx = begin(&storage, "the archive").await;
    for account in order.iter().rev() {
        archive_account(&mut tx, admin, later(), *account)
            .await
            .map_err(|error| TestCaseError::fail(format!("cannot archive {account}: {error}")))?;
    }
    tx.commit()
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot commit the archive: {error}")))?;
    let after = figures(&storage).await?;
    prop_assert_eq!(&after, &before, "the archive changed a figure");
    let report = check_report(&storage).await;
    prop_assert!(report.is_sound(), "check: {:?}", report.violations());
    storage.close().await;
    Ok(())
}

/// One operation of the looks' property; indices are resolved at replay time.
#[derive(Clone, Debug)]
enum LookOp {
    Create {
        parent: Index,
        name: String,
    },
    Move {
        account: Index,
        parent: Index,
    },
    Post {
        account: Index,
        other: Index,
        minor: i64,
    },
    Opening {
        account: Index,
        minor: i64,
    },
    Archive {
        account: Index,
    },
    Unarchive {
        account: Index,
    },
}

/// The names the looks' property gives new accounts.
const LOOK_WORDS: &[&str] = &["A", "B", "Cash", "x"];

/// One random operation of the looks' property.
fn look_op() -> impl Strategy<Value = LookOp> {
    prop_oneof![
        4 => (any::<Index>(), prop::sample::select(LOOK_WORDS))
            .prop_map(|(parent, name)| LookOp::Create { parent, name: name.to_owned() }),
        1 => (any::<Index>(), any::<Index>())
            .prop_map(|(account, parent)| LookOp::Move { account, parent }),
        2 => (any::<Index>(), any::<Index>(), amount())
            .prop_map(|(account, other, minor)| LookOp::Post { account, other, minor }),
        1 => (any::<Index>(), amount())
            .prop_map(|(account, minor)| LookOp::Opening { account, minor }),
        2 => any::<Index>().prop_map(|account| LookOp::Archive { account }),
        2 => any::<Index>().prop_map(|account| LookOp::Unarchive { account }),
    ]
}

/// Whether a look's answer agrees with what its operation then did: nothing to refuse and a
/// success, or the very refusal (the same variant and the same sentence) the operation returned.
fn agrees(
    look: &Option<AccountError>,
    done: &Result<Account, AccountError>,
    label: &str,
) -> Result<(), TestCaseError> {
    match (look, done) {
        (None, Ok(_)) => Ok(()),
        (Some(said), Err(refused)) => {
            prop_assert_eq!(
                std::mem::discriminant(said),
                std::mem::discriminant(refused),
                "{}: the look said {:?}, the operation {:?}",
                label,
                said,
                refused
            );
            prop_assert_eq!(said.to_string(), refused.to_string(), "{}", label);
            Ok(())
        }
        (look, done) => Err(TestCaseError::fail(format!(
            "{label}: the look said {look:?}, the operation {done:?}"
        ))),
    }
}

/// Looks at `account`'s archive (`archive`) or unarchive, then does it, in one transaction,
/// checks that the two agree and that the look wrote nothing, and commits only when `keep` and
/// the operation succeeded.
async fn look_then_do(
    storage: &Storage,
    admin: UserId,
    account: AccountId,
    archive: bool,
    keep: bool,
) -> Result<(), TestCaseError> {
    let label = format!(
        "the {} of account {account}",
        if archive { "archive" } else { "unarchive" }
    );
    let mut tx = begin(storage, &label).await;
    let before = accounts::accounts(&mut tx)
        .await
        .map_err(|error| TestCaseError::fail(format!("{label}: {error}")))?;
    let rows = ledger_rows(&mut tx).await;
    let look = if archive {
        archive_refusal(&mut tx, account).await
    } else {
        unarchive_refusal(&mut tx, account).await
    }
    .map_err(|error| TestCaseError::fail(format!("{label}: the look failed: {error}")))?;
    let after = accounts::accounts(&mut tx)
        .await
        .map_err(|error| TestCaseError::fail(format!("{label}: {error}")))?;
    prop_assert_eq!(&after, &before, "{}: the look wrote", label);
    prop_assert_eq!(
        ledger_rows(&mut tx).await,
        rows,
        "{}: the look wrote",
        label
    );
    let done = if archive {
        archive_account(&mut tx, admin, later(), account).await
    } else {
        unarchive_account(&mut tx, admin, later(), account).await
    };
    agrees(&look, &done, &label)?;
    if keep && done.is_ok() {
        tx.commit()
            .await
            .map_err(|error| TestCaseError::fail(format!("{label}: cannot commit: {error}")))?;
    }
    Ok(())
}

/// Replays `ops` on a fresh book without the starter chart, each archive and unarchive through
/// [`look_then_do`], then looks at and tries every account's archive and unarchive without keeping
/// them.
async fn looks_agree(ops: &[LookOp]) -> Result<(), TestCaseError> {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    for op in ops {
        let accounts = load(&storage).await?;
        let pick = |index: &Index| accounts[index.index(accounts.len())].id;
        match op {
            LookOp::Archive { account } => {
                look_then_do(&storage, admin, pick(account), true, true).await?;
            }
            LookOp::Unarchive { account } => {
                look_then_do(&storage, admin, pick(account), false, true).await?;
            }
            LookOp::Create { parent, name } => {
                let mut tx = begin(&storage, "a creation").await;
                let new = NewAccount {
                    name: name.clone(),
                    parent: pick(parent),
                    owner: None,
                };
                if create_account(&mut tx, admin, later(), &new).await.is_ok() {
                    tx.commit()
                        .await
                        .map_err(|error| TestCaseError::fail(format!("{op:?}: {error}")))?;
                }
            }
            LookOp::Move { account, parent } => {
                let mut tx = begin(&storage, "a move").await;
                if move_account(&mut tx, admin, later(), pick(account), pick(parent))
                    .await
                    .is_ok()
                {
                    tx.commit()
                        .await
                        .map_err(|error| TestCaseError::fail(format!("{op:?}: {error}")))?;
                }
            }
            LookOp::Post {
                account,
                other,
                minor,
            } => {
                let mut tx = begin(&storage, "an entry").await;
                let entry = new_transaction(
                    "2026-02-01",
                    &[(pick(account), *minor), (pick(other), -*minor)],
                );
                if transactions::create_transaction(&mut tx, admin, later(), &entry)
                    .await
                    .is_ok()
                {
                    tx.commit()
                        .await
                        .map_err(|error| TestCaseError::fail(format!("{op:?}: {error}")))?;
                }
            }
            LookOp::Opening { account, minor } => {
                let mut tx = begin(&storage, "an opening balance").await;
                let opening = NewOpeningBalance {
                    account: pick(account),
                    date: date("2026-01-01"),
                    amount: Money::from_minor(*minor),
                };
                if transactions::create_opening_balance(&mut tx, admin, later(), today(), &opening)
                    .await
                    .is_ok()
                {
                    tx.commit()
                        .await
                        .map_err(|error| TestCaseError::fail(format!("{op:?}: {error}")))?;
                }
            }
        }
    }
    for account in load(&storage).await? {
        for archive in [true, false] {
            look_then_do(&storage, admin, account.id, archive, false).await?;
        }
    }
    storage.close().await;
    Ok(())
}
