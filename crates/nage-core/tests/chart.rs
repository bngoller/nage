//! The account pages' models (SPEC 6.2, W2, decisions 120 and 128 to 138): the list of the chart,
//! one account's page and the forms' pick lists, read in one read transaction over books built
//! through the core's operations, with golden snapshots of their Debug renderings; and the home
//! page's empty state of a book whose accounts are all archived. Every scenario is also a subject
//! of nage check. The one row no operation writes yet, a deactivation, is planted by
//! `test_support::deactivate_unchecked` until milestone 8 slice 1 (decisions 98 and 115).

mod common;

use std::collections::BTreeSet;

use nage_core::accounts::{
    AccountBoxes, AccountId, Kind, NewAccount, SystemKey, Word, archive_account, archive_refusal,
    create_account, move_account, set_owner,
};
use nage_core::chart::{
    self, AccountView, ChartLine, Kept, OWNER_COLOURS, OpeningBalanceAccount, OpeningFact, Owner,
    OwnerChoice, OwnerTag, PartOwner, Place, PlacePart, TrailStep, name_with_person, write_place,
};
use nage_core::home::{self, GroupHeading, Line};
use nage_core::money::{MinorDigits, Money};
use nage_core::storage::{Storage, WriteTransaction};
use nage_core::test_support;
use nage_core::transactions;
use nage_core::users::{self, NewUser, UserId};

use common::{
    account_named, begin, check_report, commit, date, labels, later, open_balance, post, reader,
    refusal, roll_back, seeded, today,
};

/// Creates `name` under `parent` for `owner` (`None` is joint) by `by` at [`later`], panicking on
/// a refusal.
async fn create(
    tx: &mut WriteTransaction,
    by: UserId,
    name: &str,
    parent: AccountId,
    owner: Option<UserId>,
) -> AccountId {
    create_account(
        tx,
        by,
        later(),
        &NewAccount {
            name: name.to_owned(),
            parent,
            owner,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot create {name}: {error}"))
    .id
}

/// Archives `account` by `by` at [`later`], panicking on a refusal.
async fn archive(tx: &mut WriteTransaction, by: UserId, account: AccountId) {
    archive_account(tx, by, later(), account)
        .await
        .unwrap_or_else(|error| panic!("cannot archive account {account}: {error}"));
}

/// Creates the user `username` shown as `display_name`, not an admin, by `admin` at [`later`].
async fn user(
    tx: &mut WriteTransaction,
    admin: UserId,
    username: &str,
    display_name: &str,
) -> UserId {
    users::create_user(
        tx,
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
    .unwrap_or_else(|error| panic!("cannot create the user {username}: {error}"))
    .id
}

/// `lines` written out one text per line: `<level> <name>`, then ` <minor units>` where the line
/// has a figure, ` (<owner>/<colour>)` where it names an owner, ` built in` and ` archived`; an
/// Other line as `<level> <other> <minor units>`.
fn written(lines: &[ChartLine]) -> Vec<String> {
    lines
        .iter()
        .map(|line| match line {
            ChartLine::Account(row) => {
                let mut text = format!("{} {}", row.level, row.name);
                if let Some(balance) = row.balance {
                    text = format!("{text} {}", balance.minor());
                }
                if let Some(owner) = &row.owner {
                    text = format!("{text} ({}/{})", owner.display_name, owner.colour);
                }
                if row.built_in {
                    text.push_str(" built in");
                }
                if row.archived {
                    text.push_str(" archived");
                }
                text
            }
            ChartLine::Other(other) => {
                format!("{} <other> {}", other.level, other.amount.minor())
            }
        })
        .collect()
}

/// The full names of `places`, each followed by ` (archived)` when it is marked so.
fn named(places: &[Place]) -> Vec<String> {
    places
        .iter()
        .map(|place| {
            if place.archived {
                format!("{} (archived)", place.full_name)
            } else {
                place.full_name.clone()
            }
        })
        .collect()
}

/// Asserts that nage check finds nothing wrong in the committed book of `storage`.
async fn assert_checked(storage: &Storage, label: &str) {
    let report = check_report(storage).await;
    assert_eq!(labels(&report), Vec::<&str>::new(), "check over {label}");
}

/// The made-up household of these tests (decision 139), committed: the admin (shown as Admin),
/// Alex and Sam; Checking owned by Alex with 2,480.15 opened and 30.00 spent on Groceries;
/// Savings with 100.00 of its own, holding Emergency fund and Holiday fund (Alex's, 500.00 from
/// Salary); 1,204.80 owed on the Credit Card; Health holding dentist and Optician.
struct Household {
    admin: UserId,
    alex: UserId,
    sam: UserId,
    assets: AccountId,
    income: AccountId,
    expenses: AccountId,
    checking: AccountId,
    savings: AccountId,
    card: AccountId,
    salary: AccountId,
    groceries: AccountId,
    health: AccountId,
    gifts: AccountId,
    opening: AccountId,
    uncategorized: AccountId,
    emergency: AccountId,
    holiday: AccountId,
}

/// Builds and commits the [`Household`] on the standard setup of `storage`, `admin` acting.
async fn household(storage: &Storage, admin: UserId) -> Household {
    let mut tx = begin(storage, "the household").await;
    let alex = user(&mut tx, admin, "alex", "Alex").await;
    let sam = user(&mut tx, admin, "sam", "Sam").await;
    let assets = account_named(&mut tx, "Assets").await;
    let income = account_named(&mut tx, "Income").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let checking = account_named(&mut tx, "Assets:Checking").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let card = account_named(&mut tx, "Liabilities:Credit Card").await;
    let salary = account_named(&mut tx, "Income:Salary").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let health = account_named(&mut tx, "Expenses:Health").await;
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let uncategorized = account_named(&mut tx, "Expenses:Uncategorized").await;
    set_owner(&mut tx, admin, later(), checking, Some(alex))
        .await
        .unwrap_or_else(|error| panic!("cannot give Checking to Alex: {error}"));
    let emergency = create(&mut tx, admin, "Emergency fund", savings, None).await;
    let holiday = create(&mut tx, admin, "Holiday fund", savings, Some(alex)).await;
    create(&mut tx, admin, "dentist", health, None).await;
    create(&mut tx, admin, "Optician", health, None).await;
    open_balance(&mut tx, admin, later(), checking, "2026-01-01", 248_015).await;
    open_balance(&mut tx, admin, later(), savings, "2026-01-01", 10_000).await;
    open_balance(&mut tx, admin, later(), card, "2026-01-01", 120_480).await;
    post(
        &mut tx,
        admin,
        later(),
        "2026-02-01",
        &[(holiday, 50_000), (salary, -50_000)],
    )
    .await;
    post(
        &mut tx,
        admin,
        later(),
        "2026-03-01",
        &[(groceries, 3_000), (checking, -3_000)],
    )
    .await;
    commit(tx, "the household").await;
    Household {
        admin,
        alex,
        sam,
        assets,
        income,
        expenses,
        checking,
        savings,
        card,
        salary,
        groceries,
        health,
        gifts,
        opening,
        uncategorized,
        emergency,
        holiday,
    }
}

/// The Expenses rows of the household's list, archived ones hidden.
const HOUSEHOLD_EXPENSES: [&str; 16] = [
    "1 Dining",
    "1 Entertainment",
    "1 Fees",
    "1 Gifts",
    "1 Groceries",
    "1 Health",
    "2 dentist",
    "2 Optician",
    "1 Housing",
    "1 Other",
    "1 Shopping",
    "1 Subscriptions",
    "1 Transport",
    "1 Travel",
    "1 Uncategorized built in",
    "1 Utilities",
];

/// The list groups the five sections, writes each as a tree ordered by the fold of the names at
/// every level, shows balances in natural sign under Assets and Liabilities only, an owner's
/// tag, the built-in mark, the Other line of an account's own amount, and the totals the home
/// page shows; categories, built-in accounts and Equity show no figure; a card holding another
/// shows its own amount owed on its Other line in natural sign.
///
/// Proves: Decision 131 with 96, 119, P8 and SPEC 6.3: five sections as trees by the fold, balances in natural sign under Assets and Liabilities only, the Other line of an own amount, the totals as the home page's.
#[tokio::test]
async fn the_chart_groups_orders_and_figures_the_accounts() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut conn = reader(&storage).await;
    let list = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert_eq!(list.as_of, today());
    assert_eq!(list.minor_digits, MinorDigits::TWO);
    assert!(list.balances_shown, "the figures show");
    assert!(!list.archived_shown);
    assert_eq!(list.archived, 0);
    assert_eq!(
        (list.assets.kind, list.assets.id, list.assets.name.as_str()),
        (Kind::Asset, h.assets, "Assets")
    );
    assert_eq!(
        written(&list.assets.rows),
        [
            "1 Cash 0",
            "1 Checking 245015 (Alex/2)",
            "1 Savings 60000",
            "2 Emergency fund 0",
            "2 Holiday fund 50000 (Alex/2)",
            "2 <other> 10000",
        ]
    );
    assert_eq!(list.assets.total, Some(Money::from_minor(305_015)));
    assert_eq!(written(&list.liabilities.rows), ["1 Credit Card 120480"]);
    assert_eq!(list.liabilities.total, Some(Money::from_minor(120_480)));
    assert_eq!(list.income.kind, Kind::Income);
    assert_eq!(written(&list.income.rows), ["1 Other", "1 Salary"]);
    assert_eq!(list.income.total, None, "categories show no figure");
    assert_eq!(written(&list.expenses.rows), HOUSEHOLD_EXPENSES);
    assert_eq!(list.expenses.total, None);
    assert_eq!(list.equity.kind, Kind::Equity);
    assert_eq!(
        written(&list.equity.rows),
        [
            "1 Opening Balances built in",
            "1 Valuation Changes built in"
        ]
    );
    assert_eq!(list.equity.total, None, "Equity shows no figure");
    for section in [
        &list.assets,
        &list.liabilities,
        &list.income,
        &list.expenses,
        &list.equity,
    ] {
        assert!(!section.all_archived, "{}", section.name);
    }
    let home = home::home_page(&mut conn, today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the home page: {error}"));
    let figures = home
        .balances
        .unwrap_or_else(|| panic!("the home page shows no figure"));
    assert_eq!(list.assets.total, Some(figures.assets.total));
    assert_eq!(list.liabilities.total, Some(figures.liabilities.total));
    drop(conn);
    let mut tx = begin(&storage, "a card holding another").await;
    create(&mut tx, h.admin, "Points", h.card, None).await;
    commit(tx, "a card holding another").await;
    let mut conn = reader(&storage).await;
    let list = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list again: {error}"));
    assert_eq!(
        written(&list.liabilities.rows),
        ["1 Credit Card 120480", "2 Points 0", "2 <other> 120480"],
        "the card's own amount owed in natural sign"
    );
    drop(conn);
    assert_checked(&storage, "the household").await;
    storage.close().await;
}

/// Archived accounts are hidden with what is inside them and counted; asked for, they stand in
/// their places, marked, with their balance at the end of the day, which an entry dated after it
/// can make differ from zero; a section whose accounts are all archived and hidden says so, apart
/// from a section that holds nothing.
///
/// Proves: Decision 131 with P8 and SPEC 6.2: archived accounts are hidden with what is inside them, counted, shown in their places when asked, and a section whose accounts are all archived says so.
#[tokio::test]
async fn the_chart_hides_and_counts_the_archived_accounts() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "the archived accounts").await;
    let old = create(&mut tx, h.admin, "Old savings", h.assets, None).await;
    let jar = create(&mut tx, h.admin, "Jar", old, None).await;
    post(
        &mut tx,
        h.admin,
        later(),
        "2026-11-09",
        &[(jar, 500), (h.salary, -500)],
    )
    .await;
    post(
        &mut tx,
        h.admin,
        later(),
        "2026-12-01",
        &[(jar, -500), (h.salary, 500)],
    )
    .await;
    archive(&mut tx, h.admin, jar).await;
    archive(&mut tx, h.admin, old).await;
    archive(&mut tx, h.admin, h.gifts).await;
    commit(tx, "the archived accounts").await;
    let mut conn = reader(&storage).await;
    let hidden = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert_eq!(hidden.archived, 3, "Jar, Old savings and Gifts");
    assert!(!hidden.archived_shown);
    assert_eq!(
        written(&hidden.assets.rows),
        [
            "1 Cash 0",
            "1 Checking 245015 (Alex/2)",
            "1 Savings 60000",
            "2 Emergency fund 0",
            "2 Holiday fund 50000 (Alex/2)",
            "2 <other> 10000",
        ]
    );
    assert_eq!(
        hidden.assets.total,
        Some(Money::from_minor(305_515)),
        "the total counts the archived accounts"
    );
    assert!(!written(&hidden.expenses.rows).contains(&String::from("1 Gifts")));
    assert!(!hidden.assets.all_archived && !hidden.expenses.all_archived);
    let shown = chart::chart(&mut conn, today(), true)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list with the archived: {error}"));
    assert!(shown.archived_shown);
    assert_eq!(shown.archived, 3);
    assert_eq!(
        written(&shown.assets.rows),
        [
            "1 Cash 0",
            "1 Checking 245015 (Alex/2)",
            "1 Old savings 500 archived",
            "2 Jar 500 archived",
            "1 Savings 60000",
            "2 Emergency fund 0",
            "2 Holiday fund 50000 (Alex/2)",
            "2 <other> 10000",
        ]
    );
    assert!(written(&shown.expenses.rows).contains(&String::from("1 Gifts archived")));
    drop(conn);
    assert_checked(&storage, "the archived accounts").await;
    storage.close().await;

    let (_dir, storage, initialized) = seeded(false).await;
    let mut tx = begin(&storage, "a book of archived income").await;
    let income = account_named(&mut tx, "Income").await;
    let old_job = create(&mut tx, initialized.admin.id, "Old job", income, None).await;
    archive(&mut tx, initialized.admin.id, old_job).await;
    commit(tx, "a book of archived income").await;
    let mut conn = reader(&storage).await;
    let hidden = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert!(hidden.income.all_archived, "every category is archived");
    assert!(hidden.income.rows.is_empty());
    assert!(
        !hidden.assets.all_archived && hidden.assets.rows.is_empty(),
        "Assets holds nothing"
    );
    assert_eq!(written(&hidden.expenses.rows), ["1 Uncategorized built in"]);
    assert!(!hidden.expenses.all_archived);
    assert_eq!(hidden.archived, 1);
    let shown = chart::chart(&mut conn, today(), true)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list with the archived: {error}"));
    assert_eq!(written(&shown.income.rows), ["1 Old job archived"]);
    assert!(!shown.income.all_archived);
    drop(conn);
    assert_checked(&storage, "a book of archived income").await;
    storage.close().await;
}

/// While no account line with a figure shows, because Assets and Liabilities hold no account or
/// only archived ones that are hidden, the list has no balances line and no total; shown, an
/// archived account brings the figures back, and so does a live account under Liabilities alone.
///
/// Proves: Decision 131 with P8: while no account line with a figure shows, none under Assets and Liabilities or all archived and hidden, the list has no balances line and no total.
#[tokio::test]
async fn the_chart_of_a_book_without_accounts_shows_no_figure() {
    let (_dir, storage, initialized) = seeded(false).await;
    let mut conn = reader(&storage).await;
    let empty = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert!(!empty.balances_shown);
    assert_eq!((empty.assets.total, empty.liabilities.total), (None, None));
    assert!(empty.assets.rows.is_empty() && empty.liabilities.rows.is_empty());
    assert!(!empty.assets.all_archived && !empty.liabilities.all_archived);
    assert_eq!(empty.archived, 0);
    drop(conn);
    let mut tx = begin(&storage, "an archived jar").await;
    let assets = account_named(&mut tx, "Assets").await;
    let jar = create(&mut tx, initialized.admin.id, "Jar", assets, None).await;
    archive(&mut tx, initialized.admin.id, jar).await;
    commit(tx, "an archived jar").await;
    let mut conn = reader(&storage).await;
    let hidden = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert!(!hidden.balances_shown, "no figure shows");
    assert_eq!(
        (hidden.assets.total, hidden.liabilities.total),
        (None, None)
    );
    assert!(hidden.assets.all_archived);
    assert!(hidden.assets.rows.is_empty());
    assert!(!hidden.liabilities.all_archived);
    let shown = chart::chart(&mut conn, today(), true)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list with the archived: {error}"));
    assert!(shown.balances_shown);
    assert_eq!(written(&shown.assets.rows), ["1 Jar 0 archived"]);
    assert_eq!(shown.assets.total, Some(Money::ZERO));
    assert_eq!(shown.liabilities.total, Some(Money::ZERO));
    drop(conn);
    let mut tx = begin(&storage, "a card alone").await;
    let liabilities = account_named(&mut tx, "Liabilities").await;
    create(
        &mut tx,
        initialized.admin.id,
        "Credit Card",
        liabilities,
        None,
    )
    .await;
    commit(tx, "a card alone").await;
    let mut conn = reader(&storage).await;
    let card_alone = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert!(
        card_alone.balances_shown,
        "a live account under Liabilities alone brings the figures"
    );
    assert_eq!(written(&card_alone.liabilities.rows), ["1 Credit Card 0"]);
    assert_eq!(
        (card_alone.assets.total, card_alone.liabilities.total),
        (Some(Money::ZERO), Some(Money::ZERO))
    );
    drop(conn);
    assert_checked(&storage, "an archived jar").await;
    storage.close().await;
}

/// An owner's colour is the user's place in the order users were created: the first user the
/// first of six colours, the sixth the sixth, the seventh the first again; a deactivation does
/// not move it, since nothing is stored.
///
/// Proves: Decision 138: the first user gets the first of six colours and the seventh the first again; nothing is stored.
#[tokio::test]
async fn owner_colours_follow_the_order_users_were_created() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "seven owners").await;
    let assets = account_named(&mut tx, "Assets").await;
    let mut owners = vec![admin];
    for number in 2..=7 {
        owners.push(
            user(
                &mut tx,
                admin,
                &format!("user{number}"),
                &format!("User {number}"),
            )
            .await,
        );
    }
    let mut accounts = Vec::new();
    for (number, owner) in (1..=7).zip(&owners) {
        accounts.push(
            create(
                &mut tx,
                admin,
                &format!("Account {number}"),
                assets,
                Some(*owner),
            )
            .await,
        );
    }
    test_support::deactivate_unchecked(&mut tx, owners[2], admin, later()).await;
    commit(tx, "seven owners").await;
    let mut conn = reader(&storage).await;
    let list = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert_eq!(OWNER_COLOURS, 6);
    assert_eq!(
        written(&list.assets.rows),
        [
            "1 Account 1 0 (Admin/1)",
            "1 Account 2 0 (User 2/2)",
            "1 Account 3 0 (User 3/3)",
            "1 Account 4 0 (User 4/4)",
            "1 Account 5 0 (User 5/5)",
            "1 Account 6 0 (User 6/6)",
            "1 Account 7 0 (User 7/1)",
        ]
    );
    let view = chart::account_view(&mut conn, today(), accounts[6])
        .await
        .unwrap_or_else(|error| panic!("cannot read Account 7: {error}"))
        .unwrap_or_else(|| panic!("Account 7 has no page"));
    assert_eq!(
        view.owner,
        Some(Owner::User(OwnerTag {
            display_name: String::from("User 7"),
            colour: 1,
        }))
    );
    drop(conn);
    assert_checked(&storage, "seven owners").await;
    storage.close().await;
}

