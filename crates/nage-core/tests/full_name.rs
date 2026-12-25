//! An account's full name with its persons, as the terminal, the log and an error write it, and
//! finding an account by it (SPEC 6.2, decision 289): each form written, with
//! `nage_core::full_name::of`, and read back, with `accounts::resolve`; a name two accounts share
//! refused with its candidates; and the helpers that find by name failing on it. The people sign in
//! by other names than they are shown by, so that the one is never taken for the other.

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use nage_core::accounts::{
    self, Account, AccountError, AccountId, ChangeError, Kind, NewAccount, Sent, SentBoxes,
    archive_account, change_account, create_account, resolve,
};
use nage_core::balances::balances_as_of;
use nage_core::chart::{self, Kept, Place};
use nage_core::full_name;
use nage_core::storage::WriteTransaction;
use nage_core::test_support;
use nage_core::transactions::{
    NewOpeningBalance, OpeningBalanceEdit, OpeningBalanceError, OpeningClash, OpeningForm,
    OpeningFormError, OpeningNamed, TransactionError, TransactionId, create_opening_balance,
    create_transaction, edit_opening_balance, remove_opening_balance, remove_opening_balance_form,
    save_opening_balance_form,
};
use nage_core::users::{self, NewUser, UserId};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::TestCaseError;
use sqlx::SqliteConnection;

use common::{
    TOMORROW_TEXT, account_named, begin, block_on, commit, date, exec, later, member, money,
    new_transaction, open_balance, refusal, roll_back, seeded, today,
};

/// Creates the user `username`, shown as `display_name`, by `admin`.
async fn person(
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
    .unwrap_or_else(|error| panic!("cannot create {username}: {error}"))
    .id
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
        name: name.to_owned(),
        parent,
        owner,
    };
    create_account(tx, by, later(), &new)
        .await
        .unwrap_or_else(|error| panic!("cannot create {name}: {error}"))
        .id
}

/// The number of the account `asked` finds, if any; a refusal fails the test.
async fn found(conn: &mut SqliteConnection, asked: &str) -> Option<AccountId> {
    resolve(conn, asked)
        .await
        .unwrap_or_else(|error| panic!("{asked:?} was refused: {error}"))
        .map(|account| account.id)
}

/// The refusal of `asked` as a name two accounts share: what was asked, the candidates and the
/// sentence.
async fn shared(conn: &mut SqliteConnection, asked: &str) -> (String, Vec<String>, String) {
    let error = refusal(resolve(conn, asked).await, asked);
    let sentence = error.to_string();
    match error {
        AccountError::NameShared { asked, candidates } => (asked, candidates, sentence),
        other => panic!("{asked:?} was refused otherwise: {other:?}"),
    }
}

/// Each shape of place writes its form: a section and a joint account bare, a person's with the
/// username after the dot and never the display name, a person's inside that person's with both, a
/// joint one inside a person's bare after it, a category bare. Alex's keep her username, and are
/// found by it, once she is deactivated. An unknown number is no account.
///
/// Proves: SPEC decision 289: full_name writes a joint account, a person's, a person's inside that person's, a joint one inside a person's, a category and a section each in its form, by the username and never the display name, and an unknown number is NoSuchAccount
#[tokio::test]
async fn a_full_name_carries_the_person_of_every_part_that_has_one() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the forms").await;
    let sam = person(&mut tx, admin, "sam", "Samuel Hill").await;
    let alex = person(&mut tx, admin, "alex", "Alexandra").await;
    let assets = account_named(&mut tx, "Assets").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let joint = create(&mut tx, admin, "Chequing", assets, None).await;
    let sams = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(alex)).await;
    let coins = create(&mut tx, admin, "Coins", wallet, Some(alex)).await;
    let kitty = create(&mut tx, admin, "Trip kitty", wallet, None).await;
    let lent = create(&mut tx, admin, "Lent", kitty, Some(sam)).await;
    let food = create(&mut tx, admin, "Food", expenses, None).await;
    let groceries = create(&mut tx, admin, "Groceries", food, None).await;
    for (account, expected) in [
        (assets, "Assets"),
        (joint, "Assets:Chequing"),
        (sams, "Assets:Chequing · sam"),
        (wallet, "Assets:Wallet · alex"),
        (coins, "Assets:Wallet · alex:Coins · alex"),
        (kitty, "Assets:Wallet · alex:Trip kitty"),
        (lent, "Assets:Wallet · alex:Trip kitty:Lent · sam"),
        (groceries, "Expenses:Food:Groceries"),
    ] {
        let written = full_name::of(&mut tx, account)
            .await
            .unwrap_or_else(|error| panic!("cannot name {expected}: {error}"));
        assert_eq!(written, expected);
        let written = accounts::full_name(&mut tx, account)
            .await
            .unwrap_or_else(|error| panic!("cannot name {expected}: {error}"));
        assert_eq!(written, expected, "by the accounts' own function");
    }
    test_support::deactivate_unchecked(&mut tx, alex, admin, later()).await;
    let written = full_name::of(&mut tx, coins)
        .await
        .unwrap_or_else(|error| panic!("cannot name a deactivated person's Coins: {error}"));
    assert_eq!(written, "Assets:Wallet · alex:Coins · alex");
    assert_eq!(found(&mut tx, &written).await, Some(coins));
    let error = refusal(
        full_name::of(&mut tx, AccountId(999)).await,
        "an unknown number",
    );
    assert!(matches!(error, AccountError::NoSuchAccount), "{error:?}");
    roll_back(tx, "the forms").await;
    storage.close().await;
}

