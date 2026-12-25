//! The rule of one name for one owner in one place (SPEC decision 288, INV-10) as a property over
//! a tree that two people change: random creations, renames, moves, changes of owner, change forms
//! and archives, with owners among three, nobody included, against an oracle keyed by place, owner
//! and fold. The people have different display names: two people of one display name are the subject
//! of `tests/chart.rs` and `tests/tree_props.rs` (SPEC decision 290). proptest is synchronous, so
//! each case runs on its own current-thread runtime.

mod common;

use std::collections::BTreeSet;

use nage_core::accounts::{
    self, Account, AccountError, AccountId, ChangeError, Changed, NewAccount, Sent, SentBoxes,
    archive_account, change_account, create_account, move_account, rename_account, set_owner,
};
use nage_core::storage::{Storage, WriteTransaction};
use nage_core::test_support;
use nage_core::users::UserId;
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::TestCaseError;

use common::{begin, block_on, check_report, commit, later, member, reader, roll_back, seeded};

/// One operation on the tree; an index is resolved against the accounts by id at replay time, a
/// place among the accounts of the right section, and an owner among nobody and the two people.
#[derive(Clone, Debug)]
enum Op {
    Create {
        parent: Index,
        name: &'static str,
        owner: Index,
    },
    Rename {
        account: Index,
        name: &'static str,
    },
    Move {
        account: Index,
        parent: Index,
    },
    Give {
        account: Index,
        owner: Index,
    },
    /// The change form, with the boxes the person changed; the others are sent as saved.
    Form {
        account: Index,
        name: Option<&'static str>,
        parent: Option<Index>,
        owner: Option<Index>,
    },
    Archive {
        account: Index,
    },
}

/// Three names, each in several capitals and spacings, and two built-in accounts' names, all in
/// ASCII, so that [`plain_fold`] says without the core's fold which of them are alike.
const NAMES: &[&str] = &[
    "Cash",
    "cash",
    " CASH ",
    "House fund",
    "house  fund",
    "HOUSE FUND",
    "Coins",
    "coins",
    "uncategorized",
    "Opening  Balances",
];

/// One of [`NAMES`].
fn name() -> impl Strategy<Value = &'static str> {
    prop::sample::select(NAMES)
}

/// One random operation, creations most often.
fn op() -> impl Strategy<Value = Op> {
    let maybe = || proptest::option::of(any::<Index>());
    prop_oneof![
        5 => (any::<Index>(), name(), any::<Index>())
            .prop_map(|(parent, name, owner)| Op::Create { parent, name, owner }),
        2 => (any::<Index>(), name()).prop_map(|(account, name)| Op::Rename { account, name }),
        2 => (any::<Index>(), any::<Index>())
            .prop_map(|(account, parent)| Op::Move { account, parent }),
        2 => (any::<Index>(), any::<Index>())
            .prop_map(|(account, owner)| Op::Give { account, owner }),
        3 => (any::<Index>(), proptest::option::of(name()), maybe(), maybe())
            .prop_map(|(account, name, parent, owner)| Op::Form { account, name, parent, owner }),
        1 => any::<Index>().prop_map(|account| Op::Archive { account }),
    ]
}

/// The fold of an ASCII name, written apart from the core's: single spaces and small letters.
fn plain_fold(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// What the oracle holds two accounts apart by: the place, the owner and the fold.
type Key = (Option<AccountId>, Option<UserId>, String);

/// What an operation asks for: the account it changes (`None` for a new one) and the key it would
/// leave; `None` for an operation that leaves every key as it is.
type Asked = Option<(Option<AccountId>, Key)>;

/// The key of `account`.
fn key(account: &Account) -> Key {
    (
        account.parent_id,
        account.owner_user_id,
        plain_fold(&account.name),
    )
}

/// How an operation ended.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// It was taken.
    Done,
    /// It was refused for a name in use.
    NameTaken,
    /// It was refused for another reason, none of it a name in use.
    Otherwise,
}

