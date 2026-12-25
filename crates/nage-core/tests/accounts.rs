//! The chart of accounts (SPEC 6.2, W2, the Core halves of INV-9 to INV-11 and the tree halves of
//! INV-8 and INV-12, decisions 95 and 96): create, rename, move, owner, archive, unarchive, their
//! refusals and their stamps, the reads by id, key and full name. Every database test works inside
//! one write transaction on the standard setup and rolls it back; the live postings a test needs
//! are written by `create_transaction` (decision 104), and a deleted transaction is still
//! planted with unchecked SQL, until the soft delete of milestone 4 slice 2 (decision 98).

mod common;

use nage_core::accounts::{
    self, Account, AccountBoxes, AccountError, AccountId, Action, BoxName, ChangeError, Changed,
    Clash, FormRefusals, Kind, NewAccount, Offers, Refused, Sent, SentBoxes, SystemKey, Word,
    archive_account, archive_refusal, capitals_or_spaces_differ, change_account, create_account,
    create_from_form, move_account, rename_account, set_owner, unarchive_account,
    unarchive_refusal,
};
use nage_core::balances::{self, KindBalance};
use nage_core::book::{self, BookError};
use nage_core::chart::{self, ChartLine};
use nage_core::fold::{self, NameError};
use nage_core::money::{MinorDigits, Money};
use nage_core::setup::{Setup, initialize};
use nage_core::storage::WriteTransaction;
use nage_core::test_support;
use nage_core::transactions;
use nage_core::users::{self, NewUser, UserError, UserId};
use sqlx::AssertSqlSafe;

use common::{
    LATER_SECOND, LATER_TEXT, NOW_TEXT, account_named, assert_sound, begin, currency, date,
    insert_transaction, later, ledger_rows, member, new_transaction, now, post, refusal, roll_back,
    seeded, stamp, standard_setup, today,
};

/// Asserts that `result` is a refusal that `expected` accepts: a match on the variant and its
/// data, never on the `Debug` text.
#[track_caller]
fn assert_refused<T: std::fmt::Debug>(
    result: Result<T, AccountError>,
    expected: impl Fn(&AccountError) -> bool,
    label: &str,
) {
    match result {
        Ok(value) => panic!("{label} was accepted: {value:?}"),
        Err(error) => assert!(expected(&error), "{label}: refused as {error:?}"),
    }
}

/// Whether `error` is a refusal of the name rules for `name_error`.
fn name_refused(error: &AccountError, name_error: NameError) -> bool {
    matches!(error, AccountError::Name { error, .. } if *error == name_error)
}

/// Whether `error` is the refusal of a name a sibling already has.
fn name_taken(error: &AccountError) -> bool {
    matches!(error, AccountError::NameTaken { .. })
}

/// A new account named `name` under `parent`, joint.
fn new(name: &str, parent: AccountId) -> NewAccount {
    NewAccount {
        name: name.to_owned(),
        parent,
        owner: None,
    }
}

/// Creates `name` under `parent` by `by` at `later`, panicking on a refusal.
async fn create(tx: &mut WriteTransaction, by: UserId, name: &str, parent: AccountId) -> Account {
    create_account(tx, by, later(), &new(name, parent))
        .await
        .unwrap_or_else(|error| panic!("cannot create {name}: {error}"))
}

/// `create_account` stores the normalized name under the parent with the parent's kind, no
/// owner, the balance-only flag off, no archive stamp and no key, created and updated by the
/// actor (a member, not the admin who set the book up) at the instant; full names join the
/// path; a chain reaches six segments and no more; the same name may live under two different
/// parents; the reads by id answer the row or `None`.
///
/// Proves: SPEC 6.2 (kinds inherited, depth at most six), W2, INV-9 (Core half: kind and
/// depth), INV-26 (Core half: the created and updated pairs name the acting user), decisions 92
/// and 96.
#[tokio::test]
async fn create_account_inherits_the_kind_checks_the_depth_and_stamps_the_row() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "create").await;
    let editor = member(&mut tx, admin, "editor").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let food = create_account(&mut tx, editor, later(), &new("  Food ", expenses))
        .await
        .unwrap_or_else(|error| panic!("cannot create Food: {error}"));
    assert_eq!(food.name, "Food", "the name is normalized");
    assert_eq!(food.kind, Kind::Expense, "the kind is the parent's");
    assert_eq!(food.parent_id, Some(expenses));
    assert_eq!(food.owner_user_id, None);
    assert!(!food.is_balance_only);
    assert_eq!(food.archived_at, None);
    assert_eq!(food.system_key, None);
    assert!(!food.is_root() && !food.is_system() && !food.is_archived());
    assert_eq!((food.created_by, food.created_at), (editor, later()));
    assert_eq!((food.updated_by, food.updated_at), (editor, later()));
    let full = accounts::full_name(&mut tx, food.id)
        .await
        .unwrap_or_else(|error| panic!("cannot name Food: {error}"));
    assert_eq!(full, "Expenses:Food");

    let mut parent = food.id;
    for name in ["Three", "Four", "Five", "Six"] {
        parent = create(&mut tx, admin, name, parent).await.id;
    }
    let deepest = accounts::full_name(&mut tx, parent)
        .await
        .unwrap_or_else(|error| panic!("cannot name the deepest account: {error}"));
    assert_eq!(deepest, "Expenses:Food:Three:Four:Five:Six");
    assert_refused(
        create_account(&mut tx, admin, later(), &new("Seven", parent)).await,
        |error| {
            matches!(
                error,
                AccountError::TooDeep {
                    depth: 7,
                    inside: false,
                    ..
                }
            )
        },
        "a seventh segment",
    );

    let income = account_named(&mut tx, "Income").await;
    let income_food = create(&mut tx, admin, "Food", income).await;
    assert_eq!(income_food.kind, Kind::Income);
    let children = accounts::children(&mut tx, expenses)
        .await
        .unwrap_or_else(|error| panic!("cannot read the children of Expenses: {error}"));
    assert!(
        children.iter().any(|child| child.id == food.id),
        "Food is not among the children of Expenses"
    );
    let read = accounts::account(&mut tx, food.id)
        .await
        .unwrap_or_else(|error| panic!("cannot read Food: {error}"));
    assert_eq!(read.as_ref(), Some(&food));
    let missing = accounts::account(&mut tx, AccountId(999))
        .await
        .unwrap_or_else(|error| panic!("cannot look up account 999: {error}"));
    assert_eq!(missing, None);
    roll_back(tx, "create").await;
    storage.close().await;
}

/// `create_account` refuses an empty, blank, over-long or colon-bearing name (a fullwidth colon
/// included), a control character, and a name a sibling already has ignoring case, white space,
/// compatibility characters and archive state; the stored name is the normalized one, so a
/// later exact duplicate of it is refused too.
///
/// Proves: SPEC 6.2 (the name rules), INV-10 (Core half), decision 95.
#[tokio::test]
async fn create_account_refuses_bad_names_and_duplicates() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "names").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let long = "x".repeat(65);
    for (name, expected, label) in [
        ("", Some(NameError::Empty), "an empty name"),
        ("   ", Some(NameError::Empty), "a blank name"),
        (
            long.as_str(),
            Some(NameError::TooLong { chars: 65 }),
            "a 65-character name",
        ),
        ("Food:Fruit", Some(NameError::Colon), "a colon"),
        (
            "Food\u{FF1A}Fruit",
            Some(NameError::Colon),
            "a fullwidth colon",
        ),
        ("Food\tFruit", Some(NameError::Control), "a tab"),
        ("groceries", None, "a sibling's name in lowercase"),
        ("GROCERIES", None, "a sibling's name in capitals"),
        (
            "\u{FF27}roceries",
            None,
            "a sibling's name with a fullwidth letter",
        ),
        (
            "\u{210D}ousing",
            None,
            "a sibling's name with a double-struck capital",
        ),
        (
            " Groceries ",
            None,
            "a sibling's name with white space around it",
        ),
    ] {
        assert_refused(
            create_account(&mut tx, admin, later(), &new(name, expenses)).await,
            |error| match expected {
                Some(name_error) => name_refused(error, name_error),
                None => name_taken(error),
            },
            label,
        );
    }
    let dining_out = create(&mut tx, admin, "Dining  Out", expenses).await;
    assert_eq!(dining_out.name, "Dining Out");
    assert_refused(
        create_account(&mut tx, admin, later(), &new("Dining Out", expenses)).await,
        name_taken,
        "the collapsed twin",
    );
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    archive_account(&mut tx, admin, later(), gifts)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Gifts: {error}"));
    assert_refused(
        create_account(&mut tx, admin, later(), &new("gifts", expenses)).await,
        name_taken,
        "an archived sibling's name",
    );
    roll_back(tx, "names").await;
    storage.close().await;
}

/// `create_account` needs an existing, live parent and allows an owner only under Assets or
/// Liabilities and only for an existing user, a deactivated one included.
///
/// Proves: SPEC 6.2 (owners on Assets and Liabilities only), 5.1 (ownership is a label),
/// INV-12 (Core half: nothing live under an archived parent), decision 96.
#[tokio::test]
async fn create_account_checks_the_parent_and_the_owner() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "parents and owners").await;
    let assets = account_named(&mut tx, "Assets").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let equity = account_named(&mut tx, "Equity").await;
    assert_refused(
        create_account(&mut tx, admin, later(), &new("Orphan", AccountId(999))).await,
        |error| matches!(error, AccountError::PlaceNotListed { .. }),
        "an unknown parent",
    );
    let travel = account_named(&mut tx, "Expenses:Travel").await;
    archive_account(&mut tx, admin, later(), travel)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Travel: {error}"));
    assert_refused(
        create_account(&mut tx, admin, later(), &new("Flights", travel)).await,
        |error| {
            matches!(
                error,
                AccountError::ParentArchived { parent, .. } if parent == "Travel"
            )
        },
        "an archived parent",
    );
    for (parent, label) in [(expenses, "an expense"), (equity, "an equity account")] {
        let with_owner = NewAccount {
            owner: Some(admin),
            ..new("Owned", parent)
        };
        assert_refused(
            create_account(&mut tx, admin, later(), &with_owner).await,
            |error| matches!(error, AccountError::OwnerNotAllowed { .. }),
            &format!("an owner on {label}"),
        );
    }
    let unknown_owner = NewAccount {
        owner: Some(UserId(99)),
        ..new("Owned", assets)
    };
    assert_refused(
        create_account(&mut tx, admin, later(), &unknown_owner).await,
        |error| matches!(error, AccountError::OwnerNotListed { .. }),
        "an unknown owner",
    );
    let owned = create_account(
        &mut tx,
        admin,
        later(),
        &NewAccount {
            owner: Some(admin),
            ..new("Admin's Checking", assets)
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create an owned account: {error}"));
    assert_eq!(owned.owner_user_id, Some(admin));
    let retired = member(&mut tx, admin, "retired").await;
    sqlx::query(AssertSqlSafe(format!(
        "UPDATE users SET disabled_by = {}, disabled_at = '{LATER_TEXT}' WHERE id = {}",
        admin.0, retired.0
    )))
    .execute(&mut *tx)
    .await
    .unwrap_or_else(|error| panic!("cannot deactivate the member: {error}"));
    let liabilities = account_named(&mut tx, "Liabilities").await;
    let owned_by_retired = create_account(
        &mut tx,
        admin,
        later(),
        &NewAccount {
            owner: Some(retired),
            ..new("Old Card", liabilities)
        },
    )
    .await
    .unwrap_or_else(|error| panic!("a deactivated owner was refused: {error}"));
    assert_eq!(owned_by_retired.owner_user_id, Some(retired));
    roll_back(tx, "parents and owners").await;
    storage.close().await;
}

/// `rename_account` stores the normalized name and the actor's stamp, allows a change of case
/// alone and the rename of a renamable system account (Uncategorized, which stays found by its
/// key), renames an archived account, and refuses a root, a sibling's name ignoring case, a bad
/// name and an unknown account.
///
/// Proves: SPEC 6.2 (roots never renamed, a non-root system account renamable), INV-10 (Core
/// half), INV-11 (Core half: roots keep their names), W2, decision 96.
#[tokio::test]
async fn rename_account_keeps_roots_and_siblings_apart() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "rename").await;
    let editor = member(&mut tx, admin, "editor").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let renamed = rename_account(&mut tx, editor, later(), groceries, "  Food  Shopping ")
        .await
        .unwrap_or_else(|error| panic!("cannot rename Groceries: {error}"));
    assert_eq!(renamed.name, "Food Shopping");
    assert_eq!((renamed.updated_by, renamed.updated_at), (editor, later()));
    assert_eq!((renamed.created_by, renamed.created_at), (admin, now()));
    let shouted = rename_account(&mut tx, editor, later(), groceries, "FOOD SHOPPING")
        .await
        .unwrap_or_else(|error| panic!("a change of case alone was refused: {error}"));
    assert_eq!(shouted.name, "FOOD SHOPPING");
    let expenses = account_named(&mut tx, "Expenses").await;
    assert_refused(
        rename_account(&mut tx, editor, later(), expenses, "Spending").await,
        |error| matches!(error, AccountError::Section { .. }),
        "renaming a root",
    );
    let uncategorized = account_named(&mut tx, "Expenses:Uncategorized").await;
    let unsorted = rename_account(&mut tx, editor, later(), uncategorized, "Unsorted")
        .await
        .unwrap_or_else(|error| panic!("cannot rename Uncategorized: {error}"));
    assert_eq!(unsorted.name, "Unsorted");
    assert_eq!(unsorted.system_key, Some(SystemKey::Uncategorized));
    let found = accounts::system_account(&mut tx, SystemKey::Uncategorized)
        .await
        .unwrap_or_else(|error| panic!("the renamed system account is lost: {error}"));
    assert_eq!(found.id, uncategorized);
    let full = accounts::full_name(&mut tx, uncategorized)
        .await
        .unwrap_or_else(|error| panic!("cannot name the renamed account: {error}"));
    assert_eq!(full, "Expenses:Unsorted");
    let dining = account_named(&mut tx, "Expenses:Dining").await;
    for (name, expected, label) in [
        ("Housing", None, "a sibling's name"),
        ("housing", None, "a sibling's name in lowercase"),
        ("", Some(NameError::Empty), "an empty name"),
        ("a:b", Some(NameError::Colon), "a colon"),
    ] {
        assert_refused(
            rename_account(&mut tx, editor, later(), dining, name).await,
            |error| match expected {
                Some(name_error) => name_refused(error, name_error),
                None => name_taken(error),
            },
            label,
        );
    }
    assert_refused(
        rename_account(&mut tx, editor, later(), AccountId(999), "Ghost").await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "an unknown account",
    );
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    archive_account(&mut tx, admin, later(), gifts)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Gifts: {error}"));
    let presents = rename_account(&mut tx, editor, later(), gifts, "Presents")
        .await
        .unwrap_or_else(|error| panic!("renaming an archived account was refused: {error}"));
    assert_eq!(presents.name, "Presents");
    assert!(presents.is_archived());
    roll_back(tx, "rename").await;
    storage.close().await;
}

/// `move_account` re-parents within the kind, re-roots the full name and stamps the row with
/// the actor (a member, not the row's creator) and the instant, the created pair staying the
/// creator's; a move under the current parent succeeds and changes no parent; an archived
/// account moves under a live parent and stays archived; it refuses a root, a system account,
/// the account itself or a descendant as the new parent, a parent of another kind, an archived
/// parent, a move that would take the subtree past six segments, a new sibling with the same
/// name, and unknown ids.
///
/// Proves: SPEC 6.2 (moves within the kind, never under a descendant, never past six), INV-8
/// (Core half: roots stay roots), INV-9 (Core half), INV-11 (Core half: system accounts never
/// re-parented), INV-12 (Core half: nothing live under an archived parent), INV-26 (Core half:
/// the updated pair names the acting user), W2, decision 96 (an archived account may be moved).
#[tokio::test]
async fn move_account_checks_kind_descendants_depth_and_names() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "move").await;
    let editor = member(&mut tx, admin, "editor").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let income = account_named(&mut tx, "Income").await;
    let food = create(&mut tx, admin, "Food", expenses).await.id;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let moved = move_account(&mut tx, editor, later(), groceries, food)
        .await
        .unwrap_or_else(|error| panic!("cannot move Groceries under Food: {error}"));
    assert_eq!(moved.parent_id, Some(food));
    assert_eq!(moved.kind, Kind::Expense);
    assert_eq!((moved.updated_by, moved.updated_at), (editor, later()));
    assert_eq!((moved.created_by, moved.created_at), (admin, now()));
    let full = accounts::full_name(&mut tx, groceries)
        .await
        .unwrap_or_else(|error| panic!("cannot name the moved account: {error}"));
    assert_eq!(full, "Expenses:Food:Groceries");

    assert_refused(
        move_account(&mut tx, admin, later(), food, groceries).await,
        |error| {
            matches!(
                error,
                AccountError::MoveUnderDescendant { refused, itself: false }
                    if refused.name.as_deref() == Some("Food")
            )
        },
        "a move under a child",
    );
    assert_refused(
        move_account(&mut tx, admin, later(), food, food).await,
        |error| {
            matches!(
                error,
                AccountError::MoveUnderDescendant { itself: true, .. }
            )
        },
        "a move under itself",
    );
    assert_refused(
        move_account(&mut tx, admin, later(), groceries, income).await,
        |error| {
            matches!(
                error,
                AccountError::KindMismatch { refused, section } if refused.word == Word::Category && section == "Expenses"
            )
        },
        "a move to another kind",
    );
    assert_refused(
        move_account(&mut tx, admin, later(), expenses, income).await,
        |error| matches!(error, AccountError::Section { .. }),
        "moving a root",
    );
    let uncategorized = account_named(&mut tx, "Expenses:Uncategorized").await;
    assert_refused(
        move_account(&mut tx, admin, later(), uncategorized, food).await,
        |error| matches!(error, AccountError::BuiltIn { .. }),
        "moving a system account",
    );
    let travel = account_named(&mut tx, "Expenses:Travel").await;
    archive_account(&mut tx, admin, later(), travel)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Travel: {error}"));
    let dining = account_named(&mut tx, "Expenses:Dining").await;
    let stayed = move_account(&mut tx, admin, later(), dining, expenses)
        .await
        .unwrap_or_else(|error| panic!("a move under the current parent was refused: {error}"));
    assert_eq!(
        stayed.parent_id,
        Some(expenses),
        "a move under the current parent changes no parent"
    );
    assert_refused(
        move_account(&mut tx, admin, later(), dining, travel).await,
        |error| matches!(error, AccountError::ParentArchived { .. }),
        "a move under an archived parent",
    );
    let fees = account_named(&mut tx, "Expenses:Fees").await;
    archive_account(&mut tx, admin, later(), fees)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Fees: {error}"));
    let moved_fees = move_account(&mut tx, admin, later(), fees, food)
        .await
        .unwrap_or_else(|error| panic!("moving an archived account was refused: {error}"));
    assert_eq!(moved_fees.parent_id, Some(food));
    assert!(moved_fees.is_archived());
    let mut parent = expenses;
    let mut chain = Vec::new();
    for name in ["Two", "Three", "Four", "Five"] {
        parent = create(&mut tx, admin, name, parent).await.id;
        chain.push(parent);
    }
    assert_refused(
        move_account(&mut tx, admin, later(), food, chain[3]).await,
        |error| {
            matches!(
                error,
                AccountError::TooDeep {
                    depth: 7,
                    inside: true,
                    ..
                }
            )
        },
        "a two-level subtree under a fifth-level parent",
    );
    let under_four = move_account(&mut tx, admin, later(), food, chain[2])
        .await
        .unwrap_or_else(|error| panic!("a move to the sixth level was refused: {error}"));
    assert_eq!(under_four.parent_id, Some(chain[2]));
    let deepest = accounts::full_name(&mut tx, groceries)
        .await
        .unwrap_or_else(|error| panic!("cannot name Groceries: {error}"));
    assert_eq!(deepest, "Expenses:Two:Three:Four:Food:Groceries");
    assert_refused(
        move_account(&mut tx, admin, later(), dining, AccountId(999)).await,
        |error| matches!(error, AccountError::PlaceNotListed { .. }),
        "an unknown new parent",
    );
    assert_refused(
        move_account(&mut tx, admin, later(), AccountId(999), food).await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "moving an unknown account",
    );
    create(&mut tx, admin, "Dining", food).await;
    assert_refused(
        move_account(&mut tx, admin, later(), dining, food).await,
        name_taken,
        "a move beside a same-named sibling",
    );
    roll_back(tx, "move").await;
    storage.close().await;
}

/// `set_owner` sets and clears the owner of an Assets or Liabilities account and stamps the
/// row with the actor (a member, neither the row's creator nor the new owner) and the instant,
/// the created pair staying the creator's; it gives an archived account an owner, the account
/// staying archived; it refuses an income account, a root, a system account, an unknown user
/// and an unknown account.
///
/// Proves: SPEC 6.2 (owners on Assets and Liabilities only), 5.1, INV-26 (Core half: the
/// updated pair names the acting user), W2, decision 96 (an archived account may be re-owned).
#[tokio::test]
async fn set_owner_is_for_assets_and_liabilities_only() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "owners").await;
    let editor = member(&mut tx, admin, "editor").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let owned = set_owner(&mut tx, editor, later(), checking, Some(admin))
        .await
        .unwrap_or_else(|error| panic!("cannot set the owner of Checking: {error}"));
    assert_eq!(owned.owner_user_id, Some(admin));
    assert_eq!((owned.updated_by, owned.updated_at), (editor, later()));
    assert_eq!((owned.created_by, owned.created_at), (admin, now()));
    let joint = set_owner(&mut tx, admin, later(), checking, None)
        .await
        .unwrap_or_else(|error| panic!("cannot clear the owner of Checking: {error}"));
    assert_eq!(joint.owner_user_id, None);
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let owned_card = set_owner(&mut tx, admin, later(), card, Some(admin))
        .await
        .unwrap_or_else(|error| panic!("cannot set the owner of the card: {error}"));
    assert_eq!(owned_card.owner_user_id, Some(admin));
    let savings = account_named(&mut tx, "Assets:Savings").await;
    archive_account(&mut tx, admin, later(), savings)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Savings: {error}"));
    let owned_savings = set_owner(&mut tx, admin, later(), savings, Some(admin))
        .await
        .unwrap_or_else(|error| panic!("re-owning an archived account was refused: {error}"));
    assert_eq!(owned_savings.owner_user_id, Some(admin));
    assert!(owned_savings.is_archived());
    let salary = account_named(&mut tx, "Income:Salary").await;
    let assets = account_named(&mut tx, "Assets").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    for (account, label) in [(salary, "an income account"), (opening, "a system account")] {
        assert_refused(
            set_owner(&mut tx, admin, later(), account, Some(admin)).await,
            |error| matches!(error, AccountError::OwnerNotAllowed { .. }),
            &format!("an owner on {label}"),
        );
    }
    assert_refused(
        set_owner(&mut tx, admin, later(), assets, Some(admin)).await,
        |error| {
            matches!(
                error,
                AccountError::Section { refused } if refused.name.as_deref() == Some("Assets")
            )
        },
        "an owner on a root",
    );
    assert_refused(
        set_owner(&mut tx, admin, later(), checking, Some(UserId(99))).await,
        |error| matches!(error, AccountError::OwnerNotListed { .. }),
        "an unknown owner",
    );
    assert_refused(
        set_owner(&mut tx, admin, later(), AccountId(999), Some(admin)).await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "an unknown account",
    );
    roll_back(tx, "owners").await;
    storage.close().await;
}