/// The full name of the place `id` in `places`.
fn listed(places: Vec<Place>, id: AccountId) -> String {
    places
        .into_iter()
        .find(|place| place.id == id)
        .unwrap_or_else(|| panic!("account {id} is not in the list"))
        .full_name
}

/// The account's name that the refusal of an opening balance holds.
fn named_by(error: OpeningBalanceError) -> String {
    match error {
        OpeningBalanceError::ZeroAmount { account }
        | OpeningBalanceError::AlreadyExists { account, .. }
        | OpeningBalanceError::DateAfterToday { account, .. }
        | OpeningBalanceError::TooLarge { account, .. }
        | OpeningBalanceError::Stale { account, .. }
        | OpeningBalanceError::RemoveStale { account, .. }
        | OpeningBalanceError::ArchivedAccount { account, .. }
        | OpeningBalanceError::ArchivedMeanwhile { account, .. } => account,
        other => panic!("the refusal names no account: {other:?}"),
    }
}

/// The account's name that a clash, or the refusal at the top, of the opening-balance form holds.
fn named_by_form(error: OpeningFormError) -> String {
    match error {
        OpeningFormError::Clash(clash) => match *clash {
            OpeningClash::Changed { account, .. }
            | OpeningClash::Removed { account }
            | OpeningClash::Entered { account, .. }
            | OpeningClash::RemoveChanged { account, .. } => account,
        },
        OpeningFormError::Refused(refusals) => named_by(
            refusals
                .top
                .unwrap_or_else(|| panic!("nothing at the top of the form")),
        ),
        OpeningFormError::Failed(error) => panic!("the form failed: {error}"),
    }
}