/// How a plain operation's `result` ended; a database error fails the case, since the core judges
/// before an index does.
fn ended(result: Result<Account, AccountError>, op: &Op) -> Result<Ended, TestCaseError> {
    match result {
        Ok(_) => Ok(Ended::Done),
        Err(AccountError::NameTaken { .. }) => Ok(Ended::NameTaken),
        Err(AccountError::Database(error)) => Err(TestCaseError::fail(format!(
            "{op:?} was refused by the database, not by the core: {error}"
        ))),
        Err(_) => Ok(Ended::Otherwise),
    }
}

/// How the change form's `result` ended. The person saw what is saved, so a clash fails the case, and
/// so does a name in use named beside another refusal.
fn form_ended(result: Result<Changed, ChangeError>, op: &Op) -> Result<Ended, TestCaseError> {
    match result {
        Ok(_) => Ok(Ended::Done),
        Err(ChangeError::Refused(refusals)) => {
            let taken = [&refusals.name, &refusals.owner]
                .into_iter()
                .flatten()
                .filter(|error| matches!(error, AccountError::NameTaken { .. }))
                .count();
            match (taken, refusals.boxes(), &refusals.top) {
                (0, _, _) => Ok(Ended::Otherwise),
                (1, 1, None) => Ok(Ended::NameTaken),
                _ => Err(TestCaseError::fail(format!(
                    "{op:?}: a name in use beside another refusal: {refusals:?}"
                ))),
            }
        }
        Err(error) => Err(TestCaseError::fail(format!("{op:?} failed: {error:?}"))),
    }
}

/// Does `op` by `by` in `tx` on the tree of `rows`, with owners among nobody and `people`. Returns
/// what it asked for and how it ended.
async fn apply(
    tx: &mut WriteTransaction,
    by: UserId,
    people: [UserId; 2],
    rows: &[Account],
    op: &Op,
) -> Result<(Asked, Ended), TestCaseError> {
    let pick = |index: &Index| &rows[index.index(rows.len())];
    // A place in the section of `account`: a move to another section is refused whatever the name.
    let place_for = |account: &Account, index: &Index| {
        let places: Vec<AccountId> = rows
            .iter()
            .filter(|row| row.kind == account.kind)
            .map(|row| row.id)
            .collect();
        places[index.index(places.len())]
    };
    let owner_of = |index: &Index| [None, Some(people[0]), Some(people[1])][index.index(3)];
    Ok(match op {
        Op::Create {
            parent,
            name,
            owner,
        } => {
            let parent = pick(parent);
            let owner = owner_of(owner).filter(|_| parent.kind.allows_owner());
            let new = NewAccount {
                name: (*name).to_owned(),
                parent: parent.id,
                owner,
            };
            let done = create_account(tx, by, later(), &new).await;
            let asked = (None, (Some(parent.id), owner, plain_fold(name)));
            (Some(asked), ended(done, op)?)
        }
        Op::Rename { account, name } => {
            let account = pick(account);
            let done = rename_account(tx, by, later(), account.id, name).await;
            let left = (account.parent_id, account.owner_user_id, plain_fold(name));
            (Some((Some(account.id), left)), ended(done, op)?)
        }
        Op::Move { account, parent } => {
            let account = pick(account);
            let parent = place_for(account, parent);
            let done = move_account(tx, by, later(), account.id, parent).await;
            let left = (
                Some(parent),
                account.owner_user_id,
                plain_fold(&account.name),
            );
            (Some((Some(account.id), left)), ended(done, op)?)
        }
        Op::Give { account, owner } => {
            let account = pick(account);
            let owner = owner_of(owner);
            let done = set_owner(tx, by, later(), account.id, owner).await;
            let left = (account.parent_id, owner, plain_fold(&account.name));
            (Some((Some(account.id), left)), ended(done, op)?)
        }
        Op::Form {
            account,
            name,
            parent,
            owner,
        } => {
            let account = pick(account);
            let has_owner = account.kind.allows_owner() && !account.is_system();
            let name = name.unwrap_or(&account.name);
            // A section lies in no place, so no form shows one for it to change.
            let parent = parent
                .as_ref()
                .filter(|_| !account.is_root())
                .map(|index| place_for(account, index))
                .or(account.parent_id);
            let owner = owner
                .as_ref()
                .filter(|_| has_owner)
                .map_or(account.owner_user_id, owner_of);
            let boxes = |name: &str, parent: Option<AccountId>, owner| SentBoxes {
                name: Sent::Value(name.to_owned()),
                inside: parent.map_or(Sent::Absent, Sent::Value),
                owner: if has_owner {
                    Sent::Value(owner)
                } else {
                    Sent::Absent
                },
            };
            let shown = boxes(&account.name, account.parent_id, account.owner_user_id);
            let wanted = boxes(name, parent, owner);
            let done = change_account(tx, by, later(), account.id, &shown, &wanted).await;
            let left = (parent, owner, plain_fold(name));
            (Some((Some(account.id), left)), form_ended(done, op)?)
        }
        Op::Archive { account } => {
            let done = archive_account(tx, by, later(), pick(account).id).await;
            (None, ended(done, op)?)
        }
    })
}