/// An account's page holds its name, full place, the trail of the accounts that hold it, its
/// owner and balance under Assets and Liabilities, the accounts directly inside it with their
/// balances, archived ones marked, and the Other line of its own amount, in natural sign under
/// Liabilities too; a category's page has no owner and no figure.
///
/// Proves: Decision 133 with P8: the trail of holders, the full place, owner and balance under Assets and Liabilities, the accounts inside, archived ones marked, and the Other line of its own amount.
#[tokio::test]
async fn an_accounts_page_holds_its_trail_owner_balance_and_inside() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "an old jar").await;
    let old_jar = create(&mut tx, h.admin, "Old jar", h.savings, None).await;
    archive(&mut tx, h.admin, old_jar).await;
    create(&mut tx, h.admin, "Points", h.card, None).await;
    commit(tx, "an old jar").await;
    let mut conn = reader(&storage).await;
    let savings = chart::account_view(&mut conn, today(), h.savings)
        .await
        .unwrap_or_else(|error| panic!("cannot read Savings: {error}"))
        .unwrap_or_else(|| panic!("Savings has no page"));
    assert_eq!(
        written(&savings.inside),
        [
            "1 Emergency fund 0",
            "1 Holiday fund 50000 (Alex/2)",
            "1 Old jar 0 archived",
            "1 <other> 10000",
        ]
    );
    assert_eq!(
        AccountView {
            inside: Vec::new(),
            ..savings
        },
        AccountView {
            as_of: today(),
            minor_digits: MinorDigits::TWO,
            id: h.savings,
            name: String::from("Savings"),
            place: String::from("Assets:Savings"),
            place_line: String::from("Assets › Savings"),
            kind: Kind::Asset,
            word: Word::Account,
            trail: Vec::new(),
            built_in: None,
            archived: false,
            owner: Some(Owner::Joint),
            balance: Some(Money::from_minor(60_000)),
            opening_balance: savings.opening_balance,
            inside: Vec::new(),
            can_hold: true,
        }
    );
    let holiday = chart::account_view(&mut conn, today(), h.holiday)
        .await
        .unwrap_or_else(|error| panic!("cannot read Holiday fund: {error}"))
        .unwrap_or_else(|| panic!("Holiday fund has no page"));
    assert_eq!(
        holiday.trail,
        [TrailStep {
            id: h.savings,
            name: String::from("Savings"),
        }]
    );
    assert_eq!(holiday.place, "Assets:Savings:Holiday fund · alex");
    assert_eq!(
        holiday.owner,
        Some(Owner::User(OwnerTag {
            display_name: String::from("Alex"),
            colour: 2,
        }))
    );
    assert_eq!(holiday.balance, Some(Money::from_minor(50_000)));
    assert!(holiday.inside.is_empty() && holiday.can_hold);
    let card = chart::account_view(&mut conn, today(), h.card)
        .await
        .unwrap_or_else(|error| panic!("cannot read the card: {error}"))
        .unwrap_or_else(|| panic!("the card has no page"));
    assert_eq!(card.balance, Some(Money::from_minor(120_480)));
    assert_eq!(card.owner, Some(Owner::Joint));
    assert_eq!(
        written(&card.inside),
        ["1 Points 0", "1 <other> 120480"],
        "the card's own amount owed in natural sign"
    );
    let health = chart::account_view(&mut conn, today(), h.health)
        .await
        .unwrap_or_else(|error| panic!("cannot read Health: {error}"))
        .unwrap_or_else(|| panic!("Health has no page"));
    assert_eq!((health.kind, health.word), (Kind::Expense, Word::Category));
    assert_eq!((health.owner, health.balance), (None, None));
    assert_eq!(written(&health.inside), ["1 dentist", "1 Optician"]);
    let checking = chart::account_view(&mut conn, today(), h.checking)
        .await
        .unwrap_or_else(|error| panic!("cannot read Checking: {error}"))
        .unwrap_or_else(|| panic!("Checking has no page"));
    assert_eq!(checking.balance, Some(Money::from_minor(245_015)));
    drop(conn);
    assert_checked(&storage, "an old jar").await;
    storage.close().await;
}