/// Alex's Coins inside Alex's Wallet, asked for in every way the core hands a full name out: each is
/// the text `full_name` writes, both persons in it.
///
/// Proves: SPEC decision 289: the full name in the balances, an account's page, both forms, the opening balance's page, a pick list's place, a clash and the refusals of an entry and of an opening balance is the one full_name writes, on an account with a person
#[tokio::test]
async fn every_full_name_the_core_hands_out_carries_the_persons() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the models").await;
    let alex = person(&mut tx, admin, "alex", "Alexandra").await;
    let assets = account_named(&mut tx, "Assets").await;
    let spare = create(&mut tx, admin, "Spare", assets, None).await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(alex)).await;
    let coins = create(&mut tx, admin, "Coins", wallet, Some(alex)).await;
    let full = full_name::of(&mut tx, coins)
        .await
        .unwrap_or_else(|error| panic!("cannot name Coins: {error}"));
    assert_eq!(full, "Assets:Wallet · alex:Coins · alex");
    let mut handed: Vec<(&str, String)> = Vec::new();

    let all = balances_as_of(&mut tx, today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the balances: {error}"));
    let balance = all.accounts.into_iter().find(|row| row.account.id == coins);
    let balance = balance.unwrap_or_else(|| panic!("Coins has no balance"));
    handed.push(("the balances", balance.full_name));
    let view = chart::account_view(&mut tx, today(), coins)
        .await
        .unwrap_or_else(|error| panic!("cannot read the page: {error}"))
        .unwrap_or_else(|| panic!("Coins has no page"));
    handed.push(("the account's page", view.place));
    let new = chart::new_form(&mut tx, Kind::Asset, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the create form: {error}"));
    handed.push(("the create form's list", listed(new.places, coins)));
    let own = chart::edit_form(&mut tx, coins, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read the change form: {error}"))
        .unwrap_or_else(|| panic!("Coins has no change form"));
    handed.push(("the change form", own.place));
    let other = chart::edit_form(&mut tx, spare, Kept::default())
        .await
        .unwrap_or_else(|error| panic!("cannot read Spare's change form: {error}"))
        .and_then(|form| form.places)
        .unwrap_or_else(|| panic!("Spare's change form has no list"));
    handed.push(("the change form's list", listed(other, coins)));
    let page = chart::opening_balance_account(&mut tx, coins)
        .await
        .unwrap_or_else(|error| panic!("cannot read the opening balance's page: {error}"))
        .unwrap_or_else(|| panic!("Coins has no opening balance's page"));
    handed.push(("the opening balance's page", page.place));

    let boxes = |name: &str| SentBoxes {
        name: Sent::Value(name.to_owned()),
        inside: Sent::Value(wallet),
        owner: Sent::Value(Some(alex)),
    };
    let changed = change_account(
        &mut tx,
        admin,
        later(),
        coins,
        &boxes("Pennies"),
        &boxes("Change"),
    )
    .await;
    match refusal(changed, "a change of a name changed meanwhile") {
        ChangeError::Clash(clash) => handed.push(("a clash", clash.place)),
        other => panic!("no clash: {other:?}"),
    }

    let entry = new_transaction("2026-01-01", &[(coins, 0), (spare, 0)]);
    let done = create_transaction(&mut tx, admin, later(), &entry).await;
    match refusal(done, "an entry of zero") {
        TransactionError::ZeroAmount { account } => handed.push(("an entry of zero", account)),
        other => panic!("another refusal: {other:?}"),
    }

    for (label, on, amount) in [
        ("an opening balance of zero", "2026-01-01", 0),
        ("an opening balance after today", TOMORROW_TEXT, 500),
        ("an opening balance too large", "2026-01-01", i64::MAX),
    ] {
        let new = NewOpeningBalance {
            account: coins,
            date: date(on),
            amount: money(amount),
        };
        let done = create_opening_balance(&mut tx, admin, later(), today(), &new).await;
        handed.push((label, named_by(refusal(done, label))));
    }
    let saved = open_balance(&mut tx, admin, later(), coins, "2026-01-01", 500).await;
    let label = "a second opening balance";
    let again = NewOpeningBalance {
        account: coins,
        date: date("2026-01-01"),
        amount: money(700),
    };
    let done = create_opening_balance(&mut tx, admin, later(), today(), &again).await;
    handed.push((label, named_by(refusal(done, label))));
    let label = "a stale change";
    let edit = OpeningBalanceEdit {
        id: saved.id,
        expected_version: 9,
        date: saved.date,
        amount: money(700),
    };
    let done = edit_opening_balance(&mut tx, admin, later(), today(), &edit).await;
    handed.push((label, named_by(refusal(done, label))));
    let label = "a stale removal";
    let done = remove_opening_balance(&mut tx, admin, later(), saved.id, 9).await;
    handed.push((label, named_by(refusal(done, label))));

    let form = |named: OpeningNamed| OpeningForm {
        date: String::from("2026-01-01"),
        amount: String::from("7.00"),
        below_zero: false,
        named,
    };
    let gone = OpeningNamed::Entry {
        id: Some(TransactionId(99)),
        version: Some(1),
    };
    for (label, named) in [
        ("a form that met an entry", OpeningNamed::New),
        ("a form that met a change", gone),
    ] {
        let done =
            save_opening_balance_form(&mut tx, admin, later(), today(), coins, &form(named)).await;
        handed.push((label, named_by_form(refusal(done, label))));
    }
    let label = "a removal that met a change";
    let done = remove_opening_balance_form(&mut tx, admin, later(), coins, gone).await;
    handed.push((label, named_by_form(refusal(done, label))));
    remove_opening_balance(&mut tx, admin, later(), saved.id, saved.version)
        .await
        .unwrap_or_else(|error| panic!("cannot remove the opening balance: {error}"));
    let label = "a form that met a removal";
    let done =
        save_opening_balance_form(&mut tx, admin, later(), today(), coins, &form(gone)).await;
    handed.push((label, named_by_form(refusal(done, label))));

    archive_account(&mut tx, admin, later(), coins)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Coins: {error}"));
    let entry = new_transaction("2026-01-01", &[(coins, 5), (spare, -5)]);
    let done = create_transaction(&mut tx, admin, later(), &entry).await;
    match refusal(done, "an entry on an archived account") {
        TransactionError::ArchivedAccount { account } => {
            handed.push(("an entry on an archived account", account));
        }
        other => panic!("another refusal: {other:?}"),
    }
    let label = "an opening balance of an archived account";
    let done = create_opening_balance(&mut tx, admin, later(), today(), &again).await;
    handed.push((label, named_by(refusal(done, label))));
    let label = "a form of an archived account";
    let new = form(OpeningNamed::New);
    let done = save_opening_balance_form(&mut tx, admin, later(), today(), coins, &new).await;
    handed.push((label, named_by_form(refusal(done, label))));

    for (label, name) in handed {
        assert_eq!(name, full, "{label}");
    }
    roll_back(tx, "the models").await;
    storage.close().await;
}

/// Every form finds its account: a part with its person, the dot with and without the spaces around
/// it, in either of its two signs, the name and the username by their folds, Joint in any capitals,
/// and a part without a person while only one account of the place has the name, an archived one
/// too. A person who has none of that name there, a display name, a number, a category, an account
/// under Equity or a section asked for as Joint, and an empty part or half of one find nothing.
///
/// Proves: SPEC decision 289: resolve finds an account by its name with its person, with and without the spaces around the dot, the username by its fold, by Joint in any capitals, and without a person while only one has the name, an archived one included; a person who has none there, a category asked for as Joint and an empty part find nothing
#[tokio::test]
async fn a_lookup_reads_every_form_a_full_name_has() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the lookups").await;
    let sam = person(&mut tx, admin, "sam", "Samuel Hill").await;
    let zoe = person(&mut tx, admin, "Zo\u{00EB}", "Alexandra").await;
    let assets = account_named(&mut tx, "Assets").await;
    let equity = account_named(&mut tx, "Equity").await;
    let expenses = account_named(&mut tx, "Expenses").await;
    let joint = create(&mut tx, admin, "Chequing", assets, None).await;
    let sams = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(zoe)).await;
    let coins = create(&mut tx, admin, "Coins", wallet, Some(zoe)).await;
    let kitty = create(&mut tx, admin, "Trip kitty", wallet, None).await;
    let bonds = create(&mut tx, admin, "Old bonds", assets, Some(sam)).await;
    archive_account(&mut tx, admin, later(), bonds)
        .await
        .unwrap_or_else(|error| panic!("cannot archive Old bonds: {error}"));
    // Its last letter has a small form of its own at the end of a word, which a dot written
    // without spaces must not hide.
    let greek = create(
        &mut tx,
        admin,
        "\u{039F}\u{0394}\u{039F}\u{03A3}",
        assets,
        Some(sam),
    )
    .await;
    let reserve = create(&mut tx, admin, "Reserve", equity, None).await;
    let food = create(&mut tx, admin, "Food", expenses, None).await;
    for (asked, expected) in [
        ("Assets:Chequing · sam", sams),
        ("Assets:Chequing·sam", sams),
        ("Assets:Chequing ·SAM", sams),
        (" assets : CHEQUING  ·  Sam ", sams),
        ("Assets:Chequing\u{0387}sam", sams),
        ("Assets:Chequing · Joint", joint),
        ("Assets:Chequing·joint", joint),
        ("Assets:Chequing · JOINT", joint),
        ("Assets:Wallet · Zo\u{00EB}", wallet),
        ("Assets:Wallet · ZOE\u{0308}", wallet),
        ("Assets:Wallet", wallet),
        ("Assets:Wallet · zo\u{00EB}:Coins · zo\u{00EB}", coins),
        ("Assets:Wallet:Coins · zo\u{00EB}", coins),
        ("Assets:Wallet · zo\u{00EB}:Coins", coins),
        ("assets:wallet:coins", coins),
        ("Assets:Wallet · zo\u{00EB}:Trip kitty", kitty),
        ("Assets:Wallet:Trip kitty · Joint", kitty),
        ("Assets:Old bonds", bonds),
        ("Assets:Old bonds · sam", bonds),
        ("Assets:\u{039F}\u{0394}\u{039F}\u{03A3} · sam", greek),
        ("Assets:\u{039F}\u{0394}\u{039F}\u{03A3}·sam", greek),
        ("Assets", assets),
        ("Equity:Reserve", reserve),
        ("Expenses:Food", food),
    ] {
        assert_eq!(found(&mut tx, asked).await, Some(expected), "{asked:?}");
    }
    for asked in [
        "Assets:Chequing · zo\u{00EB}",
        "Assets:Chequing · nobody",
        "Assets:Chequing · Samuel Hill",
        "Assets:Chequing · user 2",
        "Assets:Wallet · sam",
        "Assets:Wallet · Joint",
        "Assets:Wallet · sam:Coins",
        "Assets:Savings",
        "Expenses:Food · Joint",
        "Expenses:Food · sam",
        "Equity:Reserve · Joint",
        "Assets · Joint",
        "Nothing",
        "",
        " ",
        "Assets:",
        ":Assets",
        "Assets::Wallet",
        "Assets: :Wallet",
        "Assets:Wallet · ",
        "Assets: · sam",
        "Assets:·",
    ] {
        assert_eq!(found(&mut tx, asked).await, None, "{asked:?}");
    }
    roll_back(tx, "the lookups").await;
    storage.close().await;
}