/// `archive_account` stamps the archive instant and the actor (a member, not the row's creator)
/// and refuses a second archive, a live child, a system account or root, a nonzero balance over
/// live postings under Assets (a deleted transaction's postings do not count, and two postings
/// that cancel out do), while the category on the other side of the entry is archived whatever
/// its sum (INV-12 as milestone 3 slice 0 narrows it); `unarchive_account` clears the stamp,
/// writes the updated pair of its own actor (the member again, where the admin archived) and
/// instant (a third one) and refuses a live account and a child whose parent is archived until
/// the parent is unarchived first.
///
/// Proves: SPEC 6.2 (archive: children first, zero balance; unarchive with a live parent),
/// INV-11 (Core half: system accounts never archived), INV-12 (Core half: the archive and
/// unarchive rules), INV-25 (deleted postings excluded), INV-26 (Core half: the updated pair
/// names the acting user), W2, decisions 96 and 104.
#[tokio::test]
async fn archive_and_unarchive_follow_the_tree_and_the_balance() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "archive").await;
    let editor = member(&mut tx, admin, "editor").await;
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    let archived = archive_account(&mut tx, editor, later(), gifts)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Gifts: {error}"));
    assert_eq!(archived.archived_at, Some(later()));
    assert!(archived.is_archived());
    assert_eq!(
        (archived.updated_by, archived.updated_at),
        (editor, later())
    );
    assert_eq!((archived.created_by, archived.created_at), (admin, now()));
    assert_refused(
        archive_account(&mut tx, admin, later(), gifts).await,
        |error| matches!(error, AccountError::AlreadyArchived),
        "a second archive",
    );
    let expenses = account_named(&mut tx, "Expenses").await;
    let food = create(&mut tx, admin, "Food", expenses).await.id;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    move_account(&mut tx, admin, later(), groceries, food)
        .await
        .unwrap_or_else(|error| panic!("cannot move Groceries under Food: {error}"));
    assert_refused(
        archive_account(&mut tx, admin, later(), food).await,
        |error| {
            matches!(
                error,
                AccountError::ChildrenNotArchived { child } if child == "Groceries"
            )
        },
        "a parent with a live child",
    );
    archive_account(&mut tx, admin, later(), groceries)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Groceries: {error}"));
    archive_account(&mut tx, admin, later(), food)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Food after its child: {error}"));
    assert_refused(
        unarchive_account(&mut tx, admin, later(), groceries).await,
        |error| {
            matches!(
                error,
                AccountError::ParentArchivedUnarchiveFirst { parent, .. } if parent == "Food"
            )
        },
        "unarchiving a child under an archived parent",
    );
    let after = stamp(LATER_SECOND + 60);
    let food_again = unarchive_account(&mut tx, editor, after, food)
        .await
        .unwrap_or_else(|error| panic!("cannot unarchive Food: {error}"));
    assert_eq!(food_again.archived_at, None);
    assert_eq!(
        (food_again.updated_by, food_again.updated_at),
        (editor, after)
    );
    assert_eq!(
        (food_again.created_by, food_again.created_at),
        (admin, later())
    );
    let groceries_again = unarchive_account(&mut tx, admin, later(), groceries)
        .await
        .unwrap_or_else(|error| panic!("cannot unarchive Groceries: {error}"));
    assert!(!groceries_again.is_archived());
    let dining = account_named(&mut tx, "Expenses:Dining").await;
    assert_refused(
        unarchive_account(&mut tx, admin, later(), dining).await,
        |error| matches!(error, AccountError::NotArchived),
        "unarchiving a live account",
    );
    let uncategorized = account_named(&mut tx, "Expenses:Uncategorized").await;
    assert_refused(
        archive_account(&mut tx, admin, later(), expenses).await,
        |error| matches!(error, AccountError::Section { .. }),
        "archiving a root",
    );
    assert_refused(
        archive_account(&mut tx, admin, later(), uncategorized).await,
        |error| matches!(error, AccountError::BuiltIn { .. }),
        "archiving a system account",
    );
    assert_refused(
        archive_account(&mut tx, admin, later(), AccountId(999)).await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "archiving an unknown account",
    );

    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let other = account_named(&mut tx, "Income:Other").await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-15",
        &[(checking, 10_000), (salary, -10_000)],
    )
    .await;
    assert_refused(
        archive_account(&mut tx, admin, later(), checking).await,
        |error| {
            matches!(
                error,
                AccountError::BalanceNotZero { kind: Kind::Asset, balance, .. }
                    if *balance == Money::from_minor(10_000)
            )
        },
        "an account with a live balance",
    );
    let salary_archived = archive_account(&mut tx, admin, later(), salary)
        .await
        .unwrap_or_else(|error| panic!("a category with a live balance was refused: {error}"));
    assert!(salary_archived.is_archived());
    post(
        &mut tx,
        admin,
        now(),
        "2026-02-15",
        &[(checking, -10_000), (other, 10_000)],
    )
    .await;
    let closed = archive_account(&mut tx, admin, later(), checking)
        .await
        .unwrap_or_else(|error| {
            panic!("an account whose postings cancel out was refused: {error}")
        });
    assert!(closed.is_archived());
    insert_transaction(
        &mut tx,
        "2026-03-01",
        "manual",
        true,
        NOW_TEXT,
        &[(savings, 5_000), (other, -5_000)],
    )
    .await;
    let unaffected = archive_account(&mut tx, admin, later(), savings)
        .await
        .unwrap_or_else(|error| panic!("a deleted transaction blocked an archive: {error}"));
    assert!(unaffected.is_archived());
    roll_back(tx, "archive").await;
    storage.close().await;
}

/// Full names are built from the root down and resolved segment by segment ignoring case,
/// white space and compatibility characters, archived accounts and roots included; an empty,
/// leading, trailing or doubled segment and an unknown segment resolve to nothing; an unknown
/// id has no full name.
///
/// Proves: SPEC 6.2 (full names join the path with a colon), decision 96.
#[tokio::test]
async fn full_names_resolve_in_both_directions() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "full names").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let food = create(&mut tx, admin, "Food", expenses).await.id;
    move_account(&mut tx, admin, later(), groceries, food)
        .await
        .unwrap_or_else(|error| panic!("cannot move Groceries under Food: {error}"));
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    archive_account(&mut tx, admin, later(), gifts)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Gifts: {error}"));
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    for (full_name, expected) in [
        ("Expenses:Food:Groceries", Some(groceries)),
        ("expenses:food:groceries", Some(groceries)),
        ("EXPENSES:FOOD:GROCERIES", Some(groceries)),
        ("Expenses", Some(expenses)),
        ("Expenses:Food", Some(food)),
        ("Equity:Opening Balances", Some(opening)),
        ("Equity:opening  balances", Some(opening)),
        ("\u{FF25}xpenses:Gifts", Some(gifts)),
        ("Expenses:Groceries", None),
        ("Expenses:Nope", None),
        ("", None),
        (":Expenses", None),
        ("Expenses:", None),
        ("Expenses::Food", None),
        ("Nope", None),
    ] {
        let resolved = accounts::resolve(&mut tx, full_name)
            .await
            .unwrap_or_else(|error| panic!("cannot resolve {full_name:?}: {error}"))
            .map(|account| account.id);
        assert_eq!(resolved, expected, "resolve({full_name:?})");
    }
    let named = accounts::full_name(&mut tx, groceries)
        .await
        .unwrap_or_else(|error| panic!("cannot name Groceries: {error}"));
    assert_eq!(named, "Expenses:Food:Groceries");
    let root = accounts::full_name(&mut tx, expenses)
        .await
        .unwrap_or_else(|error| panic!("cannot name Expenses: {error}"));
    assert_eq!(root, "Expenses");
    assert_refused(
        accounts::full_name(&mut tx, AccountId(999)).await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "the full name of an unknown account",
    );
    roll_back(tx, "full names").await;
    storage.close().await;
}

/// The eight system accounts are found by key; a missing one is reported as such.
///
/// Proves: SPEC 6.2 (the system accounts are found by their keys; a missing one is reported),
/// decision 96.
#[tokio::test]
async fn system_accounts_are_found_by_key_and_a_missing_one_is_reported() {
    let (_dir, storage, _initialized) = seeded(false).await;
    let mut tx = begin(&storage, "system keys").await;
    for key in SystemKey::ALL {
        let account = accounts::system_account(&mut tx, key)
            .await
            .unwrap_or_else(|error| panic!("no {key} account: {error}"));
        assert_eq!(account.system_key, Some(key));
        assert_eq!(account.kind, key.kind());
    }
    sqlx::query("DELETE FROM accounts WHERE system_key = 'uncategorized'")
        .execute(&mut *tx)
        .await
        .unwrap_or_else(|error| panic!("cannot delete Uncategorized: {error}"));
    assert_refused(
        accounts::system_account(&mut tx, SystemKey::Uncategorized).await,
        |error| {
            matches!(
                error,
                AccountError::MissingSystemAccount(SystemKey::Uncategorized)
            )
        },
        "a deleted system account",
    );
    roll_back(tx, "system keys").await;
    storage.close().await;
}

/// Every refusal has its own message that a form can show, and the kinds, keys and ids print
/// as their stored texts.
///
/// Proves: W2 (every refusal explains itself), decision 96.
#[test]
fn account_refusals_explain_themselves() {
    let new_account = Refused {
        word: Word::Account,
        name: None,
        action: Action::Created,
    };
    let savings = |action| Refused {
        word: Word::Account,
        name: Some(String::from("Savings")),
        action,
    };
    let groceries = Refused {
        word: Word::Category,
        name: Some(String::from("Groceries")),
        action: Action::Moved,
    };
    let messages: Vec<String> = [
        AccountError::Name {
            refused: new_account.clone(),
            error: NameError::Empty,
        },
        AccountError::NameTaken {
            refused: new_account.clone(),
            holder: String::from("Assets"),
            name: String::from("Checking"),
            archived: false,
            capitals: true,
            offers: Offers::Name,
        },
        AccountError::NoSuchAccount,
        AccountError::PlaceNotListed {
            refused: new_account.clone(),
        },
        AccountError::OwnerNotListed {
            refused: new_account.clone(),
        },
        AccountError::ParentArchived {
            refused: new_account.clone(),
            parent: String::from("Old savings"),
        },
        AccountError::Section {
            refused: Refused {
                word: Word::Account,
                name: Some(String::from("Assets")),
                action: Action::Renamed,
            },
        },
        AccountError::BuiltIn {
            refused: Refused {
                word: Word::Account,
                name: Some(String::from("Opening Balances")),
                action: Action::Archived,
            },
        },
        AccountError::MoveUnderDescendant {
            refused: savings(Action::Moved),
            itself: false,
        },
        AccountError::TooDeep {
            refused: savings(Action::Moved),
            depth: 7,
            inside: false,
            section: String::from("Assets"),
        },
        AccountError::KindMismatch {
            refused: groceries,
            section: String::from("Expenses"),
        },
        AccountError::OwnerNotAllowed {
            refused: new_account,
        },
        AccountError::ChildrenNotArchived {
            child: String::from("Emergency fund · Sam"),
        },
        AccountError::BalanceNotZero {
            kind: Kind::Asset,
            balance: Money::from_minor(248_015),
            digits: MinorDigits::TWO,
        },
        AccountError::BalanceNotZero {
            kind: Kind::Liability,
            balance: Money::from_minor(120_480),
            digits: MinorDigits::TWO,
        },
        AccountError::ArchivedMeanwhile { kind: Kind::Asset },
        AccountError::AlreadyArchived,
        AccountError::NotArchived,
        AccountError::ParentArchivedUnarchiveFirst {
            parent: String::from("Old savings"),
        },
        AccountError::MissingSystemAccount(SystemKey::Uncategorized),
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(
        messages,
        [
            "Not created. Type a name.",
            "Not created. Assets already has Checking. Capitals and extra spaces do not count. Pick another name.",
            "No account has that number. Pick one from Accounts.",
            "Not created. Pick a place from the list.",
            "Not created. Pick Joint or a name from the list.",
            "Not created. Old savings is archived. Pick another place, or unarchive that one first.",
            "Not saved. Assets is one of the five sections, which stay as they are.",
            "Not archived. Nage itself uses Opening Balances.",
            "Not saved. That place is inside this account. Pick another place.",
            "Not saved. Too deep. That would be level 7, and 6 is the most, counting Assets. Pick a place higher up.",
            "Not saved. Pick a place under Expenses.",
            "Not created. Only accounts under Assets and Liabilities have an owner.",
            "Not archived. Emergency fund · Sam inside it is not archived. Archive that one first.",
            "Not archived. It holds 2,480.15, and only an account at zero can be archived.",
            "Not archived. 1,204.80 is owed on it, and only an account at zero can be archived.",
            "Not saved. This account was archived while you were working, so only its name can change now. Unarchive it first to move it or change its owner.",
            "Not archived. It is archived already.",
            "Not unarchived. It is not archived.",
            "Not unarchived. Old savings, which holds it, is archived. Unarchive that one first.",
            "the system account uncategorized is missing",
        ]
    );
    let mut distinct = messages.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        messages.len(),
        "two refusals share a message"
    );
    assert_eq!(Kind::Liability.to_string(), "liability");
    assert_eq!(SystemKey::OpeningBalances.to_string(), "opening_balances");
    assert_eq!(AccountId(7).to_string(), "7");
    assert_eq!(UserId(3).to_string(), "3");
    assert_eq!("expense".parse::<Kind>(), Ok(Kind::Expense));
    assert!(
        "expenses".parse::<Kind>().is_err(),
        "the plural is not a kind"
    );
    assert_eq!("expenses".parse::<SystemKey>(), Ok(SystemKey::Expenses));
    assert!(
        "expense".parse::<SystemKey>().is_err(),
        "the singular is not a key"
    );
    assert_eq!(Kind::Income.root_key(), SystemKey::Income);
    assert_eq!(
        SystemKey::Uncategorized.parent_key(),
        Some(SystemKey::Expenses)
    );
    assert_eq!(SystemKey::Assets.parent_key(), None);
    assert_eq!(
        Kind::ALL.map(Kind::sign),
        [1, -1, -1, -1, 1],
        "the signs of SPEC 6.3"
    );
    assert_eq!(
        Kind::ALL.map(Kind::allows_owner),
        [true, true, false, false, false]
    );
}

/// The made-up household of the refusal and change tests (decision 139), built through the
/// core's operations on the standard setup with the starter chart: a member Sam; Savings holding
/// Emergency fund and Holiday fund, and a second Holiday fund directly under Assets; Old savings
/// holding Jar, both archived; the archived category Old gym; a chain of Assets accounts down to
/// the fifth level and a chain of categories down to the sixth; Checking holding 2,480.15 against
/// Salary and 1,204.80 owed on the Credit Card against Groceries.
struct Scene {
    admin: UserId,
    sam: UserId,
    assets: AccountId,
    liabilities: AccountId,
    equity: AccountId,
    income: AccountId,
    expenses: AccountId,
    checking: AccountId,
    savings: AccountId,
    cash: AccountId,
    card: AccountId,
    salary: AccountId,
    groceries: AccountId,
    uncategorized: AccountId,
    opening: AccountId,
    emergency: AccountId,
    holiday: AccountId,
    loose_holiday: AccountId,
    old_savings: AccountId,
    jar: AccountId,
    old_gym: AccountId,
    fourth: AccountId,
    fifth: AccountId,
    sixth: AccountId,
}

/// Builds the [`Scene`] in `tx`, the admin `admin` acting.
async fn scene(tx: &mut WriteTransaction, admin: UserId) -> Scene {
    let sam = member(tx, admin, "sam").await;
    let assets = account_named(tx, "Assets").await;
    let liabilities = account_named(tx, "Liabilities").await;
    let equity = account_named(tx, "Equity").await;
    let income = account_named(tx, "Income").await;
    let expenses = account_named(tx, "Expenses").await;
    let checking = account_named(tx, "Assets:Checking").await;
    let savings = account_named(tx, "Assets:Savings").await;
    let cash = account_named(tx, "Assets:Cash").await;
    let card = account_named(tx, "Liabilities:Credit Card").await;
    let salary = account_named(tx, "Income:Salary").await;
    let groceries = account_named(tx, "Expenses:Groceries").await;
    let uncategorized = account_named(tx, "Expenses:Uncategorized").await;
    let opening = account_named(tx, "Equity:Opening Balances").await;
    let emergency = create(tx, admin, "Emergency fund", savings).await.id;
    let holiday = create(tx, admin, "Holiday fund", savings).await.id;
    let loose_holiday = create(tx, admin, "Holiday fund", assets).await.id;
    let old_savings = create(tx, admin, "Old savings", assets).await.id;
    let jar = create(tx, admin, "Jar", old_savings).await.id;
    let old_gym = create(tx, admin, "Old gym", expenses).await.id;
    for archived in [jar, old_savings, old_gym] {
        archive_account(tx, admin, later(), archived)
            .await
            .unwrap_or_else(|error| panic!("cannot archive account {archived}: {error}"));
    }
    let mut level = assets;
    let mut chain = Vec::new();
    for name in ["Level two", "Level three", "Level four", "Level five"] {
        level = create(tx, admin, name, level).await.id;
        chain.push(level);
    }
    let mut category = expenses;
    for name in ["Home", "Repairs", "Roof", "Gutters", "Leaves"] {
        category = create(tx, admin, name, category).await.id;
    }
    post(
        tx,
        admin,
        later(),
        "2026-11-01",
        &[(checking, 248_015), (salary, -248_015)],
    )
    .await;
    post(
        tx,
        admin,
        later(),
        "2026-11-02",
        &[(groceries, 120_480), (card, -120_480)],
    )
    .await;
    Scene {
        admin,
        sam,
        assets,
        liabilities,
        equity,
        income,
        expenses,
        checking,
        savings,
        cash,
        card,
        salary,
        groceries,
        uncategorized,
        opening,
        emergency,
        holiday,
        loose_holiday,
        old_savings,
        jar,
        old_gym,
        fourth: chain[2],
        fifth: chain[3],
        sixth: category,
    }
}

/// The boxes of an account form: the name, the place it goes inside and the owner.
fn sent(name: &str, inside: AccountId, owner: Option<UserId>) -> SentBoxes {
    SentBoxes {
        name: Sent::Value(name.to_owned()),
        inside: Sent::Value(inside),
        owner: Sent::Value(owner),
    }
}

/// The boxes of a category's form, which has no owner.
fn sent_category(name: &str, inside: AccountId) -> SentBoxes {
    SentBoxes {
        owner: Sent::Absent,
        ..sent(name, inside, None)
    }
}

/// The boxes of a create form holding `name` alone: directly under the section, Joint.
fn sent_name(name: &str) -> SentBoxes {
    SentBoxes {
        name: Sent::Value(name.to_owned()),
        inside: Sent::Absent,
        owner: Sent::Absent,
    }
}

/// The refusals of a form `result` holds, panicking when it was accepted or refused otherwise.
#[track_caller]
fn form_refusals(result: Result<Account, AccountError>, label: &str) -> FormRefusals {
    match result {
        Ok(account) => panic!("{label} was accepted: {account:?}"),
        Err(AccountError::Form(refusals)) => *refusals,
        Err(error) => panic!("{label}: refused as {error:?}, not as a form"),
    }
}

/// The refusals of a change `result` holds, panicking when it was saved, clashed or failed.
#[track_caller]
fn change_refusals(result: Result<Changed, ChangeError>, label: &str) -> FormRefusals {
    match result {
        Ok(changed) => panic!("{label} was accepted: {changed:?}"),
        Err(ChangeError::Refused(refusals)) => *refusals,
        Err(error) => panic!("{label}: {error:?}, not refused"),
    }
}

/// The clash of a change `result`, panicking when it was saved, refused or failed.
#[track_caller]
fn clash_of(result: Result<Changed, ChangeError>, label: &str) -> Clash {
    match result {
        Ok(changed) => panic!("{label} was accepted: {changed:?}"),
        Err(ChangeError::Clash(clash)) => *clash,
        Err(error) => panic!("{label}: {error:?}, not a clash"),
    }
}

/// The account a change `result` saved, panicking when it saved nothing or failed.
#[track_caller]
fn saved_by(result: Result<Changed, ChangeError>, label: &str) -> Account {
    match result {
        Ok(Changed::Saved(account)) => account,
        Ok(Changed::Nothing) => panic!("{label} saved nothing"),
        Err(error) => panic!("{label}: {error}"),
    }
}

/// Every account as `tx` sees it: what a refused, clashing or empty change must leave as it
/// found it (decision 99).
async fn chart_rows(tx: &mut WriteTransaction) -> Vec<Account> {
    accounts::accounts(tx)
        .await
        .unwrap_or_else(|error| panic!("cannot read the accounts: {error}"))
}

/// One case of the change form's Inside box: what the request sends, the refusal expected under
/// Inside, and the case's label.
type InsideCase = (SentBoxes, fn(&AccountError) -> bool, &'static str);

/// What a refusal of a new account worded `word` needs of it.
fn new_refused(word: Word) -> Refused {
    Refused {
        word,
        name: None,
        action: Action::Created,
    }
}

/// What a refusal of `action` on the account named `name`, worded `word`, needs of it.
fn refused_at(word: Word, name: &str, action: Action) -> Refused {
    Refused {
        word,
        name: Some(name.to_owned()),
        action,
    }
}

/// `create_account` refuses with the places, names and figures its sentence needs: the word by
/// the section, the holder as a sentence names it (a section by its name, an account by its own
/// name) and the sibling's stored name for a name taken, the depth, the archived place by its own
/// name, and a place or an owner no account or user is.
///
/// Proves: Decision 136 with the pause's P9 and decision 273: each refusal of create_account carries the word, the holder by the section's or its own name, the sibling's name, the depth, the archived place by its own name, and the place or owner that is not in the list.
#[tokio::test]
async fn create_account_refusals_name_their_places() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "create refusals").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let admin = s.admin;
    let refused = |result: Result<Account, AccountError>, label: &str| refusal(result, label);
    let error = refused(
        create_account(&mut tx, admin, later(), &new("", s.assets)).await,
        "an empty name",
    );
    assert!(
        matches!(&error, AccountError::Name { refused, error: NameError::Empty } if *refused == new_refused(Word::Account)),
        "an empty name: {error:?}"
    );
    let error = refused(
        create_account(&mut tx, admin, later(), &new("Bills: Hydro", s.expenses)).await,
        "a colon",
    );
    assert!(
        matches!(&error, AccountError::Name { refused, error: NameError::Colon } if *refused == new_refused(Word::Category)),
        "a colon: {error:?}"
    );
    let error = refused(
        create_account(&mut tx, admin, later(), &new("  checking ", s.assets)).await,
        "a name taken",
    );
    assert!(
        matches!(
            &error,
            AccountError::NameTaken { refused, holder, name, archived: false, capitals: true, offers: Offers::NameOrOwner }
                if *refused == new_refused(Word::Account) && holder == "Assets" && name == "Checking"
        ),
        "a name taken: {error:?}"
    );
    let error = refused(
        create_account(&mut tx, admin, later(), &new("emergency FUND", s.savings)).await,
        "a name taken inside Savings",
    );
    assert!(
        matches!(
            &error,
            AccountError::NameTaken { holder, name, .. }
                if holder == "Savings" && name == "Emergency fund"
        ),
        "a name taken inside Savings: {error:?}"
    );
    let error = refused(
        create_account(&mut tx, admin, later(), &new("Moss", s.sixth)).await,
        "a seventh level",
    );
    assert!(
        matches!(
            &error,
            AccountError::TooDeep { refused, depth: 7, inside: false, section }
                if *refused == new_refused(Word::Category) && section == "Expenses"
        ),
        "a seventh level: {error:?}"
    );
    let error = refused(
        create_account(&mut tx, admin, later(), &new("Coins", s.old_savings)).await,
        "an archived place",
    );
    assert!(
        matches!(
            &error,
            AccountError::ParentArchived { refused, parent }
                if *refused == new_refused(Word::Account) && parent == "Old savings"
        ),
        "an archived place: {error:?}"
    );
    let error = refused(
        create_account(&mut tx, admin, later(), &new("Coins", AccountId(999))).await,
        "a place no account is",
    );
    assert!(
        matches!(&error, AccountError::PlaceNotListed { refused } if refused.name.is_none() && refused.action == Action::Created),
        "a place no account is: {error:?}"
    );
    let with_owner = |name: &str, parent: AccountId, owner: UserId| NewAccount {
        owner: Some(owner),
        ..new(name, parent)
    };
    let error = refused(
        create_account(
            &mut tx,
            admin,
            later(),
            &with_owner("Coins", s.assets, UserId(99)),
        )
        .await,
        "an owner no user is",
    );
    assert!(
        matches!(&error, AccountError::OwnerNotListed { refused } if *refused == new_refused(Word::Account)),
        "an owner no user is: {error:?}"
    );
    let error = refused(
        create_account(
            &mut tx,
            admin,
            later(),
            &with_owner("Rent", s.expenses, s.sam),
        )
        .await,
        "an owner under Expenses",
    );
    assert!(
        matches!(&error, AccountError::OwnerNotAllowed { refused } if *refused == new_refused(Word::Category)),
        "an owner under Expenses: {error:?}"
    );
    assert_sound(&mut tx, "the create refusals").await;
    roll_back(tx, "create refusals").await;
    storage.close().await;
}