/// Every account of `storage`, by id.
async fn load(storage: &Storage) -> Result<Vec<Account>, TestCaseError> {
    let mut conn = reader(storage).await;
    accounts::accounts(&mut conn)
        .await
        .map_err(|error| TestCaseError::fail(format!("cannot load the accounts: {error}")))
}

/// Replays `ops` on a fresh book, the two people taking turns, and holds each against the oracle:
/// an operation is refused for a name in use only where another account has the key it would leave,
/// and is taken only where none has; one that is taken leaves that key, one that is refused leaves
/// every account as it was; and no two accounts ever share a key. nage check runs at the end.
async fn replay(ops: &[Op]) -> Result<(), TestCaseError> {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the people").await;
    let sam = member(&mut tx, admin, "sam").await;
    let alex = member(&mut tx, admin, "alex").await;
    commit(tx, "the people").await;
    let people = [sam, alex];
    let mut rows = load(&storage).await?;
    for (op, by) in ops.iter().zip(people.into_iter().cycle()) {
        let mut tx = begin(&storage, "an operation").await;
        let (asked, ended) = apply(&mut tx, by, people, &rows, op).await?;
        if ended == Ended::Done {
            commit(tx, "an operation").await;
        } else {
            roll_back(tx, "an operation").await;
        }
        let after = load(&storage).await?;
        let in_use = asked.as_ref().is_some_and(|(account, left)| {
            rows.iter()
                .any(|row| Some(row.id) != *account && key(row) == *left)
        });
        match ended {
            Ended::Done => {
                prop_assert!(!in_use, "{:?} was taken beside a namesake", op);
                if let Some((account, left)) = asked {
                    let changed = match account {
                        Some(id) => after.iter().find(|row| row.id == id),
                        None => after.last(),
                    };
                    prop_assert_eq!(changed.map(key), Some(left), "what {:?} left", op);
                }
            }
            Ended::NameTaken => {
                prop_assert!(in_use, "{:?} was refused for a name nobody has there", op);
                prop_assert_eq!(&after, &rows, "the refused {:?} wrote", op);
            }
            Ended::Otherwise => prop_assert_eq!(&after, &rows, "the refused {:?} wrote", op),
        }
        let mut seen = BTreeSet::new();
        for row in &after {
            prop_assert!(
                seen.insert(key(row)),
                "after {:?} two accounts of one owner are alike: {:?}",
                op,
                row
            );
        }
        rows = after;
    }
    let report = check_report(&storage).await;
    prop_assert!(report.is_sound(), "check: {:?}", report.violations());
    storage.close().await;
    Ok(())
}

proptest! {
    #![proptest_config(test_support::proptest_config(file!()))]

    /// Random runs of up to forty operations by two people in turn, over few names and owners among
    /// nobody and the two: each is refused for a name in use exactly where the oracle finds one,
    /// never by an index, no two accounts of one owner in one place are ever alike, and nage check
    /// finds nothing wrong at the end.
    ///
    /// Proves: INV-10 (Core half), SPEC decision 288, as a property: after any run of creations, renames, moves, owner changes, change forms and archives by two people with owners among three, no place holds two accounts of one owner whose names fold alike, the core refuses a name exactly when an oracle keyed by place, owner and fold does, never the database, and nage check reports nothing
    #[test]
    fn two_people_changing_a_tree_never_break_the_rule_by_owner(
        ops in prop::collection::vec(op(), 1..=40)
    ) {
        block_on(replay(&ops))?;
    }
}