/// A part without a person that two or three accounts answer to is refused, the candidates joint
/// first and then by person, each then finding its own account: at the end; in the middle, where
/// what was asked stops; inside a joint account whose own name is shared, whose candidates say
/// Joint twice; inside one that alone has its name, which stays bare in them; inside Alex's Wallet,
/// where they carry her too; and where the joint one's only namesake is archived, which counts like
/// any other.
///
/// Proves: SPEC decision 289: a part without a person that two or three accounts answer to, at the end or in the middle, is NameShared with what was asked and the candidates joint first, then by person, its sentence word for word, and each candidate then finds its own account
#[tokio::test]
async fn a_name_two_accounts_share_is_refused_with_how_each_is_asked_for() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the shared names").await;
    let sam = person(&mut tx, admin, "sam", "Samuel Hill").await;
    let alex = person(&mut tx, admin, "alex", "Alexandra").await;
    let assets = account_named(&mut tx, "Assets").await;
    // Made in another order than the candidates stand in.
    let sams = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
    let joint = create(&mut tx, admin, "Chequing", assets, None).await;

    let (asked, candidates, sentence) = shared(&mut tx, "Assets:Chequing").await;
    assert_eq!(asked, "Assets:Chequing");
    assert_eq!(
        candidates,
        ["Assets:Chequing · Joint", "Assets:Chequing · sam"]
    );
    assert_eq!(
        sentence,
        "More than one account is named Assets:Chequing. Name the one you mean: Assets:Chequing · Joint or Assets:Chequing · sam."
    );

    let alexs = create(&mut tx, admin, "chequing", assets, Some(alex)).await;
    let (asked, candidates, sentence) = shared(&mut tx, "Assets:Chequing").await;
    assert_eq!(asked, "Assets:Chequing");
    assert_eq!(
        sentence,
        "More than one account is named Assets:Chequing. Name the one you mean: Assets:Chequing · Joint, Assets:chequing · alex or Assets:Chequing · sam."
    );
    assert_eq!(candidates.len(), 3, "{candidates:?}");
    for (candidate, expected) in candidates.iter().zip([joint, alexs, sams]) {
        assert_eq!(
            found(&mut tx, candidate).await,
            Some(expected),
            "{candidate}"
        );
    }

    // In the middle: what was asked stops at the shared part, as typed but for its spaces.
    let coins = create(&mut tx, admin, "Coins", joint, None).await;
    let (asked, middle, _) = shared(&mut tx, " assets:  CHEQUING :Coins").await;
    assert_eq!(asked, "assets:CHEQUING");
    assert_eq!(middle, candidates, "the candidates in the middle");
    assert_eq!(
        found(&mut tx, "Assets:Chequing · Joint:Coins").await,
        Some(coins)
    );

    // Inside a joint account whose own name is shared, and then two people's alone.
    let sams_coins = create(&mut tx, admin, "Coins", joint, Some(sam)).await;
    let (asked, candidates, _) = shared(&mut tx, "Assets:Chequing · Joint:Coins").await;
    assert_eq!(asked, "Assets:Chequing · Joint:Coins");
    assert_eq!(
        candidates,
        [
            "Assets:Chequing · Joint:Coins · Joint",
            "Assets:Chequing · Joint:Coins · sam"
        ]
    );
    for (candidate, expected) in candidates.iter().zip([coins, sams_coins]) {
        assert_eq!(
            found(&mut tx, candidate).await,
            Some(expected),
            "{candidate}"
        );
    }
    let sams_jar = create(&mut tx, admin, "Jar", assets, Some(sam)).await;
    let alexs_jar = create(&mut tx, admin, "Jar", assets, Some(alex)).await;
    let (_, candidates, _) = shared(&mut tx, "Assets:Jar").await;
    assert_eq!(candidates, ["Assets:Jar · alex", "Assets:Jar · sam"]);
    for (candidate, expected) in candidates.iter().zip([alexs_jar, sams_jar]) {
        assert_eq!(
            found(&mut tx, candidate).await,
            Some(expected),
            "{candidate}"
        );
    }

    // Inside a joint account that alone has its name, which stays bare in the candidates.
    let shelf = create(&mut tx, admin, "Shelf", assets, None).await;
    create(&mut tx, admin, "Cup", shelf, None).await;
    create(&mut tx, admin, "Cup", shelf, Some(sam)).await;
    let (_, candidates, _) = shared(&mut tx, "Assets:Shelf:Cup").await;
    assert_eq!(
        candidates,
        ["Assets:Shelf:Cup · Joint", "Assets:Shelf:Cup · sam"]
    );

    // Inside a person's account that alone has its name, asked for without that person.
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(alex)).await;
    let alexs_pennies = create(&mut tx, admin, "Pennies", wallet, Some(alex)).await;
    let pennies = create(&mut tx, admin, "Pennies", wallet, None).await;
    let (asked, candidates, _) = shared(&mut tx, "Assets:Wallet:Pennies").await;
    assert_eq!(asked, "Assets:Wallet:Pennies");
    assert_eq!(
        candidates,
        [
            "Assets:Wallet · alex:Pennies · Joint",
            "Assets:Wallet · alex:Pennies · alex"
        ]
    );
    for (candidate, expected) in candidates.iter().zip([pennies, alexs_pennies]) {
        assert_eq!(
            found(&mut tx, candidate).await,
            Some(expected),
            "{candidate}"
        );
    }

    // An archived namesake counts: the live one is not taken, nor offered by the name refused.
    let sams_tin = create(&mut tx, admin, "Tin", assets, Some(sam)).await;
    let tin = create(&mut tx, admin, "Tin", assets, None).await;
    archive_account(&mut tx, admin, later(), sams_tin)
        .await
        .unwrap_or_else(|error| panic!("cannot archive sam's Tin: {error}"));
    let (_, candidates, _) = shared(&mut tx, "Assets:Tin").await;
    assert_eq!(candidates, ["Assets:Tin · Joint", "Assets:Tin · sam"]);
    for (candidate, expected) in candidates.iter().zip([tin, sams_tin]) {
        assert_eq!(
            found(&mut tx, candidate).await,
            Some(expected),
            "{candidate}"
        );
    }
    roll_back(tx, "the shared names").await;
    storage.close().await;
}