/// `rename_account`, `move_account` and `set_owner` name the account by its own name in each
/// refusal, a section as `Section` (an owner given to one included) and a built-in account as
/// `BuiltIn`, with the places the sentences need, each by its own name.
///
/// Proves: Decision 136 with P14 and decision 273: each refusal of rename_account, move_account and set_owner names the account by its own name, a section (an owner given to one included) as Section and a built-in account apart.
#[tokio::test]
async fn rename_move_and_owner_refusals_name_their_places() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "rename, move and owner refusals").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let admin = s.admin;
    let error = refusal(
        rename_account(&mut tx, admin, later(), s.savings, " ").await,
        "an empty new name",
    );
    assert!(
        matches!(
            &error,
            AccountError::Name { refused, error: NameError::Empty }
                if *refused == refused_at(Word::Account, "Savings", Action::Renamed)
        ),
        "an empty new name: {error:?}"
    );
    let error = refusal(
        rename_account(&mut tx, admin, later(), s.holiday, "emergency FUND").await,
        "a sibling's name",
    );
    assert!(
        matches!(
            &error,
            AccountError::NameTaken { refused, holder, name, archived: false, capitals: true, offers: Offers::Name }
                if *refused == refused_at(Word::Account, "Holiday fund", Action::Renamed)
                    && holder == "Savings"
                    && name == "Emergency fund"
        ),
        "a sibling's name: {error:?}"
    );
    let error = refusal(
        rename_account(&mut tx, admin, later(), s.assets, "Things").await,
        "a section renamed",
    );
    assert!(
        matches!(&error, AccountError::Section { refused } if *refused == refused_at(Word::Account, "Assets", Action::Renamed)),
        "a section renamed: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.assets, s.liabilities).await,
        "a section moved",
    );
    assert!(
        matches!(&error, AccountError::Section { refused } if *refused == refused_at(Word::Account, "Assets", Action::Moved)),
        "a section moved: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.opening, s.equity).await,
        "a built-in account moved",
    );
    assert!(
        matches!(&error, AccountError::BuiltIn { refused } if *refused == refused_at(Word::Account, "Opening Balances", Action::Moved)),
        "a built-in account moved: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.savings, s.emergency).await,
        "a move inside itself",
    );
    assert!(
        matches!(
            &error,
            AccountError::MoveUnderDescendant { refused, itself: false }
                if *refused == refused_at(Word::Account, "Savings", Action::Moved)
        ),
        "a move inside itself: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.groceries, s.income).await,
        "a move to another section",
    );
    assert!(
        matches!(
            &error,
            AccountError::KindMismatch { refused, section }
                if *refused == refused_at(Word::Category, "Groceries", Action::Moved) && section == "Expenses"
        ),
        "a move to another section: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.holiday, s.old_savings).await,
        "a move into an archived place",
    );
    assert!(
        matches!(
            &error,
            AccountError::ParentArchived { refused, parent }
                if *refused == refused_at(Word::Account, "Holiday fund", Action::Moved)
                    && parent == "Old savings"
        ),
        "a move into an archived place: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.savings, s.fifth).await,
        "a move too deep",
    );
    assert!(
        matches!(
            &error,
            AccountError::TooDeep { refused, depth: 7, inside: true, section }
                if *refused == refused_at(Word::Account, "Savings", Action::Moved) && section == "Assets"
        ),
        "a move too deep: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.loose_holiday, s.savings).await,
        "a move beside a namesake",
    );
    assert!(
        matches!(
            &error,
            AccountError::NameTaken { refused, holder, name, archived: false, capitals: false, offers: Offers::NameOrPlace }
                if *refused == refused_at(Word::Account, "Holiday fund", Action::Moved)
                    && holder == "Savings"
                    && name == "Holiday fund"
        ),
        "a move beside a namesake: {error:?}"
    );
    let error = refusal(
        move_account(&mut tx, admin, later(), s.savings, AccountId(999)).await,
        "a move to a place no account is",
    );
    assert!(
        matches!(&error, AccountError::PlaceNotListed { refused } if *refused == refused_at(Word::Account, "Savings", Action::Moved)),
        "a move to a place no account is: {error:?}"
    );
    let error = refusal(
        set_owner(&mut tx, admin, later(), s.assets, Some(s.sam)).await,
        "an owner given to a section",
    );
    assert!(
        matches!(&error, AccountError::Section { refused } if *refused == refused_at(Word::Account, "Assets", Action::Changed)),
        "an owner given to a section: {error:?}"
    );
    let error = refusal(
        set_owner(&mut tx, admin, later(), s.groceries, Some(s.sam)).await,
        "an owner given to a category",
    );
    assert!(
        matches!(&error, AccountError::OwnerNotAllowed { refused } if *refused == refused_at(Word::Category, "Groceries", Action::Changed)),
        "an owner given to a category: {error:?}"
    );
    let error = refusal(
        set_owner(&mut tx, admin, later(), s.opening, Some(s.sam)).await,
        "an owner given to a built-in account",
    );
    assert!(
        matches!(&error, AccountError::OwnerNotAllowed { refused } if *refused == refused_at(Word::Account, "Opening Balances", Action::Changed)),
        "an owner given to a built-in account: {error:?}"
    );
    let error = refusal(
        set_owner(&mut tx, admin, later(), s.checking, Some(UserId(99))).await,
        "an owner no user is",
    );
    assert!(
        matches!(&error, AccountError::OwnerNotListed { refused } if *refused == refused_at(Word::Account, "Checking", Action::Changed)),
        "an owner no user is: {error:?}"
    );
    assert_sound(&mut tx, "the rename, move and owner refusals").await;
    roll_back(tx, "rename, move and owner refusals").await;
    storage.close().await;
}

/// `archive_account` and `unarchive_account` name the account and the child or the holder in
/// each refusal, and a balance as the account's own entries over all dates in natural sign, an
/// entry dated after today included, with the book's digits; the sentence says what an account
/// under Assets holds and what is owed on an account under Liabilities, and a category that holds
/// entries is archived (INV-12 as milestone 3 slice 0 narrows it), the refusal for a balance being
/// shown on an account under Assets.
///
/// Proves: Decision 136 and INV-12 with P9: archive and unarchive refusals name the child, the holder and the own entries over all dates in natural sign, in the book's digits, under Liabilities as owed.
#[tokio::test]
async fn archive_and_unarchive_refusals_name_their_places() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "archive refusals").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let admin = s.admin;
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.savings).await,
        "a holder of live accounts",
    );
    assert!(
        matches!(
            &error,
            AccountError::ChildrenNotArchived { child } if child == "Emergency fund"
        ),
        "a holder of live accounts: {error:?}"
    );
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.checking).await,
        "an account holding money",
    );
    assert!(
        matches!(
            &error,
            AccountError::BalanceNotZero { kind: Kind::Asset, balance, digits }
                if *balance == Money::from_minor(248_015)
                    && *digits == MinorDigits::TWO
        ),
        "an account holding money: {error:?}"
    );
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.card).await,
        "a card with money owed on it",
    );
    assert!(
        matches!(
            &error,
            AccountError::BalanceNotZero { kind: Kind::Liability, balance, digits }
                if *balance == Money::from_minor(120_480)
                    && *digits == MinorDigits::TWO
        ),
        "a card with money owed on it: {error:?}"
    );
    assert!(
        error.to_string().contains("1,204.80 is owed on it"),
        "the card's sentence: {error}"
    );
    let checking_error = refusal(
        archive_account(&mut tx, admin, later(), s.checking).await,
        "an account under Assets holding money",
    );
    assert_eq!(
        checking_error.to_string(),
        "Not archived. It holds 2,480.15, and only an account at zero can be archived.",
        "the sentence of an account under Assets"
    );
    let groceries = archive_account(&mut tx, admin, later(), s.groceries)
        .await
        .unwrap_or_else(|error| panic!("a category with entries was refused: {error}"));
    assert!(
        groceries.is_archived(),
        "a category with entries is archived"
    );
    post(
        &mut tx,
        admin,
        later(),
        "2027-01-15",
        &[(s.cash, 2_500), (s.salary, -2_500)],
    )
    .await;
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.cash).await,
        "an account whose money comes after today",
    );
    assert!(
        matches!(
            &error,
            AccountError::BalanceNotZero { balance, .. }
                if *balance == Money::from_minor(2_500)
        ),
        "an account whose money comes after today: {error:?}"
    );
    let error = refusal(
        unarchive_account(&mut tx, admin, later(), s.jar).await,
        "an unarchive inside an archived holder",
    );
    assert!(
        matches!(
            &error,
            AccountError::ParentArchivedUnarchiveFirst { parent } if parent == "Old savings"
        ),
        "an unarchive inside an archived holder: {error:?}"
    );
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.old_savings).await,
        "a second archive",
    );
    assert!(
        matches!(&error, AccountError::AlreadyArchived),
        "a second archive: {error:?}"
    );
    let error = refusal(
        unarchive_account(&mut tx, admin, later(), s.checking).await,
        "an unarchive of a live account",
    );
    assert!(
        matches!(&error, AccountError::NotArchived),
        "an unarchive of a live account: {error:?}"
    );
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.uncategorized).await,
        "a built-in category archived",
    );
    assert!(
        matches!(&error, AccountError::BuiltIn { refused } if *refused == refused_at(Word::Category, "Uncategorized", Action::Archived)),
        "a built-in category archived: {error:?}"
    );
    let error = refusal(
        archive_account(&mut tx, admin, later(), s.liabilities).await,
        "a section archived",
    );
    assert!(
        matches!(&error, AccountError::Section { refused } if *refused == refused_at(Word::Account, "Liabilities", Action::Archived)),
        "a section archived: {error:?}"
    );
    assert_sound(&mut tx, "the archive refusals").await;
    roll_back(tx, "archive refusals").await;
    storage.close().await;
}

/// Every account refusal as the operations produce it on the made-up household, in its two
/// parts (what was not done, then the line), a number no account has as the line alone: one
/// text snapshot of every sentence.
///
/// Proves: Decision 248 as milestone 3 slice 0 builds it, with decision 136, P4, P9 and P14: every account refusal, produced by the operations on a made-up book, in its two parts, pinned as one text snapshot.
#[tokio::test]
async fn the_account_refusals_in_words() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "the refusals in words").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let admin = s.admin;
    let mut said: Vec<(&str, String)> = Vec::new();
    let label = "A new account with an empty name, under Assets";
    let result = create_account(&mut tx, admin, later(), &new("", s.assets)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new category named Bills: Hydro, under Expenses";
    let result = create_account(&mut tx, admin, later(), &new("Bills: Hydro", s.expenses)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings renamed to a name of 71 characters";
    let result = rename_account(&mut tx, admin, later(), s.savings, &"x".repeat(71)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings renamed to a name with a tab in it";
    let result = rename_account(&mut tx, admin, later(), s.savings, "Rainy\tday").await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new account named with an escape character in it, under Assets";
    let result = create_account(&mut tx, admin, later(), &new("Pay\u{1b}day", s.assets)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new account named checking, under Assets";
    let result = create_account(&mut tx, admin, later(), &new("checking", s.assets)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Assets:Holiday fund moved inside Savings, which holds a Holiday fund";
    let result = move_account(&mut tx, admin, later(), s.loose_holiday, s.savings).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings moved inside its own Emergency fund";
    let result = move_account(&mut tx, admin, later(), s.savings, s.emergency).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings moved inside itself";
    let result = move_account(&mut tx, admin, later(), s.savings, s.savings).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new category inside a category at the sixth level";
    let result = create_account(&mut tx, admin, later(), &new("Moss", s.sixth)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings, which holds Emergency fund, moved inside an account at the fifth level";
    let result = move_account(&mut tx, admin, later(), s.savings, s.fifth).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Groceries moved under Income";
    let result = move_account(&mut tx, admin, later(), s.groceries, s.income).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new account inside the archived Old savings";
    let result = create_account(&mut tx, admin, later(), &new("Coins", s.old_savings)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Holiday fund moved inside the archived Old savings";
    let result = move_account(&mut tx, admin, later(), s.holiday, s.old_savings).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings archived while Emergency fund inside it is not";
    let result = archive_account(&mut tx, admin, later(), s.savings).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Checking archived while it holds 2,480.15";
    let result = archive_account(&mut tx, admin, later(), s.checking).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Credit Card archived while 1,204.80 is owed on it";
    let result = archive_account(&mut tx, admin, later(), s.card).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Jar unarchived while Old savings, which holds it, is archived";
    let result = unarchive_account(&mut tx, admin, later(), s.jar).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Opening Balances archived";
    let result = archive_account(&mut tx, admin, later(), s.opening).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Opening Balances moved";
    let result = move_account(&mut tx, admin, later(), s.opening, s.equity).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Assets renamed";
    let result = rename_account(&mut tx, admin, later(), s.assets, "Things").await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Assets moved";
    let result = move_account(&mut tx, admin, later(), s.assets, s.liabilities).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Assets archived";
    let result = archive_account(&mut tx, admin, later(), s.assets).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "An owner given to Assets";
    let result = set_owner(&mut tx, admin, later(), s.assets, Some(s.sam)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new category with an owner, under Expenses";
    let rent = NewAccount {
        owner: Some(s.sam),
        ..new("Rent", s.expenses)
    };
    let result = create_account(&mut tx, admin, later(), &rent).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "An owner given to Groceries";
    let result = set_owner(&mut tx, admin, later(), s.groceries, Some(s.sam)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new account inside a place the list does not offer";
    let elsewhere = SentBoxes {
        inside: Sent::Value(s.card),
        ..sent_name("Spare")
    };
    let result = create_from_form(&mut tx, admin, later(), Kind::Asset, &elsewhere).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new account with an owner the list does not offer";
    let nobody = SentBoxes {
        owner: Sent::Value(Some(UserId(99))),
        ..sent_name("Spare")
    };
    let result = create_from_form(&mut tx, admin, later(), Kind::Asset, &nobody).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings moved inside a place the list does not offer";
    let result = move_account(&mut tx, admin, later(), s.savings, AccountId(999)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings given an owner the list does not offer";
    let result = set_owner(&mut tx, admin, later(), s.savings, Some(UserId(99))).await;
    said.push((label, refusal(result, label).to_string()));
    let label =
        "A full change form of Old savings saved with another place after another save archived it";
    let result = change_account(
        &mut tx,
        admin,
        later(),
        s.old_savings,
        &sent("Old savings", s.assets, None),
        &sent("Old savings", s.savings, None),
    )
    .await;
    said.push((label, refusal(result, label).to_string()));
    let label =
        "A full change form of Old gym saved with another place after another save archived it";
    let result = change_account(
        &mut tx,
        admin,
        later(),
        s.old_gym,
        &sent_category("Old gym", s.expenses),
        &sent_category("Old gym", s.groceries),
    )
    .await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Old savings archived a second time";
    let result = archive_account(&mut tx, admin, later(), s.old_savings).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Checking unarchived while it is not archived";
    let result = unarchive_account(&mut tx, admin, later(), s.checking).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A change of Savings's name after another save changed its name";
    let result = change_account(
        &mut tx,
        admin,
        later(),
        s.savings,
        &sent("Savings box", s.assets, None),
        &sent("Rainy day", s.assets, None),
    )
    .await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A change of Savings's name and owner after another save changed both";
    let result = change_account(
        &mut tx,
        admin,
        later(),
        s.savings,
        &sent("Savings box", s.assets, Some(s.sam)),
        &sent("Rainy day", s.assets, Some(admin)),
    )
    .await;
    said.push((label, refusal(result, label).to_string()));
    move_account(&mut tx, admin, later(), s.cash, s.savings)
        .await
        .unwrap_or_else(|error| panic!("cannot move Cash inside Savings: {error}"));
    set_owner(&mut tx, admin, later(), s.cash, Some(s.sam))
        .await
        .unwrap_or_else(|error| panic!("cannot give Cash to Sam: {error}"));
    let label = "A change of Cash's place and owner after another save changed both";
    let result = change_account(
        &mut tx,
        admin,
        later(),
        s.cash,
        &sent("Cash", s.assets, None),
        &sent("Cash", s.checking, Some(admin)),
    )
    .await;
    said.push((label, refusal(result, label).to_string()));
    let label =
        "A new account named Old savings, under Assets, which holds the archived Old savings";
    let result = create_account(&mut tx, admin, later(), &new("Old savings", s.assets)).await;
    said.push((label, refusal(result, label).to_string()));
    let stray_gym = create(&mut tx, admin, "Old gym", s.groceries).await.id;
    let label = "An Old gym moved from Groceries under Expenses, which holds the archived Old gym";
    let result = move_account(&mut tx, admin, later(), stray_gym, s.expenses).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "A new account named with the angle, under Assets";
    let result = create_account(&mut tx, admin, later(), &new("Jar \u{203A} Sam", s.assets)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Savings renamed to a name with the middle dot";
    let result = rename_account(&mut tx, admin, later(), s.savings, "Jar \u{00B7} Sam").await;
    said.push((label, refusal(result, label).to_string()));
    let home = account_named(&mut tx, "Expenses:Home").await;
    let label = "Home, which holds four levels of sub-categories, moved inside Groceries";
    let result = move_account(&mut tx, admin, later(), home, s.groceries).await;
    said.push((label, refusal(result, label).to_string()));
    post(
        &mut tx,
        admin,
        later(),
        "2026-11-03",
        &[(s.cash, -3_520), (s.salary, 3_520)],
    )
    .await;
    let label = "Cash archived while it is overdrawn by 35.20";
    let result = archive_account(&mut tx, admin, later(), s.cash).await;
    said.push((label, refusal(result, label).to_string()));
    let loan = create(&mut tx, admin, "Loan", s.liabilities).await.id;
    post(
        &mut tx,
        admin,
        later(),
        "2026-11-04",
        &[(loan, 3_000), (s.salary, -3_000)],
    )
    .await;
    let label = "Loan archived while it is in credit by 30.00";
    let result = archive_account(&mut tx, admin, later(), loan).await;
    said.push((label, refusal(result, label).to_string()));
    let owned = |name: &str, parent: AccountId| NewAccount {
        owner: Some(s.sam),
        ..new(name, parent)
    };
    let wallet = create_account(&mut tx, admin, later(), &owned("Wallet", s.assets))
        .await
        .unwrap_or_else(|error| panic!("cannot create Wallet: {error}"))
        .id;
    create_account(&mut tx, admin, later(), &owned("Coins", wallet))
        .await
        .unwrap_or_else(|error| panic!("cannot create Coins: {error}"));
    let label =
        "A new account of sam's named coins inside Wallet, which is sam's and holds sam's Coins";
    let result = create_account(&mut tx, admin, later(), &owned("coins", wallet)).await;
    said.push((label, refusal(result, label).to_string()));
    let joint_coins = create(&mut tx, admin, "Coins", wallet).await.id;
    let label =
        "A new joint account named coins inside Wallet, which is sam's and holds a joint Coins too";
    let result = create_account(&mut tx, admin, later(), &new("coins", wallet)).await;
    said.push((label, refusal(result, label).to_string()));
    let label =
        "The joint Coins inside Wallet, which is sam's, given to sam, who has a Coins there";
    let result = set_owner(&mut tx, admin, later(), joint_coins, Some(s.sam)).await;
    said.push((label, refusal(result, label).to_string()));
    archive_account(&mut tx, admin, later(), joint_coins)
        .await
        .unwrap_or_else(|error| panic!("cannot archive the joint Coins: {error}"));
    let sams_rainy = create_account(&mut tx, admin, later(), &owned("Rainy day", s.assets))
        .await
        .unwrap_or_else(|error| panic!("cannot create sam's Rainy day: {error}"))
        .id;
    let label = "A new account of sam's named Rainy day, under Assets, which holds sam's Rainy day";
    let result = create_account(&mut tx, admin, later(), &owned("Rainy day", s.assets)).await;
    said.push((label, refusal(result, label).to_string()));
    let joint_rainy = create(&mut tx, admin, "Rainy day", s.assets).await.id;
    let label = "The joint Rainy day under Assets given to sam, who has a Rainy day there";
    let result = set_owner(&mut tx, admin, later(), joint_rainy, Some(s.sam)).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "The Rainy day of sam's under Assets made joint, where a joint Rainy day stands";
    let result = set_owner(&mut tx, admin, later(), sams_rainy, None).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "Wallet archived while Coins, which is sam's, inside it is not";
    let result = archive_account(&mut tx, admin, later(), wallet).await;
    said.push((label, refusal(result, label).to_string()));
    let label = "An account number nobody has";
    let result = rename_account(&mut tx, admin, later(), AccountId(999), "Ghost").await;
    said.push((label, refusal(result, label).to_string()));
    let refusals = said
        .iter()
        .map(|(label, sentence)| format!("{label}:\n{sentence}"))
        .collect::<Vec<String>>()
        .join("\n\n");
    insta::assert_snapshot!("account_refusals", refusals);
    assert_sound(&mut tx, "the refusals in words").await;
    roll_back(tx, "the refusals in words").await;
    storage.close().await;
}

/// `create_from_form` returns every refusal of the form at once, at most one per box in the
/// order name, inside, owner, leaves the name taken out when the place or the owner itself is
/// refused, and writes nothing; a form without a problem creates the account where it was asked,
/// for the owner chosen, Joint when the box is empty; a name taken inside a person's account names
/// that account with its person.
///
/// Proves: Decision 132 with P3, decision 99 and SPEC decision 288: create_from_form returns every refusal at once, one per box in the order name, inside, owner, leaves out the name taken when the place or the owner is refused, and writes nothing.
#[tokio::test]
async fn a_create_form_refused_in_two_boxes_writes_nothing() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a form refused in two boxes").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let admin = s.admin;
    let before = chart_rows(&mut tx).await;
    let three = sent("Bills: Hydro", s.old_savings, Some(UserId(99)));
    let refusals = form_refusals(
        create_from_form(&mut tx, admin, later(), Kind::Asset, &three).await,
        "a form with three problems",
    );
    assert!(refusals.top.is_none(), "a top refusal: {refusals:?}");
    assert!(
        matches!(
            &refusals.name,
            Some(AccountError::Name {
                error: NameError::Colon,
                ..
            })
        ),
        "the name box: {refusals:?}"
    );
    assert!(
        matches!(&refusals.inside, Some(AccountError::ParentArchived { parent, .. }) if parent == "Old savings"),
        "the inside box: {refusals:?}"
    );
    assert!(
        matches!(&refusals.owner, Some(AccountError::OwnerNotListed { .. })),
        "the owner box: {refusals:?}"
    );
    let sentences = refusals.to_string();
    let name_at = sentences.find("A name cannot hold a colon");
    let inside_at = sentences.find("is archived. Pick another place");
    let owner_at = sentences.find("Pick Joint or a name");
    assert!(
        name_at < inside_at && inside_at < owner_at && name_at.is_some(),
        "the sentences in the order name, inside, owner: {sentences}"
    );
    let taken_but_refused = sent("Jar", s.old_savings, None);
    let refusals = form_refusals(
        create_from_form(&mut tx, admin, later(), Kind::Asset, &taken_but_refused).await,
        "a name taken in a refused place",
    );
    assert!(
        refusals.name.is_none(),
        "the name taken in a refused place is left out: {refusals:?}"
    );
    assert!(
        refusals.inside.is_some() && refusals.owner.is_none(),
        "{refusals:?}"
    );
    let taken = SentBoxes {
        owner: Sent::Value(Some(UserId(99))),
        ..sent_name("checking")
    };
    let refusals = form_refusals(
        create_from_form(&mut tx, admin, later(), Kind::Asset, &taken).await,
        "a name taken and an owner no user is",
    );
    assert!(
        refusals.name.is_none(),
        "the name taken for a refused owner is left out: {refusals:?}"
    );
    assert!(refusals.inside.is_none(), "the inside box: {refusals:?}");
    assert!(
        matches!(&refusals.owner, Some(AccountError::OwnerNotListed { .. })),
        "the owner box: {refusals:?}"
    );
    let refusals = form_refusals(
        create_from_form(
            &mut tx,
            admin,
            later(),
            Kind::Asset,
            &sent("holiday FUND", s.savings, None),
        )
        .await,
        "a name taken inside Savings",
    );
    assert!(
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, .. }) if holder == "Savings" && name == "Holiday fund"),
        "the name box names the place chosen: {refusals:?}"
    );
    assert_eq!(
        chart_rows(&mut tx).await,
        before,
        "a refused form wrote nothing"
    );
    let rainy = create_from_form(
        &mut tx,
        admin,
        later(),
        Kind::Asset,
        &sent(" Rainy  day ", s.savings, Some(s.sam)),
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create Rainy day: {error}"));
    assert_eq!(rainy.name, "Rainy day");
    assert_eq!(rainy.parent_id, Some(s.savings));
    assert_eq!(rainy.owner_user_id, Some(s.sam));
    assert_eq!((rainy.created_by, rainy.created_at), (admin, later()));
    create_from_form(
        &mut tx,
        admin,
        later(),
        Kind::Asset,
        &sent("Coins", rainy.id, None),
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create Coins: {error}"));
    let refusals = form_refusals(
        create_from_form(
            &mut tx,
            admin,
            later(),
            Kind::Asset,
            &sent("coins", rainy.id, None),
        )
        .await,
        "a name taken inside sam's Rainy day",
    );
    assert!(
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, .. }) if holder == "Rainy day \u{00B7} sam" && name == "Coins \u{00B7} Joint"),
        "the name box names the place chosen with its person: {refusals:?}"
    );
    let piggy = create_from_form(
        &mut tx,
        admin,
        later(),
        Kind::Asset,
        &sent("Piggy bank", s.assets, Some(s.sam)),
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create Piggy bank: {error}"))
    .id;
    archive_account(&mut tx, admin, later(), piggy)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Piggy bank: {error}"));
    let refusals = form_refusals(
        create_from_form(
            &mut tx,
            admin,
            later(),
            Kind::Asset,
            &sent("Pennies", piggy, None),
        )
        .await,
        "a place inside sam's archived Piggy bank",
    );
    assert_eq!(
        refusals
            .inside
            .as_ref()
            .and_then(AccountError::line)
            .as_deref(),
        Some(
            "Piggy bank \u{00B7} sam is archived. Pick another place, or unarchive that one first."
        ),
        "the inside box names the archived place chosen with its person: {refusals:?}"
    );
    let tips = create_from_form(&mut tx, admin, later(), Kind::Income, &sent_name("Tips"))
        .await
        .unwrap_or_else(|error| panic!("cannot create Tips: {error}"));
    assert_eq!(tips.parent_id, Some(s.income));
    assert_eq!(tips.owner_user_id, None, "an empty owner box is Joint");
    assert_eq!(tips.kind, Kind::Income);
    assert_sound(&mut tx, "a form refused in two boxes").await;
    roll_back(tx, "a form refused in two boxes").await;
    storage.close().await;
}

/// The create form refuses under Inside, as not in the list, a number no account has, a
/// malformed one, a place in another section, another section and a built-in account, and a
/// place at the sixth level as too deep, the new account at the seventh; and
/// under Owner, as not in the list, a number no user has, a malformed one and a deactivated
/// user; an owner sent to a category's form is refused as not allowed.
///
/// Proves: Decisions 132 and 136 with P3 and P6: an unknown or malformed number, another section's place, a section or a built-in account under Inside, an unknown, malformed or deactivated owner under Owner, as not in the list.
#[tokio::test]
async fn the_create_form_refuses_what_its_lists_do_not_offer() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "the create form's lists").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let admin = s.admin;
    let before = chart_rows(&mut tx).await;
    for (under, inside, label) in [
        (
            Kind::Asset,
            Sent::Value(AccountId(999)),
            "a number no account has",
        ),
        (Kind::Asset, Sent::Malformed, "a malformed number"),
        (
            Kind::Asset,
            Sent::Value(s.groceries),
            "a place in another section",
        ),
        (Kind::Asset, Sent::Value(s.liabilities), "another section"),
        (
            Kind::Asset,
            Sent::Value(s.opening),
            "a built-in account of Equity",
        ),
        (
            Kind::Expense,
            Sent::Value(s.uncategorized),
            "a built-in category",
        ),
        (Kind::Expense, Sent::Value(s.salary), "an income category"),
    ] {
        let boxes = SentBoxes {
            inside,
            ..sent_name("Spare")
        };
        let refusals = form_refusals(
            create_from_form(&mut tx, admin, later(), under, &boxes).await,
            label,
        );
        assert!(
            matches!(
                &refusals.inside,
                Some(AccountError::PlaceNotListed { refused }) if refused.name.is_none() && refused.action == Action::Created
            ),
            "{label}: {refusals:?}"
        );
        assert!(
            refusals.name.is_none() && refusals.owner.is_none() && refusals.top.is_none(),
            "{label}: {refusals:?}"
        );
    }
    let deep = SentBoxes {
        inside: Sent::Value(s.sixth),
        ..sent_name("Moss")
    };
    let refusals = form_refusals(
        create_from_form(&mut tx, admin, later(), Kind::Expense, &deep).await,
        "a place at the sixth level",
    );
    assert!(
        matches!(
            &refusals.inside,
            Some(AccountError::TooDeep {
                depth: 7,
                inside: false,
                ..
            })
        ),
        "a place at the sixth level: {refusals:?}"
    );
    let retired = member(&mut tx, admin, "retired").await;
    test_support::deactivate_unchecked(&mut tx, retired, admin, later()).await;
    for (owner, label) in [
        (Sent::Value(Some(UserId(99))), "a number no user has"),
        (Sent::Malformed, "a malformed owner"),
        (Sent::Value(Some(retired)), "a deactivated user"),
    ] {
        let boxes = SentBoxes {
            owner,
            ..sent_name("Spare")
        };
        let refusals = form_refusals(
            create_from_form(&mut tx, admin, later(), Kind::Liability, &boxes).await,
            label,
        );
        assert!(
            matches!(&refusals.owner, Some(AccountError::OwnerNotListed { refused }) if refused.word == Word::Account),
            "{label}: {refusals:?}"
        );
        assert!(
            refusals.name.is_none() && refusals.inside.is_none(),
            "{label}: {refusals:?}"
        );
    }
    let owned_category = SentBoxes {
        owner: Sent::Value(Some(s.sam)),
        ..sent_name("Rent")
    };
    let refusals = form_refusals(
        create_from_form(&mut tx, admin, later(), Kind::Expense, &owned_category).await,
        "an owner sent to a category's form",
    );
    assert!(
        matches!(&refusals.top, Some(AccountError::OwnerNotAllowed { refused }) if refused.word == Word::Category)
            && refusals.owner.is_none(),
        "an owner sent to a category's form: {refusals:?}"
    );
    let malformed_on_income = SentBoxes {
        owner: Sent::Malformed,
        ..sent_name("Tips")
    };
    let refusals = form_refusals(
        create_from_form(&mut tx, admin, later(), Kind::Income, &malformed_on_income).await,
        "a malformed owner sent to an income category's form",
    );
    assert!(
        matches!(&refusals.top, Some(AccountError::OwnerNotAllowed { refused }) if refused.word == Word::Category)
            && refusals.owner.is_none(),
        "a malformed owner sent to an income category's form: {refusals:?}"
    );
    assert_eq!(
        chart_rows(&mut tx).await,
        before,
        "the refused forms wrote nothing"
    );
    assert_sound(&mut tx, "the create form's lists").await;
    roll_back(tx, "the create form's lists").await;
    storage.close().await;
}

/// `change_account` judges each box against what the form showed: the name after it is
/// normalized, a box the request does not carry as unchanged; it saves only the boxes the person
/// changed, keeping what another save wrote in the others, and writes the updated pair of the
/// acting user and instant, the created pair untouched; an owner changed back to Joint, and a
/// name and an owner changed in one save, are written.
///
/// Proves: Decision 134 with P2 and INV-26: changed is judged per box against what the form showed, the name normalized, a box not sent unchanged; another save's other boxes are kept and the updated pair stamped.
#[tokio::test]
async fn change_account_saves_only_the_changed_boxes() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "changed boxes").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let shown = sent("Savings", s.assets, None);
    set_owner(&mut tx, s.admin, later(), s.savings, Some(s.admin))
        .await
        .unwrap_or_else(|error| panic!("the other save failed: {error}"));
    let at = stamp(LATER_SECOND + 60);
    let saved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            at,
            s.savings,
            &shown,
            &sent("  Rainy   day ", s.assets, None),
        )
        .await,
        "a new name",
    );
    assert_eq!(saved.name, "Rainy day", "the name is normalized");
    assert_eq!(saved.parent_id, Some(s.assets));
    assert_eq!(
        saved.owner_user_id,
        Some(s.admin),
        "the other save's owner is kept"
    );
    assert_eq!((saved.updated_by, saved.updated_at), (s.sam, at));
    assert_eq!((saved.created_by, saved.created_at), (s.admin, now()));
    let shown = sent("Rainy day", s.assets, Some(s.admin));
    let wanted = SentBoxes {
        name: Sent::Absent,
        inside: Sent::Absent,
        owner: Sent::Value(Some(s.sam)),
    };
    let later_still = stamp(LATER_SECOND + 120);
    let saved = saved_by(
        change_account(&mut tx, s.admin, later_still, s.savings, &shown, &wanted).await,
        "a new owner alone",
    );
    assert_eq!(saved.name, "Rainy day", "a box not sent is unchanged");
    assert_eq!(saved.owner_user_id, Some(s.sam));
    assert_eq!((saved.updated_by, saved.updated_at), (s.admin, later_still));
    let saved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            later_still,
            s.savings,
            &sent("Rainy day", s.assets, Some(s.sam)),
            &sent("Rainy day", s.assets, None),
        )
        .await,
        "an owned account made joint again",
    );
    assert_eq!(saved.owner_user_id, None, "Joint is a change of owner");
    let saved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            later_still,
            s.checking,
            &sent("Checking", s.assets, None),
            &sent("Main account", s.assets, Some(s.sam)),
        )
        .await,
        "a new name and a new owner in one save",
    );
    assert_eq!(
        (saved.name.as_str(), saved.owner_user_id),
        ("Main account", Some(s.sam)),
        "both boxes are written"
    );
    let moved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.groceries,
            &sent_category("Groceries", s.expenses),
            &sent_category("groceries", s.expenses),
        )
        .await,
        "a change of capitals alone",
    );
    assert_eq!(moved.name, "groceries", "a change of capitals is a change");
    let moved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.holiday,
            &sent("Holiday fund", s.savings, None),
            &sent("Holiday fund", s.checking, None),
        )
        .await,
        "a move",
    );
    assert_eq!(moved.parent_id, Some(s.checking));
    assert_sound(&mut tx, "changed boxes").await;
    roll_back(tx, "changed boxes").await;
    storage.close().await;
}