/// A built-in account's page carries its key and cannot hold another; an archived account's
/// page is marked and cannot hold another; a section and an unknown number have no page.
///
/// Proves: Decisions 133 and 135 with INV-11: a built-in account carries its key, an archived one its mark, and a root or an unknown number has no page.
#[tokio::test]
async fn a_built_in_or_archived_account_page_and_no_page_for_a_root() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "archived gifts").await;
    archive(&mut tx, h.admin, h.gifts).await;
    commit(tx, "archived gifts").await;
    let mut conn = reader(&storage).await;
    let opening = chart::account_view(&mut conn, today(), h.opening)
        .await
        .unwrap_or_else(|error| panic!("cannot read Opening Balances: {error}"))
        .unwrap_or_else(|| panic!("Opening Balances has no page"));
    assert_eq!(opening.built_in, Some(SystemKey::OpeningBalances));
    assert_eq!(opening.place, "Equity:Opening Balances");
    assert_eq!((opening.kind, opening.word), (Kind::Equity, Word::Account));
    assert_eq!((opening.owner, opening.balance), (None, None));
    assert!(!opening.can_hold && !opening.archived);
    let uncategorized = chart::account_view(&mut conn, today(), h.uncategorized)
        .await
        .unwrap_or_else(|error| panic!("cannot read Uncategorized: {error}"))
        .unwrap_or_else(|| panic!("Uncategorized has no page"));
    assert_eq!(uncategorized.built_in, Some(SystemKey::Uncategorized));
    assert_eq!(uncategorized.word, Word::Category);
    let gifts = chart::account_view(&mut conn, today(), h.gifts)
        .await
        .unwrap_or_else(|error| panic!("cannot read Gifts: {error}"))
        .unwrap_or_else(|| panic!("Gifts has no page"));
    assert!(gifts.archived && !gifts.can_hold);
    assert_eq!(gifts.built_in, None);
    for (id, label) in [
        (h.assets, "Assets"),
        (h.expenses, "Expenses"),
        (AccountId(999), "an unknown number"),
    ] {
        let page = chart::account_view(&mut conn, today(), id)
            .await
            .unwrap_or_else(|error| panic!("cannot look {label} up: {error}"));
        assert_eq!(page, None, "{label} has no page");
    }
    drop(conn);
    assert_checked(&storage, "archived gifts").await;
    storage.close().await;
}

/// An account at the sixth level, an archived account and a built-in account cannot hold
/// another, so their pages offer no New ... inside; one at the fifth level can.
///
/// Proves: Decision 133 with P5 and P13: an account at the sixth level, an archived account and a built-in account cannot hold another, so their pages offer no New inside.
#[tokio::test]
async fn an_account_at_the_sixth_level_can_hold_nothing() {
    let (_dir, storage, initialized) = seeded(true).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "six levels").await;
    let mut parent = account_named(&mut tx, "Expenses").await;
    let mut chain = Vec::new();
    for name in ["Home", "Repairs", "Roof", "Gutters", "Leaves"] {
        parent = create(&mut tx, admin, name, parent, None).await;
        chain.push(parent);
    }
    let gifts = account_named(&mut tx, "Expenses:Gifts").await;
    archive(&mut tx, admin, gifts).await;
    let uncategorized = account_named(&mut tx, "Expenses:Uncategorized").await;
    commit(tx, "six levels").await;
    let mut conn = reader(&storage).await;
    let leaves = chart::account_view(&mut conn, today(), chain[4])
        .await
        .unwrap_or_else(|error| panic!("cannot read Leaves: {error}"))
        .unwrap_or_else(|| panic!("Leaves has no page"));
    assert!(!leaves.can_hold, "the sixth level holds nothing");
    assert_eq!(leaves.place, "Expenses:Home:Repairs:Roof:Gutters:Leaves");
    let trail: Vec<&str> = leaves.trail.iter().map(|step| step.name.as_str()).collect();
    assert_eq!(trail, ["Home", "Repairs", "Roof", "Gutters"]);
    let gutters = chart::account_view(&mut conn, today(), chain[3])
        .await
        .unwrap_or_else(|error| panic!("cannot read Gutters: {error}"))
        .unwrap_or_else(|| panic!("Gutters has no page"));
    assert!(gutters.can_hold, "the fifth level holds another");
    for (id, label) in [
        (gifts, "an archived category"),
        (uncategorized, "a built-in category"),
    ] {
        let view = chart::account_view(&mut conn, today(), id)
            .await
            .unwrap_or_else(|error| panic!("cannot read {label}: {error}"))
            .unwrap_or_else(|| panic!("{label} has no page"));
        assert!(!view.can_hold, "{label} holds nothing");
    }
    drop(conn);
    assert_checked(&storage, "six levels").await;
    storage.close().await;
}