/// Gives the account `id` the name `name`, as one stored before the middle dot was refused, by raw
/// SQL: no operation writes such a name any more.
async fn old_name(tx: &mut WriteTransaction, id: AccountId, name: &str) {
    let folded = nage_core::fold::fold(name);
    exec(
        tx,
        &[&format!(
            "UPDATE accounts SET name = '{name}', name_folded = '{folded}' WHERE id = {id}"
        )],
    )
    .await;
}

/// Gives the user `id` the username `username`, as one stored before the middle dot was refused.
async fn old_username(tx: &mut WriteTransaction, id: UserId, username: &str) {
    let folded = nage_core::fold::fold(username);
    exec(
        tx,
        &[&format!(
            "UPDATE users SET username = '{username}', username_folded = '{folded}' WHERE id = {id}"
        )],
    )
    .await;
}

/// Names and usernames stored with a middle dot: a joint account and a person's are found by the
/// whole name, with the person after it and as Joint, and the account of a person whose username
/// holds the dot is found by it. Where the words name two accounts, the name of the one and the name
/// with its person of the other, or two names with their persons cut at different dots, the lookup
/// is refused; each is still found by a form the other does not have.
///
/// Proves: SPEC decisions 272 and 289: a part is read every way its dots allow: an account whose stored name holds a middle dot is found by its whole name, and with its person after it, and so is the account of a person whose stored username holds one; where the same words name more than one account the lookup is refused, and neither is found for the other
#[tokio::test]
async fn a_name_with_a_middle_dot_from_before_the_rule_is_still_found() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "the old names").await;
    let sam = person(&mut tx, admin, "sam", "Samuel Hill").await;
    let robin = person(&mut tx, admin, "robin", "Robin").await;
    let ex = person(&mut tx, admin, "ex", "Exeter").await;
    old_username(&mut tx, robin, "al · ex").await;
    let assets = account_named(&mut tx, "Assets").await;
    let rainy = create(&mut tx, admin, "Rainy", assets, None).await;
    old_name(&mut tx, rainy, "Rainy · day").await;
    let bonds = create(&mut tx, admin, "Bonds", assets, Some(sam)).await;
    old_name(&mut tx, bonds, "Bonds·old").await;
    let wallet = create(&mut tx, admin, "Wallet", assets, Some(robin)).await;
    let old_purse = create(&mut tx, admin, "Old purse", assets, None).await;
    old_name(&mut tx, old_purse, "Purse · sam").await;
    let purse = create(&mut tx, admin, "Purse", assets, Some(sam)).await;
    let tin = create(&mut tx, admin, "Tin", assets, Some(robin)).await;
    let old_tin = create(&mut tx, admin, "Old tin", assets, Some(ex)).await;
    old_name(&mut tx, old_tin, "Tin · al").await;
    for (asked, expected) in [
        ("Assets:Rainy · day", rainy),
        ("assets:rainy · DAY", rainy),
        ("Assets:Rainy · day · Joint", rainy),
        ("Assets:Bonds·old", bonds),
        ("Assets:Bonds·old · sam", bonds),
        ("Assets:Bonds·old·sam", bonds),
        ("Assets:Wallet", wallet),
        ("Assets:Wallet · al · ex", wallet),
        ("Assets:Purse", purse),
        ("Assets:Purse · sam · Joint", old_purse),
        ("Assets:Tin", tin),
        ("Assets:Tin · al", old_tin),
    ] {
        assert_eq!(found(&mut tx, asked).await, Some(expected), "{asked:?}");
    }
    for asked in ["Assets:Purse · sam", "Assets:Tin · al · ex"] {
        let (named, candidates, _) = shared(&mut tx, asked).await;
        assert_eq!(named, asked);
        assert_eq!(candidates.len(), 2, "{candidates:?}");
    }
    for asked in [
        "Assets:Rainy",
        "Assets:Wallet · al",
        "Assets:Purse · sam · sam",
    ] {
        assert_eq!(found(&mut tx, asked).await, None, "{asked:?}");
    }
    roll_back(tx, "the old names").await;
    storage.close().await;
}