/// A box the person changed that another save changed since the form was shown, to another
/// value, is a clash: it names the clashing boxes, every box the person changed and what is
/// saved, is judged before every refusal, and writes nothing; two saves of the same value do
/// not clash; a shown value that is malformed counts as changed by another save, and a malformed
/// value sent in a box another save changed is a clash.
///
/// Proves: Decision 134 with P2: a box another save changed meanwhile to another value is a clash naming the boxes, what is saved and what was changed, judged first, nothing written; the same value is no clash.
#[tokio::test]
async fn change_account_refuses_a_clash_and_writes_nothing() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a clash").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let shown = sent("Savings", s.assets, None);
    rename_account(&mut tx, s.sam, later(), s.savings, "Nest egg")
        .await
        .unwrap_or_else(|error| panic!("the other rename failed: {error}"));
    set_owner(&mut tx, s.sam, later(), s.savings, Some(s.sam))
        .await
        .unwrap_or_else(|error| panic!("the other owner failed: {error}"));
    let before = chart_rows(&mut tx).await;
    let clash = clash_of(
        change_account(
            &mut tx,
            s.admin,
            later(),
            s.savings,
            &shown,
            &sent("Rainy day", s.assets, None),
        )
        .await,
        "a rename after another rename",
    );
    assert_eq!(
        clash,
        Clash {
            place: String::from("Assets:Nest egg · sam"),
            boxes: vec![BoxName::Name],
            changed: vec![BoxName::Name],
            saved: AccountBoxes {
                name: String::from("Nest egg"),
                parent: Some(s.assets),
                owner: Some(s.sam),
            },
        }
    );
    let clash = clash_of(
        change_account(
            &mut tx,
            s.admin,
            later(),
            s.savings,
            &sent("Nest egg", s.assets, None),
            &sent("Rainy day", s.assets, Some(s.admin)),
        )
        .await,
        "a rename and an owner after another owner",
    );
    assert_eq!(clash.boxes, vec![BoxName::Owner]);
    assert_eq!(clash.changed, vec![BoxName::Name, BoxName::Owner]);
    let clash = clash_of(
        change_account(
            &mut tx,
            s.admin,
            later(),
            s.savings,
            &sent("Nest egg", s.assets, None),
            &sent("a:b", s.groceries, Some(UserId(99))),
        )
        .await,
        "a clash with refusals besides",
    );
    assert_eq!(
        clash.boxes,
        vec![BoxName::Owner],
        "the clash is judged before the refusals"
    );
    let malformed_shown = SentBoxes {
        inside: Sent::Malformed,
        ..sent("Nest egg", s.assets, Some(s.sam))
    };
    let clash = clash_of(
        change_account(
            &mut tx,
            s.admin,
            later(),
            s.savings,
            &malformed_shown,
            &sent("Nest egg", s.checking, Some(s.sam)),
        )
        .await,
        "a malformed shown place",
    );
    assert_eq!(clash.boxes, vec![BoxName::Inside]);
    let malformed_wanted = SentBoxes {
        owner: Sent::Malformed,
        ..sent("Nest egg", s.assets, None)
    };
    let clash = clash_of(
        change_account(
            &mut tx,
            s.admin,
            later(),
            s.savings,
            &sent("Nest egg", s.assets, None),
            &malformed_wanted,
        )
        .await,
        "a malformed owner after another owner",
    );
    assert_eq!(clash.boxes, vec![BoxName::Owner]);
    assert_eq!(chart_rows(&mut tx).await, before, "a clash wrote nothing");
    let same = change_account(
        &mut tx,
        s.admin,
        later(),
        s.savings,
        &shown,
        &sent("Nest egg", s.assets, Some(s.sam)),
    )
    .await
    .unwrap_or_else(|error| panic!("the same values clashed: {error}"));
    assert_eq!(
        same,
        Changed::Nothing,
        "both saves changed the boxes to the same values"
    );
    assert_eq!(chart_rows(&mut tx).await, before, "nothing to write");
    assert_sound(&mut tx, "a clash").await;
    roll_back(tx, "a clash").await;
    storage.close().await;
}

/// A form that sends what it showed, one that sends what another save already wrote, one whose
/// name differs only by spaces the core would trim, and one that carries no box, all write
/// nothing and leave the updated pair as it was.
///
/// Proves: Decision 134 with P2: a form that sends what it showed, what is already saved, or a name with a trailing space added, writes nothing and leaves the updated pair as it was.
#[tokio::test]
async fn change_account_that_changes_nothing_writes_nothing() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "nothing changed").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let before = chart_rows(&mut tx).await;
    let shown = sent("Savings", s.assets, None);
    for (wanted, label) in [
        (sent("Savings", s.assets, None), "what the form showed"),
        (sent("Savings ", s.assets, None), "a trailing space"),
        (sent("  Savings", s.assets, None), "a leading space"),
        (
            SentBoxes {
                name: Sent::Absent,
                inside: Sent::Absent,
                owner: Sent::Absent,
            },
            "no box",
        ),
    ] {
        let changed = change_account(&mut tx, s.sam, later(), s.savings, &shown, &wanted)
            .await
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        assert_eq!(changed, Changed::Nothing, "{label}");
    }
    assert_eq!(chart_rows(&mut tx).await, before, "nothing was written");
    set_owner(&mut tx, s.admin, later(), s.savings, Some(s.sam))
        .await
        .unwrap_or_else(|error| panic!("the other save failed: {error}"));
    let after_other = chart_rows(&mut tx).await;
    let changed = change_account(
        &mut tx,
        s.sam,
        stamp(LATER_SECOND + 60),
        s.savings,
        &shown,
        &sent("Savings", s.assets, Some(s.sam)),
    )
    .await
    .unwrap_or_else(|error| panic!("what is already saved: {error}"));
    assert_eq!(changed, Changed::Nothing, "what is already saved");
    assert_eq!(
        chart_rows(&mut tx).await,
        after_other,
        "the updated pair is the other save's"
    );
    assert_sound(&mut tx, "nothing changed").await;
    roll_back(tx, "nothing changed").await;
    storage.close().await;
}

/// A rename and a move in one save are judged where the form ends: the name taken in the new
/// place with the new name, the depth and the account's own inside with the new place.
///
/// Proves: Decision 134 with P2: a rename and a move in one save are judged in the new place with the new name, so Assets:Spare renamed to Checking inside Assets:Savings passes; depth and into-itself use the new place.
#[tokio::test]
async fn change_account_judges_a_form_where_it_ends() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "where the form ends").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let spare = create(&mut tx, s.admin, "Spare", s.assets).await.id;
    let saved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            later(),
            spare,
            &sent("Spare", s.assets, None),
            &sent("Checking", s.savings, None),
        )
        .await,
        "Spare renamed to Checking inside Savings",
    );
    assert_eq!(saved.name, "Checking");
    assert_eq!(saved.parent_id, Some(s.savings));
    let full = accounts::full_name(&mut tx, spare)
        .await
        .unwrap_or_else(|error| panic!("cannot name the account: {error}"));
    assert_eq!(full, "Assets:Savings:Checking");
    let other = create(&mut tx, s.admin, "Other spare", s.assets).await.id;
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            other,
            &sent("Other spare", s.assets, None),
            &sent("Holiday fund", s.savings, None),
        )
        .await,
        "a new name taken in the new place",
    );
    assert!(
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, refused, archived: false, capitals: false, offers: Offers::NamePlaceOrOwner }) if holder == "Savings" && name == "Holiday fund" && refused.name.as_deref() == Some("Other spare") && refused.action == Action::Renamed),
        "{refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.loose_holiday,
            &sent("Holiday fund", s.assets, None),
            &sent("Holiday fund", s.savings, None),
        )
        .await,
        "a move alone into a place holding its name",
    );
    assert!(
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, refused, archived: false, capitals: false, offers: Offers::NamePlaceOrOwner }) if holder == "Savings" && name == "Holiday fund" && refused.action == Action::Moved),
        "{refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.savings,
            &sent("Savings", s.assets, None),
            &sent("Savings", s.fifth, None),
        )
        .await,
        "Savings inside the fifth level",
    );
    assert!(
        matches!(
            &refusals.inside,
            Some(AccountError::TooDeep {
                depth: 7,
                inside: true,
                ..
            })
        ),
        "{refusals:?}"
    );
    let saved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.savings,
            &sent("Savings", s.assets, None),
            &sent("Deep savings", s.fourth, None),
        )
        .await,
        "Savings inside the fourth level",
    );
    assert_eq!(saved.parent_id, Some(s.fourth));
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.savings,
            &sent("Deep savings", s.fourth, None),
            &sent("Deep savings", s.holiday, None),
        )
        .await,
        "Savings inside its own Holiday fund",
    );
    assert!(
        matches!(&refusals.inside, Some(AccountError::MoveUnderDescendant { refused, itself: false }) if refused.name.as_deref() == Some("Deep savings")),
        "{refusals:?}"
    );
    assert_sound(&mut tx, "where the form ends").await;
    roll_back(tx, "where the form ends").await;
    storage.close().await;
}

/// A save with a good new name and a refused place writes nothing; a save refused in two boxes
/// returns both refusals at once; each names the account by its own name as saved.
///
/// Proves: Decisions 99 and 134 with P2 and P3 and decision 273: a good new name and a refused place write nothing, every refusal returned at once, each naming the account by its own name as saved.
#[tokio::test]
async fn change_account_refused_in_its_second_box_writes_nothing() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "the second box refused").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let before = chart_rows(&mut tx).await;
    let shown = sent("Savings", s.assets, None);
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.savings,
            &shown,
            &sent("Rainy day", s.card, None),
        )
        .await,
        "a good name and a place in another section",
    );
    assert!(refusals.name.is_none(), "{refusals:?}");
    assert!(
        matches!(&refusals.inside, Some(AccountError::KindMismatch { refused, section }) if refused.name.as_deref() == Some("Savings") && section == "Assets"),
        "{refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.savings,
            &shown,
            &sent("Checking", s.card, None),
        )
        .await,
        "a name taken where it stands and a place in another section",
    );
    assert!(
        refusals.name.is_none(),
        "the name is not judged in the old place when the new one is refused: {refusals:?}"
    );
    assert!(
        matches!(&refusals.inside, Some(AccountError::KindMismatch { .. })),
        "{refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.savings,
            &shown,
            &sent("Rainy: day", s.assets, Some(UserId(99))),
        )
        .await,
        "a bad name and an owner no user is",
    );
    assert!(
        matches!(&refusals.name, Some(AccountError::Name { refused, error: NameError::Colon }) if *refused == refused_at(Word::Account, "Savings", Action::Renamed)),
        "{refusals:?}"
    );
    assert!(refusals.inside.is_none(), "{refusals:?}");
    assert!(
        matches!(&refusals.owner, Some(AccountError::OwnerNotListed { refused }) if *refused == refused_at(Word::Account, "Savings", Action::Changed)),
        "{refusals:?}"
    );
    assert_eq!(chart_rows(&mut tx).await, before, "nothing was written");
    assert_sound(&mut tx, "the second box refused").await;
    roll_back(tx, "the second box refused").await;
    storage.close().await;
}

