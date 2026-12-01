//! The chart of accounts (SPEC 6.2, W2, the Core halves of INV-9 to INV-11 and the tree halves of
//! INV-8 and INV-12, decisions 95 and 96): create, rename, move, owner, archive, unarchive, their
//! refusals and their stamps, the reads by id, key and full name. Every database test works inside
//! one write transaction on the standard setup and rolls it back; the live postings a test needs
//! are written by `create_transaction` (decision 104), and a deleted transaction is still
//! planted with unchecked SQL, until the soft delete of milestone 4 slice 2 (decision 98).

mod common;

use nage_core::accounts::{
    self, Account, AccountBoxes, AccountError, AccountId, Action, BoxName, ChangeError, Changed,
    Clash, FormRefusals, Kind, NewAccount, Refused, Sent, SentBoxes, SystemKey, Word,
    archive_account, archive_refusal, capitals_or_spaces_differ, change_account, create_account,
    create_from_form, move_account, rename_account, set_owner, unarchive_account,
    unarchive_refusal,
};
use nage_core::balances::{self, KindBalance};
use nage_core::book::{self, BookError};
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
    seeded, stamp, standard_setup,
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
            moves: false,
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
            AccountError::NameTaken { refused, holder, name, archived: false, capitals: true, moves: false }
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
            AccountError::NameTaken { refused, holder, name, archived: false, capitals: true, moves: false }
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
            AccountError::NameTaken { refused, holder, name, archived: false, capitals: false, moves: true }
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
    let label = "A new account named coins inside Wallet, which is sam's and holds Coins";
    let result = create_account(&mut tx, admin, later(), &new("coins", wallet)).await;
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
/// order name, inside, owner, leaves the name taken out when the place itself is refused, and
/// writes nothing; a form without a problem creates the account where it was asked, for the
/// owner chosen, Joint when the box is empty; a name taken inside a person's account names that
/// account with its person.
///
/// Proves: Decision 132 with P3 and decision 99: create_from_form returns every refusal at once, one per box in the order name, inside, owner, leaves out the name taken when the place is refused, and writes nothing.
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
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, .. }) if holder == "Assets" && name == "Checking"),
        "the name box: {refusals:?}"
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
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, .. }) if holder == "Rainy day \u{00B7} sam" && name == "Coins"),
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
            place: String::from("Assets:Nest egg"),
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
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, refused, archived: false, capitals: false, moves: true }) if holder == "Savings" && name == "Holiday fund" && refused.name.as_deref() == Some("Other spare") && refused.action == Action::Renamed),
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
        matches!(&refusals.name, Some(AccountError::NameTaken { holder, name, refused, archived: false, capitals: false, moves: true }) if holder == "Savings" && name == "Holiday fund" && refused.action == Action::Moved),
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
/// the middle dot were refused holds it: the one row of this file written with unchecked SQL
/// besides the deleted transactions (decision 98), since no operation can write such a name now.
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