/// A person who signs in as joint: where only that person has the name, and where only the household
/// has it, a part that says joint finds the one there is; where both have it, the part is refused in
/// any capitals and finds neither.
///
/// Proves: SPEC decision 289: in a book where a person signs in as joint, a part that says joint after the dot finds that person's account while no account without an owner has the name there, finds the one without an owner while that person has none there, and is refused as shared while both stand there, neither being found for the other
#[tokio::test]
async fn a_person_who_signs_in_as_joint_is_never_taken_for_the_joint_account() {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "a person named joint").await;
    let jo = person(&mut tx, admin, "joint", "Jo").await;
    let sam = person(&mut tx, admin, "sam", "Samuel Hill").await;
    let assets = account_named(&mut tx, "Assets").await;
    let theirs = create(&mut tx, admin, "Cash", assets, Some(jo)).await;
    create(&mut tx, admin, "Cash", assets, Some(sam)).await;
    let household = create(&mut tx, admin, "Box", assets, None).await;
    create(&mut tx, admin, "Box", assets, Some(sam)).await;
    for word in ["joint", "Joint", "JOINT"] {
        let asked = format!("Assets:Cash · {word}");
        assert_eq!(found(&mut tx, &asked).await, Some(theirs), "{asked}");
        let asked = format!("Assets:Box · {word}");
        assert_eq!(found(&mut tx, &asked).await, Some(household), "{asked}");
    }
    create(&mut tx, admin, "Cash", assets, None).await;
    create(&mut tx, admin, "Box", assets, Some(jo)).await;
    for name in ["Cash", "Box"] {
        for word in ["joint", "Joint", "JOINT"] {
            let asked = format!("Assets:{name} · {word}");
            let (named, candidates, _) = shared(&mut tx, &asked).await;
            assert_eq!(named, asked);
            assert_eq!(candidates.len(), 2, "sam's is not among {candidates:?}");
        }
        let asked = format!("Assets:{name}");
        let (_, candidates, _) = shared(&mut tx, &asked).await;
        assert_eq!(candidates.len(), 3, "{candidates:?}");
    }
    roll_back(tx, "a person named joint").await;
    storage.close().await;
}