/// The change form refuses, each in its sentence: a place no account is, a malformed one and a
/// built-in account as not in the list; another section; an archived place; the account itself
/// and a place inside it; a place too deep; an owner no user is, a malformed one and a
/// deactivated user who is not the saved owner; a section's change at the top; a built-in
/// category's move; an owner given to a category.
///
/// Proves: Decisions 134 and 136 with P3: an unknown, malformed or built-in place as not in the list, another section, an archived place, itself or inside it, too deep, and an owner outside the list, each in its sentence.
#[tokio::test]
async fn the_change_form_refuses_what_its_lists_do_not_offer() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "the change form's lists").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let retired = member(&mut tx, s.admin, "retired").await;
    test_support::deactivate_unchecked(&mut tx, retired, s.admin, later()).await;
    let before = chart_rows(&mut tx).await;
    let shown = sent("Savings", s.assets, None);
    let with_inside = |inside: Sent<AccountId>| SentBoxes {
        inside,
        ..sent("Savings", s.assets, None)
    };
    let not_listed = |error: &AccountError| matches!(error, AccountError::PlaceNotListed { refused } if refused.name.as_deref() == Some("Savings") && refused.action == Action::Moved);
    let cases: [InsideCase; 7] = [
        (
            with_inside(Sent::Value(AccountId(999))),
            not_listed,
            "a number no account has",
        ),
        (
            with_inside(Sent::Malformed),
            not_listed,
            "a malformed number",
        ),
        (
            with_inside(Sent::Value(s.liabilities)),
            |error| matches!(error, AccountError::KindMismatch { section, .. } if section == "Assets"),
            "another section",
        ),
        (
            with_inside(Sent::Value(s.old_savings)),
            |error| matches!(error, AccountError::ParentArchived { parent, .. } if parent == "Old savings"),
            "an archived place",
        ),
        (
            with_inside(Sent::Value(s.savings)),
            |error| {
                matches!(
                    error,
                    AccountError::MoveUnderDescendant { itself: true, .. }
                )
            },
            "itself",
        ),
        (
            with_inside(Sent::Value(s.emergency)),
            |error| {
                matches!(
                    error,
                    AccountError::MoveUnderDescendant { itself: false, .. }
                )
            },
            "a place inside it",
        ),
        (
            with_inside(Sent::Value(s.fifth)),
            |error| {
                matches!(
                    error,
                    AccountError::TooDeep {
                        depth: 7,
                        inside: true,
                        ..
                    }
                )
            },
            "too deep",
        ),
    ];
    for (wanted, check, label) in cases {
        let refusals = change_refusals(
            change_account(&mut tx, s.sam, later(), s.savings, &shown, &wanted).await,
            label,
        );
        let inside = refusals
            .inside
            .as_ref()
            .unwrap_or_else(|| panic!("{label}: nothing under Inside: {refusals:?}"));
        assert!(check(inside), "{label}: {inside:?}");
        assert!(
            refusals.name.is_none() && refusals.owner.is_none() && refusals.top.is_none(),
            "{label}: {refusals:?}"
        );
    }
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.groceries,
            &sent_category("Groceries", s.expenses),
            &sent_category("Groceries", s.uncategorized),
        )
        .await,
        "a built-in category",
    );
    assert!(
        matches!(&refusals.inside, Some(AccountError::PlaceNotListed { refused }) if *refused == refused_at(Word::Category, "Groceries", Action::Moved)),
        "a built-in category: {refusals:?}"
    );
    for (owner, label) in [
        (Sent::Value(Some(UserId(99))), "a number no user has"),
        (Sent::Malformed, "a malformed owner"),
        (Sent::Value(Some(retired)), "a deactivated user"),
    ] {
        let wanted = SentBoxes {
            owner,
            ..sent("Savings", s.assets, None)
        };
        let refusals = change_refusals(
            change_account(&mut tx, s.sam, later(), s.savings, &shown, &wanted).await,
            label,
        );
        assert!(
            matches!(&refusals.owner, Some(AccountError::OwnerNotListed { refused }) if *refused == refused_at(Word::Account, "Savings", Action::Changed)),
            "{label}: {refusals:?}"
        );
    }
    let section_shown = SentBoxes {
        name: Sent::Value(String::from("Assets")),
        inside: Sent::Absent,
        owner: Sent::Absent,
    };
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.assets,
            &section_shown,
            &SentBoxes {
                name: Sent::Value(String::from("Our things")),
                ..section_shown.clone()
            },
        )
        .await,
        "a section renamed",
    );
    assert!(
        matches!(&refusals.top, Some(AccountError::Section { refused }) if *refused == refused_at(Word::Account, "Assets", Action::Changed)),
        "a section renamed: {refusals:?}"
    );
    assert!(
        refusals.name.is_none() && refusals.inside.is_none() && refusals.owner.is_none(),
        "a section renamed: {refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.uncategorized,
            &sent_category("Uncategorized", s.expenses),
            &sent_category("Uncategorized", s.groceries),
        )
        .await,
        "a built-in category moved",
    );
    assert!(
        matches!(&refusals.inside, Some(AccountError::BuiltIn { refused }) if *refused == refused_at(Word::Category, "Uncategorized", Action::Moved)),
        "a built-in category moved: {refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.groceries,
            &sent("Groceries", s.expenses, None),
            &sent("Groceries", s.expenses, Some(s.sam)),
        )
        .await,
        "an owner given to a category",
    );
    assert!(
        matches!(&refusals.top, Some(AccountError::OwnerNotAllowed { refused }) if *refused == refused_at(Word::Category, "Groceries", Action::Changed)),
        "an owner given to a category: {refusals:?}"
    );
    assert_eq!(
        refusals.boxes(),
        0,
        "the form has no Owner box to count: {refusals:?}"
    );
    assert_eq!(chart_rows(&mut tx).await, before, "nothing was written");
    assert_sound(&mut tx, "the change form's lists").await;
    roll_back(tx, "the change form's lists").await;
    storage.close().await;
}

/// A full change form shown before another save archived the account, saved with another place
/// or another owner, is refused at the top with nothing written, for an account and a category
/// alike; a save of its name alone is written, with the updated pair.
///
/// Proves: Decision 134 with P4: a full form saved after another save archived the account, changing its place or owner, is refused at the top with nothing written; its name alone is saved.
#[tokio::test]
async fn a_move_of_an_account_archived_meanwhile_is_refused_at_the_top() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "archived meanwhile").await;
    let s = scene(&mut tx, initialized.admin.id).await;
    let before = chart_rows(&mut tx).await;
    let shown = sent("Old savings", s.assets, None);
    for (wanted, label) in [
        (sent("Old savings", s.savings, None), "another place"),
        (sent("Old savings", s.assets, Some(s.sam)), "another owner"),
        (
            sent("Closed savings", s.checking, None),
            "a new name and another place",
        ),
    ] {
        let refusals = change_refusals(
            change_account(&mut tx, s.sam, later(), s.old_savings, &shown, &wanted).await,
            label,
        );
        assert!(
            matches!(
                &refusals.top,
                Some(AccountError::ArchivedMeanwhile { kind: Kind::Asset })
            ),
            "{label}: {refusals:?}"
        );
        assert!(
            refusals.inside.is_none() && refusals.owner.is_none(),
            "{label}: {refusals:?}"
        );
    }
    let refusals = change_refusals(
        change_account(
            &mut tx,
            s.sam,
            later(),
            s.old_gym,
            &sent_category("Old gym", s.expenses),
            &sent_category("Old gym", s.groceries),
        )
        .await,
        "a category moved",
    );
    assert!(
        matches!(
            &refusals.top,
            Some(AccountError::ArchivedMeanwhile {
                kind: Kind::Expense
            })
        ),
        "a category moved: {refusals:?}"
    );
    assert_eq!(chart_rows(&mut tx).await, before, "nothing was written");
    let at = stamp(LATER_SECOND + 60);
    let saved = saved_by(
        change_account(
            &mut tx,
            s.sam,
            at,
            s.old_savings,
            &shown,
            &sent("Closed savings", s.assets, None),
        )
        .await,
        "the name alone",
    );
    assert_eq!(saved.name, "Closed savings");
    assert!(saved.is_archived(), "it stays archived");
    assert_eq!((saved.updated_by, saved.updated_at), (s.sam, at));
    assert_sound(&mut tx, "archived meanwhile").await;
    roll_back(tx, "archived meanwhile").await;
    storage.close().await;
}

/// What an archive must leave as it found it: every account's own amount and roll-up over all
/// dates, the five sections' sums, and how many transactions and postings the book holds.
type Figures = (Vec<(AccountId, Money, Money)>, Vec<KindBalance>, (i64, i64));

/// The [`Figures`] of the book as `tx` sees it.
async fn figures(tx: &mut WriteTransaction) -> Figures {
    let all = balances::balances_as_of(tx, date("2199-12-31"))
        .await
        .unwrap_or_else(|error| panic!("cannot read the balances: {error}"));
    let accounts = all
        .accounts
        .iter()
        .map(|balance| (balance.account.id, balance.own, balance.total))
        .collect();
    let rows = ledger_rows(tx).await;
    (accounts, all.kinds, rows)
}

/// Whether the look's refusal `look` is the very refusal `done` the operation then gave: the same
/// variant and the same sentence.
#[track_caller]
fn assert_same_refusal(look: &AccountError, done: &AccountError, label: &str) {
    assert_eq!(
        std::mem::discriminant(look),
        std::mem::discriminant(done),
        "{label}: the look said {look:?}, the operation {done:?}"
    );
    assert_eq!(
        look.to_string(),
        done.to_string(),
        "{label}: the look and the operation say it apart"
    );
}

/// Looks at what archiving `account` would refuse, checks that the look found a refusal and wrote
/// nothing, then archives it by `by` and checks that the operation gave the very refusal the look
/// gave and wrote nothing either. Returns the look's refusal.
async fn archive_look_then_act(
    tx: &mut WriteTransaction,
    by: UserId,
    account: AccountId,
    label: &str,
) -> AccountError {
    let chart = chart_rows(tx).await;
    let ledger = ledger_rows(tx).await;
    let look = archive_refusal(tx, account)
        .await
        .unwrap_or_else(|error| panic!("{label}: the look failed: {error}"))
        .unwrap_or_else(|| panic!("{label}: the look found nothing to refuse"));
    assert_eq!(chart_rows(tx).await, chart, "{label}: the look wrote");
    assert_eq!(ledger_rows(tx).await, ledger, "{label}: the look wrote");
    let done = refusal(archive_account(tx, by, later(), account).await, label);
    assert_same_refusal(&look, &done, label);
    assert_eq!(chart_rows(tx).await, chart, "{label}: the refusal wrote");
    look
}

/// As [`archive_look_then_act`], for an unarchive.
async fn unarchive_look_then_act(
    tx: &mut WriteTransaction,
    by: UserId,
    account: AccountId,
    label: &str,
) -> AccountError {
    let chart = chart_rows(tx).await;
    let ledger = ledger_rows(tx).await;
    let look = unarchive_refusal(tx, account)
        .await
        .unwrap_or_else(|error| panic!("{label}: the look failed: {error}"))
        .unwrap_or_else(|| panic!("{label}: the look found nothing to refuse"));
    assert_eq!(chart_rows(tx).await, chart, "{label}: the look wrote");
    assert_eq!(ledger_rows(tx).await, ledger, "{label}: the look wrote");
    let done = refusal(unarchive_account(tx, by, later(), account).await, label);
    assert_same_refusal(&look, &done, label);
    assert_eq!(chart_rows(tx).await, chart, "{label}: the refusal wrote");
    look
}

/// Asserts that the archive look finds nothing to refuse for `account` and writes nothing.
async fn assert_archive_look_finds_nothing(
    tx: &mut WriteTransaction,
    account: AccountId,
    label: &str,
) {
    let chart = chart_rows(tx).await;
    let ledger = ledger_rows(tx).await;
    let look = archive_refusal(tx, account)
        .await
        .unwrap_or_else(|error| panic!("{label}: the look failed: {error}"));
    assert!(look.is_none(), "{label}: the look refused as {look:?}");
    assert_eq!(chart_rows(tx).await, chart, "{label}: the look wrote");
    assert_eq!(ledger_rows(tx).await, ledger, "{label}: the look wrote");
}

/// Asserts that the unarchive look finds nothing to refuse for `account` and writes nothing.
async fn assert_unarchive_look_finds_nothing(
    tx: &mut WriteTransaction,
    account: AccountId,
    label: &str,
) {
    let chart = chart_rows(tx).await;
    let ledger = ledger_rows(tx).await;
    let look = unarchive_refusal(tx, account)
        .await
        .unwrap_or_else(|error| panic!("{label}: the look failed: {error}"));
    assert!(look.is_none(), "{label}: the look refused as {look:?}");
    assert_eq!(chart_rows(tx).await, chart, "{label}: the look wrote");
    assert_eq!(ledger_rows(tx).await, ledger, "{label}: the look wrote");
}

/// A category under Expenses and one under Income that hold entries, and an account made under
/// Equity through the core with entries on it, are archived; their entries stay: every account's
/// own amount and roll-up, every section's sum and the count of transactions and postings read
/// the same before and after, and nage check finds nothing wrong.
///
/// Proves: INV-12 as narrowed: a category under Expenses or Income with live entries, and an account made under Equity through the core with entries on it, are archived, and every posting, balance and sum reads the same before and after
#[tokio::test]
async fn archive_account_archives_a_category_that_holds_entries_and_keeps_every_entry() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "used categories").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let equity = account_named(&mut tx, "Equity").await;
    let reserve = create(&mut tx, admin, "Reserve", equity).await.id;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-15",
        &[(checking, 250_000), (salary, -250_000)],
    )
    .await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-20",
        &[(groceries, 4_210), (checking, -4_210)],
    )
    .await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-01-25",
        &[(checking, -10_000), (reserve, 10_000)],
    )
    .await;
    let before = figures(&mut tx).await;
    for (account, label) in [
        (groceries, "Groceries"),
        (salary, "Salary"),
        (reserve, "an account under Equity"),
    ] {
        let own = balances::own_balance(&mut tx, account)
            .await
            .unwrap_or_else(|error| panic!("cannot read the balance of {label}: {error}"));
        assert_ne!(own, Money::ZERO, "{label} holds entries");
        let archived = archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("{label} with entries was refused: {error}"));
        assert!(archived.is_archived(), "{label} is archived");
        assert_eq!(archived.archived_at, Some(later()));
    }
    assert_eq!(
        figures(&mut tx).await,
        before,
        "an archive changed an entry, a balance or a sum"
    );
    // Entries made at instants later than the one the archive is handed, as when two requests
    // crossed or the clock was set back: a used category, and an account under Assets at zero,
    // are archived no earlier than their newest entry (SPEC decision 271), the updated pair as
    // handed, and check finds nothing wrong.
    let travel = account_named(&mut tx, "Expenses:Travel").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let next_day = stamp(LATER_SECOND + 86_400);
    let day_after = stamp(LATER_SECOND + 2 * 86_400);
    post(
        &mut tx,
        admin,
        next_day,
        "2026-01-28",
        &[(travel, 1_500), (checking, -1_500)],
    )
    .await;
    post(
        &mut tx,
        admin,
        next_day,
        "2026-01-28",
        &[(savings, 2_000), (checking, -2_000)],
    )
    .await;
    post(
        &mut tx,
        admin,
        day_after,
        "2026-01-29",
        &[(checking, 2_000), (savings, -2_000)],
    )
    .await;
    for (account, newest, label) in [
        (travel, next_day, "a used category"),
        (savings, day_after, "an account under Assets at zero"),
    ] {
        let archived = archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("{label} was refused: {error}"));
        assert_eq!(
            archived.archived_at,
            Some(newest),
            "{label}: the archive is stamped with its newest entry's instant"
        );
        assert_eq!(
            (archived.updated_by, archived.updated_at),
            (admin, later()),
            "{label}: the updated pair as handed"
        );
    }
    assert_sound(&mut tx, "used categories archived").await;
    roll_back(tx, "used categories").await;
    storage.close().await;
}

/// An account under Assets that holds money or is overdrawn, and one under Liabilities on which
/// money is owed or that is in credit, are refused with their own amount over all dates in
/// natural sign and the book's digits, the line saying which way it stands without a minus, in a
/// book without decimals and one with three as in one with two; the refusal writes nothing.
///
/// Proves: INV-12 Core half: an account under Assets or Liabilities whose own live entries do not sum to zero is refused with BalanceNotZero and nothing is written
#[tokio::test]
async fn archive_account_still_refuses_an_asset_or_liability_account_not_at_zero() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "accounts not at zero").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let liabilities = account_named(&mut tx, "Liabilities").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let loan = create(&mut tx, admin, "Loan", liabilities).await.id;
    for postings in [
        [(checking, 248_015), (salary, -248_015)],
        [(savings, -3_520), (salary, 3_520)],
        [(groceries, 120_480), (card, -120_480)],
        [(loan, 3_000), (salary, -3_000)],
    ] {
        post(&mut tx, admin, now(), "2026-02-01", &postings).await;
    }
    let chart = chart_rows(&mut tx).await;
    let before = figures(&mut tx).await;
    for (account, kind, natural, line, label) in [
        (
            checking,
            Kind::Asset,
            248_015,
            "It holds 2,480.15, and only an account at zero can be archived.",
            "an account that holds money",
        ),
        (
            savings,
            Kind::Asset,
            -3_520,
            "It is overdrawn by 35.20, and only an account at zero can be archived.",
            "an overdrawn account",
        ),
        (
            card,
            Kind::Liability,
            120_480,
            "1,204.80 is owed on it, and only an account at zero can be archived.",
            "a card with money owed on it",
        ),
        (
            loan,
            Kind::Liability,
            -3_000,
            "It is in credit by 30.00, and only an account at zero can be archived.",
            "a loan in credit",
        ),
    ] {
        let error = refusal(
            archive_account(&mut tx, admin, later(), account).await,
            label,
        );
        assert!(
            matches!(
                &error,
                AccountError::BalanceNotZero { kind: refused, balance, digits }
                    if *refused == kind
                        && *balance == Money::from_minor(natural)
                        && *digits == MinorDigits::TWO
            ),
            "{label}: {error:?}"
        );
        assert_eq!(error.line().as_deref(), Some(line), "{label}");
    }
    assert_eq!(chart_rows(&mut tx).await, chart, "a refusal wrote");
    assert_eq!(figures(&mut tx).await, before, "a refusal changed an entry");
    assert_sound(&mut tx, "accounts not at zero").await;
    roll_back(tx, "accounts not at zero").await;
    storage.close().await;
    for (code, line) in [
        (
            "JPY",
            "It holds 245,000, and only an account at zero can be archived.",
        ),
        (
            "KWD",
            "It holds 245.000, and only an account at zero can be archived.",
        ),
    ] {
        let (_dir, storage) = test_support::open_migrated().await;
        let mut tx = begin(&storage, code).await;
        let setup = Setup {
            currency: currency(code),
            ..standard_setup(true)
        };
        let initialized = initialize(&mut tx, now(), &setup)
            .await
            .unwrap_or_else(|error| panic!("cannot set up a book in {code}: {error}"));
        let admin = initialized.admin.id;
        let checking = account_named(&mut tx, "Assets:Checking").await;
        let salary = account_named(&mut tx, "Income:Salary").await;
        post(
            &mut tx,
            admin,
            now(),
            "2026-02-01",
            &[(checking, 245_000), (salary, -245_000)],
        )
        .await;
        let error = refusal(
            archive_account(&mut tx, admin, later(), checking).await,
            code,
        );
        assert_eq!(
            error.line().as_deref(),
            Some(line),
            "the figure in the digits of a book in {code}"
        );
        roll_back(tx, code).await;
        storage.close().await;
    }
}

/// Whatever its section, a section and a built-in account are never archived and an account
/// holding a live one is refused naming it, under Assets, Liabilities, Equity, Income and
/// Expenses alike; a used category is archived once what is inside it is, and then takes no new
/// account inside it and no new entry, nor does what is inside it.
///
/// Proves: INV-11 and INV-12 Core half: whatever its section, a section, a built-in account and an account with a live sub-account are refused, and an archived category takes nothing new inside it
#[tokio::test]
async fn archive_account_keeps_every_other_rule_for_every_section() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "every other rule").await;
    let assets = account_named(&mut tx, "Assets").await;
    let liabilities = account_named(&mut tx, "Liabilities").await;
    let equity = account_named(&mut tx, "Equity").await;
    let income = account_named(&mut tx, "Income").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let food = create(&mut tx, admin, "Food", expenses).await.id;
    let snacks = create(&mut tx, admin, "Snacks", food).await.id;
    let wallet = create(&mut tx, admin, "Wallet", assets).await.id;
    create(&mut tx, admin, "Coins", wallet).await;
    let loan = create(&mut tx, admin, "Loan", liabilities).await.id;
    create(&mut tx, admin, "Part", loan).await;
    let reserve = create(&mut tx, admin, "Reserve", equity).await.id;
    create(&mut tx, admin, "Slice", reserve).await;
    let tips = create(&mut tx, admin, "Tips", income).await.id;
    create(&mut tx, admin, "Cash tips", tips).await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-02-01",
        &[(snacks, 500), (checking, -500)],
    )
    .await;
    let chart = chart_rows(&mut tx).await;
    for (root, name) in [
        (assets, "Assets"),
        (liabilities, "Liabilities"),
        (equity, "Equity"),
        (income, "Income"),
        (expenses, "Expenses"),
    ] {
        assert_refused(
            archive_account(&mut tx, admin, later(), root).await,
            |error| matches!(error, AccountError::Section { refused } if refused.name.as_deref() == Some(name)),
            name,
        );
    }
    for full_name in [
        "Equity:Opening Balances",
        "Equity:Valuation Changes",
        "Expenses:Uncategorized",
    ] {
        let built_in = account_named(&mut tx, full_name).await;
        assert_refused(
            archive_account(&mut tx, admin, later(), built_in).await,
            |error| matches!(error, AccountError::BuiltIn { .. }),
            full_name,
        );
    }
    for (holder, child_name) in [
        (food, "Snacks"),
        (wallet, "Coins"),
        (loan, "Part"),
        (reserve, "Slice"),
        (tips, "Cash tips"),
    ] {
        assert_refused(
            archive_account(&mut tx, admin, later(), holder).await,
            |error| matches!(error, AccountError::ChildrenNotArchived { child } if child == child_name),
            &format!("the holder of {child_name}"),
        );
    }
    assert_eq!(chart_rows(&mut tx).await, chart, "a refusal wrote");
    for (account, label) in [(snacks, "Snacks"), (food, "Food")] {
        archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("cannot archive {label}: {error}"));
    }
    assert_refused(
        create_account(&mut tx, admin, later(), &new("Fruit", food)).await,
        |error| matches!(error, AccountError::ParentArchived { parent, .. } if parent == "Food"),
        "a new category inside the archived Food",
    );
    for (account, label) in [(food, "Food"), (snacks, "Snacks")] {
        let entry = transactions::create_transaction(
            &mut tx,
            admin,
            later(),
            &new_transaction("2026-03-01", &[(account, 100), (checking, -100)]),
        )
        .await;
        assert!(
            entry.is_err(),
            "a new entry on the archived {label}: {entry:?}"
        );
    }
    assert_sound(&mut tx, "every other rule").await;
    roll_back(tx, "every other rule").await;
    storage.close().await;
}

/// The texts that hold the angle or the middle dot, each with the refusal the name rule gives:
/// the two signs as typed, the middle dot as the Greek ano teleia and inside Ŀ and ŀ.
const SIGNED_NAMES: [(&str, NameError); 5] = [
    ("Jar \u{203A} Sam", NameError::Angle),
    ("Jar \u{00B7} Sam", NameError::MiddleDot),
    ("Jar\u{0387}Sam", NameError::MiddleDot),
    ("\u{013F}antern", NameError::MiddleDot),
    ("Ja\u{0140}r", NameError::MiddleDot),
];

/// An account or a category created, created by its form, renamed or changed by its form, a book
/// name, a username and a display name each refuse a name that holds the angle or the middle dot,
/// by the variant of its sign, and nothing is written.
///
/// Proves: INV-10 as amended: an account or category created, renamed or changed by form, a book name, a username and a display name each refuse either sign with its own variant, the middle dot also as U+0387 and inside U+013F and U+0140, the angle as typed only
#[tokio::test]
async fn every_kind_of_name_refuses_the_angle_and_the_middle_dot() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "signed names").await;
    let assets = account_named(&mut tx, "Assets").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let chart = chart_rows(&mut tx).await;
    for (name, expected) in SIGNED_NAMES {
        for (parent, label) in [(assets, "a new account"), (expenses, "a new category")] {
            assert_refused(
                create_account(&mut tx, admin, later(), &new(name, parent)).await,
                |error| name_refused(error, expected),
                &format!("{label} named {name:?}"),
            );
        }
        for (account, label) in [(savings, "Savings"), (groceries, "Groceries")] {
            assert_refused(
                rename_account(&mut tx, admin, later(), account, name).await,
                |error| name_refused(error, expected),
                &format!("{label} renamed {name:?}"),
            );
        }
        for (kind, label) in [
            (Kind::Asset, "the Assets form"),
            (Kind::Expense, "the Expenses form"),
        ] {
            let refusals = form_refusals(
                create_from_form(&mut tx, admin, later(), kind, &sent_name(name)).await,
                label,
            );
            assert!(
                matches!(&refusals.name, Some(error) if name_refused(error, expected)),
                "{label} with {name:?}: {refusals:?}"
            );
        }
        let refusals = change_refusals(
            change_account(
                &mut tx,
                admin,
                later(),
                savings,
                &sent("Savings", assets, None),
                &sent(name, assets, None),
            )
            .await,
            "the change form of Savings",
        );
        assert!(
            matches!(&refusals.name, Some(error) if name_refused(error, expected)),
            "the change form of Savings with {name:?}: {refusals:?}"
        );
        let refusals = change_refusals(
            change_account(
                &mut tx,
                admin,
                later(),
                groceries,
                &sent_category("Groceries", expenses),
                &sent_category(name, expenses),
            )
            .await,
            "the change form of Groceries",
        );
        assert!(
            matches!(&refusals.name, Some(error) if name_refused(error, expected)),
            "the change form of Groceries with {name:?}: {refusals:?}"
        );
        let user = |username: &str, display_name: &str| NewUser {
            username: username.to_owned(),
            display_name: display_name.to_owned(),
            password_hash: String::from("hash"),
            is_admin: false,
        };
        let error = refusal(
            users::create_user(&mut tx, Some(admin), later(), &user(name, "Plain")).await,
            "a username",
        );
        assert!(
            matches!(error, UserError::Username(error) if error == expected),
            "the username {name:?}: {error:?}"
        );
        let error = refusal(
            users::create_user(&mut tx, Some(admin), later(), &user("plain", name)).await,
            "a display name",
        );
        assert!(
            matches!(error, UserError::DisplayName(error) if error == expected),
            "the display name {name:?}: {error:?}"
        );
    }
    assert_eq!(chart_rows(&mut tx).await, chart, "a refusal wrote");
    assert_sound(&mut tx, "signed names").await;
    roll_back(tx, "signed names").await;
    storage.close().await;
    let (_dir, storage) = test_support::open_migrated().await;
    let mut tx = begin(&storage, "a signed book name").await;
    for (name, expected) in SIGNED_NAMES {
        let error = refusal(
            book::create_book(&mut tx, now(), name, currency("CAD")).await,
            "a book name",
        );
        assert!(
            matches!(error, BookError::Name(error) if error == expected),
            "the book name {name:?}: {error:?}"
        );
    }
    let book = book::book(&mut tx)
        .await
        .unwrap_or_else(|error| panic!("cannot read the book: {error}"));
    assert_eq!(book, None, "a refused book name wrote the book");
    roll_back(tx, "a signed book name").await;
    storage.close().await;
}