/// The create form's lists: the places of one section in the order of the list page, each in
/// full, without archived places, built-in accounts or places at the sixth level; the owners
/// under Assets and Liabilities only, every active user by the fold of the display name, then of
/// the username, which stands in brackets after a display name two of them share (SPEC decision
/// 290).
///
/// Proves: Decision 132 with P5: places of one section in the list page's order, in full, archived places, built-in accounts and sixth-level places left out; Joint then active users by the fold.
#[tokio::test]
async fn the_pick_lists_offer_the_places_and_the_owners() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "the lists").await;
    let mut parent = h.expenses;
    for name in ["Home", "Repairs", "Roof", "Gutters", "Leaves"] {
        parent = create(&mut tx, h.admin, name, parent, None).await;
    }
    archive(&mut tx, h.admin, h.gifts).await;
    user(&mut tx, h.admin, "bea", "bea").await;
    let robin_zoe = user(&mut tx, h.admin, "zoe", "Robin").await;
    let robin_rob = user(&mut tx, h.admin, "rob", "Robin").await;
    let zed = user(&mut tx, h.admin, "zed", "Zed").await;
    test_support::deactivate_unchecked(&mut tx, zed, h.admin, later()).await;
    commit(tx, "the lists").await;
    let mut conn = reader(&storage).await;
    let expenses = chart::new_form(&mut conn, Kind::Expense, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Expenses form: {error}"));
    assert_eq!(
        (expenses.kind, expenses.word),
        (Kind::Expense, Word::Category)
    );
    assert_eq!(
        expenses.section,
        Place {
            id: h.expenses,
            full_name: String::from("Expenses"),
            line: String::from("Expenses"),
            archived: false,
        }
    );
    assert_eq!(
        named(&expenses.places),
        [
            "Expenses:Dining",
            "Expenses:Entertainment",
            "Expenses:Fees",
            "Expenses:Groceries",
            "Expenses:Health",
            "Expenses:Health:dentist",
            "Expenses:Health:Optician",
            "Expenses:Home",
            "Expenses:Home:Repairs",
            "Expenses:Home:Repairs:Roof",
            "Expenses:Home:Repairs:Roof:Gutters",
            "Expenses:Housing",
            "Expenses:Other",
            "Expenses:Shopping",
            "Expenses:Subscriptions",
            "Expenses:Transport",
            "Expenses:Travel",
            "Expenses:Utilities",
        ]
    );
    assert_eq!(expenses.owners, None, "a category has no owner");
    let assets = chart::new_form(&mut conn, Kind::Asset, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Assets form: {error}"));
    assert_eq!(assets.word, Word::Account);
    assert_eq!(
        named(&assets.places),
        [
            "Assets:Cash",
            "Assets:Checking · alex",
            "Assets:Savings",
            "Assets:Savings:Emergency fund",
            "Assets:Savings:Holiday fund · alex",
        ]
    );
    let owners = assets
        .owners
        .unwrap_or_else(|| panic!("the Assets form has no owners"));
    let names: Vec<(&str, bool)> = owners
        .iter()
        .map(|owner| (owner.display_name.as_str(), owner.deactivated))
        .collect();
    assert_eq!(
        names,
        [
            ("Admin", false),
            ("Alex", false),
            ("bea", false),
            ("Robin (rob)", false),
            ("Robin (zoe)", false),
            ("Sam", false)
        ]
    );
    assert_eq!(owners[1].id, h.alex);
    assert_eq!(
        (owners[3].id, owners[4].id),
        (robin_rob, robin_zoe),
        "the same display name by the username"
    );
    assert_eq!(owners[5].id, h.sam);
    let income = chart::new_form(&mut conn, Kind::Income, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Income form: {error}"));
    assert_eq!(named(&income.places), ["Income:Other", "Income:Salary"]);
    assert_eq!(income.section.id, h.income);
    drop(conn);
    assert_checked(&storage, "the lists").await;
    storage.close().await;
}

/// The change form offers no place that is the account, inside it, archived, built in or too
/// deep for what it holds; a deactivated owner only on the account already theirs, marked; the
/// form of a built-in or an archived account holds the name alone; it shows what is saved.
///
/// Proves: Decision 134 with P4 and P5: no place that is the account, inside it, archived, built in or too deep for what it holds; a deactivated owner only on its own account; an archived account's form the name alone.
#[tokio::test]
async fn the_change_form_leaves_out_the_account_and_what_is_inside_it() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "the change forms").await;
    let mut parent = h.checking;
    for name in ["Level three", "Level four", "Level five"] {
        parent = create(&mut tx, h.admin, name, parent, None).await;
    }
    let old = create(&mut tx, h.admin, "Old savings", h.assets, None).await;
    archive(&mut tx, h.admin, old).await;
    let zed = user(&mut tx, h.admin, "zed", "Zed").await;
    set_owner(&mut tx, h.admin, later(), h.savings, Some(zed))
        .await
        .unwrap_or_else(|error| panic!("cannot give Savings to Zed: {error}"));
    test_support::deactivate_unchecked(&mut tx, zed, h.admin, later()).await;
    commit(tx, "the change forms").await;
    let mut conn = reader(&storage).await;
    let savings = chart::edit_form(&mut conn, h.savings, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Savings: {error}"))
        .unwrap_or_else(|| panic!("Savings has no form"));
    assert_eq!(
        named(savings.places.as_deref().unwrap_or_default()),
        [
            "Assets:Cash",
            "Assets:Checking · alex",
            "Assets:Checking · alex:Level three",
            "Assets:Checking · alex:Level three:Level four",
        ]
    );
    assert_eq!(savings.section.full_name, "Assets");
    assert_eq!(
        savings.saved,
        AccountBoxes {
            name: String::from("Savings"),
            parent: Some(h.assets),
            owner: Some(zed),
        }
    );
    let owners: Vec<(&str, bool)> = savings
        .owners
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|owner| (owner.display_name.as_str(), owner.deactivated))
        .collect();
    assert_eq!(
        owners,
        [
            ("Admin", false),
            ("Alex", false),
            ("Sam", false),
            ("Zed", true)
        ]
    );
    assert!(!savings.archived && savings.built_in.is_none());
    let checking = chart::edit_form(&mut conn, h.checking, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Checking: {error}"))
        .unwrap_or_else(|| panic!("Checking has no form"));
    let owners: Vec<&str> = checking
        .owners
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|owner| owner.display_name.as_str())
        .collect();
    assert_eq!(owners, ["Admin", "Alex", "Sam"], "Zed only on Savings");
    let emergency = chart::edit_form(&mut conn, h.emergency, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Emergency fund: {error}"))
        .unwrap_or_else(|| panic!("Emergency fund has no form"));
    assert_eq!(
        named(emergency.places.as_deref().unwrap_or_default()),
        [
            "Assets:Cash",
            "Assets:Checking · alex",
            "Assets:Checking · alex:Level three",
            "Assets:Checking · alex:Level three:Level four",
            "Assets:Checking · alex:Level three:Level four:Level five",
            "Assets:Savings · zed",
            "Assets:Savings · zed:Holiday fund · alex",
        ]
    );
    assert_eq!(
        emergency.trail,
        [TrailStep {
            id: h.savings,
            name: String::from("Savings"),
        }]
    );
    let groceries = chart::edit_form(&mut conn, h.groceries, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Groceries: {error}"))
        .unwrap_or_else(|| panic!("Groceries has no form"));
    assert_eq!(groceries.word, Word::Category);
    assert_eq!(groceries.owners, None, "a category has no owner");
    let places = named(groceries.places.as_deref().unwrap_or_default());
    assert!(
        !places.contains(&String::from("Expenses:Groceries"))
            && !places.contains(&String::from("Expenses:Uncategorized"))
            && places.contains(&String::from("Expenses:Health:dentist")),
        "{places:?}"
    );
    for (id, label) in [
        (old, "an archived account"),
        (h.opening, "a built-in account"),
    ] {
        let form = chart::edit_form(&mut conn, id, Kept::default())
            .await
            .unwrap_or_else(|error| panic!("cannot read the form of {label}: {error}"))
            .unwrap_or_else(|| panic!("{label} has no form"));
        assert_eq!(
            (form.places, form.owners),
            (None, None),
            "{label}: the name alone"
        );
    }
    let opening = chart::edit_form(&mut conn, h.opening, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Opening Balances: {error}"))
        .unwrap_or_else(|| panic!("Opening Balances has no form"));
    assert_eq!(opening.built_in, Some(SystemKey::OpeningBalances));
    let old_form = chart::edit_form(&mut conn, old, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Old savings: {error}"))
        .unwrap_or_else(|| panic!("Old savings has no form"));
    assert!(old_form.archived);
    for (id, label) in [
        (h.assets, "a section"),
        (AccountId(999), "an unknown number"),
    ] {
        let form = chart::edit_form(&mut conn, id, Kept::default())
            .await
            .unwrap_or_else(|error| panic!("cannot look {label} up: {error}"));
        assert_eq!(form, None, "{label} has no form");
    }
    drop(conn);
    assert_checked(&storage, "the change forms").await;
    storage.close().await;
}

/// A place archived meanwhile and a deactivated owner that a returned form holds stay in their
/// lists as one extra choice each, in their order, marked; a kept choice the lists offer anyway
/// is not doubled, and one of another section or a built-in account is not added; the change
/// form keeps the account itself, or a place that went inside it meanwhile, as one extra choice,
/// so that the next send is refused again instead of moving the account where nobody chose.
///
/// Proves: Decisions 132 and 134 with P5: a place archived meanwhile or a deactivated owner a returned form holds stays in its list as one extra choice, marked archived or deactivated.
#[tokio::test]
async fn a_returned_form_keeps_a_choice_the_lists_no_longer_offer() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "kept choices").await;
    let old = create(&mut tx, h.admin, "Old savings", h.assets, None).await;
    archive(&mut tx, h.admin, old).await;
    let zed = user(&mut tx, h.admin, "zed", "Zed").await;
    test_support::deactivate_unchecked(&mut tx, zed, h.admin, later()).await;
    commit(tx, "kept choices").await;
    let mut conn = reader(&storage).await;
    let kept = Kept {
        place: Some(old),
        owner: Some(zed),
    };
    let form = chart::new_form(&mut conn, Kind::Asset, kept)
        .await
        .unwrap_or_else(|error| panic!("cannot read the returned form: {error}"));
    assert_eq!(
        named(&form.places),
        [
            "Assets:Cash",
            "Assets:Checking · alex",
            "Assets:Old savings (archived)",
            "Assets:Savings",
            "Assets:Savings:Emergency fund",
            "Assets:Savings:Holiday fund · alex",
        ]
    );
    let owners: Vec<(&str, bool)> = form
        .owners
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|owner| (owner.display_name.as_str(), owner.deactivated))
        .collect();
    assert_eq!(
        owners,
        [
            ("Admin", false),
            ("Alex", false),
            ("Sam", false),
            ("Zed", true)
        ]
    );
    let edit = chart::edit_form(&mut conn, h.checking, kept)
        .await
        .unwrap_or_else(|error| panic!("cannot read the returned change form: {error}"))
        .unwrap_or_else(|| panic!("Checking has no form"));
    assert!(
        named(edit.places.as_deref().unwrap_or_default())
            .contains(&String::from("Assets:Old savings (archived)"))
    );
    assert!(
        edit.owners
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|owner| owner.id == zed && owner.deactivated)
    );
    let plain = chart::new_form(&mut conn, Kind::Asset, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the fresh form: {error}"));
    for (kept, label) in [
        (
            Kept {
                place: Some(h.checking),
                owner: Some(h.alex),
            },
            "choices the lists offer",
        ),
        (
            Kept {
                place: Some(h.groceries),
                owner: None,
            },
            "a place of another section",
        ),
    ] {
        let form = chart::new_form(&mut conn, Kind::Asset, kept)
            .await
            .unwrap_or_else(|error| panic!("cannot read the form with {label}: {error}"));
        assert_eq!(form, plain, "{label}");
    }
    let plain_expenses = chart::new_form(&mut conn, Kind::Expense, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the fresh Expenses form: {error}"));
    let kept_built_in = chart::new_form(
        &mut conn,
        Kind::Expense,
        Kept {
            place: Some(h.uncategorized),
            owner: None,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot read the form keeping Uncategorized: {error}"));
    assert_eq!(
        kept_built_in, plain_expenses,
        "a built-in account kept is not added"
    );
    let plain_savings = chart::edit_form(&mut conn, h.savings, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Savings: {error}"))
        .unwrap_or_else(|| panic!("Savings has no form"));
    let plain_places = named(plain_savings.places.as_deref().unwrap_or_default());
    assert!(
        !plain_places.contains(&String::from("Assets:Savings:Emergency fund")),
        "{plain_places:?}"
    );
    for (place, full_name, label) in [
        (h.savings, "Assets:Savings", "the account itself"),
        (
            h.emergency,
            "Assets:Savings:Emergency fund",
            "a place that went inside it",
        ),
    ] {
        let form = chart::edit_form(
            &mut conn,
            h.savings,
            Kept {
                place: Some(place),
                owner: None,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("cannot read the form keeping {label}: {error}"))
        .unwrap_or_else(|| panic!("Savings has no form"));
        let places = named(form.places.as_deref().unwrap_or_default());
        assert_eq!(
            places.iter().filter(|kept| *kept == full_name).count(),
            1,
            "{label} kept as one extra choice: {places:?}"
        );
        assert_eq!(places.len(), plain_places.len() + 1, "{label}: {places:?}");
    }
    drop(conn);
    assert_checked(&storage, "kept choices").await;
    storage.close().await;
}

/// The models of the list, an account's page, a create form and a change form of the household,
/// read in one read transaction, as golden snapshots of their Debug renderings.
///
/// Proves: Decision 120's pattern for 131 to 134: golden snapshots of the list, an account page and the pick lists, read in one read transaction.
#[tokio::test]
async fn the_models_of_the_account_pages_golden() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = storage
        .begin_read()
        .await
        .unwrap_or_else(|error| panic!("cannot begin a read transaction: {error}"));
    let list = chart::chart(&mut tx, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    let page = chart::account_view(&mut tx, today(), h.savings)
        .await
        .unwrap_or_else(|error| panic!("cannot read Savings: {error}"));
    let new = chart::new_form(&mut tx, Kind::Asset, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Assets form: {error}"));
    let edit = chart::edit_form(&mut tx, h.holiday, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Holiday fund: {error}"));
    tx.rollback()
        .await
        .unwrap_or_else(|error| panic!("cannot end the read transaction: {error}"));
    insta::assert_debug_snapshot!("account_pages_list", list);
    insta::assert_debug_snapshot!("account_pages_savings", page);
    insta::assert_debug_snapshot!("account_pages_new_account", new);
    insta::assert_debug_snapshot!("account_pages_change_holiday_fund", edit);
    assert_checked(&storage, "the household").await;
    storage.close().await;
}

/// The home page's empty state says whether Assets and Liabilities hold only archived accounts:
/// not for a book without any, nor for one whose only archived account is a category; yes once
/// every account under Assets and Liabilities is archived; never while figures show.
///
/// Proves: Decision 137 amending 119: the home model's empty state says whether Assets and Liabilities hold only archived accounts.
#[tokio::test]
async fn home_tells_an_all_archived_book_from_an_empty_one() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "an archived category").await;
    let income = account_named(&mut tx, "Income").await;
    let old_job = create(&mut tx, admin, "Old job", income, None).await;
    archive(&mut tx, admin, old_job).await;
    commit(tx, "an archived category").await;
    let mut conn = reader(&storage).await;
    let empty = home::home_page(&mut conn, today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the home page: {error}"));
    assert_eq!(empty.balances, None);
    assert!(!empty.all_archived, "a book without accounts");
    drop(conn);
    let mut tx = begin(&storage, "archived accounts").await;
    let assets = account_named(&mut tx, "Assets").await;
    let liabilities = account_named(&mut tx, "Liabilities").await;
    let jar = create(&mut tx, admin, "Jar", assets, None).await;
    let loan = create(&mut tx, admin, "Old loan", liabilities, None).await;
    archive(&mut tx, admin, jar).await;
    archive(&mut tx, admin, loan).await;
    commit(tx, "archived accounts").await;
    let mut conn = reader(&storage).await;
    let archived = home::home_page(&mut conn, today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the home page: {error}"));
    assert_eq!(archived.balances, None);
    assert!(archived.all_archived, "every account is archived");
    drop(conn);
    let mut tx = begin(&storage, "a live account").await;
    create(&mut tx, admin, "Wallet", liabilities, None).await;
    commit(tx, "a live account").await;
    let mut conn = reader(&storage).await;
    let live = home::home_page(&mut conn, today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the home page: {error}"));
    assert!(live.balances.is_some());
    assert!(!live.all_archived);
    drop(conn);
    assert_checked(&storage, "the archived and live accounts").await;
    storage.close().await;
}

/// The account `id` as the opening-balance pages read it.
async fn read(conn: &mut sqlx::SqliteConnection, id: AccountId) -> Option<OpeningBalanceAccount> {
    chart::opening_balance_account(conn, id)
        .await
        .unwrap_or_else(|error| panic!("cannot read account {id}: {error}"))
}

/// The page of `id` as of today, which must exist.
async fn view(conn: &mut sqlx::SqliteConnection, id: AccountId, label: &str) -> AccountView {
    chart::account_view(conn, today(), id)
        .await
        .unwrap_or_else(|error| panic!("cannot read {label}: {error}"))
        .unwrap_or_else(|| panic!("{label} has no page"))
}

/// An account's page under Assets or Liabilities that is neither built in nor archived names its
/// live opening balance in natural sign with its day (a card's amount owed, an overdrawn
/// account's below zero), or none yet, also after a removal and on an account inside another;
/// a category, a built-in account and an archived account name none.
///
/// Proves: Decision 141 with A7: an Assets or Liabilities account's view carries its live opening balance in natural sign with its day, or none yet after a removal, and a category, a built-in account and an archived account carry none.
#[tokio::test]
async fn an_accounts_page_names_its_opening_balance() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut conn = reader(&storage).await;
    let fresh = account_named(&mut conn, "Assets:Checking").await;
    assert_eq!(
        view(&mut conn, fresh, "Checking before any entry")
            .await
            .opening_balance,
        Some(OpeningFact::NoneYet),
        "an account without one yet"
    );
    drop(conn);
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "more opening balances").await;
    let wallet = create(&mut tx, h.admin, "Wallet", h.assets, None).await;
    open_balance(&mut tx, h.admin, later(), wallet, "2026-02-01", -1_500).await;
    let old = create(&mut tx, h.admin, "Old jar", h.assets, None).await;
    archive(&mut tx, h.admin, old).await;
    let savings_entry = transactions::opening_balance(&mut tx, h.savings)
        .await
        .unwrap_or_else(|error| panic!("cannot read the opening balance of Savings: {error}"))
        .unwrap_or_else(|| panic!("Savings has no opening balance"));
    transactions::remove_opening_balance(
        &mut tx,
        h.admin,
        later(),
        savings_entry.id,
        savings_entry.version,
    )
    .await
    .unwrap_or_else(|error| panic!("cannot remove the opening balance of Savings: {error}"));
    commit(tx, "more opening balances").await;
    let mut conn = reader(&storage).await;
    let entered = |on: &str, natural: i64| {
        Some(OpeningFact::Entered {
            date: date(on),
            amount: Money::from_minor(natural),
        })
    };
    for (id, label, expected) in [
        (h.checking, "Checking", entered("2026-01-01", 248_015)),
        (h.card, "the card", entered("2026-01-01", 120_480)),
        (wallet, "an overdrawn wallet", entered("2026-02-01", -1_500)),
        (
            h.savings,
            "Savings after a removal",
            Some(OpeningFact::NoneYet),
        ),
        (h.emergency, "Emergency fund", Some(OpeningFact::NoneYet)),
        (h.groceries, "a category", None),
        (h.opening, "a built-in account", None),
        (old, "an archived account", None),
    ] {
        assert_eq!(
            view(&mut conn, id, label).await.opening_balance,
            expected,
            "{label}"
        );
    }
    drop(conn);
    assert_checked(&storage, "the opening balances").await;
    storage.close().await;
}

/// The read of the opening-balance pages gives an account that takes one its name, full place,
/// trail, section, the book's digits, the archived mark and its live opening balance with entry
/// and version, or none; a category and a built-in account are read but take none; an archived
/// account is marked; a section and an unknown number have no read. The read never touches the
/// roll-up: over a book whose totals no longer fit in 64 bits (built through the core's
/// operations: the largest amount the book can hold paid into Cash from income, beside the
/// household's own balances), where an account's page cannot be read, it still answers.
///
/// Proves: Decisions 140 and 141 with the pause's P5: the read gives an account that takes one its full place, trail, kind, the book's digits and its live opening balance with entry and version, or none; a category and a built-in account take none; an archived account is marked; a section and an unknown number have no read; the roll-up is never read.
#[tokio::test]
async fn the_opening_balance_pages_read_the_account_and_its_opening_balance() {
    let (_dir, storage, initialized) = seeded(true).await;
    let mut conn = reader(&storage).await;
    let fresh = account_named(&mut conn, "Assets:Cash").await;
    assert_eq!(
        read(&mut conn, fresh).await,
        Some(OpeningBalanceAccount {
            id: fresh,
            name: String::from("Cash"),
            place: String::from("Assets:Cash"),
            place_line: String::from("Assets › Cash"),
            trail: Vec::new(),
            kind: Kind::Asset,
            minor_digits: MinorDigits::TWO,
            archived: false,
            takes_opening_balance: true,
            opening_balance: None,
        }),
        "an account without one yet"
    );
    drop(conn);
    let h = household(&storage, initialized.admin.id).await;
    let mut tx = begin(&storage, "an archived jar").await;
    let old = create(&mut tx, h.admin, "Old jar", h.savings, None).await;
    archive(&mut tx, h.admin, old).await;
    commit(tx, "an archived jar").await;
    let mut conn = reader(&storage).await;
    let checking_entry = transactions::opening_balance(&mut conn, h.checking)
        .await
        .unwrap_or_else(|error| panic!("cannot read the opening balance of Checking: {error}"));
    assert!(checking_entry.is_some());
    let card_entry = transactions::opening_balance(&mut conn, h.card)
        .await
        .unwrap_or_else(|error| panic!("cannot read the opening balance of the card: {error}"));
    let savings = TrailStep {
        id: h.savings,
        name: String::from("Savings"),
    };
    let expected = [
        OpeningBalanceAccount {
            id: h.checking,
            name: String::from("Checking"),
            place: String::from("Assets:Checking · alex"),
            place_line: String::from("Assets › Checking · Alex"),
            trail: Vec::new(),
            kind: Kind::Asset,
            minor_digits: MinorDigits::TWO,
            archived: false,
            takes_opening_balance: true,
            opening_balance: checking_entry,
        },
        OpeningBalanceAccount {
            id: h.card,
            name: String::from("Credit Card"),
            place: String::from("Liabilities:Credit Card"),
            place_line: String::from("Liabilities › Credit Card"),
            trail: Vec::new(),
            kind: Kind::Liability,
            minor_digits: MinorDigits::TWO,
            archived: false,
            takes_opening_balance: true,
            opening_balance: card_entry,
        },
        OpeningBalanceAccount {
            id: h.holiday,
            name: String::from("Holiday fund"),
            place: String::from("Assets:Savings:Holiday fund · alex"),
            place_line: String::from("Assets › Savings › Holiday fund · Alex"),
            trail: vec![savings.clone()],
            kind: Kind::Asset,
            minor_digits: MinorDigits::TWO,
            archived: false,
            takes_opening_balance: true,
            opening_balance: None,
        },
        OpeningBalanceAccount {
            id: old,
            name: String::from("Old jar"),
            place: String::from("Assets:Savings:Old jar"),
            place_line: String::from("Assets › Savings › Old jar"),
            trail: vec![savings],
            kind: Kind::Asset,
            minor_digits: MinorDigits::TWO,
            archived: true,
            takes_opening_balance: true,
            opening_balance: None,
        },
        OpeningBalanceAccount {
            id: h.groceries,
            name: String::from("Groceries"),
            place: String::from("Expenses:Groceries"),
            place_line: String::from("Expenses › Groceries"),
            trail: Vec::new(),
            kind: Kind::Expense,
            minor_digits: MinorDigits::TWO,
            archived: false,
            takes_opening_balance: false,
            opening_balance: None,
        },
        OpeningBalanceAccount {
            id: h.opening,
            name: String::from("Opening Balances"),
            place: String::from("Equity:Opening Balances"),
            place_line: String::from("Equity › Opening Balances"),
            trail: Vec::new(),
            kind: Kind::Equity,
            minor_digits: MinorDigits::TWO,
            archived: false,
            takes_opening_balance: false,
            opening_balance: None,
        },
    ];
    for account in &expected {
        assert_eq!(
            read(&mut conn, account.id).await.as_ref(),
            Some(account),
            "{}",
            account.place
        );
    }
    for (id, label) in [
        (h.assets, "a section"),
        (h.expenses, "another section"),
        (AccountId(999), "an unknown number"),
    ] {
        assert_eq!(read(&mut conn, id).await, None, "{label} has no read");
    }
    drop(conn);
    assert_checked(&storage, "the household").await;

    let mut tx = begin(&storage, "a total that does not fit").await;
    let cash = account_named(&mut tx, "Assets:Cash").await;
    post(
        &mut tx,
        h.admin,
        later(),
        "2026-03-02",
        &[(cash, i64::MAX), (h.salary, -i64::MAX)],
    )
    .await;
    commit(tx, "a total that does not fit").await;
    let mut conn = reader(&storage).await;
    assert!(
        chart::account_view(&mut conn, today(), h.checking)
            .await
            .is_err(),
        "the roll-up of Assets no longer fits"
    );
    assert_eq!(
        read(&mut conn, h.checking).await.as_ref(),
        Some(&expected[0]),
        "the read of the opening-balance pages answers without the roll-up"
    );
    drop(conn);
    storage.close().await;
}

/// The accounts of the starter chart the test of leftover N6 uses, and the admin.
struct Places {
    admin: UserId,
    checking: AccountId,
    savings: AccountId,
    groceries: AccountId,
    uncategorized: AccountId,
}

/// A refused change whose kept place another save has since moved one level too deep for the
/// account and what it holds, and one whose kept place is a built-in account, each come back
/// with that place in the change form's list, once, so that the next send is refused again
/// instead of moving the account where nobody chose.
///
/// Proves: Decision 148 with 134, leftover N6 and the pause's P7: a refused change whose kept place another save moved one level too deep, and one whose kept place is built in, each come back with that place in the change form's list; red against the scaffold's planted N6, the assertion's message carrying the stub.
#[tokio::test]
async fn a_returned_change_form_keeps_a_place_too_deep_now_or_built_in() {
    const STUB: &str = "core: a returned change form keeps a place too deep now or built in";
    let (_dir, storage, initialized) = seeded(true).await;
    let mut tx = begin(&storage, "a place moved deeper").await;
    let h = Places {
        admin: initialized.admin.id,
        checking: account_named(&mut tx, "Assets:Checking").await,
        savings: account_named(&mut tx, "Assets:Savings").await,
        groceries: account_named(&mut tx, "Expenses:Groceries").await,
        uncategorized: account_named(&mut tx, "Expenses:Uncategorized").await,
    };
    create(&mut tx, h.admin, "Emergency fund", h.savings, None).await;
    let level_three = create(&mut tx, h.admin, "Level three", h.checking, None).await;
    let level_four = create(&mut tx, h.admin, "Level four", level_three, None).await;
    let wallet = create(&mut tx, h.admin, "Wallet", h.checking, None).await;
    commit(tx, "a place moved deeper").await;

    let mut conn = reader(&storage).await;
    let before = chart::edit_form(&mut conn, h.savings, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Savings: {error}"))
        .unwrap_or_else(|| panic!("Savings has no form"));
    assert!(
        named(before.places.as_deref().unwrap_or_default())
            .contains(&String::from("Assets:Checking:Wallet")),
        "Savings, holding two levels, fits inside Wallet before the move"
    );
    drop(conn);
    let mut tx = begin(&storage, "the other save").await;
    move_account(&mut tx, h.admin, later(), wallet, level_four)
        .await
        .unwrap_or_else(|error| panic!("cannot move Wallet: {error}"));
    commit(tx, "the other save").await;

    let mut conn = reader(&storage).await;
    let plain = chart::edit_form(&mut conn, h.savings, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Savings: {error}"))
        .unwrap_or_else(|| panic!("Savings has no form"));
    let plain_places = named(plain.places.as_deref().unwrap_or_default());
    let too_deep = "Assets:Checking:Level three:Level four:Wallet";
    assert!(
        !plain_places.contains(&String::from(too_deep)),
        "Wallet is too deep for Savings now: {plain_places:?}"
    );
    let kept_deep = chart::edit_form(
        &mut conn,
        h.savings,
        Kept {
            place: Some(wallet),
            owner: None,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot read the form keeping Wallet: {error}"))
    .unwrap_or_else(|| panic!("Savings has no form"));
    let places = named(kept_deep.places.as_deref().unwrap_or_default());
    assert_eq!(
        places.iter().filter(|place| *place == too_deep).count(),
        1,
        "{STUB}: the place too deep now is kept as one extra choice: {places:?}"
    );
    assert_eq!(
        places.len(),
        plain_places.len() + 1,
        "{STUB}: one extra choice: {places:?}"
    );

    let plain = chart::edit_form(&mut conn, h.groceries, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Groceries: {error}"))
        .unwrap_or_else(|| panic!("Groceries has no form"));
    let plain_places = named(plain.places.as_deref().unwrap_or_default());
    assert!(!plain_places.contains(&String::from("Expenses:Uncategorized")));
    let kept_built_in = chart::edit_form(
        &mut conn,
        h.groceries,
        Kept {
            place: Some(h.uncategorized),
            owner: None,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot read the form keeping Uncategorized: {error}"))
    .unwrap_or_else(|| panic!("Groceries has no form"));
    let places = named(kept_built_in.places.as_deref().unwrap_or_default());
    assert_eq!(
        places
            .iter()
            .filter(|place| *place == "Expenses:Uncategorized")
            .count(),
        1,
        "{STUB}: the built-in place is kept as one extra choice: {places:?}"
    );
    assert_eq!(
        places.len(),
        plain_places.len() + 1,
        "{STUB}: one extra choice: {places:?}"
    );
    drop(conn);
    assert_checked(&storage, "the moved place").await;
    storage.close().await;
}

/// A part of a place: `name` with `owner`.
fn part(name: &str, owner: PartOwner) -> PlacePart {
    PlacePart {
        name: name.to_owned(),
        owner,
    }
}

/// The owner `display_name`, who is the user `id`.
fn person(id: i64, display_name: &str) -> PartOwner {
    PartOwner::Person {
        id: UserId(id),
        display_name: display_name.to_owned(),
    }
}

/// The place writer writes every line of words.md section 2: the angle with a space on each side
/// between the parts, the section in front only where asked, and a person after a middle dot only
/// where the part's owner differs from the part before it: a first part that is a person's
/// carries the person, a first joint part stands bare, Joint is written for a joint part inside a
/// person's, a joint part after a joint part stands bare, a person after a joint part is written
/// again, and categories and the accounts under Equity always stand bare. Two people with one
/// display name are two owners and each is written; the same person twice is written once. A
/// place whose first part has its section's name, by the fold, is written with the section in
/// front even where the section does not lead, and once where it does. No line holds a colon.
///
/// Proves: SPEC decision 265 as milestone 3 slice 0 settles it: every line of words.md section 2, the section in front or not, a person only where it differs from the part before, judged by who the person is so that two people with one display name are each written, Joint inside a person's, an account named like its section written with the section in front where the section does not lead (Assets › Assets, Assets › Assets › Coins), no colon
#[test]
fn write_place_writes_every_case_of_a_place_and_a_person() {
    let sam = || person(2, "Sam");
    let alex = || person(3, "Alex");
    let other_sam = || person(4, "Sam");
    let joint = || PartOwner::Joint;
    let bare = || PartOwner::Unowned;
    let cases: Vec<(&str, bool, Vec<PlacePart>, &str)> = vec![
        ("Assets", false, vec![part("Chequing", joint())], "Chequing"),
        (
            "Assets",
            false,
            vec![part("Savings", joint()), part("Emergency fund", sam())],
            "Savings \u{203A} Emergency fund \u{00B7} Sam",
        ),
        (
            "Assets",
            false,
            vec![part("Savings", joint()), part("Holiday fund", joint())],
            "Savings \u{203A} Holiday fund",
        ),
        (
            "Assets",
            false,
            vec![part("Wallet", alex())],
            "Wallet \u{00B7} Alex",
        ),
        (
            "Assets",
            false,
            vec![part("Wallet", alex()), part("Coins", alex())],
            "Wallet \u{00B7} Alex \u{203A} Coins",
        ),
        (
            "Assets",
            false,
            vec![part("Wallet", alex()), part("Trip kitty", joint())],
            "Wallet \u{00B7} Alex \u{203A} Trip kitty \u{00B7} Joint",
        ),
        (
            "Assets",
            true,
            vec![part("Savings", joint()), part("Emergency fund", sam())],
            "Assets \u{203A} Savings \u{203A} Emergency fund \u{00B7} Sam",
        ),
        (
            "Assets",
            true,
            vec![part("Chequing", joint())],
            "Assets \u{203A} Chequing",
        ),
        (
            "Assets",
            true,
            vec![part("Wallet", alex()), part("Trip kitty", joint())],
            "Assets \u{203A} Wallet \u{00B7} Alex \u{203A} Trip kitty \u{00B7} Joint",
        ),
        (
            "Assets",
            false,
            vec![
                part("Wallet", alex()),
                part("Kitty", joint()),
                part("Jar", joint()),
            ],
            "Wallet \u{00B7} Alex \u{203A} Kitty \u{00B7} Joint \u{203A} Jar",
        ),
        (
            "Assets",
            false,
            vec![
                part("Wallet", alex()),
                part("Kitty", joint()),
                part("Coins", alex()),
            ],
            "Wallet \u{00B7} Alex \u{203A} Kitty \u{00B7} Joint \u{203A} Coins \u{00B7} Alex",
        ),
        (
            "Assets",
            false,
            vec![
                part("Savings", joint()),
                part("Emergency fund", sam()),
                part("Spare", sam()),
            ],
            "Savings \u{203A} Emergency fund \u{00B7} Sam \u{203A} Spare",
        ),
        (
            "Assets",
            false,
            vec![part("Wallet", sam()), part("Purse", other_sam())],
            "Wallet \u{00B7} Sam \u{203A} Purse \u{00B7} Sam",
        ),
        (
            "Liabilities",
            false,
            vec![part("Card", sam()), part("Points", alex())],
            "Card \u{00B7} Sam \u{203A} Points \u{00B7} Alex",
        ),
        (
            "Expenses",
            false,
            vec![part("Food", bare()), part("Groceries", bare())],
            "Food \u{203A} Groceries",
        ),
        (
            "Expenses",
            true,
            vec![part("Food", bare()), part("Groceries", bare())],
            "Expenses \u{203A} Food \u{203A} Groceries",
        ),
        ("Equity", false, vec![part("Reserve", bare())], "Reserve"),
        (
            "Equity",
            true,
            vec![part("Opening Balances", bare())],
            "Equity \u{203A} Opening Balances",
        ),
        (
            "Assets",
            false,
            vec![part("Assets", joint())],
            "Assets \u{203A} Assets",
        ),
        (
            "Assets",
            false,
            vec![part("Assets", joint()), part("Coins", joint())],
            "Assets \u{203A} Assets \u{203A} Coins",
        ),
        (
            "Assets",
            true,
            vec![part("Assets", joint()), part("Coins", joint())],
            "Assets \u{203A} Assets \u{203A} Coins",
        ),
        (
            "Assets",
            false,
            vec![part("ASSETS", sam())],
            "Assets \u{203A} ASSETS \u{00B7} Sam",
        ),
        // The section's name in full-width letters.
        (
            "Assets",
            false,
            vec![part(
                "\u{FF21}\u{FF53}\u{FF53}\u{FF45}\u{FF54}\u{FF53}",
                joint(),
            )],
            "Assets \u{203A} \u{FF21}\u{FF53}\u{FF53}\u{FF45}\u{FF54}\u{FF53}",
        ),
        (
            "Expenses",
            false,
            vec![part("expenses", bare()), part("Food", bare())],
            "Expenses \u{203A} expenses \u{203A} Food",
        ),
        (
            "Assets",
            false,
            vec![part("Savings", joint()), part("Assets", joint())],
            "Savings \u{203A} Assets",
        ),
    ];
    for (section, leads, parts, expected) in cases {
        let line = write_place(section, leads, &parts);
        assert_eq!(
            line, expected,
            "write_place({section:?}, {leads}, {parts:?})"
        );
        assert!(!line.contains(':'), "a colon in {line:?}");
    }
}

/// A name in a sentence carries its person after the middle dot, and a joint account or a
/// category stands bare.
///
/// Proves: Milestone 3 slice 0, words.md section 2 item 4: a name in a sentence carries its person after the middle dot, and a joint account or a category stands bare
#[test]
fn name_with_person_names_a_person_and_leaves_joint_and_unowned_bare() {
    for (named, expected) in [
        (
            part("Emergency fund", person(2, "Sam")),
            "Emergency fund \u{00B7} Sam",
        ),
        (part("Wallet", person(3, "Alex")), "Wallet \u{00B7} Alex"),
        (part("Holiday fund", PartOwner::Joint), "Holiday fund"),
        (part("Groceries", PartOwner::Unowned), "Groceries"),
        (part("Reserve", PartOwner::Unowned), "Reserve"),
    ] {
        assert_eq!(name_with_person(&named), expected, "{named:?}");
    }
}

/// The made-up household of words.md written onto the starter chart, committed: Sam and Alex;
/// Emergency fund (Sam's) and Holiday fund (joint) inside Savings; Wallet (Alex's) holding Coins
/// (Alex's) and Trip kitty (joint); an account named Assets directly under Assets, holding Coins;
/// the category Food holding Snacks.
struct WordsHousehold {
    assets: AccountId,
    savings: AccountId,
    emergency: AccountId,
    holiday: AccountId,
    wallet: AccountId,
    coins: AccountId,
    kitty: AccountId,
    named_assets: AccountId,
    named_coins: AccountId,
    food: AccountId,
    snacks: AccountId,
    groceries: AccountId,
    opening: AccountId,
}

/// Builds and commits the [`WordsHousehold`] on the standard setup of `storage`, `admin` acting.
async fn places_household(storage: &Storage, admin: UserId) -> WordsHousehold {
    let mut tx = begin(storage, "the places").await;
    let sam = user(&mut tx, admin, "sam", "Sam").await;
    let alex = user(&mut tx, admin, "alex", "Alex").await;
    let assets = account_named(&mut tx, "Assets").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let savings = account_named(&mut tx, "Assets:Savings").await;
    let groceries = account_named(&mut tx, "Expenses:Groceries").await;
    let opening = account_named(&mut tx, "Equity:Opening Balances").await;
    let emergency = create(&mut tx, admin, "Emergency fund", savings, Some(sam)).await;
    let holiday = create(&mut tx, admin, "Holiday fund", savings, None).await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(alex)).await;
    let coins = create(&mut tx, admin, "Coins", wallet, Some(alex)).await;
    let kitty = create(&mut tx, admin, "Trip kitty", wallet, None).await;
    let named_assets = create(&mut tx, admin, "Assets", assets, None).await;
    let named_coins = create(&mut tx, admin, "Coins", named_assets, None).await;
    let food = create(&mut tx, admin, "Food", expenses, None).await;
    let snacks = create(&mut tx, admin, "Snacks", food, None).await;
    commit(tx, "the places").await;
    WordsHousehold {
        assets,
        savings,
        emergency,
        holiday,
        wallet,
        coins,
        kitty,
        named_assets,
        named_coins,
        food,
        snacks,
        groceries,
        opening,
    }
}

/// The lines of a form's list: the section's own line first, then each place's.
fn lines(section: &Place, places: &[Place]) -> Vec<String> {
    std::iter::once(section.line.clone())
        .chain(places.iter().map(|place| place.line.clone()))
        .collect()
}

/// The create forms' lists give the section's own name first, then every place's line without
/// the section, with the persons of words.md section 2 and an account named like its section
/// written with the section in front; the change form's list writes its places the same way, and
/// its fact Inside is the line of the place that holds the account, the section's own name for
/// directly under it.
///
/// Proves: SPEC decision 265 and the pause's P5: the create and change forms' lists give the section's own name first, then every place's line without the section, for a household built through core operations
#[tokio::test]
async fn pick_lists_carry_each_place_line_as_the_pages_write_it() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = places_household(&storage, initialized.admin.id).await;
    let mut conn = reader(&storage).await;
    let assets = chart::new_form(&mut conn, Kind::Asset, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Assets form: {error}"));
    assert_eq!(
        lines(&assets.section, &assets.places),
        [
            "Assets",
            "Assets \u{203A} Assets",
            "Assets \u{203A} Assets \u{203A} Coins",
            "Cash",
            "Checking",
            "Savings",
            "Savings \u{203A} Emergency fund \u{00B7} Sam",
            "Savings \u{203A} Holiday fund",
            "Wallet \u{00B7} Alex",
            "Wallet \u{00B7} Alex \u{203A} Coins",
            "Wallet \u{00B7} Alex \u{203A} Trip kitty \u{00B7} Joint",
        ]
    );
    let liabilities = chart::new_form(&mut conn, Kind::Liability, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Liabilities form: {error}"));
    assert_eq!(
        lines(&liabilities.section, &liabilities.places),
        ["Liabilities", "Credit Card"]
    );
    let expenses = chart::new_form(&mut conn, Kind::Expense, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the Expenses form: {error}"));
    let expense_lines = lines(&expenses.section, &expenses.places);
    assert_eq!(expense_lines[0], "Expenses");
    for line in ["Food", "Food \u{203A} Snacks", "Groceries"] {
        assert!(
            expense_lines.contains(&String::from(line)),
            "{line:?} is not in {expense_lines:?}"
        );
    }
    let holiday = chart::edit_form(&mut conn, h.holiday, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of Holiday fund: {error}"))
        .unwrap_or_else(|| panic!("Holiday fund has no form"));
    assert_eq!(
        lines(
            &holiday.section,
            holiday.places.as_deref().unwrap_or_default()
        ),
        [
            "Assets",
            "Assets \u{203A} Assets",
            "Assets \u{203A} Assets \u{203A} Coins",
            "Cash",
            "Checking",
            "Savings",
            "Savings \u{203A} Emergency fund \u{00B7} Sam",
            "Wallet \u{00B7} Alex",
            "Wallet \u{00B7} Alex \u{203A} Coins",
            "Wallet \u{00B7} Alex \u{203A} Trip kitty \u{00B7} Joint",
        ]
    );
    for (id, parent_line, label) in [
        (h.holiday, "Savings", "Holiday fund"),
        (h.savings, "Assets", "Savings"),
        (h.coins, "Wallet \u{00B7} Alex", "Coins in Wallet"),
        (h.named_coins, "Assets \u{203A} Assets", "Coins in Assets"),
        (h.snacks, "Food", "Snacks"),
        (h.food, "Expenses", "Food"),
    ] {
        let form = chart::edit_form(&mut conn, id, Kept::default())
            .await
            .unwrap_or_else(|error| panic!("cannot read the form of {label}: {error}"))
            .unwrap_or_else(|| panic!("{label} has no form"));
        assert_eq!(form.parent_line, parent_line, "{label}");
    }
    drop(conn);
    assert_checked(&storage, "the places").await;
    storage.close().await;
}

/// An account's page, its change form and its opening balance pages carry the place line with the
/// section in front and the persons of words.md section 2.
///
/// Proves: SPEC decision 265: an account's page, its change form and its opening balance pages carry the place line with the section in front and the persons of words.md section 2
#[tokio::test]
async fn account_pages_carry_the_place_line_with_the_section() {
    let (_dir, storage, initialized) = seeded(true).await;
    let h = places_household(&storage, initialized.admin.id).await;
    let mut conn = reader(&storage).await;
    for (id, expected) in [
        (h.savings, "Assets \u{203A} Savings"),
        (
            h.emergency,
            "Assets \u{203A} Savings \u{203A} Emergency fund \u{00B7} Sam",
        ),
        (h.holiday, "Assets \u{203A} Savings \u{203A} Holiday fund"),
        (h.wallet, "Assets \u{203A} Wallet \u{00B7} Alex"),
        (
            h.coins,
            "Assets \u{203A} Wallet \u{00B7} Alex \u{203A} Coins",
        ),
        (
            h.kitty,
            "Assets \u{203A} Wallet \u{00B7} Alex \u{203A} Trip kitty \u{00B7} Joint",
        ),
        (h.named_assets, "Assets \u{203A} Assets"),
        (h.named_coins, "Assets \u{203A} Assets \u{203A} Coins"),
        (h.groceries, "Expenses \u{203A} Groceries"),
        (h.snacks, "Expenses \u{203A} Food \u{203A} Snacks"),
        (h.opening, "Equity \u{203A} Opening Balances"),
    ] {
        let view = chart::account_view(&mut conn, today(), id)
            .await
            .unwrap_or_else(|error| panic!("cannot read the page of {expected}: {error}"))
            .unwrap_or_else(|| panic!("{expected} has no page"));
        assert_eq!(view.place_line, expected, "the account's page");
        let form = chart::edit_form(&mut conn, id, Kept::default())
            .await
            .unwrap_or_else(|error| panic!("cannot read the form of {expected}: {error}"))
            .unwrap_or_else(|| panic!("{expected} has no form"));
        assert_eq!(form.place_line, expected, "the change form");
        let opening = chart::opening_balance_account(&mut conn, id)
            .await
            .unwrap_or_else(|error| {
                panic!("cannot read the opening balance of {expected}: {error}")
            })
            .unwrap_or_else(|| panic!("{expected} has no opening balance read"));
        assert_eq!(opening.place_line, expected, "the opening balance pages");
    }
    assert_eq!(
        chart::account_view(&mut conn, today(), h.assets)
            .await
            .unwrap_or_else(|error| panic!("cannot look Assets up: {error}")),
        None,
        "a section has no page"
    );
    drop(conn);
    assert_checked(&storage, "the places").await;
    storage.close().await;
}

/// A made-up book, committed, of people who share display names: Samuel and Sam, both shown as
/// Sam, Samuel first in the book; Robin, and the deactivated Rob shown as ROBIN; Alex and the
/// admin, whose names nobody shares. Chequing directly under Assets four times (Samuel's, Alex's,
/// joint, Sam's, made in that order); Sam's Wallet holding Coins three times (Samuel's, Sam's,
/// joint, in that order); Robin's Purse holding Notes (Samuel's); Rob's Vault.
struct Namesakes {
    samuel: UserId,
    sam: UserId,
    alex: UserId,
    robin: UserId,
    rob: UserId,
    admin: UserId,
    assets: AccountId,
    chequing_samuel: AccountId,
    chequing_alex: AccountId,
    chequing_joint: AccountId,
    chequing_sam: AccountId,
    wallet: AccountId,
    coins_samuel: AccountId,
    coins_sam: AccountId,
    coins_joint: AccountId,
    purse: AccountId,
    notes: AccountId,
    vault: AccountId,
}

/// Builds and commits the [`Namesakes`] on the standard setup of `storage` without the starter
/// chart, `admin` acting.
async fn namesakes(storage: &Storage, admin: UserId) -> Namesakes {
    let mut tx = begin(storage, "the namesakes").await;
    let samuel = user(&mut tx, admin, "samuel", "Sam").await;
    let sam = user(&mut tx, admin, "sam", "Sam").await;
    let alex = user(&mut tx, admin, "alex", "Alex").await;
    let robin = user(&mut tx, admin, "robin", "Robin").await;
    let rob = user(&mut tx, admin, "rob", "ROBIN").await;
    let assets = account_named(&mut tx, "Assets").await;
    let chequing_samuel = create(&mut tx, admin, "Chequing", assets, Some(samuel)).await;
    let chequing_alex = create(&mut tx, admin, "Chequing", assets, Some(alex)).await;
    let chequing_joint = create(&mut tx, admin, "Chequing", assets, None).await;
    let chequing_sam = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(sam)).await;
    let coins_samuel = create(&mut tx, admin, "Coins", wallet, Some(samuel)).await;
    let coins_sam = create(&mut tx, admin, "Coins", wallet, Some(sam)).await;
    let coins_joint = create(&mut tx, admin, "Coins", wallet, None).await;
    let purse = create(&mut tx, admin, "Purse", assets, Some(robin)).await;
    let notes = create(&mut tx, admin, "Notes", purse, Some(samuel)).await;
    let vault = create(&mut tx, admin, "Vault", assets, Some(rob)).await;
    test_support::deactivate_unchecked(&mut tx, rob, admin, later()).await;
    commit(tx, "the namesakes").await;
    Namesakes {
        samuel,
        sam,
        alex,
        robin,
        rob,
        admin,
        assets,
        chequing_samuel,
        chequing_alex,
        chequing_joint,
        chequing_sam,
        wallet,
        coins_samuel,
        coins_sam,
        coins_joint,
        purse,
        notes,
        vault,
    }
}

/// The create form for Assets, with what a returned form `kept`.
async fn assets_form(conn: &mut sqlx::SqliteConnection, kept: Kept) -> chart::NewForm {
    chart::new_form(conn, Kind::Asset, kept)
        .await
        .unwrap_or_else(|error| panic!("cannot read the Assets form: {error}"))
}

/// The fresh change form of `id`, which must exist.
async fn change_form(
    conn: &mut sqlx::SqliteConnection,
    id: AccountId,
    label: &str,
) -> chart::EditForm {
    chart::edit_form(conn, id, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the form of {label}: {error}"))
        .unwrap_or_else(|| panic!("{label} has no form"))
}

/// Where another user has a display name that folds alike, in other capitals or deactivated
/// included, a pick list's line, a place line and a sentence write the username in brackets after
/// the person; a person nobody shares a name with stands as before, and gains the brackets once a
/// second person of that name joins; no two lines of a list read alike.
///
/// Proves: SPEC decisions 265 and 290: where another user, active or deactivated, has a display name that folds alike, a pick list's line, a place line and a sentence write the username in brackets after the person, a person nobody shares a name with stands as before, and no two lines of the list read alike
#[tokio::test]
async fn two_people_of_one_display_name_are_told_apart_wherever_a_person_follows_a_part() {
    let (_dir, storage, initialized) = seeded(false).await;
    let h = namesakes(&storage, initialized.admin.id).await;
    let mut conn = reader(&storage).await;
    let form = assets_form(&mut conn, Kept::default()).await;
    let new_lines = lines(&form.section, &form.places);
    assert_eq!(
        new_lines,
        [
            "Assets",
            "Chequing",
            "Chequing \u{00B7} Alex",
            "Chequing \u{00B7} Sam (sam)",
            "Chequing \u{00B7} Sam (samuel)",
            "Purse \u{00B7} Robin (robin)",
            "Purse \u{00B7} Robin (robin) \u{203A} Notes \u{00B7} Sam (samuel)",
            "Vault \u{00B7} ROBIN (rob)",
            "Wallet \u{00B7} Sam (sam)",
            "Wallet \u{00B7} Sam (sam) \u{203A} Coins \u{00B7} Joint",
            "Wallet \u{00B7} Sam (sam) \u{203A} Coins",
            "Wallet \u{00B7} Sam (sam) \u{203A} Coins \u{00B7} Sam (samuel)",
        ]
    );
    let distinct: BTreeSet<&String> = new_lines.iter().collect();
    assert_eq!(distinct.len(), new_lines.len(), "two lines read alike");
    let form = change_form(&mut conn, h.coins_sam, "Sam's Coins").await;
    assert_eq!(form.parent_line, "Wallet \u{00B7} Sam (sam)");
    let without_itself: Vec<String> = new_lines
        .iter()
        .filter(|line| *line != "Wallet \u{00B7} Sam (sam) \u{203A} Coins")
        .cloned()
        .collect();
    assert_eq!(
        lines(&form.section, form.places.as_deref().unwrap_or_default()),
        without_itself,
        "the change form's list"
    );
    for (id, expected) in [
        (h.chequing_joint, "Assets \u{203A} Chequing"),
        (h.chequing_alex, "Assets \u{203A} Chequing \u{00B7} Alex"),
        (
            h.chequing_samuel,
            "Assets \u{203A} Chequing \u{00B7} Sam (samuel)",
        ),
        (
            h.coins_samuel,
            "Assets \u{203A} Wallet \u{00B7} Sam (sam) \u{203A} Coins \u{00B7} Sam (samuel)",
        ),
        (
            h.coins_sam,
            "Assets \u{203A} Wallet \u{00B7} Sam (sam) \u{203A} Coins",
        ),
        (
            h.notes,
            "Assets \u{203A} Purse \u{00B7} Robin (robin) \u{203A} Notes \u{00B7} Sam (samuel)",
        ),
        (h.vault, "Assets \u{203A} Vault \u{00B7} ROBIN (rob)"),
    ] {
        assert_eq!(
            view(&mut conn, id, expected).await.place_line,
            expected,
            "the account's page"
        );
        assert_eq!(
            change_form(&mut conn, id, expected).await.place_line,
            expected,
            "the change form"
        );
        assert_eq!(
            read(&mut conn, id).await.map(|account| account.place_line),
            Some(expected.to_owned()),
            "the opening balance pages"
        );
    }
    drop(conn);
    let mut tx = begin(&storage, "the refusals").await;
    for (name, parent, owner, expected) in [
        (
            "Chequing",
            h.assets,
            h.samuel,
            "Assets already has Chequing \u{00B7} Sam (samuel). Pick another name or owner.",
        ),
        (
            "Chequing",
            h.assets,
            h.alex,
            "Assets already has Chequing \u{00B7} Alex. Pick another name or owner.",
        ),
        (
            "Coins",
            h.wallet,
            h.sam,
            "Wallet \u{00B7} Sam (sam) already has Coins. Pick another name or owner.",
        ),
        (
            "Coins",
            h.wallet,
            h.samuel,
            "Wallet \u{00B7} Sam (sam) already has Coins \u{00B7} Sam (samuel). Pick another name or owner.",
        ),
    ] {
        let new = NewAccount {
            name: name.to_owned(),
            parent,
            owner: Some(owner),
        };
        let refused = refusal(
            create_account(&mut tx, h.admin, later(), &new).await,
            expected,
        );
        assert_eq!(refused.line().as_deref(), Some(expected));
    }
    let refused = archive_refusal(&mut tx, h.purse)
        .await
        .unwrap_or_else(|error| panic!("cannot look at the archive of Purse: {error}"))
        .unwrap_or_else(|| panic!("Purse can be archived"));
    assert_eq!(
        refused.line().as_deref(),
        Some("Notes \u{00B7} Sam (samuel) inside it is not archived. Archive that one first.")
    );
    roll_back(tx, "the refusals").await;
    assert_checked(&storage, "the namesakes").await;
    storage.close().await;

    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "one Sam").await;
    let sam = user(&mut tx, admin, "sam", "Sam").await;
    let assets = account_named(&mut tx, "Assets").await;
    let chequing = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    commit(tx, "one Sam").await;
    let mut conn = reader(&storage).await;
    assert_eq!(
        view(&mut conn, chequing, "Chequing").await.place_line,
        "Assets \u{203A} Chequing \u{00B7} Sam",
        "while nobody shares the name"
    );
    drop(conn);
    let mut tx = begin(&storage, "a second Sam").await;
    // Typed with a full-width S, which the fold makes equal and small letters alone do not.
    user(&mut tx, admin, "samuel", "\u{FF33}am").await;
    commit(tx, "a second Sam").await;
    let mut conn = reader(&storage).await;
    assert_eq!(
        view(&mut conn, chequing, "Chequing").await.place_line,
        "Assets \u{203A} Chequing \u{00B7} Sam (sam)",
        "once a second person of that name has joined"
    );
    drop(conn);
    storage.close().await;
}

/// `owners` as the Owner box offers them: who, the text and whether it is marked deactivated.
fn offered(owners: Option<&[OwnerChoice]>) -> Vec<(UserId, &str, bool)> {
    owners
        .unwrap_or_default()
        .iter()
        .map(|owner| (owner.id, owner.display_name.as_str(), owner.deactivated))
        .collect()
}

/// The Owner box of the create form and of the change form writes two people of one display name
/// with their usernames, in the order of the usernames; Robin carries hers though the other of that
/// name is deactivated and not offered; a deactivated one, on the account already theirs or kept by
/// a returned form, stays marked; the others stand by the display name alone. A card's change form,
/// under Liabilities, offers the same people.
///
/// Proves: SPEC decisions 132 and 290: the owners both forms offer write two people of one display name with their usernames in brackets, in the order of the usernames, a deactivated one still marked, and everyone else by the display name alone
#[tokio::test]
async fn the_owner_box_tells_two_people_of_one_display_name_apart() {
    let (_dir, storage, initialized) = seeded(false).await;
    let h = namesakes(&storage, initialized.admin.id).await;
    let active = [
        (h.admin, "Admin", false),
        (h.alex, "Alex", false),
        (h.robin, "Robin (robin)", false),
        (h.sam, "Sam (sam)", false),
        (h.samuel, "Sam (samuel)", false),
    ];
    let with_rob = [
        (h.admin, "Admin", false),
        (h.alex, "Alex", false),
        (h.rob, "ROBIN (rob)", true),
        (h.robin, "Robin (robin)", false),
        (h.sam, "Sam (sam)", false),
        (h.samuel, "Sam (samuel)", false),
    ];
    let mut tx = begin(&storage, "a card").await;
    let liabilities = account_named(&mut tx, "Liabilities").await;
    let card = create(&mut tx, h.admin, "Card", liabilities, None).await;
    commit(tx, "a card").await;
    let mut conn = reader(&storage).await;
    let fresh = assets_form(&mut conn, Kept::default()).await;
    assert_eq!(offered(fresh.owners.as_deref()), active, "the create form");
    let kept = Kept {
        place: None,
        owner: Some(h.rob),
    };
    let returned = assets_form(&mut conn, kept).await;
    assert_eq!(
        offered(returned.owners.as_deref()),
        with_rob,
        "a returned create form that keeps the deactivated owner"
    );
    let chequing = change_form(&mut conn, h.chequing_sam, "Sam's Chequing").await;
    assert_eq!(
        offered(chequing.owners.as_deref()),
        active,
        "the change form"
    );
    let card = change_form(&mut conn, card, "the card").await;
    assert_eq!(
        offered(card.owners.as_deref()),
        active,
        "the change form of a card"
    );
    let vault = change_form(&mut conn, h.vault, "Vault").await;
    assert_eq!(
        offered(vault.owners.as_deref()),
        with_rob,
        "the change form of the deactivated owner's account"
    );
    drop(conn);
    assert_checked(&storage, "the namesakes").await;
    storage.close().await;
}

/// Each account's line in a section of Home, by its name, with the owner it names.
fn home_owners(section: &home::Section) -> Vec<(&str, Option<&str>)> {
    section
        .groups
        .iter()
        .flat_map(|group| &group.lines)
        .filter_map(|line| match line {
            Line::Account(account) => Some((account.name.as_str(), account.owner.as_deref())),
            Line::Other(_) => None,
        })
        .collect()
}

/// In a book whose create form tells the two Sams apart, the pills of the list and of an account's
/// page, Home's group headings and Home's word for an owner write the display name alone.
///
/// Proves: SPEC decision 290: in a book where the create form tells two people of one display name apart, the list's and the account page's pills, Home's group headings and Home's word for an owner write the display name alone
#[tokio::test]
async fn pills_and_home_keep_the_display_name_alone() {
    let (_dir, storage, initialized) = seeded(false).await;
    let h = namesakes(&storage, initialized.admin.id).await;
    let mut conn = reader(&storage).await;
    let form = assets_form(&mut conn, Kept::default()).await;
    let box_lines: Vec<&str> = offered(form.owners.as_deref())
        .into_iter()
        .map(|(_, text, _)| text)
        .collect();
    assert!(
        box_lines.contains(&"Sam (sam)") && box_lines.contains(&"Sam (samuel)"),
        "the create form tells them apart: {box_lines:?}"
    );
    let list = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    assert_eq!(
        written(&list.assets.rows),
        [
            "1 Chequing 0",
            "1 Chequing 0 (Alex/4)",
            "1 Chequing 0 (Sam/3)",
            "1 Chequing 0 (Sam/2)",
            "1 Purse 0 (Robin/5)",
            "2 Notes 0 (Sam/2)",
            "1 Vault 0 (ROBIN/6)",
            "1 Wallet 0 (Sam/3)",
            "2 Coins 0",
            "2 Coins 0 (Sam/3)",
            "2 Coins 0 (Sam/2)",
        ]
    );
    let wallet = view(&mut conn, h.wallet, "Wallet").await;
    assert_eq!(
        wallet.owner,
        Some(Owner::User(OwnerTag {
            display_name: String::from("Sam"),
            colour: 3,
        }))
    );
    assert_eq!(
        written(&wallet.inside),
        ["1 Coins 0", "1 Coins 0 (Sam/3)", "1 Coins 0 (Sam/2)"]
    );
    let figures = home::home_page(&mut conn, today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the home page: {error}"))
        .balances
        .unwrap_or_else(|| panic!("the home page shows no figure"));
    let headings: Vec<Option<GroupHeading>> = figures
        .assets
        .groups
        .iter()
        .map(|group| group.heading.clone())
        .collect();
    let owner = |name: &str| Some(GroupHeading::Owner(name.to_owned()));
    assert_eq!(
        headings,
        [
            Some(GroupHeading::Joint),
            owner("Alex"),
            owner("ROBIN"),
            owner("Robin"),
            owner("Sam"),
            owner("Sam"),
        ]
    );
    assert_eq!(
        home_owners(&figures.assets),
        [
            ("Chequing", None),
            ("Chequing", None),
            ("Vault", None),
            ("Purse", None),
            ("Notes", Some("Sam")),
            ("Chequing", None),
            ("Wallet", None),
            ("Coins", None),
            ("Coins", None),
            ("Coins", Some("Sam")),
            ("Chequing", None),
        ]
    );
    drop(conn);
    assert_checked(&storage, "the namesakes").await;
    storage.close().await;
}

/// The accounts of one name stand joint first, then by person, two people of one display name by
/// their usernames, in the create form's list, the change form's and the accounts list, though they
/// were made in another order and Samuel is before Sam in the book. Four people named Sam, one typed
/// with a full-width letter and one whose username has a capital, stand in that order too, in the
/// list and in the Owner box, each told apart by the username as it is stored.
///
/// Proves: SPEC decisions 288 and 290: in both forms' pick lists accounts of one name stand joint first, then by person, whatever order they were made in, and in the pick lists and the accounts list alike two people of one display name stand in the order of their usernames
#[tokio::test]
async fn two_people_of_one_display_name_stand_in_the_order_of_their_usernames() {
    let (_dir, storage, initialized) = seeded(false).await;
    let h = namesakes(&storage, initialized.admin.id).await;
    let order = [
        h.chequing_joint,
        h.chequing_alex,
        h.chequing_sam,
        h.chequing_samuel,
        h.purse,
        h.notes,
        h.vault,
        h.wallet,
        h.coins_joint,
        h.coins_sam,
        h.coins_samuel,
    ];
    let ids = |places: &[Place]| places.iter().map(|place| place.id).collect::<Vec<_>>();
    let mut conn = reader(&storage).await;
    let new = assets_form(&mut conn, Kept::default()).await;
    assert_eq!(ids(&new.places), order, "the create form's list");
    let vault = change_form(&mut conn, h.vault, "Vault").await;
    let without_vault: Vec<AccountId> = order.into_iter().filter(|id| *id != h.vault).collect();
    assert_eq!(
        ids(vault.places.as_deref().unwrap_or_default()),
        without_vault,
        "the change form's list"
    );
    let list = chart::chart(&mut conn, today(), false)
        .await
        .unwrap_or_else(|error| panic!("cannot read the list: {error}"));
    let rows: Vec<AccountId> = list
        .assets
        .rows
        .iter()
        .filter_map(|line| match line {
            ChartLine::Account(row) => Some(row.id),
            ChartLine::Other(_) => None,
        })
        .collect();
    assert_eq!(rows, order, "the accounts list");
    drop(conn);

    // A capital in a username does not count: Samson stands between sam and samuel. A display name
    // typed with a full-width S is the same name: sally stands before sam.
    let mut tx = begin(&storage, "four people named Sam").await;
    let samson = user(&mut tx, h.admin, "Samson", "Sam").await;
    let sally = user(&mut tx, h.admin, "sally", "\u{FF33}am").await;
    let chequing_samson = create(&mut tx, h.admin, "Chequing", h.assets, Some(samson)).await;
    let chequing_sally = create(&mut tx, h.admin, "Chequing", h.assets, Some(sally)).await;
    commit(tx, "four people named Sam").await;
    let mut conn = reader(&storage).await;
    let new = assets_form(&mut conn, Kept::default()).await;
    let first: Vec<(AccountId, &str)> = new
        .places
        .iter()
        .take(6)
        .map(|place| (place.id, place.line.as_str()))
        .collect();
    assert_eq!(
        first,
        [
            (h.chequing_joint, "Chequing"),
            (h.chequing_alex, "Chequing \u{00B7} Alex"),
            (chequing_sally, "Chequing \u{00B7} \u{FF33}am (sally)"),
            (h.chequing_sam, "Chequing \u{00B7} Sam (sam)"),
            (chequing_samson, "Chequing \u{00B7} Sam (Samson)"),
            (h.chequing_samuel, "Chequing \u{00B7} Sam (samuel)"),
        ],
        "the create form's list with four people named Sam"
    );
    assert_eq!(
        offered(new.owners.as_deref()),
        [
            (h.admin, "Admin", false),
            (h.alex, "Alex", false),
            (h.robin, "Robin (robin)", false),
            (sally, "\u{FF33}am (sally)", false),
            (h.sam, "Sam (sam)", false),
            (samson, "Sam (Samson)", false),
            (h.samuel, "Sam (samuel)", false),
        ],
        "the Owner box with four people named Sam"
    );
    drop(conn);
    assert_checked(&storage, "the namesakes").await;
    storage.close().await;
}