/// The names of the property: few, so that places share them, in several capitals, and among them
/// the words a full name writes itself.
const NAMES: &[&str] = &["Cash", "CASH", "Coins", "coins", "Joint", "sam", "user 2"];

/// The accounts beside `account`, itself among them, whose names are alike ignoring capitals.
fn alike<'a>(rows: &'a [Account], account: &Account) -> Vec<&'a Account> {
    rows.iter()
        .filter(|row| {
            row.parent_id == account.parent_id && row.name.eq_ignore_ascii_case(&account.name)
        })
        .collect()
}

/// Makes the accounts of `made` (a place, a name, an owner among nobody, sam and alex), leaving out
/// those the core refuses, then writes every account's full name and looks each up. The oracle walks
/// down from the section: the first part without an owner whose name another account of the place
/// has is where the lookup is refused, its candidates those accounts; without one it finds the
/// account.
async fn names_find_their_own(
    made: &[(Index, &'static str, Option<bool>)],
) -> Result<(), TestCaseError> {
    let (_dir, storage, initialized) = seeded(false).await;
    let admin = initialized.admin.id;
    let mut tx = begin(&storage, "a random tree").await;
    let sam = member(&mut tx, admin, "sam").await;
    let alex = member(&mut tx, admin, "alex").await;
    let load = |error: AccountError| TestCaseError::fail(format!("cannot read: {error}"));
    for (parent, name, owner) in made {
        let rows = accounts::accounts(&mut tx).await.map_err(load)?;
        let parent = &rows[parent.index(rows.len())];
        let new = NewAccount {
            name: (*name).to_owned(),
            parent: parent.id,
            owner: owner
                .map(|sams| if sams { sam } else { alex })
                .filter(|_| parent.kind.allows_owner()),
        };
        let made = create_account(&mut tx, admin, later(), &new).await;
        if let Err(AccountError::Database(error)) = made {
            return Err(TestCaseError::fail(format!("{new:?}: {error}")));
        }
    }
    let rows = accounts::accounts(&mut tx).await.map_err(load)?;
    let mut names = Vec::new();
    for row in &rows {
        names.push(full_name::of(&mut tx, row.id).await.map_err(load)?);
    }
    for (row, name) in rows.iter().zip(&names) {
        let mut chain = vec![row];
        while let Some(parent) = chain
            .last()
            .and_then(|last| rows.iter().find(|row| Some(row.id) == last.parent_id))
        {
            chain.push(parent);
        }
        let refused = chain
            .iter()
            .rev()
            .find(|part| part.owner_user_id.is_none() && alike(&rows, part).len() > 1);
        match (resolve(&mut tx, name).await, refused) {
            (Ok(Some(account)), None) => prop_assert_eq!(&account, row, "{:?}", name),
            (Err(AccountError::NameShared { candidates, .. }), Some(part)) => {
                let mut found = Vec::new();
                for candidate in &candidates {
                    let account = resolve(&mut tx, candidate).await.map_err(|error| {
                        TestCaseError::fail(format!("{candidate:?} was refused: {error}"))
                    })?;
                    found.extend(account.map(|account| account.id));
                }
                prop_assert_eq!(found.first(), Some(&part.id), "the joint one stands first");
                found.sort_unstable();
                let expected: Vec<AccountId> =
                    alike(&rows, part).iter().map(|row| row.id).collect();
                prop_assert_eq!(found, expected, "{:?} gave {:?}", name, candidates);
            }
            (other, refused) => {
                return Err(TestCaseError::fail(format!(
                    "{name:?} gave {other:?}, the part refused being {refused:?}"
                )));
            }
        }
    }
    roll_back(tx, "a random tree").await;
    storage.close().await;
    Ok(())
}

proptest! {
    #![proptest_config(test_support::proptest_config(file!()))]

    /// Over random trees with owners among nobody and two people, every account's full name finds
    /// that account, or is refused where a part without an owner shares its name, and then each
    /// candidate finds one of the accounts that share it, every one of them once.
    ///
    /// Proves: SPEC decision 289, as a property over random trees with owners among three: the full name of every account finds that very account or is refused as shared, and each candidate of a refusal finds the account it stands for
    #[test]
    fn a_full_name_never_finds_another_account(
        made in prop::collection::vec(
            (any::<Index>(), prop::sample::select(NAMES), proptest::option::of(any::<bool>())),
            1..=25,
        )
    ) {
        block_on(names_find_their_own(&made))?;
    }
}

/// The core tests' own helper on a name that the household and sam share: it panics with the
/// refusal's sentence, and with the person it gives each account.
///
/// Proves: SPEC decision 289: the core tests' helper account_named panics with the refusal's sentence on a name two accounts share, and never takes the first
#[test]
fn the_helper_that_finds_by_name_fails_on_a_shared_name() {
    let (dir, joint, sams) = block_on(async {
        let (dir, storage, initialized) = seeded(false).await;
        let admin = initialized.admin.id;
        let mut tx = begin(&storage, "a shared name").await;
        let sam = member(&mut tx, admin, "sam").await;
        let assets = account_named(&mut tx, "Assets").await;
        let joint = create(&mut tx, admin, "Chequing", assets, None).await;
        let sams = create(&mut tx, admin, "Chequing", assets, Some(sam)).await;
        commit(tx, "a shared name").await;
        storage.close().await;
        (dir, joint, sams)
    });
    let path = dir.db_path();
    let look = |full_name: &str| {
        block_on(async {
            let mut conn = common::raw_connection(&path, true).await;
            account_named(&mut conn, full_name).await
        })
    };
    let payload = match catch_unwind(AssertUnwindSafe(|| look("Assets:Chequing"))) {
        Ok(id) => panic!("the helper took account {id}"),
        Err(payload) => payload,
    };
    let message = payload
        .downcast_ref::<String>()
        .unwrap_or_else(|| panic!("the helper panicked without a message"));
    assert!(
        message.ends_with(
            "More than one account is named Assets:Chequing. Name the one you mean: Assets:Chequing · Joint or Assets:Chequing · sam."
        ),
        "the helper's message: {message}"
    );
    assert_eq!(look("Assets:Chequing · Joint"), joint);
    assert_eq!(look("Assets:Chequing · sam"), sams);
}