/// Plants `name` as the name of `account`, with its fold, as a book written before the angle and
/// the middle dot were refused holds it: a row of this file written with unchecked SQL, as the
/// deleted transactions (decision 98) and the owners of [`plant_owner`] are, since no operation can
/// write such a name now.
async fn plant_name(tx: &mut WriteTransaction, account: AccountId, name: &str) {
    let sql = format!(
        "UPDATE accounts SET name = '{name}', name_folded = '{}' WHERE id = {}",
        fold::fold(name),
        account.0
    );
    sqlx::query(AssertSqlSafe(sql.clone()))
        .execute(&mut **tx)
        .await
        .unwrap_or_else(|error| panic!("cannot execute `{sql}`: {error}"));
}

/// An account whose name holds the angle, and one whose name holds the middle dot, planted with
/// their folds as an older book holds them, keep working: a rename that gives the name back as
/// stored is accepted, the account is moved, given an owner and moved again by a change form that
/// leaves the name alone, and archived, its name unchanged each time, and nage check reports
/// nothing for it; a rename to a name without the sign is accepted, while a rename or a change form
/// that gives it another name holding a sign is refused, one that changes only its capitals
/// included.
///
/// Proves: SPEC decision 272 and the pause's P3: an account name holding the angle or the middle dot, planted with its folded name as an older book holds it (the one place where a test of this file writes a row itself, as the check tests plant theirs), is moved and archived with its name unchanged, a change form that leaves the name alone is saved, a rename to a name without the sign is accepted, a rename that keeps the sign is refused, and nage check reports nothing for it
#[tokio::test]
async fn an_account_named_with_a_sign_before_this_rule_keeps_working() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "an older name").await;
    let sam = member(&mut tx, admin, "sam").await;
    let assets = account_named(&mut tx, "Assets").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let jar = create(&mut tx, admin, "Jar", savings).await.id;
    let tin = create(&mut tx, admin, "Tin", savings).await.id;
    let jar_name = "Jar \u{203A} Sam";
    let tin_name = "Tin \u{00B7} Alex";
    plant_name(&mut tx, jar, jar_name).await;
    plant_name(&mut tx, tin, tin_name).await;
    let same = rename_account(&mut tx, admin, later(), jar, jar_name)
        .await
        .unwrap_or_else(|error| panic!("the name given back as stored was refused: {error}"));
    assert_eq!(same.name, jar_name);
    let moved = move_account(&mut tx, admin, later(), jar, assets)
        .await
        .unwrap_or_else(|error| panic!("cannot move {jar_name}: {error}"));
    assert_eq!(
        (moved.name.as_str(), moved.parent_id),
        (jar_name, Some(assets))
    );
    let owned = saved_by(
        change_account(
            &mut tx,
            admin,
            later(),
            tin,
            &sent(tin_name, savings, None),
            &sent(tin_name, savings, Some(sam)),
        )
        .await,
        "a change of owner that leaves the name alone",
    );
    assert_eq!(
        (owned.name.as_str(), owned.owner_user_id),
        (tin_name, Some(sam))
    );
    let moved = saved_by(
        change_account(
            &mut tx,
            admin,
            later(),
            tin,
            &sent(tin_name, savings, Some(sam)),
            &sent(tin_name, checking, Some(sam)),
        )
        .await,
        "a move by the change form that leaves the name alone",
    );
    assert_eq!(
        (moved.name.as_str(), moved.parent_id),
        (tin_name, Some(checking))
    );
    for (account, name) in [(jar, jar_name), (tin, tin_name)] {
        let archived = archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("cannot archive {name}: {error}"));
        assert_eq!(archived.name, name);
        assert!(archived.is_archived());
    }
    assert_sound(&mut tx, "the older names").await;
    assert_refused(
        rename_account(&mut tx, admin, later(), jar, "Jar \u{203A} Alex").await,
        |error| name_refused(error, NameError::Angle),
        "a rename that keeps the angle",
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            admin,
            later(),
            tin,
            &sent(tin_name, checking, Some(sam)),
            &sent("Tin \u{00B7} Sam", checking, Some(sam)),
        )
        .await,
        "a change form that keeps the middle dot",
    );
    assert!(
        matches!(&refusals.name, Some(error) if name_refused(error, NameError::MiddleDot)),
        "a change form that keeps the middle dot: {refusals:?}"
    );
    assert_refused(
        rename_account(&mut tx, admin, later(), jar, "JAR \u{203A} SAM").await,
        |error| name_refused(error, NameError::Angle),
        "a rename that changes only the capitals of a name with the angle",
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            admin,
            later(),
            tin,
            &sent(tin_name, checking, Some(sam)),
            &sent("TIN \u{00B7} ALEX", checking, Some(sam)),
        )
        .await,
        "a change form that changes only the capitals of a name with the middle dot",
    );
    assert!(
        matches!(&refusals.name, Some(error) if name_refused(error, NameError::MiddleDot)),
        "a change form that changes only the capitals of a name with the middle dot: {refusals:?}"
    );
    let renamed = rename_account(&mut tx, admin, later(), jar, "Jar")
        .await
        .unwrap_or_else(|error| panic!("a rename without the sign was refused: {error}"));
    assert_eq!(renamed.name, "Jar");
    let renamed = saved_by(
        change_account(
            &mut tx,
            admin,
            later(),
            tin,
            &sent(tin_name, checking, Some(sam)),
            &sent("Tin", checking, Some(sam)),
        )
        .await,
        "a change form without the sign",
    );
    assert_eq!(renamed.name, "Tin");
    assert_sound(&mut tx, "the names changed").await;
    roll_back(tx, "an older name").await;
    storage.close().await;
}

/// The two people of the tests of one name for one owner in one place (SPEC decision 288), shown
/// as Sam and Alex, with the sections and the starter accounts those tests write in.
struct TwoPeople {
    admin: UserId,
    sam: UserId,
    alex: UserId,
    assets: AccountId,
    liabilities: AccountId,
    equity: AccountId,
    expenses: AccountId,
    savings: AccountId,
}

/// Adds Sam and Alex to the standard setup with the starter chart in `tx`, the admin `admin`
/// acting.
async fn two_people(tx: &mut WriteTransaction, admin: UserId) -> TwoPeople {
    TwoPeople {
        admin,
        sam: person(tx, admin, "sam", "Sam").await,
        alex: person(tx, admin, "alex", "Alex").await,
        assets: account_named(tx, "Assets").await,
        liabilities: account_named(tx, "Liabilities").await,
        equity: account_named(tx, "Equity").await,
        expenses: account_named(tx, "Expenses").await,
        savings: account_named(tx, "Assets:Savings").await,
    }
}

/// Creates the user `username` shown as `display_name`, not an admin, by `admin` at [`later`].
async fn person(
    tx: &mut WriteTransaction,
    admin: UserId,
    username: &str,
    display_name: &str,
) -> UserId {
    let new = NewUser {
        username: username.to_owned(),
        display_name: display_name.to_owned(),
        password_hash: String::from("hash"),
        is_admin: false,
    };
    users::create_user(tx, Some(admin), later(), &new)
        .await
        .unwrap_or_else(|error| panic!("cannot create the user {username}: {error}"))
        .id
}

/// One plain operation on the chart, as the tests of decision 288 ask for it.
#[derive(Clone, Copy, Debug)]
enum Ask<'a> {
    /// A new account of this name inside this one for this owner, nobody being joint.
    Create(&'a str, AccountId, Option<UserId>),
    Rename(AccountId, &'a str),
    Move(AccountId, AccountId),
    Give(AccountId, Option<UserId>),
}

/// Does `ask` by `by` at [`later`].
async fn try_ask(
    tx: &mut WriteTransaction,
    by: UserId,
    ask: Ask<'_>,
) -> Result<Account, AccountError> {
    match ask {
        Ask::Create(name, parent, owner) => {
            let new = NewAccount {
                owner,
                ..new(name, parent)
            };
            create_account(tx, by, later(), &new).await
        }
        Ask::Rename(account, name) => rename_account(tx, by, later(), account, name).await,
        Ask::Move(account, parent) => move_account(tx, by, later(), account, parent).await,
        Ask::Give(account, owner) => set_owner(tx, by, later(), account, owner).await,
    }
}

/// Does `ask`, which must be taken, and returns the account as stored.
async fn taken(tx: &mut WriteTransaction, by: UserId, ask: Ask<'_>) -> Account {
    try_ask(tx, by, ask)
        .await
        .unwrap_or_else(|error| panic!("{ask:?} was refused: {error}"))
}

/// Asks for `ask`, which must be refused in exactly `sentence` and must write nothing.
async fn said(tx: &mut WriteTransaction, by: UserId, ask: Ask<'_>, sentence: &str) {
    let before = chart_rows(tx).await;
    let error = refusal(try_ask(tx, by, ask).await, &format!("{ask:?}"));
    assert_eq!(error.to_string(), sentence, "{ask:?}");
    assert_eq!(chart_rows(tx).await, before, "{ask:?}: the refusal wrote");
}

/// Archives `account` by `by`, which must be taken.
async fn archived(tx: &mut WriteTransaction, by: UserId, account: AccountId) {
    archive_account(tx, by, later(), account)
        .await
        .unwrap_or_else(|error| panic!("cannot archive account {account}: {error}"));
}

/// Asserts that a form is refused in the box `under` alone, in exactly `line`, one box counted.
#[track_caller]
fn assert_only(refusals: &FormRefusals, under: BoxName, line: &str, label: &str) {
    let found = |refusal: &Option<AccountError>| refusal.as_ref().and_then(AccountError::line);
    let expected = |name: BoxName| (name == under).then(|| line.to_owned());
    assert_eq!(
        [
            found(&refusals.name),
            found(&refusals.inside),
            found(&refusals.owner)
        ],
        [
            expected(BoxName::Name),
            expected(BoxName::Inside),
            expected(BoxName::Owner)
        ],
        "{label}: the lines under Name, Inside and Owner"
    );
    assert!(refusals.top.is_none(), "{label}: {refusals:?}");
    assert_eq!(refusals.boxes(), 1, "{label}: the boxes counted");
}

/// The names and the owners of the accounts inside `parent` whose name is `name` ignoring ASCII
/// capitals, in the order they were made.
async fn namesakes(
    tx: &mut WriteTransaction,
    parent: AccountId,
    name: &str,
) -> Vec<(String, Option<UserId>)> {
    accounts::children(tx, parent)
        .await
        .unwrap_or_else(|error| panic!("cannot read what is inside {parent}: {error}"))
        .into_iter()
        .filter(|account| account.name.eq_ignore_ascii_case(name))
        .map(|account| (account.name, account.owner_user_id))
        .collect()
}

/// The household's Chequing, Alex's chequing and Sam's CHEQUING are created under Assets, under
/// Liabilities and inside Alex's Wallet, and so are three accounts named Rainy day through the
/// create form; each keeps its name as typed and its owner, and nage check finds nothing wrong.
///
/// Proves: SPEC decision 288, INV-10 (Core half): a joint account and two people's of one name, also apart by capitals, are created in one place, under Assets, under Liabilities and inside a person's account, by create_account and by the create form, and nage check reports nothing
#[tokio::test]
async fn two_people_may_each_have_an_account_of_one_name_in_one_place() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "one name, three owners").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let wallet = taken(
        &mut tx,
        h.admin,
        Ask::Create("Wallet", h.assets, Some(h.alex)),
    )
    .await
    .id;
    for (parent, under, label) in [
        (h.assets, Kind::Asset, "Assets"),
        (h.liabilities, Kind::Liability, "Liabilities"),
        (wallet, Kind::Asset, "Alex's Wallet"),
    ] {
        let chequing = [
            ("Chequing", None),
            ("chequing", Some(h.alex)),
            ("CHEQUING", Some(h.sam)),
        ];
        for (name, owner) in chequing {
            let made = taken(&mut tx, h.admin, Ask::Create(name, parent, owner)).await;
            assert_eq!(made.kind, under, "{label}: {name}");
        }
        let rainy = [
            ("Rainy day", Some(h.sam)),
            ("RAINY DAY", None),
            ("rainy day", Some(h.alex)),
        ];
        for (name, owner) in rainy {
            create_from_form(&mut tx, h.admin, later(), under, &sent(name, parent, owner))
                .await
                .unwrap_or_else(|error| panic!("{label}: the form refused {name}: {error}"));
        }
        for expected in [chequing, rainy] {
            assert_eq!(
                namesakes(&mut tx, parent, expected[0].0).await,
                expected.map(|(name, owner)| (name.to_owned(), owner)),
                "{label}"
            );
        }
    }
    assert_sound(&mut tx, "one name, three owners").await;
    roll_back(tx, "one name, three owners").await;
    storage.close().await;
}

/// Beside the household's House fund, Sam's HOUSE FUND and Alex's archived House Fund in one place,
/// each of the three owners is refused another one, whatever the capitals, the spaces and a
/// full-width letter, typed or stored; the line names the owner's own account and never another's,
/// and nothing is written.
///
/// Proves: SPEC decision 288, INV-10 (Core half): a second account of one person, a second joint one and one whose twin is archived are each refused beside another owner's of that name, ignoring capitals, extra spaces and compatibility signs, the twin named being the owner's own, and nothing is written
#[tokio::test]
async fn one_owner_never_has_two_accounts_of_one_name_in_one_place() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "one owner, one name").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let mut twins = Vec::new();
    for (name, owner) in [
        ("House fund", None),
        ("HOUSE FUND", Some(h.sam)),
        ("House Fund", Some(h.alex)),
    ] {
        twins.push(
            taken(&mut tx, h.admin, Ask::Create(name, h.assets, owner))
                .await
                .id,
        );
    }
    archived(&mut tx, h.admin, twins[2]).await;
    for (owner, own, fact, or_unarchive) in [
        (None, "House fund", "House fund.", ""),
        (Some(h.sam), "HOUSE FUND", "HOUSE FUND \u{00B7} Sam.", ""),
        (
            Some(h.alex),
            "House Fund",
            "House Fund \u{00B7} Alex, which is archived.",
            ", or unarchive that one",
        ),
    ] {
        for typed in [
            "House fund",
            "HOUSE FUND",
            "House Fund",
            "  house   fund ",
            "\u{FF28}ouse fund",
        ] {
            let capitals = if typed == own || typed.starts_with('\u{FF28}') {
                ""
            } else {
                " Capitals and extra spaces do not count."
            };
            said(
                &mut tx,
                h.admin,
                Ask::Create(typed, h.assets, owner),
                &format!(
                    "Not created. Assets already has {fact}{capitals} Pick another name or owner{or_unarchive}."
                ),
            )
            .await;
        }
    }
    let wide = Ask::Create("\u{FF26}erry fund", h.assets, None);
    taken(&mut tx, h.admin, wide).await;
    said(
        &mut tx,
        h.admin,
        Ask::Create("Ferry fund", h.assets, None),
        "Not created. Assets already has \u{FF26}erry fund. Pick another name or owner.",
    )
    .await;
    assert_sound(&mut tx, "one owner, one name").await;
    roll_back(tx, "one owner, one name").await;
    storage.close().await;
}

/// A category beside Groceries and beside the built-in Uncategorized, and an account under Equity
/// beside Reserve and beside the built-in Opening Balances, are refused when created, renamed and
/// moved there, and so is a built-in account renamed to a neighbour's name; no line offers an
/// owner, and nothing is written.
///
/// Proves: SPEC decision 288, INV-10 (Core half): a second category, a second account under Equity and one beside a built-in account's name are refused at create, rename and move, their line offering no owner
#[tokio::test]
async fn categories_equity_and_built_in_accounts_keep_one_name_in_one_place() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "names without owners").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    taken(&mut tx, h.admin, Ask::Create("Reserve", h.equity, None)).await;
    for (root, section, name) in [
        (h.expenses, "Expenses", "Groceries"),
        (h.expenses, "Expenses", "Uncategorized"),
        (h.equity, "Equity", "Reserve"),
        (h.equity, "Equity", "Opening Balances"),
    ] {
        let holder = format!("Beside {name}");
        let holder = taken(&mut tx, h.admin, Ask::Create(&holder, root, None))
            .await
            .id;
        let inside = taken(&mut tx, h.admin, Ask::Create(name, holder, None))
            .await
            .id;
        let fact = format!("{section} already has {name}.");
        let lower = name.to_lowercase();
        said(
            &mut tx,
            h.admin,
            Ask::Create(&lower, root, None),
            &format!(
                "Not created. {fact} Capitals and extra spaces do not count. Pick another name."
            ),
        )
        .await;
        said(
            &mut tx,
            h.admin,
            Ask::Rename(holder, name),
            &format!("Not saved. {fact} Pick another name."),
        )
        .await;
        said(
            &mut tx,
            h.admin,
            Ask::Move(inside, root),
            &format!("Not saved. {fact} Pick another name or another place."),
        )
        .await;
    }
    for (built_in, name, line) in [
        (
            "Equity:Valuation Changes",
            "Reserve",
            "Not saved. Equity already has Reserve. Pick another name.",
        ),
        (
            "Expenses:Uncategorized",
            "Groceries",
            "Not saved. Expenses already has Groceries. Pick another name.",
        ),
    ] {
        let built_in = account_named(&mut tx, built_in).await;
        said(&mut tx, h.admin, Ask::Rename(built_in, name), line).await;
    }
    assert_sound(&mut tx, "names without owners").await;
    roll_back(tx, "names without owners").await;
    storage.close().await;
}

/// Sam's account takes the name the household's and Alex's have, and the household's the one that
/// only Sam's has; a second one of Sam's and a second joint one are refused it; a change of
/// capitals of its own name is taken.
///
/// Proves: SPEC decision 288: rename_account takes a name another person's or the household's account has in that place and refuses one that the account's own owner has there, a change of capitals of its own name being taken, and a refusal writes nothing
#[tokio::test]
async fn a_rename_is_judged_for_the_accounts_own_owner() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "renames by owner").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    taken(&mut tx, h.admin, Ask::Create("Chequing", h.assets, None)).await;
    taken(
        &mut tx,
        h.admin,
        Ask::Create("Travel", h.assets, Some(h.sam)),
    )
    .await;
    let mut made = Vec::new();
    for (name, owner) in [
        ("Sam's first", Some(h.sam)),
        ("Sam's second", Some(h.sam)),
        ("Alex's first", Some(h.alex)),
        ("Spare", None),
    ] {
        made.push(
            taken(&mut tx, h.admin, Ask::Create(name, h.assets, owner))
                .await
                .id,
        );
    }
    let [sams, sams_second, alexs, spare] = made[..] else {
        panic!("four accounts were made: {made:?}");
    };
    for (account, name, owner) in [
        (sams, "Chequing", Some(h.sam)),
        (alexs, "chequing", Some(h.alex)),
        (sams, "CHEQUING", Some(h.sam)),
    ] {
        let renamed = taken(&mut tx, h.sam, Ask::Rename(account, name)).await;
        assert_eq!(
            (
                renamed.name.as_str(),
                renamed.parent_id,
                renamed.owner_user_id
            ),
            (name, Some(h.assets), owner)
        );
        assert_eq!((renamed.updated_by, renamed.updated_at), (h.sam, later()));
    }
    said(
        &mut tx,
        h.admin,
        Ask::Rename(sams_second, "Chequing"),
        "Not saved. Assets already has CHEQUING \u{00B7} Sam. Capitals and extra spaces do not count. Pick another name.",
    )
    .await;
    said(
        &mut tx,
        h.admin,
        Ask::Rename(spare, "Chequing"),
        "Not saved. Assets already has Chequing. Pick another name.",
    )
    .await;
    let renamed = taken(&mut tx, h.admin, Ask::Rename(spare, "Travel")).await;
    assert_eq!(
        (renamed.name.as_str(), renamed.owner_user_id),
        ("Travel", None),
        "the household's takes the name only Sam's has"
    );
    assert_sound(&mut tx, "renames by owner").await;
    roll_back(tx, "renames by owner").await;
    storage.close().await;
}

/// The household's Holiday fund moves inside Savings beside Sam's, and Alex's beside both; a second
/// one of Sam's, of Alex's and of the household's is each refused there.
///
/// Proves: SPEC decision 288: move_account takes an account beside another owner's of its name and refuses it beside one of its own owner's, joint and person's alike, and a refusal writes nothing
#[tokio::test]
async fn a_move_is_judged_for_the_accounts_own_owner() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "moves by owner").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let name = "Holiday fund";
    taken(&mut tx, h.admin, Ask::Create(name, h.savings, Some(h.sam))).await;
    for owner in [None, Some(h.alex)] {
        let account = taken(&mut tx, h.admin, Ask::Create(name, h.assets, owner))
            .await
            .id;
        let moved = taken(&mut tx, h.sam, Ask::Move(account, h.savings)).await;
        assert_eq!(
            (moved.parent_id, moved.owner_user_id),
            (Some(h.savings), owner)
        );
        assert_eq!((moved.updated_by, moved.updated_at), (h.sam, later()));
    }
    for (owner, other) in [
        (None, "Holiday fund"),
        (Some(h.sam), "Holiday fund \u{00B7} Sam"),
        (Some(h.alex), "Holiday fund \u{00B7} Alex"),
    ] {
        let account = taken(&mut tx, h.admin, Ask::Create(name, h.assets, owner))
            .await
            .id;
        said(
            &mut tx,
            h.admin,
            Ask::Move(account, h.savings),
            &format!("Not saved. Savings already has {other}. Pick another name or another place."),
        )
        .await;
    }
    assert_sound(&mut tx, "moves by owner").await;
    roll_back(tx, "moves by owner").await;
    storage.close().await;
}

/// The household's Chequing cannot be given to Sam, who has one there, nor to Alex, whose own is
/// archived, and Sam's cannot be made joint beside the household's; it can be given to a third
/// person, after which Sam's can be made joint.
///
/// Proves: SPEC decision 288: set_owner refuses a person, or nobody, who has an account of that name in that place, archived or not, with Not saved. and the line that offers another owner or name, takes one who has none, and a refusal writes nothing
#[tokio::test]
async fn a_change_of_owner_is_judged_for_the_new_owner() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "owners by name").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let create = |owner| Ask::Create("Chequing", h.assets, owner);
    let joint = taken(&mut tx, h.admin, create(None)).await.id;
    let sams = taken(&mut tx, h.admin, create(Some(h.sam))).await.id;
    let alexs = taken(&mut tx, h.admin, create(Some(h.alex))).await.id;
    archived(&mut tx, h.admin, alexs).await;
    for (account, owner, line) in [
        (
            joint,
            Some(h.sam),
            "Not saved. Assets already has Chequing \u{00B7} Sam. Pick another owner or name.",
        ),
        (
            joint,
            Some(h.alex),
            "Not saved. Assets already has Chequing \u{00B7} Alex, which is archived. Pick another owner or name, or unarchive that one.",
        ),
        (
            sams,
            None,
            "Not saved. Assets already has Chequing \u{00B7} Joint. Pick another owner or name.",
        ),
    ] {
        said(&mut tx, h.admin, Ask::Give(account, owner), line).await;
    }
    for (account, owner) in [(joint, Some(h.admin)), (sams, None), (joint, Some(h.sam))] {
        let given = taken(&mut tx, h.sam, Ask::Give(account, owner)).await;
        assert_eq!(given.owner_user_id, owner);
        assert_eq!((given.updated_by, given.updated_at), (h.sam, later()));
    }
    assert_sound(&mut tx, "owners by name").await;
    roll_back(tx, "owners by name").await;
    storage.close().await;
}

/// The create form makes Sam's and Alex's Chequing beside the household's, and refuses each owner
/// a second one under Name alone, one box counted; an empty Owner box is Joint, both where the
/// household has the name and where only Sam has it; a category's form, which has no Owner box,
/// offers another name alone.
///
/// Proves: SPEC decisions 132 and 288: create_from_form creates a name for an owner who has none of it in that place and refuses it under Name, counted as one box, for an owner who has, an empty Owner box being Joint
#[tokio::test]
async fn the_create_form_judges_the_name_for_the_owner_it_sends() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "the create form by owner").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let owners = [
        (Sent::Absent, None, "Chequing"),
        (
            Sent::Value(Some(h.sam)),
            Some(h.sam),
            "Chequing \u{00B7} Sam",
        ),
        (
            Sent::Value(Some(h.alex)),
            Some(h.alex),
            "Chequing \u{00B7} Alex",
        ),
    ];
    for (owner, stored, _) in &owners {
        let boxes = SentBoxes {
            owner: owner.clone(),
            ..sent_name("Chequing")
        };
        let made = create_from_form(&mut tx, h.admin, later(), Kind::Asset, &boxes)
            .await
            .unwrap_or_else(|error| panic!("{owner:?}: {error}"));
        assert_eq!(
            (made.parent_id, made.owner_user_id),
            (Some(h.assets), *stored)
        );
    }
    let before = chart_rows(&mut tx).await;
    let joint = (Sent::Value(None), None, "Chequing");
    for (owner, _, other) in owners.iter().chain([&joint]) {
        let boxes = SentBoxes {
            owner: owner.clone(),
            ..sent_name("Chequing")
        };
        let label = format!("a second Chequing for {owner:?}");
        let refusals = form_refusals(
            create_from_form(&mut tx, h.admin, later(), Kind::Asset, &boxes).await,
            &label,
        );
        assert_only(
            &refusals,
            BoxName::Name,
            &format!("Assets already has {other}. Pick another name or owner."),
            &label,
        );
        assert_eq!(
            refusals.top_line().as_deref(),
            Some("Not created. One box needs a change."),
            "{label}"
        );
    }
    let label = "a second Groceries under Expenses, whose form has no Owner box";
    let refusals = form_refusals(
        create_from_form(
            &mut tx,
            h.admin,
            later(),
            Kind::Expense,
            &sent_name("Groceries"),
        )
        .await,
        label,
    );
    let line = "Expenses already has Groceries. Pick another name.";
    assert_only(&refusals, BoxName::Name, line, label);
    assert_eq!(chart_rows(&mut tx).await, before, "a refused form wrote");
    taken(
        &mut tx,
        h.admin,
        Ask::Create("Bike fund", h.assets, Some(h.sam)),
    )
    .await;
    let made = create_from_form(
        &mut tx,
        h.admin,
        later(),
        Kind::Asset,
        &sent_name("Bike fund"),
    )
    .await
    .unwrap_or_else(|error| panic!("a joint one beside Sam's: {error}"));
    assert_eq!(made.owner_user_id, None);
    assert_sound(&mut tx, "the create form by owner").await;
    roll_back(tx, "the create form by owner").await;
    storage.close().await;
}

/// Each mix of a new name, a new place and a new owner in one save that would leave Sam a second
/// account of one name inside Savings is refused, under Owner when the owner is the one box
/// changed and under Name otherwise, with the ending that fits what the save changes, and writes
/// nothing; the very same save is taken once Sam's other account has another name, though Alex has
/// one of that name there. The form of an archived account, a category's and that of an account
/// under Equity end without an owner. A box the person left as the form showed it counts as it is
/// saved now: a new name for an account another save gave to Sam meanwhile is judged for Sam, and a
/// new owner for one renamed meanwhile by its new name.
///
/// Proves: SPEC decisions 134 and 288: change_account judges the final name, place and owner whenever a save changes any of them, each of the seven mixes once allowed and once refused, under Owner when the owner alone changes and under Name otherwise, with the ending of its mix, and an archived or a category's form without an owner in its ending
#[tokio::test]
async fn the_change_form_judges_the_name_the_place_and_the_owner_together() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "the change form's mixes").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let in_place = "Pick another name or owner.";
    let moving = "Pick another name, place or owner.";
    for (number, (renames, moves, gives), under, ending) in [
        (1, (true, false, false), BoxName::Name, in_place),
        (2, (false, true, false), BoxName::Name, moving),
        (
            3,
            (false, false, true),
            BoxName::Owner,
            "Pick another owner or name.",
        ),
        (4, (true, true, false), BoxName::Name, moving),
        (5, (true, false, true), BoxName::Name, in_place),
        (6, (false, true, true), BoxName::Name, moving),
        (7, (true, true, true), BoxName::Name, moving),
    ] {
        let last = format!("Fund {number}");
        let first = if renames {
            format!("Start {number}")
        } else {
            last.clone()
        };
        let place = if moves { h.assets } else { h.savings };
        let owner = if gives { None } else { Some(h.sam) };
        let account = taken(&mut tx, h.admin, Ask::Create(&first, place, owner))
            .await
            .id;
        taken(
            &mut tx,
            h.admin,
            Ask::Create(&last, h.savings, Some(h.alex)),
        )
        .await;
        let twin = taken(&mut tx, h.admin, Ask::Create(&last, h.savings, Some(h.sam)))
            .await
            .id;
        let shown = sent(&first, place, owner);
        let wanted = sent(&last, h.savings, Some(h.sam));
        let label = format!("mix {number}");
        let before = chart_rows(&mut tx).await;
        let refusals = change_refusals(
            change_account(&mut tx, h.sam, later(), account, &shown, &wanted).await,
            &label,
        );
        assert_only(
            &refusals,
            under,
            &format!("Savings already has {last} \u{00B7} Sam. {ending}"),
            &label,
        );
        assert_eq!(
            refusals.top_line().as_deref(),
            Some("Not saved. One box needs a change."),
            "{label}"
        );
        assert_eq!(chart_rows(&mut tx).await, before, "{label}: it wrote");
        taken(
            &mut tx,
            h.admin,
            Ask::Rename(twin, &format!("Gone {number}")),
        )
        .await;
        let saved = saved_by(
            change_account(&mut tx, h.sam, later(), account, &shown, &wanted).await,
            &label,
        );
        assert_eq!(
            (saved.name, saved.parent_id, saved.owner_user_id),
            (last, Some(h.savings), Some(h.sam)),
            "{label}"
        );
    }

    let chest = taken(
        &mut tx,
        h.admin,
        Ask::Create("Old chest", h.assets, Some(h.sam)),
    )
    .await
    .id;
    archived(&mut tx, h.admin, chest).await;
    taken(
        &mut tx,
        h.admin,
        Ask::Create("Chest", h.assets, Some(h.sam)),
    )
    .await;
    let dining = account_named(&mut tx, "Expenses:Dining").await;
    let stray = taken(&mut tx, h.admin, Ask::Create("Groceries", dining, None))
        .await
        .id;
    let reserve = taken(&mut tx, h.admin, Ask::Create("Reserve", h.equity, None))
        .await
        .id;
    let buffer = taken(&mut tx, h.admin, Ask::Create("Buffer", reserve, None))
        .await
        .id;
    taken(&mut tx, h.admin, Ask::Create("Buffer", h.equity, None)).await;
    let before = chart_rows(&mut tx).await;
    for (account, shown, wanted, line) in [
        (
            chest,
            sent_name("Old chest"),
            sent_name("Chest"),
            "Assets already has Chest \u{00B7} Sam. Pick another name.",
        ),
        (
            dining,
            sent_category("Dining", h.expenses),
            sent_category("Groceries", h.expenses),
            "Expenses already has Groceries. Pick another name.",
        ),
        (
            stray,
            sent_category("Groceries", dining),
            sent_category("Groceries", h.expenses),
            "Expenses already has Groceries. Pick another name or another place.",
        ),
        (
            reserve,
            sent_category("Reserve", h.equity),
            sent_category("Buffer", h.equity),
            "Equity already has Buffer. Pick another name.",
        ),
        (
            buffer,
            sent_category("Buffer", reserve),
            sent_category("Buffer", h.equity),
            "Equity already has Buffer. Pick another name or another place.",
        ),
    ] {
        let refusals = change_refusals(
            change_account(&mut tx, h.sam, later(), account, &shown, &wanted).await,
            line,
        );
        assert_only(&refusals, BoxName::Name, line, line);
    }
    assert_eq!(chart_rows(&mut tx).await, before, "a refused form wrote");
    let saved = saved_by(
        change_account(
            &mut tx,
            h.sam,
            later(),
            chest,
            &sent_name("Old chest"),
            &sent_name("Checking"),
        )
        .await,
        "Sam's archived account given a name only the household has",
    );
    assert_eq!(saved.name, "Checking");

    let spare = create(&mut tx, h.admin, "Spare", h.assets).await.id;
    let tin = create(&mut tx, h.admin, "Old tin", h.assets).await.id;
    let sams_tin = Ask::Create("Tin", h.assets, Some(h.sam));
    taken(&mut tx, h.admin, sams_tin).await;
    // What another save changed after the two forms were opened.
    taken(&mut tx, h.admin, Ask::Give(spare, Some(h.sam))).await;
    taken(&mut tx, h.admin, Ask::Rename(tin, "Tin")).await;
    let before = chart_rows(&mut tx).await;
    for (account, shown, wanted, under, line) in [
        (
            spare,
            sent("Spare", h.assets, None),
            sent("Chest", h.assets, None),
            BoxName::Name,
            "Assets already has Chest \u{00B7} Sam. Pick another name or owner.",
        ),
        (
            tin,
            sent("Old tin", h.assets, None),
            sent("Old tin", h.assets, Some(h.sam)),
            BoxName::Owner,
            "Assets already has Tin \u{00B7} Sam. Pick another owner or name.",
        ),
    ] {
        let label = format!("beside a box another save changed: {line}");
        let refusals = change_refusals(
            change_account(&mut tx, h.sam, later(), account, &shown, &wanted).await,
            &label,
        );
        assert_only(&refusals, under, line, &label);
    }
    assert_eq!(
        chart_rows(&mut tx).await,
        before,
        "a form refused beside a box another save changed wrote"
    );
    assert_sound(&mut tx, "the change form's mixes").await;
    roll_back(tx, "the change form's mixes").await;
    storage.close().await;
}

/// A name in use beside a refused place, a refused owner or a name refused by its own rule has no
/// line on either form, nor has it where the form is refused at its top, the owner sent for a
/// category and the move of an account archived meanwhile; the same name has its line once the
/// refused box is mended.
///
/// Proves: SPEC decision 288: on the create form and on the change form a name in use has no line while Inside or Owner is refused, or the name by its own rule, and has it once the box is mended
#[tokio::test]
async fn a_refused_box_leaves_the_name_in_use_unjudged() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a refused box").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let chest = create(&mut tx, h.admin, "Old chest", h.assets).await.id;
    archived(&mut tx, h.admin, chest).await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    taken(&mut tx, h.admin, Ask::Create("Cash", h.assets, Some(h.sam))).await;
    let before = chart_rows(&mut tx).await;
    let mended = sent("Checking", h.assets, None);
    let nobody = Some(UserId(99));
    let cases = [
        (sent("Checking", card, None), BoxName::Inside),
        (
            SentBoxes {
                inside: Sent::Malformed,
                ..mended.clone()
            },
            BoxName::Inside,
        ),
        (sent("Checking", h.assets, nobody), BoxName::Owner),
        (
            SentBoxes {
                owner: Sent::Malformed,
                ..mended.clone()
            },
            BoxName::Owner,
        ),
        (sent("Check:ing", h.assets, None), BoxName::Name),
    ];
    let shown = sent("Savings", h.assets, None);
    let line = "Assets already has Checking. Pick another name or owner.";
    for (boxes, refused) in &cases {
        let label = format!("{boxes:?}");
        let on_create = form_refusals(
            create_from_form(&mut tx, h.admin, later(), Kind::Asset, boxes).await,
            &label,
        );
        let on_change = change_refusals(
            change_account(&mut tx, h.admin, later(), h.savings, &shown, boxes).await,
            &label,
        );
        for refusals in [on_create, on_change] {
            let marked = [
                refusals.name.is_some(),
                refusals.inside.is_some(),
                refusals.owner.is_some(),
            ];
            assert_eq!(
                marked,
                [BoxName::Name, BoxName::Inside, BoxName::Owner].map(|name| name == *refused),
                "{label}: {refusals:?}"
            );
            assert!(
                !matches!(&refusals.name, Some(error) if name_taken(error)),
                "{label}: {refusals:?}"
            );
        }
    }
    let on_create = form_refusals(
        create_from_form(&mut tx, h.admin, later(), Kind::Asset, &mended).await,
        "the create form mended",
    );
    assert_only(&on_create, BoxName::Name, line, "the create form mended");
    let on_change = change_refusals(
        change_account(&mut tx, h.admin, later(), h.savings, &shown, &mended).await,
        "the change form mended",
    );
    assert_only(&on_change, BoxName::Name, line, "the change form mended");

    let shown = sent("Cash", h.assets, None);
    let refusals = change_refusals(
        change_account(
            &mut tx,
            h.admin,
            later(),
            cash,
            &shown,
            &sent("Ca:sh", h.assets, Some(h.sam)),
        )
        .await,
        "a bad name and an owner who has the old one",
    );
    assert!(
        matches!(&refusals.name, Some(error) if name_refused(error, NameError::Colon))
            && refusals.owner.is_none(),
        "{refusals:?}"
    );
    let refusals = change_refusals(
        change_account(
            &mut tx,
            h.admin,
            later(),
            cash,
            &shown,
            &sent("Cash", h.assets, Some(h.sam)),
        )
        .await,
        "the bad name mended",
    );
    assert_only(
        &refusals,
        BoxName::Owner,
        "Assets already has Cash \u{00B7} Sam. Pick another owner or name.",
        "the bad name mended",
    );

    let owned = SentBoxes {
        owner: Sent::Value(Some(h.sam)),
        ..sent_name("Groceries")
    };
    let refusals = form_refusals(
        create_from_form(&mut tx, h.admin, later(), Kind::Expense, &owned).await,
        "an owner sent for a category",
    );
    assert!(
        matches!(&refusals.top, Some(AccountError::OwnerNotAllowed { .. }))
            && refusals.boxes() == 0,
        "{refusals:?}"
    );
    let shown = sent("Old chest", h.assets, None);
    let refusals = change_refusals(
        change_account(
            &mut tx,
            h.admin,
            later(),
            chest,
            &shown,
            &sent("Checking", h.savings, None),
        )
        .await,
        "a name in use and a move of an archived account",
    );
    assert!(
        matches!(&refusals.top, Some(AccountError::ArchivedMeanwhile { .. }))
            && refusals.boxes() == 0,
        "{refusals:?}"
    );
    let refusals = change_refusals(
        change_account(&mut tx, h.admin, later(), chest, &shown, &mended).await,
        "the archived account left where it is",
    );
    assert_only(
        &refusals,
        BoxName::Name,
        "Assets already has Checking. Pick another name.",
        "the archived account left where it is",
    );
    assert_eq!(chart_rows(&mut tx).await, before, "a refused form wrote");
    assert_sound(&mut tx, "a refused box").await;
    roll_back(tx, "a refused box").await;
    storage.close().await;
}

/// A joint account given to Sam with a new name, in a new place, or both, in one save, where every
/// state between the first and the last (the new name with the old owner, the old name with the
/// new owner, each in either place) is already another account's: the save is taken, that one
/// account is as the save asks with the updated pair of the person and the instant, and every
/// other account stands as it was.
///
/// Proves: SPEC decision 288: change_account saves a name and an owner, a place and an owner, and all three together where each half-way state would meet an account of one owner and one name, writing the updated pair once
#[tokio::test]
async fn a_save_that_ends_allowed_meets_no_index_half_way() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "half-way states").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    for (first, last, to) in [
        ("Bowl", "Plate", h.assets),
        ("Tent", "Tent", h.savings),
        ("Lamp", "Torch", h.savings),
    ] {
        let account = create(&mut tx, h.admin, first, h.assets).await.id;
        let mut between = Vec::new();
        for name in [first, last] {
            for place in [h.assets, to] {
                for owner in [None, Some(h.sam)] {
                    let state = (name, place, owner);
                    if state != (first, h.assets, None)
                        && state != (last, to, Some(h.sam))
                        && !between.contains(&state)
                    {
                        between.push(state);
                    }
                }
            }
        }
        assert!(between.len() >= 2, "the half-way states: {between:?}");
        for (name, place, owner) in between {
            taken(&mut tx, h.admin, Ask::Create(name, place, owner)).await;
        }
        let mut expected = chart_rows(&mut tx).await;
        let at = stamp(LATER_SECOND + 60);
        let saved = saved_by(
            change_account(
                &mut tx,
                h.alex,
                at,
                account,
                &sent(first, h.assets, None),
                &sent(last, to, Some(h.sam)),
            )
            .await,
            &format!("{first} to {last}"),
        );
        for row in expected.iter_mut().filter(|row| row.id == account) {
            row.name = last.to_owned();
            row.parent_id = Some(to);
            row.owner_user_id = Some(h.sam);
            (row.updated_by, row.updated_at) = (h.alex, at);
            assert_eq!(&saved, row, "{first} to {last}");
        }
        assert_eq!(chart_rows(&mut tx).await, expected, "{first} to {last}");
    }
    assert_sound(&mut tx, "half-way states").await;
    roll_back(tx, "half-way states").await;
    storage.close().await;
}

/// The whole lines, word for word, as the operations and the forms refuse a name in use: whose the
/// other account is under Assets, inside Alex's Wallet (Alex's own bare, a joint one with Joint,
/// Sam's with Sam) and inside a joint account there, an archived one, one apart by capitals, a
/// rename, a move and a change of owner, each with its ending; on the change form a change of owner
/// alone stands under Owner, to a person and to Joint alike. A change of owner, on the form and
/// outside it, always says whose the other account is, also where the line under Name writes it
/// bare: Alex's own Coins inside Alex's Wallet with Alex, the household's Chequing with Joint.
///
/// Proves: SPEC decisions 276 and 288: the whole lines as the operations and forms refuse, word for word: a person's account and a joint one under Assets, a person's own inside that person's account bare and a joint one there with Joint, an archived one, one apart by capitals, a move, and the lines under Owner, where the other account always carries its person or Joint
#[tokio::test]
async fn the_line_for_a_name_in_use_says_whose_the_other_account_is() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "whose the other account is").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let (sam, alex) = (Some(h.sam), Some(h.alex));
    let mut made = Vec::new();
    for ask in [
        Ask::Create("Chequing", h.assets, None),
        Ask::Create("Chequing", h.assets, sam),
        Ask::Create("Checking", h.assets, sam),
        Ask::Create("Rent jar", h.assets, None),
        Ask::Create("rent jar", h.assets, sam),
        Ask::Create("Old jar", h.assets, None),
        Ask::Create("Old jar", h.assets, sam),
        Ask::Create("Old savings", h.assets, None),
        Ask::Create("Wallet", h.assets, alex),
        Ask::Create("Holiday fund", h.savings, alex),
        Ask::Create("Holiday fund", h.assets, alex),
        Ask::Create("Coins", h.assets, alex),
    ] {
        made.push(taken(&mut tx, h.admin, ask).await.id);
    }
    let [
        chequing,
        sams_chequing,
        sams_checking,
        rent_jar,
        _,
        old_jar,
        sams_old_jar,
        old_savings,
        wallet,
        saved_holiday,
        holiday,
        loose_coins,
    ] = made[..]
    else {
        panic!("twelve accounts were made: {made:?}");
    };
    for account in [sams_old_jar, old_savings] {
        archived(&mut tx, h.admin, account).await;
    }
    let coins = taken(&mut tx, h.admin, Ask::Create("Coins", wallet, None))
        .await
        .id;
    let alexs_coins = taken(&mut tx, h.admin, Ask::Create("Coins", wallet, alex))
        .await
        .id;
    taken(&mut tx, h.admin, Ask::Create("Coins", wallet, sam)).await;
    let inner = taken(&mut tx, h.admin, Ask::Create("Box", wallet, None))
        .await
        .id;
    for owner in [None, alex] {
        taken(&mut tx, h.admin, Ask::Create("Key", inner, owner)).await;
    }
    for (ask, sentence) in [
        (
            Ask::Create("Chequing", h.assets, sam),
            "Not created. Assets already has Chequing · Sam. Pick another name or owner.",
        ),
        (
            Ask::Create("Chequing", h.assets, None),
            "Not created. Assets already has Chequing. Pick another name or owner.",
        ),
        (
            Ask::Create("checking", h.assets, sam),
            "Not created. Assets already has Checking · Sam. Capitals and extra spaces do not count. Pick another name or owner.",
        ),
        (
            Ask::Create("Old savings", h.assets, None),
            "Not created. Assets already has Old savings, which is archived. Pick another name or owner, or unarchive that one.",
        ),
        (
            Ask::Create("Old jar", h.assets, sam),
            "Not created. Assets already has Old jar · Sam, which is archived. Pick another name or owner, or unarchive that one.",
        ),
        (
            Ask::Create("Coins", wallet, alex),
            "Not created. Wallet · Alex already has Coins. Pick another name or owner.",
        ),
        (
            Ask::Create("Coins", wallet, None),
            "Not created. Wallet · Alex already has Coins · Joint. Pick another name or owner.",
        ),
        (
            Ask::Create("Coins", wallet, sam),
            "Not created. Wallet · Alex already has Coins · Sam. Pick another name or owner.",
        ),
        (
            Ask::Create("Key", inner, None),
            "Not created. Box already has Key. Pick another name or owner.",
        ),
        (
            Ask::Create("Key", inner, alex),
            "Not created. Box already has Key · Alex. Pick another name or owner.",
        ),
        (
            Ask::Create("Groceries", h.expenses, None),
            "Not created. Expenses already has Groceries. Pick another name.",
        ),
        (
            Ask::Rename(sams_checking, "Chequing"),
            "Not saved. Assets already has Chequing · Sam. Pick another name.",
        ),
        (
            Ask::Rename(rent_jar, "Old savings"),
            "Not saved. Assets already has Old savings, which is archived. Pick another name, or unarchive that one.",
        ),
        (
            Ask::Move(holiday, h.savings),
            "Not saved. Savings already has Holiday fund · Alex. Pick another name or another place.",
        ),
        (
            Ask::Move(loose_coins, wallet),
            "Not saved. Wallet · Alex already has Coins. Pick another name or another place.",
        ),
        (
            Ask::Give(chequing, sam),
            "Not saved. Assets already has Chequing · Sam. Pick another owner or name.",
        ),
        (
            Ask::Give(rent_jar, sam),
            "Not saved. Assets already has rent jar · Sam. Capitals and extra spaces do not count. Pick another owner or name.",
        ),
        (
            Ask::Give(old_jar, sam),
            "Not saved. Assets already has Old jar · Sam, which is archived. Pick another owner or name, or unarchive that one.",
        ),
        (
            Ask::Give(coins, alex),
            "Not saved. Wallet · Alex already has Coins · Alex. Pick another owner or name.",
        ),
        (
            Ask::Give(sams_chequing, None),
            "Not saved. Assets already has Chequing · Joint. Pick another owner or name.",
        ),
        (
            Ask::Give(alexs_coins, None),
            "Not saved. Wallet · Alex already has Coins · Joint. Pick another owner or name.",
        ),
    ] {
        said(&mut tx, h.admin, ask, sentence).await;
    }

    let created = form_refusals(
        create_from_form(
            &mut tx,
            h.admin,
            later(),
            Kind::Asset,
            &sent("Coins", wallet, None),
        )
        .await,
        "the create form",
    );
    assert_only(
        &created,
        BoxName::Name,
        "Wallet · Alex already has Coins · Joint. Pick another name or owner.",
        "the create form",
    );
    let moved = (
        holiday,
        sent("Holiday fund", h.assets, alex),
        sent("Holiday fund", h.savings, alex),
    );
    let given = |account, name| {
        (
            account,
            sent(name, h.assets, None),
            sent(name, h.assets, sam),
        )
    };
    let archived_first = "archived";
    for (before, (account, shown, wanted), under, line) in [
        (
            "",
            moved.clone(),
            BoxName::Name,
            "Savings already has Holiday fund · Alex. Pick another name, place or owner.",
        ),
        (
            archived_first,
            moved,
            BoxName::Name,
            "Savings already has Holiday fund · Alex, which is archived. Pick another name, place or owner, or unarchive that one.",
        ),
        (
            "",
            given(chequing, "Chequing"),
            BoxName::Owner,
            "Assets already has Chequing · Sam. Pick another owner or name.",
        ),
        (
            "",
            (
                sams_chequing,
                sent("Chequing", h.assets, sam),
                sent("Chequing", h.assets, None),
            ),
            BoxName::Owner,
            "Assets already has Chequing · Joint. Pick another owner or name.",
        ),
        (
            "",
            (
                coins,
                sent("Coins", wallet, None),
                sent("Coins", wallet, alex),
            ),
            BoxName::Owner,
            "Wallet · Alex already has Coins · Alex. Pick another owner or name.",
        ),
        (
            "",
            given(rent_jar, "Rent jar"),
            BoxName::Owner,
            "Assets already has rent jar · Sam. Capitals and extra spaces do not count. Pick another owner or name.",
        ),
        (
            "",
            given(old_jar, "Old jar"),
            BoxName::Owner,
            "Assets already has Old jar · Sam, which is archived. Pick another owner or name, or unarchive that one.",
        ),
    ] {
        if before == archived_first {
            archived(&mut tx, h.admin, saved_holiday).await;
        }
        let refusals = change_refusals(
            change_account(&mut tx, h.admin, later(), account, &shown, &wanted).await,
            line,
        );
        assert_only(&refusals, under, line, line);
    }
    assert_sound(&mut tx, "whose the other account is").await;
    roll_back(tx, "whose the other account is").await;
    storage.close().await;
}

/// `lines` of the accounts list or of an account's page, one text each: the level, the name and,
/// where the line has one, the owner in brackets.
fn written(lines: &[ChartLine]) -> Vec<String> {
    lines
        .iter()
        .map(|line| match line {
            ChartLine::Account(row) => {
                let owner = row
                    .owner
                    .as_ref()
                    .map(|owner| format!(" ({})", owner.display_name))
                    .unwrap_or_default();
                format!("{} {}{owner}", row.level, row.name)
            }
            ChartLine::Other(other) => format!("{} <other>", other.level),
        })
        .collect()
}

/// Three accounts of one name apart by capitals, the household's, Alex's and Sam's, each holding
/// one account, made in each of the six orders inside a place of their own, between an apple and a
/// zebra: the list and the place's own page have the household's first, then Alex's, then Sam's,
/// though Sam joined the book first and has the lower username, and each is followed in the list
/// by what is inside it. Directly under Assets it is the same, and so is all of it once Alex is
/// deactivated.
///
/// Proves: SPEC decision 288: in the accounts list and among an account's sub-accounts, accounts whose names fold alike stand joint first, then by their people's display names, whatever order they were made in, each followed by what is inside it
#[tokio::test]
async fn accounts_of_one_name_stand_joint_first_then_by_person() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the order of one name").await;
    let sam = person(&mut tx, admin, "amy", "Sam").await;
    let alex = person(&mut tx, admin, "zed", "Alex").await;
    let assets = account_named(&mut tx, "Assets").await;
    let namesakes = [
        ("coins", None, "Bits"),
        ("Coins", Some(alex), "Notes"),
        ("COINS", Some(sam), "Dimes"),
    ];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut listed = Vec::new();
    let mut places = Vec::new();
    for (number, order) in orders.into_iter().enumerate() {
        let name = format!("Place {number}");
        let place = create(&mut tx, admin, &name, assets).await.id;
        create(&mut tx, admin, "zebra", place).await;
        for index in order {
            let (name, owner, inside) = namesakes[index];
            let holder = taken(&mut tx, admin, Ask::Create(name, place, owner))
                .await
                .id;
            create(&mut tx, admin, inside, holder).await;
        }
        create(&mut tx, admin, "Apple", place).await;
        places.push(place);
        listed.push(format!("1 {name}"));
        listed.extend(
            [
                "2 Apple",
                "2 coins",
                "3 Bits",
                "2 Coins (Alex)",
                "3 Notes",
                "2 COINS (Sam)",
                "3 Dimes",
                "2 zebra",
            ]
            .map(String::from),
        );
    }
    for index in orders[5] {
        let (name, owner, _) = namesakes[index];
        taken(&mut tx, admin, Ask::Create(name, assets, owner)).await;
    }
    let mut expected: Vec<String> = ["1 coins", "1 Coins (Alex)", "1 COINS (Sam)"]
        .map(String::from)
        .to_vec();
    expected.extend(listed);
    for label in ["while both are active", "once Alex is deactivated"] {
        if label == "once Alex is deactivated" {
            test_support::deactivate_unchecked(&mut tx, alex, admin, later()).await;
        }
        let list = chart::chart(&mut tx, today(), false)
            .await
            .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
        assert_eq!(
            written(&list.assets.rows),
            expected,
            "the accounts list {label}"
        );
        for place in &places {
            let view = chart::account_view(&mut tx, today(), *place)
                .await
                .unwrap_or_else(|error| panic!("cannot read account {place}: {error}"))
                .unwrap_or_else(|| panic!("account {place} has no page"));
            assert_eq!(
                written(&view.inside),
                [
                    "1 Apple",
                    "1 coins",
                    "1 Coins (Alex)",
                    "1 COINS (Sam)",
                    "1 zebra"
                ],
                "the page of {} {label}",
                view.name
            );
        }
    }
    assert_sound(&mut tx, "the order of one name").await;
    roll_back(tx, "the order of one name").await;
    storage.close().await;
}

/// Plants `owner` as the owner of `account`, which may not have one, as a damaged book holds it: no
/// operation gives a category, an account under Equity or a built-in account an owner, so the row
/// is written with unchecked SQL, as [`plant_name`] writes its.
async fn plant_owner(tx: &mut WriteTransaction, account: AccountId, owner: UserId) {
    let changed = sqlx::query("UPDATE accounts SET owner_user_id = ?1 WHERE id = ?2")
        .bind(owner)
        .bind(account)
        .execute(&mut **tx)
        .await
        .unwrap_or_else(|error| panic!("cannot give account {account} an owner: {error}"))
        .rows_affected();
    assert_eq!(changed, 1, "rows changed by giving account {account}");
}

/// Groceries, the built-in Uncategorized, Reserve under Equity and the built-in Opening Balances,
/// each given to Sam by hand: another one of the name is refused when created, renamed and moved
/// there, as though nobody owned the damaged one, and the damaged one itself, renamed or moved
/// beside a sound account, is refused the name that has; the line names no person, and nothing is
/// written.
///
/// Proves: SPEC decision 288, INV-10 (Core half): where a damaged book has given a category or an account under Equity an owner, planted through SQL, a second account of its name in its place is still refused at create, rename and move
#[tokio::test]
async fn an_owner_from_a_damaged_book_does_not_free_a_categorys_name() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "an owner planted").await;
    let h = two_people(&mut tx, initialized.admin.id).await;
    let reserve = create(&mut tx, h.admin, "Reserve", h.equity).await.id;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let uncategorized = account_named(&mut tx, "Expenses:Uncategorized").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    for (damaged, name, root, section, movable) in [
        (groceries, "Groceries", h.expenses, "Expenses", true),
        (
            uncategorized,
            "Uncategorized",
            h.expenses,
            "Expenses",
            false,
        ),
        (reserve, "Reserve", h.equity, "Equity", true),
        (opening, "Opening Balances", h.equity, "Equity", false),
    ] {
        let beside = format!("Beside {name}");
        let holder = create(&mut tx, h.admin, &beside, root).await.id;
        let inside = create(&mut tx, h.admin, name, holder).await.id;
        plant_owner(&mut tx, damaged, h.sam).await;
        let fact = format!("{section} already has {name}.");
        for (ask, sentence) in [
            (
                Ask::Create(name, root, None),
                format!("Not created. {fact} Pick another name."),
            ),
            (
                Ask::Rename(holder, name),
                format!("Not saved. {fact} Pick another name."),
            ),
            (
                Ask::Move(inside, root),
                format!("Not saved. {fact} Pick another name or another place."),
            ),
            (
                Ask::Rename(damaged, &beside),
                format!("Not saved. {section} already has {beside}. Pick another name."),
            ),
        ] {
            said(&mut tx, h.admin, ask, &sentence).await;
        }
        if movable {
            said(
                &mut tx,
                h.admin,
                Ask::Move(damaged, holder),
                &format!(
                    "Not saved. {beside} already has {name}. Pick another name or another place."
                ),
            )
            .await;
        }
    }
    roll_back(tx, "an owner planted").await;
    storage.close().await;
}

/// The name taken's line says Capitals and extra spaces do not count. only when what was typed
/// differs from the name in use by capitals or extra spaces alone, at a create, a create by form,
/// a rename, a move and a change by form; it leaves it out when the two are the same letter for
/// letter, and when they are equal only by another folding: a full-width letter, an accent typed
/// as two signs.
///
/// Proves: Words.md section 4 and the pause's ruling on finding C23: the name taken's line says Capitals and extra spaces do not count. only when what was typed and the name in use differ by capitals or spaces alone, and leaves it out when they are the same or equal only by another folding, a full-width letter or an accent typed as two signs
#[tokio::test]
async fn the_capitals_sentence_is_said_only_when_capitals_or_spaces_differ() {
    const SENTENCE: &str = "Capitals and extra spaces do not count.";
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the capitals sentence").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let dining = account_named(&mut tx, "Expenses:Dining").await;
    let health = account_named(&mut tx, "Expenses:Health").await;
    create(&mut tx, admin, "Night Out", expenses).await;
    let mut cafe_made = false;
    let said = |error: &AccountError, capitals: bool, label: &str| {
        assert!(
            matches!(error, AccountError::NameTaken { capitals: flag, .. } if *flag == capitals),
            "{label}: {error:?}"
        );
        let line = error.line().unwrap_or_default();
        assert_eq!(line.contains(SENTENCE), capitals, "{label}: {line}");
    };
    for (typed, capitals) in [
        ("groceries", true),
        ("GROCERIES", true),
        ("  Groceries ", true),
        ("NIGHT   out", true),
        ("Groceries", false),
        ("Night Out", false),
        ("caf\u{00E9}", true),
        ("CAF\u{00C9}", true),
        ("\u{FF27}roceries", false),
        ("Cafe\u{0301}", false),
        ("CAFE\u{0301}", false),
    ] {
        if !typed.is_ascii() && !cafe_made {
            create(&mut tx, admin, "Caf\u{00E9}", expenses).await;
            cafe_made = true;
        }
        let label = format!("a new category named {typed:?}");
        let error = refusal(
            create_account(&mut tx, admin, later(), &new(typed, expenses)).await,
            &label,
        );
        said(&error, capitals, &label);
        let label = format!("Dining renamed {typed:?}");
        let error = refusal(
            rename_account(&mut tx, admin, later(), dining, typed).await,
            &label,
        );
        said(&error, capitals, &label);
        let label = format!("the Expenses form with {typed:?}");
        let refusals = form_refusals(
            create_from_form(&mut tx, admin, later(), Kind::Expense, &sent_name(typed)).await,
            &label,
        );
        let error = refusals
            .name
            .unwrap_or_else(|| panic!("{label}: no refusal under Name"));
        said(&error, capitals, &label);
        let label = format!("the change form of Dining with {typed:?}");
        let refusals = change_refusals(
            change_account(
                &mut tx,
                admin,
                later(),
                dining,
                &sent_category("Dining", expenses),
                &sent_category(typed, expenses),
            )
            .await,
            &label,
        );
        let error = refusals
            .name
            .unwrap_or_else(|| panic!("{label}: no refusal under Name"));
        said(&error, capitals, &label);
    }
    for (name, holder, capitals) in [("groceries", health, true), ("Groceries", dining, false)] {
        let moving = create(&mut tx, admin, name, holder).await.id;
        let label = format!("{name:?} moved beside Groceries");
        let error = refusal(
            move_account(&mut tx, admin, later(), moving, expenses).await,
            &label,
        );
        said(&error, capitals, &label);
        let label = format!("{name:?} moved beside Groceries by its change form");
        let refusals = change_refusals(
            change_account(
                &mut tx,
                admin,
                later(),
                moving,
                &sent_category(name, holder),
                &sent_category(name, expenses),
            )
            .await,
            &label,
        );
        let error = refusals
            .name
            .unwrap_or_else(|| panic!("{label}: no refusal under Name"));
        said(&error, capitals, &label);
    }
    for (typed, in_use, differ) in [
        ("groceries", "Groceries", true),
        ("Dining  Out", "Dining Out", true),
        (" Dining Out", "Dining Out", true),
        ("dining\u{00A0}out", "Dining Out", true),
        ("Groceries", "Groceries", false),
        ("\u{FF27}roceries", "Groceries", false),
        ("Cafe\u{0301}", "Caf\u{00E9}", false),
        ("O\u{FB03}ce", "Office", false),
    ] {
        assert_eq!(
            capitals_or_spaces_differ(typed, in_use),
            differ,
            "capitals_or_spaces_differ({typed:?}, {in_use:?})"
        );
    }
    roll_back(tx, "the capitals sentence").await;
    storage.close().await;
}

/// For a section, a built-in account, an account holding live ones (named by the first of the
/// list's order, not the first made), an account under Assets that holds money, a card with money
/// owed on it and an account archived already, the archive's look returns the very refusal the
/// archive then returns, and neither writes anything; an unknown account is `NoSuchAccount` to the
/// look.
///
/// Proves: Milestone 3 slice 0 item 6: for a section, a built-in account, one archived already, one with a live sub-account and one not at zero, the look returns the very refusal the operation then returns, and writes nothing
#[tokio::test]
async fn archive_refusal_says_what_archive_account_then_refuses() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the archive's look").await;
    let assets = account_named(&mut tx, "Assets").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let jar = create(&mut tx, admin, "Jar", savings).await.id;
    create(&mut tx, admin, "Bowl", savings).await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-02-01",
        &[(checking, 248_015), (salary, -248_015)],
    )
    .await;
    post(
        &mut tx,
        admin,
        now(),
        "2026-02-02",
        &[(groceries, 120_480), (card, -120_480)],
    )
    .await;
    let look = archive_look_then_act(&mut tx, admin, assets, "a section").await;
    assert!(matches!(look, AccountError::Section { .. }), "{look:?}");
    let look = archive_look_then_act(&mut tx, admin, opening, "a built-in account").await;
    assert!(matches!(look, AccountError::BuiltIn { .. }), "{look:?}");
    let look = archive_look_then_act(&mut tx, admin, savings, "the holder of Jar and Bowl").await;
    assert!(
        matches!(&look, AccountError::ChildrenNotArchived { child } if child == "Bowl"),
        "the first live account inside by the list's order, Bowl made after Jar: {look:?}"
    );
    let look = archive_look_then_act(&mut tx, admin, checking, "an account holding money").await;
    assert!(
        matches!(
            look,
            AccountError::BalanceNotZero {
                kind: Kind::Asset,
                ..
            }
        ),
        "{look:?}"
    );
    let look = archive_look_then_act(&mut tx, admin, card, "a card with money owed").await;
    assert!(
        matches!(
            look,
            AccountError::BalanceNotZero {
                kind: Kind::Liability,
                ..
            }
        ),
        "{look:?}"
    );
    archive_account(&mut tx, admin, later(), jar)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Jar: {error}"));
    let look = archive_look_then_act(&mut tx, admin, jar, "an account archived already").await;
    assert!(matches!(look, AccountError::AlreadyArchived), "{look:?}");
    assert_refused(
        archive_refusal(&mut tx, AccountId(999)).await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "the look at an unknown account",
    );
    assert_sound(&mut tx, "the archive's look").await;
    roll_back(tx, "the archive's look").await;
    storage.close().await;
}

/// The archive's look finds nothing to refuse, and writes nothing, for a category under Expenses
/// and one under Income that hold entries, an account under Equity with entries, an account at
/// zero and one whose entries cancel out; each is then archived.
///
/// Proves: Milestone 3 slice 0 items 1 and 6: the look finds nothing to refuse where the archive then succeeds, a used category included
#[tokio::test]
async fn archive_refusal_is_none_for_a_category_with_entries_and_an_account_at_zero() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "nothing to refuse").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let equity = account_named(&mut tx, "Equity").await;
    let reserve = create(&mut tx, admin, "Reserve", equity).await.id;
    for postings in [
        [(checking, 250_000), (salary, -250_000)],
        [(groceries, 4_210), (checking, -4_210)],
        [(reserve, 1_000), (checking, -1_000)],
        [(savings, 700), (checking, -700)],
        [(savings, -700), (checking, 700)],
    ] {
        post(&mut tx, admin, now(), "2026-02-01", &postings).await;
    }
    for (account, label) in [
        (groceries, "a category with entries"),
        (salary, "an income category with entries"),
        (reserve, "an account under Equity with entries"),
        (cash, "an account at zero"),
        (savings, "an account whose entries cancel out"),
    ] {
        assert_archive_look_finds_nothing(&mut tx, account, label).await;
        let archived = archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("{label}: the archive refused after the look: {error}"));
        assert!(archived.is_archived(), "{label}");
    }
    assert_sound(&mut tx, "nothing to refuse").await;
    roll_back(tx, "nothing to refuse").await;
    storage.close().await;
}

/// The unarchive's look returns `NotArchived` for an account that is not archived and
/// `ParentArchivedUnarchiveFirst` for one inside an archived one, the holder named with its person
/// when it has one, exactly as the unarchive then refuses, and nothing where the unarchive then
/// succeeds, writing nothing; an unknown account is `NoSuchAccount` to the look.
///
/// Proves: Milestone 3 slice 0 item 6: the unarchive look returns NotArchived, ParentArchivedUnarchiveFirst or nothing, exactly as the operation then decides, and writes nothing
#[tokio::test]
async fn unarchive_refusal_says_what_unarchive_account_then_refuses() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the unarchive's look").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let jar = create(&mut tx, admin, "Jar", savings).await.id;
    let look = unarchive_look_then_act(&mut tx, admin, checking, "a live account").await;
    assert!(matches!(look, AccountError::NotArchived), "{look:?}");
    for (account, label) in [(jar, "Jar"), (savings, "Savings")] {
        archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("cannot archive {label}: {error}"));
    }
    let look = unarchive_look_then_act(&mut tx, admin, jar, "Jar inside Savings").await;
    assert!(
        matches!(&look, AccountError::ParentArchivedUnarchiveFirst { parent } if parent == "Savings"),
        "{look:?}"
    );
    for (account, label) in [(savings, "Savings"), (jar, "Jar")] {
        assert_unarchive_look_finds_nothing(&mut tx, account, label).await;
        let unarchived = unarchive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| {
                panic!("{label}: the unarchive refused after the look: {error}")
            });
        assert!(!unarchived.is_archived(), "{label}");
    }
    let sam = member(&mut tx, admin, "sam").await;
    set_owner(&mut tx, admin, later(), savings, Some(sam))
        .await
        .unwrap_or_else(|error| panic!("cannot give Savings to sam: {error}"));
    for (account, label) in [(jar, "Jar"), (savings, "Savings")] {
        archive_account(&mut tx, admin, later(), account)
            .await
            .unwrap_or_else(|error| panic!("cannot archive {label}: {error}"));
    }
    let look = unarchive_look_then_act(&mut tx, admin, jar, "Jar inside sam's Savings").await;
    assert!(
        matches!(&look, AccountError::ParentArchivedUnarchiveFirst { parent } if parent == "Savings \u{00B7} sam"),
        "the holder named with its person: {look:?}"
    );
    assert_refused(
        unarchive_refusal(&mut tx, AccountId(999)).await,
        |error| matches!(error, AccountError::NoSuchAccount),
        "the look at an unknown account",
    );
    assert_sound(&mut tx, "the unarchive's look").await;
    roll_back(tx, "the unarchive's look").await;
    storage.close().await;
}

/// After the archive's look found nothing to refuse, an entry on the account or a live account
/// made inside it makes the archive refuse by its own check, writing nothing.
///
/// Proves: Milestone 3 slice 0 item 6: an entry or a live sub-account added after the look found nothing makes the archive refuse by its own check, and nothing is written
#[tokio::test]
async fn archive_account_refuses_by_itself_after_the_look_said_yes() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the archive decides again").await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    assert_archive_look_finds_nothing(&mut tx, cash, "Cash at zero").await;
    post(
        &mut tx,
        admin,
        later(),
        "2026-02-01",
        &[(cash, 2_500), (salary, -2_500)],
    )
    .await;
    let chart = chart_rows(&mut tx).await;
    assert_refused(
        archive_account(&mut tx, admin, later(), cash).await,
        |error| {
            matches!(
                error,
                AccountError::BalanceNotZero { kind: Kind::Asset, balance, .. }
                    if *balance == Money::from_minor(2_500)
            )
        },
        "Cash after an entry",
    );
    assert_eq!(chart_rows(&mut tx).await, chart, "the refusal wrote");
    assert_archive_look_finds_nothing(&mut tx, groceries, "Groceries").await;
    create(&mut tx, admin, "Snacks", groceries).await;
    let chart = chart_rows(&mut tx).await;
    assert_refused(
        archive_account(&mut tx, admin, later(), groceries).await,
        |error| matches!(error, AccountError::ChildrenNotArchived { child } if child == "Snacks"),
        "Groceries after a sub-category",
    );
    assert_eq!(chart_rows(&mut tx).await, chart, "the refusal wrote");
    assert_sound(&mut tx, "the archive decides again").await;
    roll_back(tx, "the archive decides again").await;
    storage.close().await;
}

/// After the unarchive's look found nothing to refuse, an archive of the account that holds it
/// makes the unarchive refuse by its own check, writing nothing.
///
/// Proves: Milestone 3 slice 0 item 6: the account that holds it archived after the look found nothing makes the unarchive refuse by its own check, and nothing is written
#[tokio::test]
async fn unarchive_account_refuses_by_itself_after_the_look_said_yes() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the unarchive decides again").await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    let tin = create(&mut tx, admin, "Tin", cash).await.id;
    assert_archive_look_finds_nothing(&mut tx, tin, "Tin").await;
    archive_account(&mut tx, admin, later(), tin)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Tin: {error}"));
    assert_unarchive_look_finds_nothing(&mut tx, tin, "Tin inside a live Cash").await;
    archive_account(&mut tx, admin, later(), cash)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Cash: {error}"));
    let chart = chart_rows(&mut tx).await;
    assert_refused(
        unarchive_account(&mut tx, admin, later(), tin).await,
        |error| matches!(error, AccountError::ParentArchivedUnarchiveFirst { parent } if parent == "Cash"),
        "Tin after Cash was archived",
    );
    assert_eq!(chart_rows(&mut tx).await, chart, "the refusal wrote");
    assert_sound(&mut tx, "the unarchive decides again").await;
    roll_back(tx, "the unarchive decides again").await;
    storage.close().await;
}
