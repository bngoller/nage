//! The account pages over HTTP (SPEC 6.2, W2, INV-27, INV-28, decisions 128 to 137, 288 and 290),
//! driving the router in process with a clock the tests set: the addresses behind the sign-in and
//! the Origin check, the list, the create pages, an account's page and its one-time messages, the
//! change form with its clash, the confirmations, and the refusals with their statuses, every
//! write all or none. Every scenario is built through the core's operations.

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use nage_core::accounts::{self, Account, AccountError, AccountId, Action, Kind, Refused, Word};
use nage_core::balances::{self, KindBalance};
use nage_core::fold::NameError;
use nage_core::money::Money;
use nage_core::storage::StorageOptions;
use nage_core::transactions::{self, NewPosting, NewTransaction, Transaction, TransactionId};
use nage_core::users::UserId;
use nage_core::words::NotDone;
use nage_web::messages::{Notice, Refusal};

use common::app::{
    ADMIN, App, Client, OTHER_PASSWORD, Options, PASSWORD, Reply, Req, assert_security_headers,
    attribute, control, main_of, unescape,
};
use common::start_tags;

/// A book set up with the starter accounts, and Sam, its admin, signed in.
async fn household() -> (App, Client) {
    let app = App::start().await;
    app.set_up_as(true).await;
    let sam = app.signed_in(ADMIN, PASSWORD).await;
    (app, sam)
}

/// Every account as stored, by id.
async fn rows(app: &App) -> Vec<Account> {
    let mut read = app.read().await;
    accounts::accounts(&mut read)
        .await
        .unwrap_or_else(|error| panic!("cannot read the accounts: {error}"))
}

/// The account `id` as stored.
async fn row(app: &App, id: AccountId) -> Account {
    rows(app)
        .await
        .into_iter()
        .find(|account| account.id == id)
        .unwrap_or_else(|| panic!("no account {id}"))
}

/// The admin's id.
async fn admin(app: &App) -> UserId {
    app.credentials(ADMIN).await.user.id
}

/// Archives `id` through the core, as another user or another window would.
async fn archive(app: &App, id: AccountId) {
    let by = admin(app).await;
    let mut tx = app.write().await;
    accounts::archive_account(&mut tx, by, app.clock.now(), id)
        .await
        .unwrap_or_else(|error| panic!("cannot archive {id}: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the archive of {id}: {error}"));
}

/// Unarchives `id` through the core, as another user or another window would.
async fn unarchive(app: &App, id: AccountId) {
    let by = admin(app).await;
    let mut tx = app.write().await;
    accounts::unarchive_account(&mut tx, by, app.clock.now(), id)
        .await
        .unwrap_or_else(|error| panic!("cannot unarchive {id}: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the unarchive of {id}: {error}"));
}

/// Renames `id` through the core, as another save would.
async fn rename(app: &App, id: AccountId, name: &str) {
    let by = admin(app).await;
    let mut tx = app.write().await;
    accounts::rename_account(&mut tx, by, app.clock.now(), id, name)
        .await
        .unwrap_or_else(|error| panic!("cannot rename {id}: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the rename of {id}: {error}"));
}

/// Moves `id` inside `parent` through the core, as another save would.
async fn move_into(app: &App, id: AccountId, parent: AccountId) {
    let by = admin(app).await;
    let mut tx = app.write().await;
    accounts::move_account(&mut tx, by, app.clock.now(), id, parent)
        .await
        .unwrap_or_else(|error| panic!("cannot move {id}: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the move of {id}: {error}"));
}

/// Gives `id` to `owner` through the core, as another save would.
async fn give(app: &App, id: AccountId, owner: Option<UserId>) {
    let by = admin(app).await;
    let mut tx = app.write().await;
    accounts::set_owner(&mut tx, by, app.clock.now(), id, owner)
        .await
        .unwrap_or_else(|error| panic!("cannot set the owner of {id}: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the owner of {id}: {error}"));
}

/// What a browser sends from the form in the page's main content: every hidden and text box
/// with its value, and every list with its chosen value, the first one when none is marked.
fn fields(reply: &Reply) -> Vec<(String, String)> {
    let main = main_of(&reply.body);
    let mut out = Vec::new();
    let mut rest = main;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        if tag.starts_with("input ") {
            let kind = attribute(tag, "type").unwrap_or_default();
            if kind == "hidden" || kind == "text" {
                let name = attribute(tag, "name").unwrap_or_default();
                out.push((name, attribute(tag, "value").unwrap_or_default()));
            }
        } else if tag.starts_with("select ") {
            let name = attribute(tag, "name").unwrap_or_default();
            let close = rest.find("</select>").unwrap_or(rest.len());
            let mut first = None;
            let mut chosen = None;
            for option in rest[..close].split("<option").skip(1) {
                let option_tag = option.split('>').next().unwrap_or_default();
                let value = attribute(option_tag, "value").unwrap_or_default();
                if first.is_none() {
                    first = Some(value.clone());
                }
                if option_tag.contains(" selected") {
                    chosen = Some(value);
                }
            }
            out.push((name, chosen.or(first).unwrap_or_default()));
        }
    }
    out
}

/// Sets the field `name` of `sent` to `value`, adding it when the form had none.
fn set(sent: &mut Vec<(String, String)>, name: &str, value: &str) {
    match sent.iter_mut().find(|(field, _)| field == name) {
        Some((_, held)) => *held = value.to_owned(),
        None => sent.push((name.to_owned(), value.to_owned())),
    }
}

/// `sent` as the pairs a request takes.
fn pairs(sent: &[(String, String)]) -> Vec<(&str, &str)> {
    sent.iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

/// Asserts that `reply` is the page for an unknown address (decision 118).
fn assert_unknown(reply: &Reply, what: &str) {
    assert_eq!(
        reply.status,
        StatusCode::NOT_FOUND,
        "status of {what}:\n{}",
        reply.body
    );
    assert!(
        reply.shows(&Refusal::NotFound.to_string()),
        "{what} is not the page for an unknown address:\n{}",
        reply.body
    );
}

/// Asserts that `reply` is a 303 to `location`.
fn assert_see_other(reply: &Reply, location: &str, what: &str) {
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of {what}:\n{}",
        reply.body
    );
    assert_eq!(reply.location(), Some(location), "where {what} leads");
}

/// Asserts that `reply` sets no one-time message.
fn assert_no_message(reply: &Reply, what: &str) {
    assert_eq!(
        reply.message_cookie(),
        None,
        "{what} sets a one-time message"
    );
}

/// `html` without its tags, with every attribute value in a tag joined after it, so that a
/// number printed in the text or in an attribute is found and a tag's own name is not.
fn text_of(html: &str) -> String {
    let mut out = String::new();
    for chunk in html.split('<') {
        let (tag, text) = chunk.split_once('>').unwrap_or(("", chunk));
        for value in tag.split('"').skip(1).step_by(2) {
            out.push(' ');
            out.push_str(value);
        }
        out.push(' ');
        out.push_str(text);
    }
    out
}

/// Whether the box `name` of the page's form carries `aria-invalid`.
fn invalid(reply: &Reply, name: &str) -> bool {
    control(main_of(&reply.body), name).contains("aria-invalid")
}

/// The value the box `name` of the page's form holds.
fn value_of(reply: &Reply, name: &str) -> String {
    attribute(control(main_of(&reply.body), name), "value").unwrap_or_default()
}

/// What a refusal of a new account needs of it.
fn new_account() -> Refused {
    Refused {
        word: Word::Account,
        name: None,
        action: Action::Created,
    }
}

/// The line `refusal` shows under its box or after Not yet.: the reason and what to do alone
/// (decision 248 as milestone 3 slice 0 builds it).
fn line_of(refusal: &AccountError) -> String {
    refusal
        .line()
        .unwrap_or_else(|| panic!("{refusal:?} has no line"))
}

/// What a refusal of `action` on the account named `name` needs of it.
fn refused_on(name: &str, action: Action) -> Refused {
    Refused {
        word: Word::Account,
        name: Some(name.to_owned()),
        action,
    }
}

/// Without a session every account address, GET and POST, leads to the sign-in page and
/// changes nothing, each answer with `Cache-Control: no-store`; signed in, `/accounts` is the
/// list, Accounts marked in a phone's bar and in a computer's rail, an archived account hidden and counted,
/// and `?archived=shown` shows it in its place.
///
/// Proves: INV-27 and decisions 128, 131 and 137 with P12: every account address, GET and POST, without a session leads to the sign-in page; GET /accounts marks Accounts and shows archived ones on request.
#[tokio::test]
async fn the_list_answers_behind_the_sign_in_as_the_room_in_view() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let jar = app.add_account("Assets", "Old jar", None).await;
    archive(&app, jar).await;
    let before = rows(&app).await;
    let mut stranger = app.client();
    let addresses = [
        ("GET", String::from("/accounts")),
        ("GET", String::from("/accounts?archived=shown")),
        ("GET", String::from("/accounts/new")),
        ("GET", String::from("/accounts/new?under=assets")),
        ("GET", format!("/accounts/{checking}")),
        ("GET", format!("/accounts/{checking}/edit")),
        ("GET", format!("/accounts/{checking}/archive")),
        ("GET", format!("/accounts/{jar}/unarchive")),
        ("POST", String::from("/accounts/new?under=assets")),
        ("POST", format!("/accounts/{checking}/edit")),
        ("POST", format!("/accounts/{checking}/archive")),
        ("POST", format!("/accounts/{jar}/unarchive")),
    ];
    for (method, uri) in &addresses {
        let what = format!("{method} {uri} without a session");
        let reply = if *method == "GET" {
            stranger.get(uri).await
        } else {
            stranger
                .post(uri, &[("name", "Sneaky"), ("shown_name", "Checking")])
                .await
        };
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "status of {what}");
        let location = reply.location().unwrap_or_default();
        assert!(
            location == "/login" || location.starts_with("/login?next="),
            "{what} leads to {location:?}"
        );
        assert_security_headers(&reply, &what);
    }
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the requests without a session"
    );

    let list = sam.get("/accounts").await;
    assert_eq!(list.status, StatusCode::OK, "status of the list");
    assert_security_headers(&list, "the list");
    assert_eq!(
        list.body
            .matches(r#"<a href="/accounts" aria-current="page">"#)
            .count(),
        2,
        "a phone's bar and a computer's rail marking Accounts on the list:\n{}",
        list.body
    );
    let main = main_of(&list.body);
    assert!(
        main.contains(">Checking<") && !main.contains(">Old jar<"),
        "the list does not hide the archived account:\n{main}"
    );
    assert!(
        list.shows("Show archived (1)"),
        "the list does not count the archived account:\n{main}"
    );
    let shown = sam.get("/accounts?archived=shown").await;
    assert_eq!(
        shown.status,
        StatusCode::OK,
        "status of the list with the archived accounts"
    );
    assert!(
        main_of(&shown.body).contains(">Old jar<") && shown.shows("Hide archived"),
        "the list does not show the archived account in its place:\n{}",
        shown.body
    );
}

/// `/accounts/new` with no query or an empty one asks what to add, each of its four choices
/// leading to the form of its own section; each of the four sections
/// opens its form, the owner box only under Assets and Liabilities; Equity, a section Nage
/// does not know and an empty one get the page for an unknown address; `inside` with a place
/// the form offers chooses it, with the trail and the way back through it, and `inside` with
/// the section itself chooses Directly under it; `inside` without
/// `under`, or with a place the form does not offer (a category, a built-in account, an
/// archived account, a number written another way, a number no account has), leads to the
/// same address without it.
///
/// Proves: Decisions 128 and 132 with P6: no or an empty query asks what to add, a section opens its form, inside preselects, an unknown section is 404, an inside without under or not offered is a 303 without it.
#[tokio::test]
async fn the_create_pages_answer_by_section() {
    let (app, mut sam) = household().await;
    let savings = app.account("Assets:Savings").await;
    let groceries = app.account("Expenses:Groceries").await;
    let opening = app.account("Equity:Opening Balances").await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    for uri in ["/accounts/new", "/accounts/new?"] {
        let reply = sam.get(uri).await;
        assert_eq!(reply.status, StatusCode::OK, "status of {uri}");
        assert!(
            reply.shows("What do you want to add?"),
            "{uri} does not ask what to add:\n{}",
            reply.body
        );
        assert_security_headers(&reply, uri);
        let main = main_of(&reply.body);
        for (under, choice) in [
            ("assets", "Something you have"),
            ("liabilities", "Something you owe"),
            ("income", "A kind of income"),
            ("expenses", "A kind of spending"),
        ] {
            assert!(
                main.contains(&format!(
                    r#"<a href="/accounts/new?under={under}"><strong>{choice}</strong>"#
                )),
                "{choice} on {uri} does not lead to the form under {under}:\n{main}"
            );
        }
    }
    for (under, heading, owner) in [
        ("assets", "New account under Assets", true),
        ("liabilities", "New account under Liabilities", true),
        ("income", "New category under Income", false),
        ("expenses", "New category under Expenses", false),
    ] {
        let uri = format!("/accounts/new?under={under}");
        let reply = sam.get(&uri).await;
        assert_eq!(reply.status, StatusCode::OK, "status of {uri}");
        assert!(
            reply.shows(heading),
            "{uri} is not its form:\n{}",
            reply.body
        );
        assert_eq!(
            main_of(&reply.body).contains(r#"name="owner""#),
            owner,
            "the owner box on {uri}"
        );
    }
    for under in ["equity", "Assets", "nonsense", ""] {
        let uri = format!("/accounts/new?under={under}");
        assert_unknown(&sam.get(&uri).await, &uri);
    }

    let uri = format!("/accounts/new?under=assets&inside={savings}");
    let reply = sam.get(&uri).await;
    assert_eq!(reply.status, StatusCode::OK, "status of {uri}");
    let main = main_of(&reply.body);
    for (what, expected) in [
        (
            "Savings chosen",
            format!(r#"<option value="{savings}" selected>Savings</option>"#),
        ),
        (
            "the trail through Savings",
            format!(r#"<a href="/accounts/{savings}">Savings</a>"#),
        ),
        (
            "the way back to Savings",
            format!(r#"<a class="button outline" href="/accounts/{savings}">Cancel</a>"#),
        ),
        (
            "the form's address keeping inside",
            format!(r#"action="/accounts/new?under=assets&amp;inside={savings}""#),
        ),
    ] {
        assert!(main.contains(&expected), "{uri} lacks {what}:\n{main}");
    }
    let assets = app.account("Assets").await;
    let uri = format!("/accounts/new?under=assets&inside={assets}");
    let reply = sam.get(&uri).await;
    assert_eq!(reply.status, StatusCode::OK, "status of {uri}");
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{assets}" selected>Assets</option>"#
        )),
        "{uri} does not choose Directly under Assets:\n{}",
        reply.body
    );

    let reply = sam.get(&format!("/accounts/new?inside={savings}")).await;
    assert_see_other(&reply, "/accounts/new", "inside without under");
    for inside in [
        groceries.to_string(),
        opening.to_string(),
        old.to_string(),
        format!("0{savings}"),
        format!("+{savings}"),
        String::from("987654"),
        String::from("savings"),
    ] {
        let uri = format!("/accounts/new?under=assets&inside={inside}");
        let reply = sam.get(&uri).await;
        assert_see_other(&reply, "/accounts/new?under=assets", &uri);
    }
}

/// A create under Assets inside Savings is one write and a 303 to the new account's page,
/// whose one-time message carries the new account's number and which says once that it was
/// created; a category is said to be a category. A message left for an account's page is
/// cleared unseen by the list, and by another account's page. Behind a proxy, the account
/// message carries Secure exactly when the session cookie does (decision 117).
///
/// Proves: Decisions 132 and 137 with INV-28 and P7: a create is one write and a 303 to the new page, its message cookie carrying the number, shown once there.
#[tokio::test]
async fn a_create_lands_on_the_new_accounts_page_with_its_message() {
    let (app, mut sam) = household().await;
    let savings = app.account("Assets:Savings").await;
    let before = rows(&app).await;
    let reply = sam
        .post(
            "/accounts/new?under=assets",
            &[
                ("name", "  Holiday   fund "),
                ("inside", &savings.to_string()),
                ("owner", ""),
            ],
        )
        .await;
    let created = app.account("Assets:Savings:Holiday fund").await;
    let page = format!("/accounts/{created}");
    assert_see_other(&reply, &page, "the create");
    assert_eq!(
        reply.message_cookie().map(|(value, _)| value),
        Some(format!("account-created.{created}")),
        "the one-time message of the create"
    );
    let after = rows(&app).await;
    assert_eq!(after.len(), before.len() + 1, "rows after the create");
    let new = row(&app, created).await;
    assert_eq!(
        (new.name.as_str(), new.parent_id, new.owner_user_id),
        ("Holiday fund", Some(savings), None),
        "the account created"
    );
    assert_eq!(new.created_by, admin(&app).await, "who created it");

    let shown = sam.get(&page).await;
    assert_eq!(shown.status, StatusCode::OK, "status of the new page");
    assert_eq!(
        shown.notices(),
        [(
            String::from("status"),
            Notice::AccountCreated {
                name: String::from("Holiday fund")
            }
            .to_string()
        )],
        "the new page's message"
    );
    assert!(
        shown.clears_the_message(),
        "the new page clears the message"
    );
    assert!(
        sam.get(&page).await.notices().is_empty(),
        "the new page says it again"
    );

    let reply = sam
        .post("/accounts/new?under=expenses", &[("name", "Pets")])
        .await;
    let pets = app.account("Expenses:Pets").await;
    assert_see_other(
        &reply,
        &format!("/accounts/{pets}"),
        "the create of a category",
    );
    let shown = sam.get(&format!("/accounts/{pets}")).await;
    assert_eq!(
        shown.notices(),
        [(
            String::from("status"),
            Notice::AccountCreated {
                name: String::from("Pets")
            }
            .to_string()
        )],
        "the new category's message"
    );

    sam.post("/accounts/new?under=expenses", &[("name", "Toys")])
        .await;
    let toys = app.account("Expenses:Toys").await;
    let list = sam.get("/accounts").await;
    assert!(
        list.notices().is_empty(),
        "the list shows an account's message"
    );
    assert!(
        list.clears_the_message(),
        "the list leaves the message waiting"
    );
    assert!(
        sam.get(&format!("/accounts/{toys}"))
            .await
            .notices()
            .is_empty(),
        "a message cleared by the list shows later"
    );

    sam.post("/accounts/new?under=expenses", &[("name", "Kites")])
        .await;
    let kites = app.account("Expenses:Kites").await;
    let other = sam.get(&format!("/accounts/{pets}")).await;
    assert!(
        other.notices().is_empty(),
        "another account's page shows the message"
    );
    assert!(
        other.clears_the_message(),
        "another account's page leaves the message waiting"
    );
    assert!(
        sam.get(&format!("/accounts/{kites}"))
            .await
            .notices()
            .is_empty(),
        "a message cleared by another account's page shows later"
    );

    let proxied = App::start_with(Options {
        trust_proxy: true,
        ..Options::default()
    })
    .await;
    proxied.set_up_as(true).await;
    for (proto, secure) in [("https", true), ("http", false)] {
        let mut client = proxied.client();
        let login = client
            .send(
                Req::form("/login", &[("username", ADMIN), ("password", PASSWORD)])
                    .header("x-forwarded-proto", proto),
            )
            .await;
        let (_, session) = login.session_cookie();
        let name = format!("Jar over {proto}");
        let reply = client
            .send(
                Req::form("/accounts/new?under=assets", &[("name", name.as_str())])
                    .header("x-forwarded-proto", proto),
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::SEE_OTHER,
            "status of the create over {proto}:\n{}",
            reply.body
        );
        let (_, message) = reply
            .message_cookie()
            .unwrap_or_else(|| panic!("the create over {proto} sets no one-time message"));
        let is_secure = |attributes: &[String]| attributes.iter().any(|one| one == "Secure");
        assert_eq!(
            (is_secure(&session), is_secure(&message)),
            (secure, secure),
            "Secure on the session cookie and on the account message over {proto}"
        );
    }
}

/// A create refused for its name answers 422 with the line at the top, the core's sentence
/// under the name box alone and what was typed kept, the place and the owner chosen; one
/// opened inside Savings keeps its trail, its way back and its address through Savings, and a
/// refused category whose address names a built-in account as inside keeps none of them and
/// says category at the top; a form
/// without any field is refused for its empty name, directly under the section and Joint; a
/// place and an owner that are not numbers as Nage writes them are each refused under their
/// box. None of them writes a row or sets a one-time message.
///
/// Proves: Decision 132 and INV-28 with P6: 422 with every problem under its box, what was typed kept, missing fields empty, a malformed place or owner refused under its box, no row and no message cookie.
#[tokio::test]
async fn a_refused_create_keeps_what_was_typed_and_writes_nothing() {
    let (app, mut sam) = household().await;
    let savings = app.account("Assets:Savings").await;
    let sam_id = admin(&app).await;
    let before = rows(&app).await;

    let reply = sam
        .post(
            "/accounts/new?under=assets",
            &[
                ("name", "Bills: Hydro"),
                ("inside", &savings.to_string()),
                ("owner", &sam_id.to_string()),
            ],
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "status");
    assert_no_message(&reply, "the refused create");
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            Refusal::BoxesNeedAChange {
                not_done: NotDone::Created,
                boxes: 1
            }
            .to_string()
        )],
        "the line at the top of the refused form"
    );
    let colon = AccountError::Name {
        refused: new_account(),
        error: NameError::Colon,
    };
    assert!(
        reply.shows(&line_of(&colon)),
        "the refused form does not say why:\n{}",
        reply.body
    );
    assert_eq!(value_of(&reply, "name"), "Bills: Hydro", "the name kept");
    let main = main_of(&reply.body);
    assert!(
        main.contains(&format!(
            r#"<option value="{savings}" selected>Savings</option>"#
        )) && main.contains(&format!(
            r#"<option value="{sam_id}" selected>Sam</option>"#
        )),
        "the place and the owner chosen are not kept:\n{main}"
    );
    assert_eq!(
        (
            invalid(&reply, "name"),
            invalid(&reply, "inside"),
            invalid(&reply, "owner")
        ),
        (true, false, false),
        "the boxes marked"
    );

    let reply = sam
        .post(
            &format!("/accounts/new?under=assets&inside={savings}"),
            &[("name", "Bills: Hydro"), ("inside", &savings.to_string())],
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a refused create opened inside Savings"
    );
    let main = main_of(&reply.body);
    for (what, expected) in [
        (
            "the trail through Savings",
            format!(r#"<a href="/accounts/{savings}">Savings</a>"#),
        ),
        (
            "the way back to Savings",
            format!(r#"<a class="button outline" href="/accounts/{savings}">Cancel</a>"#),
        ),
        (
            "the form's address keeping inside",
            format!(r#"action="/accounts/new?under=assets&amp;inside={savings}""#),
        ),
    ] {
        assert!(
            main.contains(&expected),
            "the refused create opened inside Savings lacks {what}:\n{main}"
        );
    }
    assert_no_message(&reply, "the refused create opened inside Savings");

    let built_in = app.account("Expenses:Uncategorized").await;
    let address = format!("/accounts/new?under=expenses&inside={built_in}");
    let reply = sam.post(&address, &[("name", "Bills: Hydro")]).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a refused category sent with a built-in account as inside"
    );
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            Refusal::BoxesNeedAChange {
                not_done: NotDone::Created,
                boxes: 1
            }
            .to_string()
        )],
        "the line at the top of a refused category"
    );
    let main = main_of(&reply.body);
    assert!(
        !main.contains(&format!(r#"<a href="/accounts/{built_in}">"#))
            && !main.contains(&format!(r#"href="/accounts/{built_in}">Cancel</a>"#))
            && !main.contains(&format!("inside={built_in}")),
        "a refused create sent with a built-in account as inside is shown as opened inside it:\n{main}"
    );
    assert_no_message(&reply, "the refused category");

    let reply = sam.post("/accounts/new?under=assets", &[]).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of an empty form"
    );
    let empty = AccountError::Name {
        refused: new_account(),
        error: NameError::Empty,
    };
    assert!(
        reply.shows(&line_of(&empty)),
        "the empty form is not refused for its empty name:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains(r#"<option value="" selected>Joint</option>"#),
        "the empty form's owner is not Joint:\n{}",
        reply.body
    );
    assert_no_message(&reply, "the empty form");

    let reply = sam
        .post(
            "/accounts/new?under=assets",
            &[
                ("name", "Fine name"),
                ("inside", &format!("0{savings}")),
                ("owner", &format!("+{sam_id}")),
            ],
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a malformed place and owner"
    );
    for refusal in [
        AccountError::PlaceNotListed {
            refused: new_account(),
        },
        AccountError::OwnerNotListed {
            refused: new_account(),
        },
    ] {
        assert!(
            reply.shows(&line_of(&refusal)),
            "the malformed form does not say {refusal}:\n{}",
            reply.body
        );
    }
    assert_eq!(
        (
            invalid(&reply, "name"),
            invalid(&reply, "inside"),
            invalid(&reply, "owner")
        ),
        (false, true, true),
        "the boxes marked on the malformed form"
    );
    assert_no_message(&reply, "the malformed form");
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");
}

/// A create with an empty name inside an archived account answers 422 with both problems at
/// once, each under its own box, which alone are marked; the archived place stays in the list,
/// chosen and marked archived; nothing is written.
///
/// Proves: Decision 132 and INV-28 with P3: a create form refused under Name and Inside at once answers 422 with both problems, each under its box, and writes nothing.
#[tokio::test]
async fn a_form_refused_in_two_boxes_shows_both_and_writes_nothing() {
    let (app, mut sam) = household().await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    let before = rows(&app).await;
    let reply = sam
        .post(
            "/accounts/new?under=assets",
            &[("name", " "), ("inside", &old.to_string())],
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "status");
    for refusal in [
        AccountError::Name {
            refused: new_account(),
            error: NameError::Empty,
        },
        AccountError::ParentArchived {
            refused: new_account(),
            parent: String::from("Old savings"),
        },
    ] {
        assert!(
            reply.shows(&line_of(&refusal)),
            "the form does not say {refusal}:\n{}",
            reply.body
        );
    }
    assert_eq!(
        (
            invalid(&reply, "name"),
            invalid(&reply, "inside"),
            invalid(&reply, "owner")
        ),
        (true, true, false),
        "the boxes marked"
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{old}" selected>Old savings (archived)</option>"#
        )),
        "the archived place chosen is not kept:\n{}",
        reply.body
    );
    assert_no_message(&reply, "the refused form");
    assert_eq!(rows(&app).await, before, "the accounts after the refusal");
}

/// A crafted create under Assets inside Equity, inside a built-in account or inside a
/// category, or for a deactivated owner, is refused under its box with 422 and writes nothing,
/// the deactivated owner kept in the list, chosen and marked;
/// an owner sent with a category is not read, and the category is joint; a place sent with a
/// built-in account's change is not read, and the account keeps its place; an owner sent with
/// a category's change is not read, and nothing is written.
///
/// Proves: Web rule 12 with P3: inside set to Equity, to a built-in account or to an Expenses category under Assets, and a deactivated owner, answer 422 under their box; an owner sent to a category's form changes nothing.
#[tokio::test]
async fn crafted_fields_are_refused_or_not_read() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let equity = app.account("Equity").await;
    let expenses = app.account("Expenses").await;
    let opening = app.account("Equity:Opening Balances").await;
    let groceries = app.account("Expenses:Groceries").await;
    let sam_id = admin(&app).await;
    let robin = app.add_named_user("robin", "Robin").await;
    app.deactivate(robin.id).await;
    let before = rows(&app).await;
    for (what, inside) in [
        ("Equity", equity),
        ("a built-in account", opening),
        ("a category", groceries),
    ] {
        let reply = sam
            .post(
                "/accounts/new?under=assets",
                &[("name", "Crafted"), ("inside", &inside.to_string())],
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of a create inside {what}"
        );
        assert!(
            reply.shows(&line_of(&AccountError::PlaceNotListed {
                refused: new_account()
            })) && invalid(&reply, "inside"),
            "a create inside {what} is not refused under Inside:\n{}",
            reply.body
        );
    }
    let reply = sam
        .post(
            "/accounts/new?under=assets",
            &[("name", "Crafted"), ("owner", &robin.id.to_string())],
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a create for a deactivated owner"
    );
    assert!(
        reply.shows(&line_of(&AccountError::OwnerNotListed {
            refused: new_account()
        })) && invalid(&reply, "owner"),
        "a create for a deactivated owner is not refused under Owner:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{}" selected>Robin (deactivated)</option>"#,
            robin.id
        )),
        "the deactivated owner chosen is not kept, chosen and marked:\n{}",
        reply.body
    );
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");

    let reply = sam
        .post(
            "/accounts/new?under=expenses",
            &[("name", "Pets"), ("owner", &sam_id.to_string())],
        )
        .await;
    let pets = app.account("Expenses:Pets").await;
    assert_see_other(
        &reply,
        &format!("/accounts/{pets}"),
        "a category with an owner",
    );
    assert_eq!(
        row(&app, pets).await.owner_user_id,
        None,
        "the category's owner"
    );

    let reply = sam
        .post(
            &format!("/accounts/{opening}/edit"),
            &[
                ("name", "Start"),
                ("shown_name", "Opening Balances"),
                ("inside", &assets.to_string()),
                ("shown_inside", &equity.to_string()),
            ],
        )
        .await;
    assert_see_other(
        &reply,
        &format!("/accounts/{opening}"),
        "a built-in account's change with a place",
    );
    let renamed = row(&app, opening).await;
    assert_eq!(
        (renamed.name.as_str(), renamed.parent_id),
        ("Start", Some(equity)),
        "the built-in account after a change with a place"
    );

    let before = rows(&app).await;
    let reply = sam
        .post(
            &format!("/accounts/{groceries}/edit"),
            &[
                ("name", "Groceries"),
                ("shown_name", "Groceries"),
                ("inside", &expenses.to_string()),
                ("shown_inside", &expenses.to_string()),
                ("owner", &sam_id.to_string()),
                ("shown_owner", ""),
            ],
        )
        .await;
    assert_see_other(
        &reply,
        &format!("/accounts/{groceries}"),
        "a category's change with an owner",
    );
    assert_no_message(&reply, "a category's change with an owner");
    assert_eq!(rows(&app).await, before, "the accounts after it");
}

/// An account number no account has, a section's, one written with a sign or a leading zero,
/// one too large for 64 bits, a negative one, zero, one with letters, an account's own number
/// written with percent-escapes and an escape that is no UTF-8 get the page for an unknown
/// address at every account address, GET and POST, which never prints the number, a section's
/// change that changes nothing included; the list opened with a number in its query does not
/// print it; an `inside` that names no place leads to the address without it; a create with no
/// section or with Equity gets the page for an unknown address. Nothing is written.
///
/// Proves: Decisions 118 and 128 with P6: an unknown, root, signed, zero-led, too large or percent-escaped number at every account address answers the 404 page, and no such number from a path or a query is printed.
#[tokio::test]
async fn an_unknown_or_malformed_account_number_gets_the_page_for_an_unknown_address() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let assets = app.account("Assets").await;
    let before = rows(&app).await;
    let numbers = [
        String::from("987654"),
        assets.to_string(),
        format!("+{checking}"),
        format!("0{checking}"),
        String::from("99999999999999999999"),
        String::from("-1"),
        String::from("0"),
        format!("{checking}abc"),
        checking
            .to_string()
            .bytes()
            .map(|digit| format!("%{digit:02X}"))
            .collect::<String>(),
        String::from("%FF"),
    ];
    for number in &numbers {
        for (method, end) in [
            ("GET", ""),
            ("GET", "/edit"),
            ("GET", "/archive"),
            ("GET", "/unarchive"),
            ("POST", "/edit"),
            ("POST", "/archive"),
            ("POST", "/unarchive"),
        ] {
            let uri = format!("/accounts/{number}{end}");
            let what = format!("{method} {uri}");
            let reply = if method == "GET" {
                sam.get(&uri).await
            } else {
                sam.post(&uri, &[("name", "Crafted"), ("shown_name", "Checking")])
                    .await
            };
            assert_unknown(&reply, &what);
            assert!(
                !text_of(main_of(&reply.body)).contains(number.as_str()),
                "{what} prints the number:\n{}",
                reply.body
            );
        }
    }
    let uri = format!("/accounts/{assets}/edit");
    let reply = sam
        .post(&uri, &[("name", "Crafted"), ("shown_name", "Assets")])
        .await;
    assert_unknown(
        &reply,
        &format!("POST {uri} with the section's own name shown"),
    );
    let reply = sam
        .post(&uri, &[("name", "Assets"), ("shown_name", "Assets")])
        .await;
    assert_unknown(
        &reply,
        &format!("POST {uri} that changes nothing of the section"),
    );
    for uri in [
        "/accounts?archived=987654",
        "/accounts?archived=shown&inside=987654",
    ] {
        let reply = sam.get(uri).await;
        assert_eq!(reply.status, StatusCode::OK, "status of {uri}");
        assert!(
            !text_of(&reply.body).contains("987654"),
            "{uri} prints the number:\n{}",
            reply.body
        );
    }
    let reply = sam.get("/accounts/new?under=assets&inside=987654").await;
    assert_see_other(&reply, "/accounts/new?under=assets", "an unknown inside");
    let reply = sam.get("/accounts/new?inside=0123").await;
    assert_see_other(&reply, "/accounts/new", "a malformed inside without under");
    for uri in ["/accounts/new", "/accounts/new?under=equity"] {
        let reply = sam.post(uri, &[("name", "Crafted")]).await;
        assert_unknown(&reply, &format!("POST {uri}"));
    }
    assert_eq!(rows(&app).await, before, "the accounts after the requests");
}

/// The change form shows what is saved: for Checking its name, the list's line Assets (directly
/// under the section) and Joint, and sends them back as what it showed; a category has Name and Inside; a built-in
/// account and an archived one have the name alone, headed Change name; a section's address
/// gets the page for an unknown address.
///
/// Proves: Decision 134 with P4 and P12: GET edit shows three boxes for an account, two for a category, the name alone for a built-in and an archived account, and the 404 page for a section.
#[tokio::test]
async fn the_change_form_shows_what_is_saved() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let checking = app.account("Assets:Checking").await;
    let groceries = app.account("Expenses:Groceries").await;
    let opening = app.account("Equity:Opening Balances").await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;

    let reply = sam.get(&format!("/accounts/{checking}/edit")).await;
    assert_eq!(reply.status, StatusCode::OK, "status of the change form");
    assert_security_headers(&reply, "the change form");
    assert!(
        reply.shows("Change account"),
        "the heading:\n{}",
        reply.body
    );
    assert_eq!(value_of(&reply, "name"), "Checking", "the name box");
    for (field, expected) in [
        ("shown_name", String::from("Checking")),
        ("shown_inside", assets.to_string()),
        ("shown_owner", String::new()),
    ] {
        assert_eq!(value_of(&reply, field), expected, "the hidden {field}");
    }
    let main = main_of(&reply.body);
    assert!(
        main.contains(&format!(
            r#"<option value="{assets}" selected>Assets</option>"#
        )) && main.contains(r#"<option value="" selected>Joint</option>"#),
        "the change form does not show the place and the owner saved:\n{main}"
    );

    for (id, heading, boxes) in [
        (groceries, "Change category", ["name", "inside"].as_slice()),
        (opening, "Change name", ["name"].as_slice()),
        (old, "Change name", ["name"].as_slice()),
    ] {
        let reply = sam.get(&format!("/accounts/{id}/edit")).await;
        assert_eq!(reply.status, StatusCode::OK, "status of the form of {id}");
        assert!(reply.shows(heading), "the heading of {id}:\n{}", reply.body);
        let main = main_of(&reply.body);
        for name in ["name", "inside", "owner"] {
            assert_eq!(
                main.contains(&format!(r#"name="{name}""#)),
                boxes.contains(&name),
                "the box {name} on the form of {id}"
            );
        }
    }
    assert_unknown(
        &sam.get(&format!("/accounts/{assets}/edit")).await,
        "a section's change form",
    );
}

/// A change of the name alone, sent while another save gave the account to Alex, is one write
/// of the name, keeps Alex as its owner and leads to the account's page, which says once that
/// it was changed; a change that changes nothing writes nothing and leads to the page with no
/// message; a change of the owner alone then gives the account to Sam.
///
/// Proves: Decisions 134 and 137 with INV-28: a change of some boxes is one write and a 303 with its message; one that changes nothing writes nothing and sets no message.
#[tokio::test]
async fn a_change_saves_only_the_changed_boxes_and_says_so_once() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let checking = app.account("Assets:Checking").await;
    let alex = app.add_named_user("alex", "Alex").await;
    let edit = format!("/accounts/{checking}/edit");
    let page = format!("/accounts/{checking}");

    let mut sent = fields(&sam.get(&edit).await);
    give(&app, checking, Some(alex.id)).await;
    app.clock.advance(60);
    set(&mut sent, "name", "Everyday");
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_see_other(&reply, &page, "the change of the name");
    assert_eq!(
        reply.message_cookie().map(|(value, _)| value),
        Some(format!("account-changed.{checking}")),
        "the one-time message of the change"
    );
    let changed = row(&app, checking).await;
    assert_eq!(
        (
            changed.name.as_str(),
            changed.parent_id,
            changed.owner_user_id
        ),
        ("Everyday", Some(assets), Some(alex.id)),
        "the account after the change of its name"
    );
    assert_eq!(changed.updated_at, app.clock.now(), "when it was changed");
    let shown = sam.get(&page).await;
    assert_eq!(
        shown.notices(),
        [(
            String::from("status"),
            Notice::AccountChanged {
                name: String::from("Everyday")
            }
            .to_string()
        )],
        "the page after the change"
    );
    assert!(
        sam.get(&page).await.notices().is_empty(),
        "the page says it again"
    );

    let before = rows(&app).await;
    app.clock.advance(60);
    let sent = fields(&sam.get(&edit).await);
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_see_other(&reply, &page, "a change of nothing");
    assert_no_message(&reply, "a change of nothing");
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after a change of nothing"
    );

    let sam_id = admin(&app).await;
    let mut sent = fields(&sam.get(&edit).await);
    set(&mut sent, "owner", &sam_id.to_string());
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_see_other(&reply, &page, "the change of the owner");
    assert_eq!(
        reply.message_cookie().map(|(value, _)| value),
        Some(format!("account-changed.{checking}")),
        "the one-time message of the change of the owner"
    );
    let changed = row(&app, checking).await;
    assert_eq!(
        (changed.name.as_str(), changed.owner_user_id),
        ("Everyday", Some(sam_id)),
        "the account after the change of its owner"
    );
}

/// A rename sent after another save renamed the account answers 409 with the clash's
/// sentence, what is saved in the name alone, the person's name in its box and what is saved
/// sent back as what the form showed; nothing is written. Save mine then saves the person's
/// name.
///
/// Proves: Decision 134 and INV-28 with P2: a clash answers 409 with the clashing boxes only under Saved now, nothing written; Save mine then saves from what is saved.
#[tokio::test]
async fn a_clashing_change_answers_409_with_what_is_saved() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let edit = format!("/accounts/{checking}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    rename(&app, checking, "Main").await;
    set(&mut sent, "name", "Daily");
    let before = rows(&app).await;
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the clash:\n{}",
        reply.body
    );
    assert_no_message(&reply, "the clash");
    assert_eq!(rows(&app).await, before, "the accounts after the clash");
    assert!(
        reply.shows("Not saved. Its name was changed while you were working."),
        "the clash's sentence:\n{}",
        reply.body
    );
    let main = main_of(&reply.body);
    assert!(
        main.contains("<dt>Name</dt><dd>Main</dd>")
            && !main.contains("<dt>Inside</dt>")
            && !main.contains("<dt>Owner</dt>"),
        "Saved now does not hold the name alone:\n{main}"
    );
    assert_eq!(value_of(&reply, "name"), "Daily", "the person's name");
    assert_eq!(
        value_of(&reply, "shown_name"),
        "Main",
        "what is saved, sent back"
    );

    let mine = sam.post(&edit, &pairs(&fields(&reply))).await;
    assert_see_other(&mine, &format!("/accounts/{checking}"), "Save mine");
    assert_eq!(
        row(&app, checking).await.name,
        "Daily",
        "the name after Save mine"
    );
}

/// Another save renamed Checking, gave it to Alex and moved it inside Savings; this save
/// renamed it alone. The clash page holds the person's name, Alex as the owner and Savings as
/// the place, and Save mine writes the name alone: Alex stays the owner and Savings the place.
/// A clash on the owner after another rename holds the name saved now, and Save mine keeps it.
/// A clash on the owner of an account another save also archived names the owner saved now
/// under Saved now, under the heading Change account, its archived mark and its three boxes.
/// Another save renamed Coin, gave it to Alex, moved it inside Tin and archived both; this save
/// changed the name and the owner. The clash page keeps archived Tin chosen in Inside, and
/// once both are unarchived, Save mine leaves Coin where it was.
///
/// Proves: Decision 134 with P2: the other save changed name and owner, this save the name alone; after Save mine the owner is still the other save's.
#[tokio::test]
async fn save_mine_writes_only_the_persons_own_boxes() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let savings = app.account("Assets:Savings").await;
    let alex = app.add_named_user("alex", "Alex").await;
    let edit = format!("/accounts/{checking}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    rename(&app, checking, "Main").await;
    give(&app, checking, Some(alex.id)).await;
    move_into(&app, checking, savings).await;
    set(&mut sent, "name", "Daily");
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the clash:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{}" selected>Alex</option>"#,
            alex.id
        )),
        "the clash page does not hold the owner saved now:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{savings}" selected>Savings</option>"#
        )),
        "the clash page does not hold the place saved now:\n{}",
        reply.body
    );
    assert_eq!(
        value_of(&reply, "shown_owner"),
        alex.id.to_string(),
        "the owner saved now, sent back"
    );
    let mine = sam.post(&edit, &pairs(&fields(&reply))).await;
    assert_see_other(&mine, &format!("/accounts/{checking}"), "Save mine");
    let saved = row(&app, checking).await;
    assert_eq!(
        (saved.name.as_str(), saved.owner_user_id, saved.parent_id),
        ("Daily", Some(alex.id), Some(savings)),
        "the account after Save mine"
    );

    let sam_id = admin(&app).await;
    let mut sent = fields(&sam.get(&edit).await);
    rename(&app, checking, "Everyday").await;
    give(&app, checking, None).await;
    set(&mut sent, "owner", &sam_id.to_string());
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the clash on the owner:\n{}",
        reply.body
    );
    assert_eq!(
        value_of(&reply, "name"),
        "Everyday",
        "the clash page does not hold the name saved now"
    );
    let mine = sam.post(&edit, &pairs(&fields(&reply))).await;
    assert_see_other(
        &mine,
        &format!("/accounts/{checking}"),
        "Save mine of the owner",
    );
    let saved = row(&app, checking).await;
    assert_eq!(
        (saved.name.as_str(), saved.owner_user_id),
        ("Everyday", Some(sam_id)),
        "the account after Save mine of the owner"
    );

    let drawer = app.add_account("Assets", "Drawer", None).await;
    let drawer_edit = format!("/accounts/{drawer}/edit");
    let mut sent = fields(&sam.get(&drawer_edit).await);
    give(&app, drawer, Some(alex.id)).await;
    archive(&app, drawer).await;
    set(&mut sent, "owner", &sam_id.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&drawer_edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the clash on the owner of an account archived meanwhile:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains("<dt>Owner</dt><dd>Alex</dd>"),
        "Saved now does not name the owner saved now:\n{}",
        reply.body
    );
    assert_eq!(rows(&app).await, before, "the accounts after the clash");
    let main = main_of(&reply.body);
    assert!(
        main.contains("<h1>Change account</h1>")
            && main.contains(r#"<small class="tag">archived</small>"#)
            && reply.shows("Saved now"),
        "the clash page of an account archived meanwhile lacks its heading, its archived mark or Saved now:\n{main}"
    );
    for name in ["name", "inside", "owner"] {
        assert!(
            !control(main, name).is_empty(),
            "the clash page of an account archived meanwhile lacks its {name} box"
        );
    }

    let tin = app.add_account("Assets", "Tin", None).await;
    app.add_account("Assets", "Pot", None).await;
    let coin = app.add_account("Assets:Pot", "Coin", None).await;
    let coin_edit = format!("/accounts/{coin}/edit");
    let mut sent = fields(&sam.get(&coin_edit).await);
    rename(&app, coin, "Coins").await;
    give(&app, coin, Some(alex.id)).await;
    move_into(&app, coin, tin).await;
    archive(&app, coin).await;
    archive(&app, tin).await;
    set(&mut sent, "name", "Coin jar");
    set(&mut sent, "owner", &sam_id.to_string());
    let reply = sam.post(&coin_edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the clash on the name and the owner of an account archived inside an archived one:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{tin}" selected>Tin (archived)</option>"#
        )),
        "the clash page does not keep the archived place that holds the account, chosen:\n{}",
        reply.body
    );
    unarchive(&app, tin).await;
    unarchive(&app, coin).await;
    let mine = sam.post(&coin_edit, &pairs(&fields(&reply))).await;
    assert_see_other(
        &mine,
        &format!("/accounts/{coin}"),
        "Save mine after both were unarchived",
    );
    let saved = row(&app, coin).await;
    assert_eq!(
        (saved.name.as_str(), saved.owner_user_id, saved.parent_id),
        ("Coin jar", Some(sam_id), Some(tin)),
        "the account after Save mine: it stays where it was"
    );
}

/// A change refused for a colon in the name and for an archived place answers 422 with the
/// line at the top and each sentence under its box, the two boxes alone marked, what was
/// typed kept, the archived place chosen and marked, and the values the form showed sent back
/// as they were sent; nothing is written. A move into a place that went inside the account
/// meanwhile comes back with that place kept and chosen, so the form sent again as it came
/// back is refused again and moves nothing.
///
/// Proves: Decisions 134 and 136 with INV-28 and P2: a refused change shows each problem under its box with 422, carries the shown values the request sent, and writes nothing.
#[tokio::test]
async fn a_refused_change_answers_422_with_the_form_as_typed() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let checking = app.account("Assets:Checking").await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    let edit = format!("/accounts/{checking}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    set(&mut sent, "name", "Checking: joint");
    set(&mut sent, "inside", &old.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status:\n{}",
        reply.body
    );
    assert_no_message(&reply, "the refused change");
    assert_eq!(rows(&app).await, before, "the accounts after the refusal");
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            Refusal::BoxesNeedAChange {
                not_done: NotDone::Saved,
                boxes: 2
            }
            .to_string()
        )],
        "the line at the top"
    );
    for refusal in [
        AccountError::Name {
            refused: refused_on("Checking", Action::Renamed),
            error: NameError::Colon,
        },
        AccountError::ParentArchived {
            refused: refused_on("Checking", Action::Moved),
            parent: String::from("Old savings"),
        },
    ] {
        assert!(
            reply.shows(&line_of(&refusal)),
            "the refused change does not say {refusal}:\n{}",
            reply.body
        );
    }
    assert_eq!(
        (
            invalid(&reply, "name"),
            invalid(&reply, "inside"),
            invalid(&reply, "owner")
        ),
        (true, true, false),
        "the boxes marked"
    );
    assert_eq!(value_of(&reply, "name"), "Checking: joint", "the name kept");
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{old}" selected>Old savings (archived)</option>"#
        )),
        "the archived place chosen is not kept:\n{}",
        reply.body
    );
    for (field, expected) in [
        ("shown_name", String::from("Checking")),
        ("shown_inside", assets.to_string()),
        ("shown_owner", String::new()),
    ] {
        assert_eq!(value_of(&reply, field), expected, "the hidden {field}");
    }

    let savings = app.account("Assets:Savings").await;
    let cash = app.account("Assets:Cash").await;
    let savings_edit = format!("/accounts/{savings}/edit");
    let mut sent = fields(&sam.get(&savings_edit).await);
    move_into(&app, cash, savings).await;
    set(&mut sent, "inside", &cash.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&savings_edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a move into a place that went inside it:\n{}",
        reply.body
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<option value="{cash}" selected>Savings › Cash</option>"#
        )),
        "the place chosen is not kept:\n{}",
        reply.body
    );
    let again = sam.post(&savings_edit, &pairs(&fields(&reply))).await;
    assert_eq!(
        again.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of the returned form sent again as it came back:\n{}",
        again.body
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the form was sent again"
    );
}

/// A rename refused for its name after another save gave the account to Alex comes back with
/// the owner the person saw, Joint, and the owner the form showed; corrected and sent again,
/// it saves the name and Alex stays the owner, as the first send would have left it. A
/// name-only form shown while the account was archived, sent after another window unarchived
/// it and refused for its name, comes back with what is saved in the boxes it did not carry,
/// in the boxes and as what they showed; mended and sent again, it writes the name alone.
///
/// Proves: Decision 134 with P2: a save refused for its name after another save changed the owner, corrected and sent again, keeps the other save's owner and meets the clash rule as the first send would have.
#[tokio::test]
async fn a_refused_change_sent_again_does_not_undo_another_save() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let alex = app.add_named_user("alex", "Alex").await;
    let edit = format!("/accounts/{checking}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    give(&app, checking, Some(alex.id)).await;
    set(&mut sent, "name", "Bad: name");
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of the refused rename:\n{}",
        reply.body
    );
    assert_eq!(
        value_of(&reply, "shown_owner"),
        "",
        "the owner the form showed, sent back"
    );
    let mut again = fields(&reply);
    set(&mut again, "name", "Daily");
    let reply = sam.post(&edit, &pairs(&again)).await;
    assert_see_other(
        &reply,
        &format!("/accounts/{checking}"),
        "the corrected rename",
    );
    let saved = row(&app, checking).await;
    assert_eq!(
        (saved.name.as_str(), saved.owner_user_id),
        ("Daily", Some(alex.id)),
        "the account after the corrected rename"
    );

    let savings = app.account("Assets:Savings").await;
    let spare = app
        .add_account("Assets:Savings", "Spare", Some(alex.id))
        .await;
    archive(&app, spare).await;
    let spare_edit = format!("/accounts/{spare}/edit");
    let mut sent = fields(&sam.get(&spare_edit).await);
    unarchive(&app, spare).await;
    set(&mut sent, "name", "Bad: spare");
    let reply = sam.post(&spare_edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of the name-only form refused after the unarchive:\n{}",
        reply.body
    );
    let main = main_of(&reply.body);
    assert!(
        main.contains(&format!(
            r#"<option value="{savings}" selected>Savings</option>"#
        )) && main.contains(&format!(
            r#"<option value="{}" selected>Alex</option>"#,
            alex.id
        )),
        "the boxes the name-only form did not carry do not hold what is saved:\n{main}"
    );
    for (field, expected) in [
        ("shown_inside", savings.to_string()),
        ("shown_owner", alex.id.to_string()),
    ] {
        assert_eq!(
            value_of(&reply, field),
            expected,
            "the hidden {field} of a box the request did not carry"
        );
    }
    let mut again = fields(&reply);
    set(&mut again, "name", "Spare jar");
    let reply = sam.post(&spare_edit, &pairs(&again)).await;
    assert_see_other(
        &reply,
        &format!("/accounts/{spare}"),
        "the mended name-only form",
    );
    let saved = row(&app, spare).await;
    assert_eq!(
        (saved.name.as_str(), saved.parent_id, saved.owner_user_id),
        ("Spare jar", Some(savings), Some(alex.id)),
        "the account after the mended name-only form: the name alone written"
    );
}

/// A full change form of Old savings, saved with another place after another save archived
/// the account, answers 422 with the name-only form and the sentence at the top; nothing is
/// written. Its name alone is then saved from that form, and the account stays archived where
/// it was. A change of owner from a full form after the archive is refused the same way. A move
/// sent after another save moved and archived the account clashes: the clash page holds the
/// place chosen beside the place saved now, and Save mine is then refused at the top.
///
/// Proves: Decision 134 with P4: a full form saved after another save archived the account answers 422 with the name-only form and the message at the top, nothing written; its name alone is then saved.
#[tokio::test]
async fn an_archived_account_takes_a_new_name_alone() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let savings = app.account("Assets:Savings").await;
    let old = app.add_account("Assets", "Old savings", None).await;
    let edit = format!("/accounts/{old}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    archive(&app, old).await;
    set(&mut sent, "inside", &savings.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status:\n{}",
        reply.body
    );
    assert_no_message(&reply, "the refused move");
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refused move"
    );
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            AccountError::ArchivedMeanwhile { kind: Kind::Asset }.to_string()
        )],
        "the sentence at the top"
    );
    let main = main_of(&reply.body);
    assert!(
        main.contains(r#"name="name""#)
            && !main.contains(r#"name="inside""#)
            && !main.contains(r#"name="owner""#),
        "the form is not the name-only form:\n{main}"
    );

    let mut again = fields(&reply);
    set(&mut again, "name", "Older savings");
    let reply = sam.post(&edit, &pairs(&again)).await;
    assert_see_other(&reply, &format!("/accounts/{old}"), "the rename");
    let renamed = row(&app, old).await;
    assert_eq!(
        (renamed.name.as_str(), renamed.parent_id),
        ("Older savings", Some(assets)),
        "the archived account after its rename"
    );
    assert!(
        renamed.archived_at.is_some(),
        "the account is still archived"
    );

    let sam_id = admin(&app).await;
    let drawer = app.add_account("Assets", "Drawer", None).await;
    let drawer_edit = format!("/accounts/{drawer}/edit");
    let mut sent = fields(&sam.get(&drawer_edit).await);
    archive(&app, drawer).await;
    set(&mut sent, "owner", &sam_id.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&drawer_edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a change of owner after the archive:\n{}",
        reply.body
    );
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            AccountError::ArchivedMeanwhile { kind: Kind::Asset }.to_string()
        )],
        "the sentence at the top of a change of owner after the archive"
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refused owner"
    );

    let checking = app.account("Assets:Checking").await;
    let shelf = app.add_account("Assets", "Shelf", None).await;
    let shelf_edit = format!("/accounts/{shelf}/edit");
    let mut sent = fields(&sam.get(&shelf_edit).await);
    move_into(&app, shelf, savings).await;
    archive(&app, shelf).await;
    set(&mut sent, "inside", &checking.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&shelf_edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of a move after another move and the archive:\n{}",
        reply.body
    );
    let main = main_of(&reply.body);
    assert!(
        main.contains(&format!(
            r#"<option value="{checking}" selected>Checking</option>"#
        )) && main.contains("<dt>Inside</dt><dd>Savings</dd>"),
        "the clash page does not hold the place chosen beside the place saved now:\n{main}"
    );
    let mine = sam.post(&shelf_edit, &pairs(&fields(&reply))).await;
    assert_eq!(
        mine.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of Save mine of a move of an archived account:\n{}",
        mine.body
    );
    assert_eq!(
        mine.notices(),
        [(
            String::from("alert"),
            AccountError::ArchivedMeanwhile { kind: Kind::Asset }.to_string()
        )],
        "the sentence at the top of Save mine"
    );
    assert_no_message(&mine, "Save mine of a move of an archived account");
    assert_eq!(rows(&app).await, before, "the accounts after Save mine");
}

/// GET of Archive shows the confirmation and changes nothing, and so does GET of Unarchive of
/// an archived account, each button posting to its own address; GET of Unarchive of an account that is not archived, and of Archive of
/// one that is, lead to its page. A section and a built-in account have neither address, GET
/// or POST: the page for an unknown address, nothing written.
///
/// Proves: Decision 135 with P6: GET of archive and unarchive shows the confirmation and changes nothing; one with nothing to do is a 303 to the page; a section or a built-in account gets the 404 page, GET and POST.
#[tokio::test]
async fn archive_and_unarchive_ask_first() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let opening = app.account("Equity:Opening Balances").await;
    let old = app.add_account("Assets", "Old savings", None).await;
    let page = format!("/accounts/{old}");
    let before = rows(&app).await;
    let reply = sam.get(&format!("{page}/archive")).await;
    assert_eq!(reply.status, StatusCode::OK, "status of the confirmation");
    assert!(
        reply.shows("Archive Old savings?")
            && main_of(&reply.body).contains(&format!(r#"action="{page}/archive""#)),
        "the confirmation of Archive:\n{}",
        reply.body
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the confirmation"
    );
    assert_see_other(
        &sam.get(&format!("{page}/unarchive")).await,
        &page,
        "the confirmation of Unarchive of an account not archived",
    );

    archive(&app, old).await;
    assert_see_other(
        &sam.get(&format!("{page}/archive")).await,
        &page,
        "the confirmation of Archive of an archived account",
    );
    let reply = sam.get(&format!("{page}/unarchive")).await;
    assert_eq!(reply.status, StatusCode::OK, "status of the confirmation");
    assert!(
        reply.shows("Unarchive Old savings?")
            && main_of(&reply.body).contains(&format!(r#"action="{page}/unarchive""#))
            && !main_of(&reply.body).contains(&format!(r#"action="{page}/archive""#)),
        "the confirmation of Unarchive:\n{}",
        reply.body
    );

    let before = rows(&app).await;
    for id in [assets, opening] {
        for action in ["archive", "unarchive"] {
            let uri = format!("/accounts/{id}/{action}");
            assert_unknown(&sam.get(&uri).await, &format!("GET {uri}"));
            assert_unknown(&sam.post(&uri, &[]).await, &format!("POST {uri}"));
        }
    }
    assert_eq!(rows(&app).await, before, "the accounts after the requests");
}

/// POST of Archive archives Old savings in one write and leads to its page, which says once
/// that it was archived; a second Archive finds nothing to do and leads to the page with no
/// message and nothing written; Unarchive then does the same the other way.
///
/// Proves: Decisions 135 and 137 with INV-12, INV-28 and P6: POST archives or unarchives in one write with its message; a repeat finds nothing to do, a 303 to the page with no message cookie.
#[tokio::test]
async fn archive_and_unarchive_act_and_a_second_counts_as_done() {
    let (app, mut sam) = household().await;
    let old = app.add_account("Assets", "Old savings", None).await;
    let page = format!("/accounts/{old}");
    for (action, archived, notice) in [
        (
            "archive",
            true,
            Notice::AccountArchived {
                name: String::from("Old savings"),
            },
        ),
        (
            "unarchive",
            false,
            Notice::AccountUnarchived {
                name: String::from("Old savings"),
            },
        ),
    ] {
        app.clock.advance(60);
        let reply = sam.post(&format!("{page}/{action}"), &[]).await;
        assert_see_other(&reply, &page, action);
        assert_eq!(
            reply.message_cookie().map(|(value, _)| value),
            Some(format!("account-{action}d.{old}")),
            "the one-time message of {action}"
        );
        let saved = row(&app, old).await;
        assert_eq!(
            saved.archived_at.is_some(),
            archived,
            "archived after {action}"
        );
        assert_eq!(saved.updated_at, app.clock.now(), "when {action} was done");
        let shown = sam.get(&page).await;
        assert_eq!(
            shown.notices(),
            [(String::from("status"), notice.to_string())],
            "the page after {action}"
        );

        let before = rows(&app).await;
        app.clock.advance(60);
        let reply = sam.post(&format!("{page}/{action}"), &[]).await;
        assert_see_other(&reply, &page, &format!("a second {action}"));
        assert_no_message(&reply, &format!("a second {action}"));
        assert_eq!(
            rows(&app).await,
            before,
            "the accounts after a second {action}"
        );
    }
}

/// Each account form, posted from another site, is refused with 403 and writes nothing; the
/// same requests from Nage's own pages are accepted.
///
/// Proves: Decision 110 and INV-28: every account POST from another origin is refused with 403 and leaves no row, beside a control the route accepts.
#[tokio::test]
async fn every_account_form_is_refused_from_another_site() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let spare = app.add_account("Assets", "Spare", None).await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    let posts: [(String, Vec<(&str, &str)>); 4] = [
        (
            String::from("/accounts/new?under=assets"),
            vec![("name", "Crafted")],
        ),
        (
            format!("/accounts/{checking}/edit"),
            vec![("name", "Renamed"), ("shown_name", "Checking")],
        ),
        (format!("/accounts/{spare}/archive"), Vec::new()),
        (format!("/accounts/{old}/unarchive"), Vec::new()),
    ];
    let before = rows(&app).await;
    for (uri, form) in &posts {
        let reply = sam
            .send(Req::form(uri, form).header("origin", "https://elsewhere.example"))
            .await;
        assert_eq!(
            reply.status,
            StatusCode::FORBIDDEN,
            "status of POST {uri} from another site"
        );
        assert!(
            reply.shows(&Refusal::CrossSite.to_string()),
            "POST {uri} from another site is not the 403 page:\n{}",
            reply.body
        );
        assert_no_message(&reply, &format!("POST {uri} from another site"));
    }
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");
    for (uri, form) in &posts {
        let reply = sam.post(uri, form).await;
        assert_eq!(
            reply.status,
            StatusCode::SEE_OTHER,
            "status of POST {uri} from Nage's own page:\n{}",
            reply.body
        );
    }
    assert_ne!(
        rows(&app).await,
        before,
        "the accounts after the accepted posts"
    );
}

/// With the writer held and a short queue, each of the four account forms answers 503 with
/// `Retry-After: 5` and the busy page, sets no cookie and writes nothing.
///
/// Proves: INV-28 and SPEC 5.4 with P12: with the writer held, each of the four account POST routes answers 503, changes no row and sets no message cookie.
#[tokio::test]
async fn every_account_save_answers_busy_and_leaves_no_trace() {
    let app = App::start_with(Options {
        storage: Some(StorageOptions {
            write_queue: Duration::from_millis(100),
            ..StorageOptions::default()
        }),
        ..Options::default()
    })
    .await;
    app.set_up_as(true).await;
    let mut sam = app.signed_in(ADMIN, PASSWORD).await;
    let checking = app.account("Assets:Checking").await;
    let spare = app.add_account("Assets", "Spare", None).await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    let posts: [(String, Vec<(&str, &str)>); 4] = [
        (
            String::from("/accounts/new?under=assets"),
            vec![("name", "Crafted")],
        ),
        (
            format!("/accounts/{checking}/edit"),
            vec![("name", "Renamed"), ("shown_name", "Checking")],
        ),
        (format!("/accounts/{spare}/archive"), Vec::new()),
        (format!("/accounts/{old}/unarchive"), Vec::new()),
    ];
    let before = rows(&app).await;
    let held = app.write().await;
    let mut replies = Vec::new();
    for (uri, form) in &posts {
        replies.push((uri, sam.post(uri, form).await));
    }
    drop(held);
    for (uri, reply) in &replies {
        assert_eq!(
            reply.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "status of POST {uri} while the writer is held:\n{}",
            reply.body
        );
        assert_eq!(
            reply.header("retry-after"),
            Some("5"),
            "Retry-After of {uri}"
        );
        assert!(
            reply.shows("Nage is busy"),
            "POST {uri} is not the busy page:\n{}",
            reply.body
        );
        assert!(
            reply.set_cookies().is_empty(),
            "POST {uri} sets a cookie: {:?}",
            reply.set_cookies()
        );
    }
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the busy posts"
    );
}

/// A book with no account under Assets and Liabilities shows Add an account on the home page,
/// a form that asks the choice page with an empty query; once its only account there is
/// archived, the home page says so and links to the list with the archived accounts shown.
///
/// Proves: Decision 137 with P8 and P12: a book with no accounts shows Add an account, leading to the choice page; one whose accounts are all archived says so, its link leading to the list with them shown.
#[tokio::test]
async fn the_home_page_leads_to_the_accounts_from_its_empty_states() {
    let app = App::start().await;
    app.set_up_as(false).await;
    let mut sam = app.signed_in(ADMIN, PASSWORD).await;
    let home = sam.get("/").await;
    let main = main_of(&home.body);
    assert!(
        main.contains(r#"<form method="get" action="/accounts/new">"#)
            && main.contains(r#"<button type="submit">Add an account</button>"#),
        "the empty home page does not offer Add an account:\n{main}"
    );
    let what = sam.get("/accounts/new?").await;
    assert_eq!(what.status, StatusCode::OK, "status of the choice page");
    assert!(
        what.shows("What do you want to add?"),
        "Add an account does not lead to the choice page:\n{}",
        what.body
    );

    let cash = app.add_account("Assets", "Cash", None).await;
    archive(&app, cash).await;
    let home = sam.get("/").await;
    assert!(
        home.shows("Every account under Assets and Liabilities is archived")
            && main_of(&home.body)
                .contains(r#"<a href="/accounts?archived=shown">See the accounts</a>"#),
        "the home page does not lead to the archived accounts:\n{}",
        home.body
    );
    let list = sam.get("/accounts?archived=shown").await;
    assert_eq!(list.status, StatusCode::OK, "status of the list");
    assert!(
        main_of(&list.body).contains(">Cash<") && list.shows("Hide archived"),
        "the list does not show the archived account:\n{}",
        list.body
    );
}

/// A POST whose body is no form, sent with content types a form never has.
fn no_form(uri: &str, content_type: &str) -> Req {
    Req::new("POST", uri)
        .header("origin", common::app::ORIGIN)
        .header("content-type", content_type)
        .body(b"{\"name\":\"x\"}".to_vec())
}

/// POST of the change form with an unknown or malformed number, or a section's, and a body that
/// is not a form answers the page for an unknown address, the address judged before the body is
/// answered, never a bare 415.
///
/// Proves: Decision 148 with 128, leftover N1: POST edit with an unknown or malformed number and a body that is not a form answers the page for an unknown address, not a bare 415; the assertion's message carries the stub.
#[tokio::test]
async fn an_unknown_number_of_a_change_is_judged_before_its_body() {
    let (app, mut sam) = household().await;
    let section = app.account("Assets").await.to_string();
    for segment in ["987654", "abc", "012", "%31", "-1", section.as_str()] {
        for content_type in ["text/plain", "application/json"] {
            let uri = format!("/accounts/{segment}/edit");
            let reply = sam.send(no_form(&uri, content_type)).await;
            assert_eq!(
                reply.status,
                StatusCode::NOT_FOUND,
                "web: the address is judged before the body: POST {uri} as {content_type}:\n{}",
                reply.body
            );
            assert!(
                reply.shows(&Refusal::NotFound.to_string()),
                "web: the address is judged before the body: POST {uri} is not the page for an unknown address:\n{}",
                reply.body
            );
        }
    }
}

/// POST of the create form with a missing or unknown section and a body that is not a form
/// answers the page for an unknown address, the section judged before the body is read.
///
/// Proves: Decision 148 with 128 and the pause's P7, N1's mistake met on POST new: a missing or unknown section with a body that is not a form answers the page for an unknown address, not a bare 415; the assertion's message carries the stub.
#[tokio::test]
async fn a_missing_or_unknown_section_of_a_create_is_judged_before_its_body() {
    let (_app, mut sam) = household().await;
    for uri in [
        "/accounts/new",
        "/accounts/new?",
        "/accounts/new?under=equity",
        "/accounts/new?under=Assets",
        "/accounts/new?under=",
        "/accounts/new?inside=12",
    ] {
        for content_type in ["text/plain", "application/json"] {
            let reply = sam.send(no_form(uri, content_type)).await;
            assert_eq!(
                reply.status,
                StatusCode::NOT_FOUND,
                "web: the address is judged before the body: POST {uri} as {content_type}:\n{}",
                reply.body
            );
            assert!(
                reply.shows(&Refusal::NotFound.to_string()),
                "web: the address is judged before the body: POST {uri} is not the page for an unknown address:\n{}",
                reply.body
            );
        }
    }
}

/// The value of the hidden field `name` in the main content of `reply`, when it has one.
fn hidden(reply: &Reply, name: &str) -> Option<String> {
    fields(reply)
        .into_iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value)
}

/// A name-only change form, shown while the account was archived and sent after another window
/// unarchived it and moved it inside another account, is refused for its name; the returned
/// form, which now has Inside and Owner, carries what is saved now as the shown values of those
/// two boxes, which the request did not carry.
///
/// Proves: Decision 148 with 134, leftover N2: after the other window also moved the account, a returned 422 of a name-only send carries what is saved now as the shown values of the boxes it did not carry; red against the scaffold's planted N2.
#[tokio::test]
async fn a_returned_form_sends_what_is_saved_for_the_boxes_it_did_not_carry() {
    let (app, mut sam) = household().await;
    let main = app.add_account("Assets", "Main", None).await;
    let tin = app.add_account("Assets", "Tin", None).await;
    archive(&app, main).await;
    let form = sam.get(&format!("/accounts/{main}/edit")).await;
    assert_eq!(form.status, StatusCode::OK, "status of the name-only form");
    let mut sent = fields(&form);
    assert!(
        sent.iter()
            .all(|(name, _)| name != "inside" && name != "owner"),
        "the archived account's form is not name-only: {sent:?}"
    );
    unarchive(&app, main).await;
    move_into(&app, main, tin).await;
    set(&mut sent, "name", "");
    let reply = sam
        .post(&format!("/accounts/{main}/edit"), &pairs(&sent))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of the refused name-only send:\n{}",
        reply.body
    );
    assert_eq!(
        (
            hidden(&reply, "shown_inside"),
            hidden(&reply, "shown_owner")
        ),
        (Some(tin.to_string()), Some(String::new())),
        "web: a returned form sends what is saved for the boxes it did not carry:\n{}",
        reply.body
    );
    assert_eq!(row(&app, main).await.parent_id, Some(tin), "Main's place");
}

/// The start tag and text of the option of value `value` in the list called `list` of the
/// main content of `reply`, when the list offers it.
fn option(reply: &Reply, list: &str, value: &str) -> Option<String> {
    let main = main_of(&reply.body);
    let start = main
        .find(&format!(r#"<select name="{list}""#))
        .or_else(|| {
            main.find(&format!(r#"name="{list}""#))
                .and_then(|at| main[..at].rfind("<select"))
        })?;
    let end = main[start..].find("</select>")? + start;
    main[start..end]
        .split("<option")
        .skip(1)
        .find(|option| option.starts_with(&format!(r#" value="{value}""#)))
        .map(|option| {
            option
                .split("</option>")
                .next()
                .unwrap_or_default()
                .to_owned()
        })
}

/// A clash on the name of a change whose Inside was set to a place archived meanwhile keeps
/// that place chosen in its list, marked archived; one whose Owner was set to a user deactivated
/// meanwhile keeps that owner chosen, marked deactivated.
///
/// Proves: Decision 148 with 134, leftover N3 and the pause's P7: a clash on the name whose Inside was set to a place archived meanwhile keeps that place chosen in its list, marked archived, and one whose Owner was set to a user deactivated meanwhile keeps that owner chosen, marked; both halves asserted; red against the scaffold's planted N3.
#[tokio::test]
async fn a_clash_keeps_a_chosen_place_and_owner_the_lists_no_longer_offer() {
    let (app, mut sam) = household().await;
    let main = app.add_account("Assets", "Main", None).await;
    let jar = app.add_account("Assets", "Jar", None).await;
    let form = sam.get(&format!("/accounts/{main}/edit")).await;
    let mut sent = fields(&form);
    set(&mut sent, "name", "Main two");
    set(&mut sent, "inside", &jar.to_string());
    rename(&app, main, "Main one").await;
    archive(&app, jar).await;
    let reply = sam
        .post(&format!("/accounts/{main}/edit"), &pairs(&sent))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the clash on the name:\n{}",
        reply.body
    );
    let place = option(&reply, "inside", &jar.to_string());
    assert!(
        place
            .as_deref()
            .is_some_and(|option| option.contains(" selected") && option.contains("archived")),
        "web: the clash page keeps the place and the owner chosen: the place Jar is {place:?}:\n{}",
        reply.body
    );

    let alex = app.add_named_user("alex", "Alex").await;
    let wallet = app.add_account("Assets", "Wallet", None).await;
    let form = sam.get(&format!("/accounts/{wallet}/edit")).await;
    let mut sent = fields(&form);
    set(&mut sent, "name", "Wallet two");
    set(&mut sent, "owner", &alex.id.to_string());
    rename(&app, wallet, "Wallet one").await;
    app.deactivate(alex.id).await;
    let reply = sam
        .post(&format!("/accounts/{wallet}/edit"), &pairs(&sent))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the second clash on the name:\n{}",
        reply.body
    );
    let owner = option(&reply, "owner", &alex.id.to_string());
    assert!(
        owner
            .as_deref()
            .is_some_and(|option| option.contains(" selected") && option.contains("deactivated")),
        "web: the clash page keeps the place and the owner chosen: the owner Alex is {owner:?}:\n{}",
        reply.body
    );
}

/// Behind a trusted proxy that names https, the one-time message of a change, an archive, an
/// unarchive and an opening balance saved and removed carries `Secure`; over plain http it does
/// not.
///
/// Proves: Decisions 108 and 148, leftover N4: the message cookie of a change, an archive, an unarchive and an opening balance saved and removed carries Secure behind a trusted https proxy and not over plain http.
#[tokio::test]
async fn every_account_message_is_secure_behind_a_trusted_https_proxy() {
    let app = App::start_with(Options {
        trust_proxy: true,
        ..Options::default()
    })
    .await;
    app.set_up_as(true).await;
    let mut sam = app.signed_in(ADMIN, PASSWORD).await;
    let checking = app.account("Assets:Checking").await;
    let cash = app.account("Assets:Cash").await;
    let spare = app.add_account("Assets", "Spare", None).await;
    for https in [true, false] {
        let send = |uri: String, fields: Vec<(String, String)>| {
            let pairs: Vec<(&str, &str)> = fields
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let request = Req::form(&uri, &pairs);
            if https {
                request.header("x-forwarded-proto", "https")
            } else {
                request
            }
        };
        let field = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let current = row(&app, checking).await.name;
        let renamed = if https {
            "Checking one"
        } else {
            "Checking two"
        };
        let change = sam
            .send(send(
                format!("/accounts/{checking}/edit"),
                vec![field("name", renamed), field("shown_name", &current)],
            ))
            .await;
        let archived = sam
            .send(send(format!("/accounts/{spare}/archive"), Vec::new()))
            .await;
        let unarchived = sam
            .send(send(format!("/accounts/{spare}/unarchive"), Vec::new()))
            .await;
        let saved = sam
            .send(send(
                format!("/accounts/{cash}/opening-balance"),
                vec![field("date", "2026-09-30"), field("amount", "12.00")],
            ))
            .await;
        let mut read = app.read().await;
        let entry = nage_core::transactions::opening_balance(&mut read, cash)
            .await
            .unwrap_or_else(|error| panic!("cannot read Cash's opening balance: {error}"))
            .unwrap_or_else(|| panic!("Cash has no opening balance"));
        drop(read);
        let removed = sam
            .send(send(
                format!("/accounts/{cash}/opening-balance/remove"),
                vec![
                    field("entry", &entry.id.to_string()),
                    field("version", &entry.version.to_string()),
                ],
            ))
            .await;
        for (what, reply) in [
            ("a change", change),
            ("an archive", archived),
            ("an unarchive", unarchived),
            ("an opening balance saved", saved),
            ("an opening balance removed", removed),
        ] {
            let attributes = reply.message_cookie().map(|(_, attributes)| attributes);
            assert_eq!(
                attributes
                    .map(|attributes| attributes.iter().any(|attribute| attribute == "Secure")),
                Some(https),
                "web: the account messages carry their number: the message of {what}, https {https}"
            );
        }
    }
}

/// An account's page asked with a message of the older codes a signed-in person can meet,
/// password-changed and password-changed-elsewhere, shows it, in the words for a person still
/// signed in, and clears it.
///
/// Proves: Decisions 137 and 148, leftover N5 and the pause's P7: an account's page asked with the message password-changed, and with password-changed-elsewhere in its signed-in words, shows that message and clears it; red against the scaffold's planted N5.
#[tokio::test]
async fn an_accounts_page_shows_an_older_message_and_clears_it() {
    let (app, mut sam) = household().await;
    let hobbies = app.add_account("Expenses", "Hobbies", None).await;
    for (code, role, text) in [
        (
            "password-changed",
            "status",
            Notice::PasswordChanged.to_string(),
        ),
        (
            "password-changed-elsewhere",
            "alert",
            Refusal::PasswordChangedElsewhereSignedIn.to_string(),
        ),
    ] {
        sam.message = Some(code.to_owned());
        let page = sam.get(&format!("/accounts/{hobbies}")).await;
        assert_eq!(page.status, StatusCode::OK, "status of the account's page");
        assert_eq!(
            page.notices(),
            [(role.to_owned(), text)],
            "web: an account's page shows an older message: {code}"
        );
        assert!(
            page.clears_the_message(),
            "web: an account's page shows an older message: {code} is not cleared"
        );
    }
}

/// Records through the core's `create_transaction` an entry dated 2026-10-01 that moves `minor`
/// minor units, in stored sign, out of `from` and into `to`, by the admin at the clock's instant.
async fn entry(app: &App, from: AccountId, to: AccountId, minor: i64) -> TransactionId {
    let by = admin(app).await;
    let mut tx = app.write().await;
    let made = transactions::create_transaction(
        &mut tx,
        by,
        app.clock.now(),
        &NewTransaction {
            date: "2026-10-01"
                .parse()
                .unwrap_or_else(|error| panic!("2026-10-01 is no date: {error}")),
            postings: vec![
                NewPosting {
                    account: from,
                    amount: Money::from_minor(-minor),
                },
                NewPosting {
                    account: to,
                    amount: Money::from_minor(minor),
                },
            ],
        },
    )
    .await
    .unwrap_or_else(|error| panic!("cannot record the entry: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit the entry: {error}"));
    made.id
}

/// The transaction `id` with its postings, as stored.
async fn stored_entry(app: &App, id: TransactionId) -> Transaction {
    let mut read = app.read().await;
    transactions::transaction(&mut read, id)
        .await
        .unwrap_or_else(|error| panic!("cannot read the entry {id}: {error}"))
        .unwrap_or_else(|| panic!("no entry {id}"))
}

/// Every account's own and rolled-up balance as of today, by id, and the five sections' sums.
async fn sums(app: &App) -> (Vec<(AccountId, Money, Money)>, Vec<KindBalance>) {
    let mut read = app.read().await;
    let all = balances::balances_as_of(&mut read, app.today())
        .await
        .unwrap_or_else(|error| panic!("cannot read the balances: {error}"));
    (
        all.accounts
            .iter()
            .map(|balance| (balance.account.id, balance.own, balance.total))
            .collect(),
        all.kinds,
    )
}

/// The line under the box `name` of the page's form, unescaped, when the box has one.
fn problem_under(reply: &Reply, name: &str) -> Option<String> {
    let main = main_of(&reply.body);
    let needle = format!(r#"name="{name}""#);
    let field = main
        .split(r#"<div class="field">"#)
        .skip(1)
        .map(|chunk| chunk.split("</div>").next().unwrap_or_default())
        .find(|chunk| chunk.contains(&needle))?;
    let open = r#"<small class="problem">"#;
    let start = field.find(open)? + open.len();
    let end = field[start..].find("</small>")? + start;
    Some(unescape(&field[start..end]))
}

/// Asserts that exactly the boxes `expected` names with a line are marked, each with that line
/// alone under it, and that every other box of the three is neither marked nor given a line.
fn assert_boxes(reply: &Reply, expected: [(&str, Option<&str>); 3], what: &str) {
    let main = main_of(&reply.body);
    for (name, line) in expected {
        if !main.contains(&format!(r#"name="{name}""#)) {
            assert!(line.is_none(), "{what}: the box {name} is not on the form");
            continue;
        }
        assert_eq!(
            (invalid(reply, name), problem_under(reply, name)),
            (line.is_some(), line.map(str::to_owned)),
            "{what}: the box {name}:\n{main}"
        );
    }
}

/// The value the list or box `name` sends from the page's form.
fn sent_value(reply: &Reply, name: &str) -> Option<String> {
    fields(reply)
        .into_iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value)
}

/// Asserts that `reply` is the page of Archive or Unarchive of `id` that can do it: 200, its
/// heading `heading`, the sentences `says`, and the button `button` with Cancel, posting to its
/// address `action`.
fn assert_can_do(reply: &Reply, id: AccountId, heading: &str, says: &str, button: &str) {
    let action = if button == "Archive" {
        "archive"
    } else {
        "unarchive"
    };
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "status of {heading}:\n{}",
        reply.body
    );
    let main = main_of(&reply.body);
    assert!(
        reply.shows(heading)
            && reply.shows(says)
            && main.contains(&format!(r#"action="/accounts/{id}/{action}""#))
            && main.contains(&format!(">{button}</button>"))
            && main.contains(&format!(r#"href="/accounts/{id}">Cancel</a>"#))
            && !reply.shows("Not yet.")
            && !main.contains(">Back</a>"),
        "{heading} does not offer {button} and Cancel with its sentences:\n{main}"
    );
}

/// Asserts that `reply` is the page of Archive or Unarchive of `id` that cannot do it yet: the
/// status `status`, its heading `heading`, Not yet. and `line`, the one button Back, no form that
/// posts and no message cookie.
fn assert_not_yet(reply: &Reply, id: AccountId, status: StatusCode, heading: &str, line: &str) {
    assert_eq!(reply.status, status, "status of {heading}:\n{}", reply.body);
    let main = main_of(&reply.body);
    assert!(
        reply.shows(heading)
            && reply.shows(&format!("Not yet. {line}"))
            && main.contains(&format!(r#"href="/accounts/{id}">Back</a>"#))
            && !main.contains(r#"method="post""#)
            && !main.contains("</button>")
            && !main.contains(">Cancel</a>"),
        "{heading} does not say Not yet. {line} with Back alone:\n{main}"
    );
    assert_no_message(reply, heading);
}

/// GET of the archive page asks the core first and writes nothing, whatever it then shows: an
/// account at zero and a category that holds entries are offered Archive and Cancel, posting to
/// the archive address, with their sentences; an account under Assets that holds money, one
/// holding a sub-account that is not archived and a category holding a sub-category that is not
/// archived say Not yet. with the line and the one button Back, and offer no Archive.
///
/// Proves: Milestone 3 slice 0 item 6 with D4 and D5: GET of the archive page answers 200 and writes nothing in each state, an account at zero and a category that holds entries with Archive and Cancel posting to the archive address, an account under Assets not at zero and one holding a sub-account that is not archived with Not yet. and its line, the one button Back and no Archive button
#[tokio::test]
async fn the_archive_page_looks_first_and_writes_nothing() {
    let (app, mut sam) = household().await;
    let sam_id = admin(&app).await;
    let checking = app.account("Assets:Checking").await;
    let spare = app.add_account("Assets", "Spare", None).await;
    let hobbies = app.add_account("Expenses", "Hobbies", None).await;
    entry(&app, checking, hobbies, 2_500).await;
    let till = app.add_account("Assets", "Till", None).await;
    app.open_balance(till, "2026-09-30", 245_000).await;
    let jars = app.add_account("Assets", "Jars", None).await;
    app.add_account("Assets:Jars", "Emergency fund", Some(sam_id))
        .await;
    let crafts = app.add_account("Expenses", "Crafts", None).await;
    app.add_account("Expenses:Crafts", "Yarn", None).await;
    let before = (rows(&app).await, sums(&app).await);

    let reply = sam.get(&format!("/accounts/{spare}/archive")).await;
    assert_can_do(
        &reply,
        spare,
        "Archive Spare?",
        "It leaves the lists and takes no new entries. Nothing is deleted; you can bring it back.",
        "Archive",
    );
    let reply = sam.get(&format!("/accounts/{hobbies}/archive")).await;
    assert_can_do(
        &reply,
        hobbies,
        "Archive Hobbies?",
        "It leaves the lists and takes no new entries. Its entries stay in every report. Nothing is deleted; you can bring it back.",
        "Archive",
    );
    let reply = sam.get(&format!("/accounts/{till}/archive")).await;
    assert_not_yet(
        &reply,
        till,
        StatusCode::OK,
        "Archive Till?",
        "It holds 2,450.00, and only an account at zero can be archived.",
    );
    let reply = sam.get(&format!("/accounts/{jars}/archive")).await;
    assert_not_yet(
        &reply,
        jars,
        StatusCode::OK,
        "Archive Jars?",
        "Emergency fund · Sam inside it is not archived. Archive that one first.",
    );
    let reply = sam.get(&format!("/accounts/{crafts}/archive")).await;
    assert_not_yet(
        &reply,
        crafts,
        StatusCode::OK,
        "Archive Crafts?",
        "Yarn inside it is not archived. Archive that one first.",
    );
    assert_eq!(
        (rows(&app).await, sums(&app).await),
        before,
        "the accounts and the balances after the five archive pages"
    );
}

/// GET of the unarchive page asks the core first and writes nothing: an archived account whose
/// holder is not archived is offered Unarchive and Cancel with its sentence; Jar inside the
/// archived Old savings says Not yet. with the line and Back, and offers no Unarchive.
///
/// Proves: Milestone 3 slice 0 item 6 and assumption 6: GET of the unarchive page answers 200 and writes nothing in both states, Unarchive and Cancel for an archived account whose holder is not archived, Not yet. with Back and no Unarchive button for Jar inside the archived Old savings
#[tokio::test]
async fn the_unarchive_page_looks_first_and_writes_nothing() {
    let (app, mut sam) = household().await;
    let old = app.add_account("Assets", "Old savings", None).await;
    let jar = app.add_account("Assets:Old savings", "Jar", None).await;
    archive(&app, jar).await;
    archive(&app, old).await;
    let before = rows(&app).await;

    let reply = sam.get(&format!("/accounts/{old}/unarchive")).await;
    assert_can_do(
        &reply,
        old,
        "Unarchive Old savings?",
        "It returns to the lists and takes new entries again.",
        "Unarchive",
    );
    let reply = sam.get(&format!("/accounts/{jar}/unarchive")).await;
    assert_not_yet(
        &reply,
        jar,
        StatusCode::OK,
        "Unarchive Jar?",
        "Old savings, which holds it, is archived. Unarchive that one first.",
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the two unarchive pages"
    );
}

/// The archive page of Spare, opened at zero, offers Archive; an entry made through the core
/// before the POST makes the POST answer 422 with the archive page saying Not yet. and the line
/// of what it holds, with Back; the same for Drawer, opened empty, when a live sub-account is made
/// inside it meanwhile. Nothing is written and no message is set; the account's page is never
/// the answer.
///
/// Proves: Milestone 3 slice 0 item 6 with INV-12 and INV-28: the archive page opened first offers Archive; an entry, and in a second case a live sub-account, made through core operations before the POST makes it answer 422 with the archive page, Not yet. and the core's line and Back, never the account's page, nothing written and no message cookie
#[tokio::test]
async fn an_archive_refused_after_the_look_answers_422_with_the_same_page() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let spare = app.add_account("Assets", "Spare", None).await;
    let drawer = app.add_account("Assets", "Drawer", None).await;
    let says =
        "It leaves the lists and takes no new entries. Nothing is deleted; you can bring it back.";

    let page = sam.get(&format!("/accounts/{spare}/archive")).await;
    assert_can_do(&page, spare, "Archive Spare?", says, "Archive");
    entry(&app, checking, spare, 1_000).await;
    let before = (rows(&app).await, sums(&app).await);
    let reply = sam.post(&format!("/accounts/{spare}/archive"), &[]).await;
    assert_not_yet(
        &reply,
        spare,
        StatusCode::UNPROCESSABLE_ENTITY,
        "Archive Spare?",
        "It holds 10.00, and only an account at zero can be archived.",
    );
    assert_eq!(
        (rows(&app).await, sums(&app).await),
        before,
        "the accounts after the refused archive of Spare"
    );

    let page = sam.get(&format!("/accounts/{drawer}/archive")).await;
    assert_can_do(&page, drawer, "Archive Drawer?", says, "Archive");
    app.add_account("Assets:Drawer", "Coins", None).await;
    let before = rows(&app).await;
    let reply = sam.post(&format!("/accounts/{drawer}/archive"), &[]).await;
    assert_not_yet(
        &reply,
        drawer,
        StatusCode::UNPROCESSABLE_ENTITY,
        "Archive Drawer?",
        "Coins inside it is not archived. Archive that one first.",
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refused archive of Drawer"
    );
}

/// The unarchive page of Jar, opened while Old savings that holds it is live, offers Unarchive;
/// Old savings archived through the core before the POST makes the POST answer 422 with the
/// unarchive page saying Not yet. and its line, with Back; nothing is written and no message is
/// set.
///
/// Proves: Milestone 3 slice 0 item 6 with INV-12 and INV-28: the unarchive page of Jar opened first offers Unarchive; Old savings, which holds it, archived through the core before the POST makes it answer 422 with the unarchive page, Not yet. and its line and Back, nothing written and no message cookie
#[tokio::test]
async fn an_unarchive_refused_after_the_look_answers_422_with_the_same_page() {
    let (app, mut sam) = household().await;
    let old = app.add_account("Assets", "Old savings", None).await;
    let jar = app.add_account("Assets:Old savings", "Jar", None).await;
    archive(&app, jar).await;
    let page = sam.get(&format!("/accounts/{jar}/unarchive")).await;
    assert_can_do(
        &page,
        jar,
        "Unarchive Jar?",
        "It returns to the lists and takes new entries again.",
        "Unarchive",
    );
    archive(&app, old).await;
    let before = rows(&app).await;
    let reply = sam.post(&format!("/accounts/{jar}/unarchive"), &[]).await;
    assert_not_yet(
        &reply,
        jar,
        StatusCode::UNPROCESSABLE_ENTITY,
        "Unarchive Jar?",
        "Old savings, which holds it, is archived. Unarchive that one first.",
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refused unarchive"
    );
}

/// A category under Expenses that holds entries, made through the core, is offered Archive by
/// its page and archived by the POST in one write, a 303 to its page with its message; every
/// entry, every balance and every section's sum reads the same before and after, and the page
/// then says Hobbies archived.
///
/// Proves: INV-12 as narrowed and INV-4 with decision 135: a category under Expenses with entries made through core operations, its archive page opened first and then posted, is archived in one write with a 303 and its message, and every posting, every balance and every section's sum reads the same before and after
#[tokio::test]
async fn a_category_that_holds_entries_is_archived_through_its_page_and_keeps_every_entry() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let hobbies = app.add_account("Expenses", "Hobbies", None).await;
    let first = entry(&app, checking, hobbies, 2_500).await;
    let second = entry(&app, checking, hobbies, 1_240).await;
    let page = sam.get(&format!("/accounts/{hobbies}/archive")).await;
    assert_can_do(
        &page,
        hobbies,
        "Archive Hobbies?",
        "It leaves the lists and takes no new entries. Its entries stay in every report. Nothing is deleted; you can bring it back.",
        "Archive",
    );
    let entries = (
        stored_entry(&app, first).await,
        stored_entry(&app, second).await,
    );
    let before_sums = sums(&app).await;
    let before = rows(&app).await;

    app.clock.advance(60);
    let reply = sam.post(&format!("/accounts/{hobbies}/archive"), &[]).await;
    assert_see_other(&reply, &format!("/accounts/{hobbies}"), "the archive");
    assert_eq!(
        reply.message_cookie().map(|(value, _)| value),
        Some(format!("account-archived.{hobbies}")),
        "the one-time message of the archive"
    );
    let after = rows(&app).await;
    let archived = row(&app, hobbies).await;
    assert_eq!(
        (archived.archived_at, archived.updated_at),
        (Some(app.clock.now()), app.clock.now()),
        "Hobbies after the archive"
    );
    assert_eq!(
        after
            .iter()
            .filter(|account| account.id != hobbies)
            .collect::<Vec<_>>(),
        before
            .iter()
            .filter(|account| account.id != hobbies)
            .collect::<Vec<_>>(),
        "the other accounts after the archive"
    );
    assert_eq!(
        (
            stored_entry(&app, first).await,
            stored_entry(&app, second).await
        ),
        entries,
        "the entries after the archive"
    );
    assert_eq!(
        sums(&app).await,
        before_sums,
        "the balances and the sections' sums after the archive"
    );
    let shown = sam.get(&format!("/accounts/{hobbies}")).await;
    assert_eq!(
        shown.notices(),
        [(String::from("status"), String::from("Hobbies archived."))],
        "the page after the archive"
    );
}

/// The archive page of Checking with an opening balance says Not yet. with what it holds and
/// Back; a POST of Archive anyway answers 422 with that same page, nothing written, no message
/// set, the opening balance still there.
///
/// Proves: INV-12 Core half through the pages: the archive page of Checking with an opening balance says Not yet. with what it holds and Back, and a POST of Archive anyway answers 422 with that same page, nothing written and no message cookie
#[tokio::test]
async fn an_asset_account_not_at_zero_is_refused_through_its_page() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    app.open_balance(checking, "2026-09-30", 245_000).await;
    let line = "It holds 2,450.00, and only an account at zero can be archived.";
    let page = sam.get(&format!("/accounts/{checking}/archive")).await;
    assert_not_yet(&page, checking, StatusCode::OK, "Archive Checking?", line);
    let before = (rows(&app).await, sums(&app).await);
    let reply = sam
        .post(&format!("/accounts/{checking}/archive"), &[])
        .await;
    assert_not_yet(
        &reply,
        checking,
        StatusCode::UNPROCESSABLE_ENTITY,
        "Archive Checking?",
        line,
    );
    assert_eq!(
        (rows(&app).await, sums(&app).await),
        before,
        "the accounts and the balances after the refused archive"
    );
}

/// The lines of the refused boxes on an account form: a colon in the name, the archived Old
/// savings under Inside, a deactivated person under Owner.
const COLON_LINE: &str = "A name cannot hold a colon (:). Use a dash.";
const ARCHIVED_PLACE_LINE: &str =
    "Old savings is archived. Pick another place, or unarchive that one first.";
const OWNER_LINE: &str = "Pick Joint or a name from the list.";

/// The create form refused in one box (a colon in the name), in two (and the archived Old
/// savings under Inside) and in three (and a deactivated person under Owner) answers 422 with
/// Not created. and the count of exactly those boxes as a word at the top, each refused box
/// marked with its line alone and no other box marked, what was typed kept; nothing is written.
///
/// Proves: SPEC decision 248 as milestone 3 slice 0 builds it with INV-28: a create refused in one, two and three boxes answers 422 with Not created. and the count of exactly those boxes as a word at the top, each refused box marked with its line alone, no other box marked, what was typed kept, nothing written
#[tokio::test]
async fn the_create_form_counts_the_refused_boxes_at_the_top() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await.to_string();
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    let old = old.to_string();
    let lee = app.add_named_user("lee", "Lee").await;
    app.deactivate(lee.id).await;
    let lee = lee.id.to_string();
    let (assets, old, lee) = (assets.as_str(), old.as_str(), lee.as_str());
    let before = rows(&app).await;
    let cases = [
        (
            "One",
            [("name", "Rainy: day"), ("inside", assets), ("owner", "")],
            [
                ("name", Some(COLON_LINE)),
                ("inside", None),
                ("owner", None),
            ],
        ),
        (
            "Two",
            [("name", "Rainy: day"), ("inside", old), ("owner", "")],
            [
                ("name", Some(COLON_LINE)),
                ("inside", Some(ARCHIVED_PLACE_LINE)),
                ("owner", None),
            ],
        ),
        (
            "Three",
            [("name", "Rainy: day"), ("inside", old), ("owner", lee)],
            [
                ("name", Some(COLON_LINE)),
                ("inside", Some(ARCHIVED_PLACE_LINE)),
                ("owner", Some(OWNER_LINE)),
            ],
        ),
    ];
    for (count, form, expected) in cases {
        let what = format!("the create form refused in {count}");
        let reply = sam.post("/accounts/new?under=assets", &form).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of {what}:\n{}",
            reply.body
        );
        let boxes = if count == "One" {
            "box needs"
        } else {
            "boxes need"
        };
        assert_eq!(
            reply.notices(),
            [(
                String::from("alert"),
                format!("Not created. {count} {boxes} a change.")
            )],
            "the top of {what}"
        );
        assert_boxes(&reply, expected, &what);
        for (name, typed) in form {
            assert_eq!(
                sent_value(&reply, name).as_deref(),
                Some(typed),
                "{what} keeps what was typed in {name}"
            );
        }
        assert_no_message(&reply, &what);
    }
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refused creates"
    );
}

/// The change form of Spare refused in one box (a colon in the name), in two (and the archived
/// Old savings under Inside) and in three (and a deactivated person under Owner) answers 422
/// with Not saved. and the count of exactly those boxes as a word at the top, each refused box
/// marked with its line alone, what was typed kept; nothing is written.
///
/// Proves: SPEC decision 248 as milestone 3 slice 0 builds it with INV-28: a change refused in one, two and three boxes answers 422 with Not saved. and the count of exactly those boxes as a word at the top, each refused box marked with its line alone, what was typed kept, nothing written
#[tokio::test]
async fn the_change_form_counts_the_refused_boxes_at_the_top() {
    let (app, mut sam) = household().await;
    let spare = app.add_account("Assets", "Spare", None).await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    let old = old.to_string();
    let piggy = app
        .add_account("Assets", "Piggy bank", Some(admin(&app).await))
        .await;
    archive(&app, piggy).await;
    let piggy = piggy.to_string();
    let lee = app.add_named_user("lee", "Lee").await;
    app.deactivate(lee.id).await;
    let lee = lee.id.to_string();
    let edit = format!("/accounts/{spare}/edit");
    let shown = fields(&sam.get(&edit).await);
    let assets = app.account("Assets").await.to_string();
    let (assets, old, piggy, lee) = (assets.as_str(), old.as_str(), piggy.as_str(), lee.as_str());
    let before = rows(&app).await;
    let cases = [
        (
            "One",
            [("name", "Rainy: day"), ("inside", assets), ("owner", "")],
            [
                ("name", Some(COLON_LINE)),
                ("inside", None),
                ("owner", None),
            ],
        ),
        (
            "Two",
            [("name", "Rainy: day"), ("inside", old), ("owner", "")],
            [
                ("name", Some(COLON_LINE)),
                ("inside", Some(ARCHIVED_PLACE_LINE)),
                ("owner", None),
            ],
        ),
        (
            "Three",
            [("name", "Rainy: day"), ("inside", old), ("owner", lee)],
            [
                ("name", Some(COLON_LINE)),
                ("inside", Some(ARCHIVED_PLACE_LINE)),
                ("owner", Some(OWNER_LINE)),
            ],
        ),
        (
            "One",
            [("name", "Spare"), ("inside", piggy), ("owner", "")],
            [
                ("name", None),
                (
                    "inside",
                    Some(
                        "Piggy bank · Sam is archived. Pick another place, or unarchive that one first.",
                    ),
                ),
                ("owner", None),
            ],
        ),
    ];
    for (count, form, expected) in cases {
        let what = format!("the change form refused in {count}");
        let mut sent = shown.clone();
        for (name, value) in form {
            set(&mut sent, name, value);
        }
        let reply = sam.post(&edit, &pairs(&sent)).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of {what}:\n{}",
            reply.body
        );
        let boxes = if count == "One" {
            "box needs"
        } else {
            "boxes need"
        };
        assert_eq!(
            reply.notices(),
            [(
                String::from("alert"),
                format!("Not saved. {count} {boxes} a change.")
            )],
            "the top of {what}"
        );
        assert_boxes(&reply, expected, &what);
        for (name, typed) in form {
            assert_eq!(
                sent_value(&reply, name).as_deref(),
                Some(typed),
                "{what} keeps what was typed in {name}"
            );
        }
        assert_no_message(&reply, &what);
    }
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refused changes"
    );
}

/// A full change form of Shelf, sent after another save archived it, that moves it and empties
/// its name answers 422 with the archived-meanwhile refusal alone at the top and no count; the
/// form comes back with the Name box alone, which still shows its own line; nothing is written.
///
/// Proves: Words.md section 1 item 6 with decision 134 and the pause's P4: a full change form that moves an account archived meanwhile, its name emptied too, answers 422 with the archived-meanwhile refusal alone at the top and no count, the form coming back with the Name box alone, which still shows its own line; nothing written
#[tokio::test]
async fn a_refusal_that_belongs_to_no_box_stands_at_the_top_alone() {
    let (app, mut sam) = household().await;
    let jars = app.add_account("Assets", "Jars", None).await;
    let shelf = app.add_account("Assets", "Shelf", None).await;
    let edit = format!("/accounts/{shelf}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    archive(&app, shelf).await;
    set(&mut sent, "inside", &jars.to_string());
    set(&mut sent, "name", "");
    let before = rows(&app).await;
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status:\n{}",
        reply.body
    );
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            String::from(
                "Not saved. This account was archived while you were working, so only its name can change now. Unarchive it first to move it or change its owner."
            )
        )],
        "the top alone"
    );
    let main = main_of(&reply.body);
    assert!(
        main.contains(r#"name="name""#)
            && !main.contains(r#"name="inside""#)
            && !main.contains(r#"name="owner""#),
        "the form is not the name-only form:\n{main}"
    );
    assert_eq!(
        (invalid(&reply, "name"), problem_under(&reply, "name")),
        (true, Some(String::from("Type a name."))),
        "the Name box's own line:\n{main}"
    );
    assert_no_message(&reply, "the refusal at the top");
    assert_eq!(rows(&app).await, before, "the accounts after the refusal");
}

/// A create whose name holds the angle, and one whose name holds the middle dot, answers 422
/// with Not created. One box needs a change. at the top and the line naming that sign under Name
/// alone, the name kept; nothing is written.
///
/// Proves: INV-10 as amended through the pages: a create whose name holds the angle, and one whose name holds the middle dot, answers 422 with Not created. One box needs a change. at the top and the line naming that sign under Name alone, the name kept, nothing written
#[tokio::test]
async fn a_name_with_either_new_sign_is_refused_under_the_name_box() {
    let (app, mut sam) = household().await;
    let before = rows(&app).await;
    for (name, sign) in [("Rainy › day", '›'), ("Rainy · day", '·')] {
        let reply = sam
            .post(
                "/accounts/new?under=assets",
                &[("name", name), ("inside", ""), ("owner", "")],
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of {name}:\n{}",
            reply.body
        );
        assert_eq!(
            reply.notices(),
            [(
                String::from("alert"),
                String::from("Not created. One box needs a change.")
            )],
            "the top of {name}"
        );
        let line = format!("A name cannot hold the sign {sign}. Use a dash.");
        assert_boxes(
            &reply,
            [
                ("name", Some(line.as_str())),
                ("inside", None),
                ("owner", None),
            ],
            name,
        );
        assert_eq!(value_of(&reply, "name"), name, "{name} kept");
        assert_no_message(&reply, name);
    }
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the two refusals"
    );
}

/// Names that hold markup are written as text: in the Not yet. line of an archive page, in the
/// line after an archive, and, for a person whose display name holds markup, in a place line, in
/// their pill on the list and in the list of what an account holds, in a pick list's line and in a
/// sentence that names the holder, and in one that names the account that has the name, under Name
/// on the create form and on the change form; no tag of them reaches a page.
///
/// Proves: Milestone 3 slice 0 web rule 4: an account holding a sub-account whose name holds markup shows that name escaped in the Not yet. line of its archive page, and an account whose name holds markup, archived through its page, is named escaped in the line after the change, and a person whose display name holds markup is written escaped in a place line, in a pick list's line and in a sentence that names a holder; no tag of any of these names reaches the page as markup
#[tokio::test]
async fn a_name_with_markup_is_written_as_text_in_a_line_and_in_a_notice() {
    let (app, mut sam) = household().await;
    let tags = ["<b>Tin</b>", "<i>Jar</i>", "<u>Kim</u>"];
    let no_tag = |reply: &Reply, what: &str| {
        for tag in tags {
            assert!(
                !reply.body.contains(tag),
                "{what} writes {tag} as markup:\n{}",
                reply.body
            );
        }
    };

    let tin_box = app.add_account("Assets", "Box", None).await;
    app.add_account("Assets:Box", "<b>Tin</b>", None).await;
    let reply = sam.get(&format!("/accounts/{tin_box}/archive")).await;
    assert_not_yet(
        &reply,
        tin_box,
        StatusCode::OK,
        "Archive Box?",
        "<b>Tin</b> inside it is not archived. Archive that one first.",
    );
    no_tag(&reply, "the archive page of Box");

    let jar = app.add_account("Assets", "<i>Jar</i>", None).await;
    let reply = sam.post(&format!("/accounts/{jar}/archive"), &[]).await;
    assert_see_other(
        &reply,
        &format!("/accounts/{jar}"),
        "the archive of the jar",
    );
    let page = sam.get(&format!("/accounts/{jar}")).await;
    assert_eq!(
        page.notices(),
        [(String::from("status"), String::from("<i>Jar</i> archived."))],
        "the line after the archive"
    );
    no_tag(&page, "the jar's page after its archive");

    let kim = app.add_named_user("kim", "<u>Kim</u>").await;
    let purse = app.add_account("Assets", "Purse", Some(kim.id)).await;
    let coins = app.add_account("Assets:Purse", "Coins", Some(kim.id)).await;
    let page = sam.get(&format!("/accounts/{coins}")).await;
    assert!(
        page.shows("Assets › Purse · <u>Kim</u> › Coins"),
        "the place line of Coins:\n{}",
        page.body
    );
    no_tag(&page, "the page of Coins");
    // An owner's pill, on the list and in the list of what an account holds.
    for (uri, what) in [
        (String::from("/accounts"), "the list with Kim's pills"),
        (format!("/accounts/{purse}"), "the page of Purse"),
    ] {
        let page = sam.get(&uri).await;
        assert!(
            main_of(&page.body).contains(
                r#"<span class="name">Coins</span><small class="tag owner owner-2">&#60;u&#62;Kim&#60;/u&#62;</small>"#
            ),
            "{what} does not write the pill beside Coins as text:\n{}",
            page.body
        );
        no_tag(&page, what);
    }

    let form = sam.get("/accounts/new?under=assets").await;
    let line = option(&form, "inside", &purse.to_string()).unwrap_or_default();
    assert!(
        unescape(&line).ends_with(">Purse · <u>Kim</u>"),
        "the pick list's line of Purse: {line:?}"
    );
    no_tag(&form, "the create form");

    let (inside, kims) = (purse.to_string(), kim.id.to_string());
    for (name, inside, line) in [
        (
            "Coins",
            inside.as_str(),
            "Purse · <u>Kim</u> already has Coins. Pick another name or owner.",
        ),
        (
            "Purse",
            "",
            "Assets already has Purse · <u>Kim</u>. Pick another name or owner.",
        ),
    ] {
        let reply = sam
            .post(
                "/accounts/new?under=assets",
                &[("name", name), ("inside", inside), ("owner", kims.as_str())],
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of the name in use, {name}:\n{}",
            reply.body
        );
        assert_eq!(
            problem_under(&reply, "name").as_deref(),
            Some(line),
            "the sentence that names the holder and the account that has the name {name}"
        );
        no_tag(&reply, "the refused create");
    }

    let spare = app.add_account("Assets:Purse", "Spare", Some(kim.id)).await;
    let edit = format!("/accounts/{spare}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    set(&mut sent, "name", "Coins");
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of the change to a name in use:\n{}",
        reply.body
    );
    assert_eq!(
        problem_under(&reply, "name").as_deref(),
        Some("Purse · <u>Kim</u> already has Coins. Pick another name or owner."),
        "the change form's line under Name that names the holder"
    );
    no_tag(&reply, "the refused change");

    let pouch = app.add_account("Assets", "Pouch", Some(kim.id)).await;
    let pouch_line = "Assets › Pouch · <u>Kim</u>";
    let reply = sam.get(&format!("/accounts/{pouch}/archive")).await;
    assert_can_do(
        &reply,
        pouch,
        "Archive Pouch?",
        "It leaves the lists and takes no new entries. Nothing is deleted; you can bring it back.",
        "Archive",
    );
    assert!(
        reply.shows(pouch_line),
        "the place line of the archive page of Pouch:\n{}",
        reply.body
    );
    no_tag(&reply, "the archive page of Pouch");
    archive(&app, pouch).await;
    let reply = sam.get(&format!("/accounts/{pouch}/unarchive")).await;
    assert_can_do(
        &reply,
        pouch,
        "Unarchive Pouch?",
        "It returns to the lists and takes new entries again.",
        "Unarchive",
    );
    assert!(
        reply.shows(pouch_line),
        "the place line of the unarchive page of Pouch:\n{}",
        reply.body
    );
    no_tag(&reply, "the unarchive page of Pouch");
    unarchive(&app, pouch).await;

    let checking = app.account("Assets:Checking").await;
    let drawer = app.add_account("Assets", "Drawer", None).await;
    let edit = format!("/accounts/{drawer}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    rename(&app, drawer, "<b>Tin</b> tray").await;
    move_into(&app, drawer, purse).await;
    give(&app, drawer, Some(kim.id)).await;
    let sam_id = admin(&app).await;
    set(&mut sent, "name", "Tray");
    set(&mut sent, "inside", &checking.to_string());
    set(&mut sent, "owner", &sam_id.to_string());
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the change after another save changed every box:\n{}",
        reply.body
    );
    for fact in [
        "Saved now",
        "<b>Tin</b> tray",
        "Purse · <u>Kim</u>",
        "<u>Kim</u>",
    ] {
        assert!(
            reply.shows(fact),
            "the clash page does not show {fact}:\n{}",
            reply.body
        );
    }
    no_tag(&reply, "the clash page of the drawer");

    let opening = format!("/accounts/{pouch}/opening-balance");
    let reply = sam.get(&opening).await;
    assert!(
        reply.shows(pouch_line),
        "the place line of the opening balance form of Pouch:\n{}",
        reply.body
    );
    no_tag(&reply, "the opening balance form of Pouch");
    app.open_balance(pouch, "2026-09-30", 1_000).await;
    let reply = sam
        .post(&opening, &[("date", "2026-09-30"), ("amount", "20.00")])
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CONFLICT,
        "status of the opening balance entered meanwhile:\n{}",
        reply.body
    );
    assert!(
        reply.shows(pouch_line) && reply.shows("Save mine"),
        "the place line of the opening balance's clash page of Pouch:\n{}",
        reply.body
    );
    no_tag(&reply, "the opening balance's clash page of Pouch");
    let reply = sam.get(&format!("{opening}/remove")).await;
    assert!(
        reply.shows("Remove the opening balance?") && reply.shows(pouch_line),
        "the place line of the Remove page of Pouch:\n{}",
        reply.body
    );
    no_tag(&reply, "the Remove page of Pouch");
}

/// The household's Checking and Sam's stand directly under Assets; the create form for Alex with
/// the same name is one write and leads to the new account's page, which says that it was created
/// as ever. The list then shows the three beside each other, the household's first, then Alex's,
/// then Sam's, though Alex's was made last, each with its owner's pill.
///
/// Proves: SPEC decision 288: a create form for Alex with a name Sam's and the household's accounts have under Assets answers 303, the account stands beside them in the list, the household's first, then Alex's, then Sam's, and the line after it is as before
#[tokio::test]
async fn a_second_persons_account_takes_a_name_that_is_taken() {
    let (app, mut sam) = household().await;
    let sam_id = admin(&app).await;
    let alex = app.add_named_user("alex", "Alex").await;
    let joint = app.account("Assets:Checking").await;
    let sams = app.add_account("Assets", "Checking", Some(sam_id)).await;
    let before = rows(&app).await;
    let reply = sam
        .post(
            "/accounts/new?under=assets",
            &[
                ("name", "Checking"),
                ("inside", ""),
                ("owner", &alex.id.to_string()),
            ],
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of the create for Alex:\n{}",
        reply.body
    );
    let alexs = app.account("Assets:Checking · alex").await;
    assert_see_other(&reply, &format!("/accounts/{alexs}"), "the create for Alex");
    let after = rows(&app).await;
    assert_eq!(after.len(), before.len() + 1, "rows after the create");
    assert_eq!(
        after
            .iter()
            .filter(|account| account.id != alexs)
            .collect::<Vec<_>>(),
        before.iter().collect::<Vec<_>>(),
        "the other accounts after the create"
    );
    let shown = sam.get(&format!("/accounts/{alexs}")).await;
    assert_eq!(
        shown.notices(),
        [(String::from("status"), String::from("Checking created."))],
        "the line after the create"
    );

    let list = sam.get("/accounts").await;
    let main = main_of(&list.body);
    let lines: Vec<(String, Option<&str>)> = main
        .split("<li ")
        .skip(1)
        .filter(|line| line.contains(r#"<span class="name">Checking</span>"#))
        .map(|line| {
            let link = start_tags(line, "<a ").first().copied().unwrap_or_default();
            let pill = line
                .split_once(r#"<small class="tag owner "#)
                .and_then(|(_, rest)| rest.split_once('>'))
                .and_then(|(_, rest)| rest.split("</small>").next());
            (attribute(link, "href").unwrap_or_default(), pill)
        })
        .collect();
    assert_eq!(
        lines,
        [
            (format!("/accounts/{joint}"), None),
            (format!("/accounts/{alexs}"), Some("Alex")),
            (format!("/accounts/{sams}"), Some("Sam")),
        ],
        "the accounts named Checking on the list, in order:\n{main}"
    );
}

/// Asserts that `reply`, the form `what` sent as `sent`, is refused in one box: 422, `not_done` and
/// the count of one at the top, `line` under the box `refused` alone, which alone is marked, every
/// box as it was sent and no message cookie.
fn assert_one_box_refused(
    reply: &Reply,
    not_done: &str,
    refused: &str,
    line: &str,
    sent: [(&str, &str); 3],
    what: &str,
) {
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of {what}:\n{}",
        reply.body
    );
    assert_eq!(
        reply.notices(),
        [(
            String::from("alert"),
            format!("{not_done} One box needs a change.")
        )],
        "the top of {what}"
    );
    assert_boxes(
        reply,
        ["name", "inside", "owner"].map(|name| (name, (name == refused).then_some(line))),
        what,
    );
    for (name, typed) in sent {
        assert_eq!(
            sent_value(reply, name).as_deref(),
            Some(typed),
            "{what} keeps what was sent in {name}"
        );
    }
    assert_no_message(reply, what);
}

/// A name its owner has in that place, refused under Name with whose the other account is: on the
/// create form Alex's own Checking beside the household's, in other capitals; the household's own;
/// Alex's own Coins inside Alex's Wallet, which stands bare, and the joint Kitty there, which
/// carries Joint; and an archived one of Alex's. On the change form, Alex's Jar moved inside
/// Savings, where Alex has a Jar, the household's Tin renamed to Cash, and Tin, given to Alex by
/// another save after the form was opened, renamed to Jar: the new name is judged for the owner
/// saved now. What was typed is kept and no row changes.
///
/// Proves: SPEC decisions 132 and 288: a create form for a name its owner has in that place, and a change form that moves an account beside its owner's namesake, answer 422 with the line under Name alone, whose the other account is in it, one box counted at the top, what was typed kept and no row changed
#[tokio::test]
async fn a_name_the_owner_has_is_refused_under_name_and_writes_nothing() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await.to_string();
    let savings = app.account("Assets:Savings").await.to_string();
    let alex_id = app.add_named_user("alex", "Alex").await.id;
    app.add_account("Assets", "Checking", Some(alex_id)).await;
    let wallet = app.add_account("Assets", "Wallet", Some(alex_id)).await;
    app.add_account("Assets:Wallet", "Coins", Some(alex_id))
        .await;
    app.add_account("Assets:Wallet", "Kitty", None).await;
    let old = app.add_account("Assets", "Old jar", Some(alex_id)).await;
    archive(&app, old).await;
    let jar = app.add_account("Assets", "Jar", Some(alex_id)).await;
    app.add_account("Assets:Savings", "Jar", Some(alex_id))
        .await;
    let tin = app.add_account("Assets", "Tin", None).await;
    let (alex, wallet) = (alex_id.to_string(), wallet.to_string());
    let (assets, savings) = (assets.as_str(), savings.as_str());
    let (alex, wallet) = (alex.as_str(), wallet.as_str());
    let before = rows(&app).await;

    for (name, inside, owner, line) in [
        (
            "checking",
            assets,
            alex,
            "Assets already has Checking · Alex. Capitals and extra spaces do not count. Pick another name or owner.",
        ),
        (
            "Checking",
            assets,
            "",
            "Assets already has Checking. Pick another name or owner.",
        ),
        (
            "Coins",
            wallet,
            alex,
            "Wallet · Alex already has Coins. Pick another name or owner.",
        ),
        (
            "Kitty",
            wallet,
            "",
            "Wallet · Alex already has Kitty · Joint. Pick another name or owner.",
        ),
        (
            "Old jar",
            assets,
            alex,
            "Assets already has Old jar · Alex, which is archived. Pick another name or owner, or unarchive that one.",
        ),
    ] {
        let sent = [("name", name), ("inside", inside), ("owner", owner)];
        let reply = sam.post("/accounts/new?under=assets", &sent).await;
        assert_one_box_refused(
            &reply,
            "Not created.",
            "name",
            line,
            sent,
            &format!("the create form refused with {line:?}"),
        );
    }

    for (id, name, inside, owner, line) in [
        (
            jar,
            "Jar",
            savings,
            alex,
            "Savings already has Jar · Alex. Pick another name, place or owner.",
        ),
        (
            tin,
            "Cash",
            assets,
            "",
            "Assets already has Cash. Pick another name or owner.",
        ),
    ] {
        let edit = format!("/accounts/{id}/edit");
        let mut form = fields(&sam.get(&edit).await);
        let sent = [("name", name), ("inside", inside), ("owner", owner)];
        for (field, value) in sent {
            set(&mut form, field, value);
        }
        let reply = sam.post(&edit, &pairs(&form)).await;
        assert_one_box_refused(
            &reply,
            "Not saved.",
            "name",
            line,
            sent,
            &format!("the change form refused with {line:?}"),
        );
    }
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");

    let edit = format!("/accounts/{tin}/edit");
    let mut form = fields(&sam.get(&edit).await);
    give(&app, tin, Some(alex_id)).await;
    let before = rows(&app).await;
    set(&mut form, "name", "Jar");
    let reply = sam.post(&edit, &pairs(&form)).await;
    assert_one_box_refused(
        &reply,
        "Not saved.",
        "name",
        "Assets already has Jar · Alex. Pick another name or owner.",
        [("name", "Jar"), ("inside", assets), ("owner", "")],
        "the new name of an account given to Alex meanwhile",
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refusal beside an owner changed meanwhile"
    );
}

/// The change form with the owner alone changed, to one who has an account of that name there: the
/// household's Checking given to Sam and, where only capitals differ, to Alex, and Sam's made joint.
/// The line stands under Owner, which alone is marked, says whose the other account is, Joint
/// included, the owner picked is kept, and no row changes. So it is when another save renamed the
/// account after the form was opened: the new owner is judged by the name saved now.
///
/// Proves: SPEC decisions 134 and 288: a change form that gives an account to a person who has one of that name there answers 422 with the line under Owner, marked, nothing under Name, one box counted at the top, the owner picked kept and no row changed
#[tokio::test]
async fn a_change_of_owner_alone_is_refused_under_owner_and_writes_nothing() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await.to_string();
    let sam_id = admin(&app).await;
    let alex_id = app.add_named_user("alex", "Alex").await.id;
    let joint = app.account("Assets:Checking").await;
    let sams = app.add_account("Assets", "Checking", Some(sam_id)).await;
    app.add_account("Assets", "CHECKING", Some(alex_id)).await;
    let (sam_id, alex) = (sam_id.to_string(), alex_id.to_string());
    let before = rows(&app).await;
    for (id, owner, line) in [
        (
            joint,
            sam_id.as_str(),
            "Assets already has Checking · Sam. Pick another owner or name.",
        ),
        (
            joint,
            alex.as_str(),
            "Assets already has CHECKING · Alex. Capitals and extra spaces do not count. Pick another owner or name.",
        ),
        (
            sams,
            "",
            "Assets already has Checking · Joint. Pick another owner or name.",
        ),
    ] {
        let edit = format!("/accounts/{id}/edit");
        let mut form = fields(&sam.get(&edit).await);
        set(&mut form, "owner", owner);
        let reply = sam.post(&edit, &pairs(&form)).await;
        assert_one_box_refused(
            &reply,
            "Not saved.",
            "owner",
            line,
            [
                ("name", "Checking"),
                ("inside", assets.as_str()),
                ("owner", owner),
            ],
            &format!("the change of owner refused with {line:?}"),
        );
    }
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");

    let tin = app.add_account("Assets", "Old tin", None).await;
    let edit = format!("/accounts/{tin}/edit");
    let mut form = fields(&sam.get(&edit).await);
    rename(&app, tin, "Checking tin").await;
    app.add_account("Assets", "Checking tin", Some(alex_id))
        .await;
    let before = rows(&app).await;
    set(&mut form, "owner", &alex);
    let reply = sam.post(&edit, &pairs(&form)).await;
    assert_one_box_refused(
        &reply,
        "Not saved.",
        "owner",
        "Assets already has Checking tin · Alex. Pick another owner or name.",
        [
            ("name", "Old tin"),
            ("inside", assets.as_str()),
            ("owner", alex.as_str()),
        ],
        "the change of owner of an account renamed meanwhile",
    );
    assert_eq!(
        rows(&app).await,
        before,
        "the accounts after the refusal beside a name changed meanwhile"
    );
}

/// A name in use beside an owner the list does not offer: Lee, deactivated, who has a Checking
/// directly under Assets as the household has, a number no user has and one Nage never prints. The
/// create form and the change form each show one line, under Owner, and count one box: whose name it
/// would be is not known, so nothing is said of it. No row changes.
///
/// Proves: SPEC decision 288: a create form and a change form with a name in use and an owner outside the list answer 422 with one line, under Owner, and one box counted at the top
#[tokio::test]
async fn a_refused_owner_leaves_the_name_line_out() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await.to_string();
    let lee = app.add_named_user("lee", "Lee").await.id;
    app.add_account("Assets", "Checking", Some(lee)).await;
    app.deactivate(lee).await;
    let spare = app.add_account("Assets", "Spare", None).await;
    let edit = format!("/accounts/{spare}/edit");
    let shown = fields(&sam.get(&edit).await);
    let before = rows(&app).await;
    for owner in [lee.to_string(), String::from("987654"), format!("+{lee}")] {
        let sent = [
            ("name", "Checking"),
            ("inside", assets.as_str()),
            ("owner", owner.as_str()),
        ];
        let created = sam.post("/accounts/new?under=assets", &sent).await;
        let mut form = shown.clone();
        for (field, value) in sent {
            set(&mut form, field, value);
        }
        let changed = sam.post(&edit, &pairs(&form)).await;
        for (reply, not_done, what) in [
            (&created, "Not created.", "the create form"),
            (&changed, "Not saved.", "the change form"),
        ] {
            let what = format!("{what} with the owner {owner}");
            assert_eq!(
                reply.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "status of {what}:\n{}",
                reply.body
            );
            assert_eq!(
                reply.notices(),
                [(
                    String::from("alert"),
                    format!("{not_done} One box needs a change.")
                )],
                "the top of {what}"
            );
            assert_eq!(
                reply.refused_boxes(),
                [(String::from("owner"), String::from(OWNER_LINE))],
                "the boxes of {what}"
            );
            assert_eq!(value_of(reply, "name"), "Checking", "the name of {what}");
            assert_no_message(reply, &what);
        }
    }
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");
}

/// Sam's Purse is renamed Coins and given to Alex in one save, where Sam has a Coins and Alex a
/// Purse: the new name alone would meet Sam's, the new owner alone would meet Alex's, and where the
/// save ends nobody has the name. Both are saved at once, and the two others stay as they were.
///
/// Proves: SPEC decision 288, INV-28: a change form with a new name and a new owner, whose half-way states would each meet a namesake, answers 303 and both are saved
#[tokio::test]
async fn a_save_of_name_and_owner_together_ends_allowed() {
    let (app, mut sam) = household().await;
    let assets = app.account("Assets").await;
    let sam_id = admin(&app).await;
    let alex = app.add_named_user("alex", "Alex").await.id;
    let purse = app.add_account("Assets", "Purse", Some(sam_id)).await;
    app.add_account("Assets", "Coins", Some(sam_id)).await;
    app.add_account("Assets", "Purse", Some(alex)).await;
    let others = |all: Vec<Account>| -> Vec<Account> {
        all.into_iter()
            .filter(|account| account.id != purse)
            .collect()
    };
    let before = others(rows(&app).await);
    let edit = format!("/accounts/{purse}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    set(&mut sent, "name", "Coins");
    set(&mut sent, "owner", &alex.to_string());
    app.clock.advance(60);
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_see_other(
        &reply,
        &format!("/accounts/{purse}"),
        "the save of the name and the owner",
    );
    assert_eq!(
        reply.message_cookie().map(|(value, _)| value),
        Some(format!("account-changed.{purse}")),
        "the one-time message of the save"
    );
    let saved = row(&app, purse).await;
    assert_eq!(
        (saved.name.as_str(), saved.parent_id, saved.owner_user_id),
        ("Coins", Some(assets), Some(alex)),
        "the account after the save"
    );
    assert_eq!(saved.updated_at, app.clock.now(), "when it was changed");
    assert_eq!(
        others(rows(&app).await),
        before,
        "the other accounts after the save"
    );
}

/// Two people displayed as Sam, sam and one whose username holds markup, each with a Purse directly
/// under Assets, and Alex, whose display name nobody shares. The create form and the change form
/// write each Sam with the username in brackets, in the lines under Inside and in the choices under
/// Owner, and Alex as ever; so do the line of a create refused under Name and of a change refused
/// under Owner, and the clash page's line Owner under Saved now. The username is text everywhere.
///
/// Proves: SPEC decision 290: in a book with two people displayed as Sam the create form and the change form write each with the username in brackets under Inside and Owner, escaped as text, a refused form's line too, and the clash page's line Owner
#[tokio::test]
async fn the_forms_tell_two_people_of_one_display_name_apart() {
    const TWIN: &str = r#"<b>"sam"</b>"#;
    const TWIN_AS_TEXT: &str = "&#60;b&#62;&#34;sam&#34;&#60;/b&#62;";
    let (app, mut sam) = household().await;
    let sam_id = admin(&app).await;
    let twin = app.add_named_user(TWIN, "Sam").await.id;
    let alex = app.add_named_user("alex", "Alex").await.id;
    let sams = app.add_account("Assets", "Purse", Some(sam_id)).await;
    let twins = app.add_account("Assets", "Purse", Some(twin)).await;
    let alexs = app.add_account("Assets", "Purse", Some(alex)).await;
    let joint = app.add_account("Assets", "Purse", None).await;
    let no_tag = |reply: &Reply, what: &str| {
        for tag in ["<b>", "</b>"] {
            assert!(
                !reply.body.contains(tag),
                "{what} writes {tag} of the username as markup:\n{}",
                reply.body
            );
        }
    };

    let edit = format!("/accounts/{joint}/edit");
    for uri in ["/accounts/new?under=assets", edit.as_str()] {
        let form = sam.get(uri).await;
        assert_eq!(form.status, StatusCode::OK, "status of {uri}");
        for (list, value, written) in [
            (
                "inside",
                sams.to_string(),
                String::from("Purse · Sam (sam)"),
            ),
            (
                "inside",
                twins.to_string(),
                format!("Purse · Sam ({TWIN_AS_TEXT})"),
            ),
            ("inside", alexs.to_string(), String::from("Purse · Alex")),
            ("owner", sam_id.to_string(), String::from("Sam (sam)")),
            ("owner", twin.to_string(), format!("Sam ({TWIN_AS_TEXT})")),
            ("owner", alex.to_string(), String::from("Alex")),
        ] {
            assert_eq!(
                option(&form, list, &value)
                    .as_deref()
                    .and_then(|option| option.split_once('>'))
                    .map(|(_, text)| text),
                Some(written.as_str()),
                "the choice {value} of the list {list} on {uri}:\n{}",
                form.body
            );
        }
        no_tag(&form, uri);
    }

    let before = rows(&app).await;
    let created = sam
        .post(
            "/accounts/new?under=assets",
            &[
                ("name", "Purse"),
                ("inside", ""),
                ("owner", &twin.to_string()),
            ],
        )
        .await;
    let mut sent = fields(&sam.get(&edit).await);
    set(&mut sent, "owner", &twin.to_string());
    let changed = sam.post(&edit, &pairs(&sent)).await;
    for (reply, name, ending, what) in [
        (
            &created,
            "name",
            "Pick another name or owner.",
            "the refused create form",
        ),
        (
            &changed,
            "owner",
            "Pick another owner or name.",
            "the refused change form",
        ),
    ] {
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of {what}:\n{}",
            reply.body
        );
        assert_eq!(
            reply.refused_boxes(),
            [(
                name.to_owned(),
                format!("Assets already has Purse · Sam ({TWIN}). {ending}")
            )],
            "the boxes of {what}"
        );
        assert!(
            reply.body.contains(&format!(
                r#"<small class="problem">Assets already has Purse · Sam ({TWIN_AS_TEXT}). {ending}</small>"#
            )),
            "the line of {what} does not write the username as text:\n{}",
            reply.body
        );
        no_tag(reply, what);
    }
    assert_eq!(rows(&app).await, before, "the accounts after the refusals");

    let drawer = app.add_account("Assets", "Drawer", None).await;
    let edit = format!("/accounts/{drawer}/edit");
    for (theirs, mine, written) in [
        (twin, alex, format!("Sam ({TWIN_AS_TEXT})")),
        (sam_id, alex, String::from("Sam (sam)")),
        (alex, twin, String::from("Alex")),
    ] {
        let mut sent = fields(&sam.get(&edit).await);
        give(&app, drawer, Some(theirs)).await;
        set(&mut sent, "owner", &mine.to_string());
        let clash = sam.post(&edit, &pairs(&sent)).await;
        assert_eq!(
            clash.status,
            StatusCode::CONFLICT,
            "status of the change after another save gave the drawer away:\n{}",
            clash.body
        );
        let line = format!("<dt>Owner</dt><dd>{written}</dd>");
        assert!(
            main_of(&clash.body).contains(&line),
            "Saved now does not hold {line}:\n{}",
            clash.body
        );
        no_tag(&clash, "the clash page of the drawer");
    }
}

/// The name of an account that holds markup, quotes and an ampersand, and how a page writes it as
/// text.
const MARKED: &str = r#"<b>"Tom's" & tin</b>"#;
const MARKED_AS_TEXT: &str = "&#60;b&#62;&#34;Tom&#39;s&#34; &#38; tin&#60;/b&#62;";

/// Asserts that `reply`, the form `what` sent for the place [`MARKED`] archived meanwhile,
/// answers 422 with the line under Inside alone, which writes the name as text, and that the name
/// makes no element anywhere on the page.
fn assert_marked_place_refused(reply: &Reply, what: &str) {
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of {what}:\n{}",
        reply.body
    );
    let line = format!("{MARKED} is archived. Pick another place, or unarchive that one first.");
    assert_boxes(
        reply,
        [
            ("name", None),
            ("inside", Some(line.as_str())),
            ("owner", None),
        ],
        what,
    );
    assert!(
        main_of(&reply.body).contains(&format!(
            r#"<small class="problem">{MARKED_AS_TEXT} is archived. Pick another place, or unarchive that one first.</small>"#
        )),
        "the line under Inside of {what} does not write the name as text:\n{}",
        reply.body
    );
    for tag in ["<b>", "</b>"] {
        assert!(
            !reply.body.contains(tag),
            "{what} writes {tag} of the name as markup:\n{}",
            reply.body
        );
    }
    assert_no_message(reply, what);
}

/// The create form under Assets is opened while the place whose name holds markup is offered;
/// another window archives that place; the form, sent for it, comes back refused under Inside
/// with the name written as text, and writes nothing.
///
/// Proves: SPEC 5.3 with decision 282: the create form sent for a place archived meanwhile, whose name holds markup and quotes, answers 422 with the name written as text in the line under Inside, and no element comes from it
#[tokio::test]
async fn a_place_with_markup_is_text_in_the_line_under_inside_on_the_create_form() {
    let (app, mut sam) = household().await;
    let tin = app.add_account("Assets", MARKED, None).await;
    let mut sent = fields(&sam.get("/accounts/new?under=assets").await);
    archive(&app, tin).await;
    set(&mut sent, "name", "Coins");
    set(&mut sent, "inside", &tin.to_string());
    let before = rows(&app).await;
    let reply = sam.post("/accounts/new?under=assets", &pairs(&sent)).await;
    assert_marked_place_refused(&reply, "the create form");
    assert_eq!(rows(&app).await, before, "the accounts after the refusal");
}

/// The change form of Checking is opened while the place whose name holds markup is offered;
/// another window archives that place; the form, sent for it, comes back refused under Inside
/// with the name written as text, and writes nothing.
///
/// Proves: SPEC 5.3 with decision 282: the change form sent for a place archived meanwhile, whose name holds markup and quotes, answers 422 with the name written as text in the line under Inside, and no element comes from it
#[tokio::test]
async fn a_place_with_markup_is_text_in_the_line_under_inside_on_the_change_form() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let tin = app.add_account("Assets", MARKED, None).await;
    let edit = format!("/accounts/{checking}/edit");
    let mut sent = fields(&sam.get(&edit).await);
    archive(&app, tin).await;
    set(&mut sent, "inside", &tin.to_string());
    let before = rows(&app).await;
    let reply = sam.post(&edit, &pairs(&sent)).await;
    assert_marked_place_refused(&reply, "the change form");
    assert_eq!(rows(&app).await, before, "the accounts after the refusal");
}

/// What `html` holds after `open`, which it must hold exactly once, up to the next `close`: a
/// block of the shell.
fn block<'a>(html: &'a str, open: &str, close: &str) -> &'a str {
    assert_eq!(html.matches(open).count(), 1, "blocks {open} in:\n{html}");
    html.split(open)
        .nth(1)
        .and_then(|rest| rest.split(close).next())
        .unwrap_or_default()
}

/// The addresses the shell of `reply` marks as in view, in the HTML's order: on a phone (its top
/// and its bar) and on a computer (its rail).
fn in_view(reply: &Reply) -> [Vec<String>; 2] {
    let marked = |block: &str| -> Vec<String> {
        start_tags(block, "<a ")
            .into_iter()
            .filter(|tag| tag.contains(r#"aria-current="page""#))
            .map(|tag| attribute(tag, "href").unwrap_or_default())
            .collect()
    };
    let html = &reply.body;
    let top = block(html, r#"<header class="bar on-phone">"#, "</header>");
    let bar = block(html, r#"<nav class="tabs on-phone""#, "</nav>");
    let rail = block(html, r#"<header class="bar on-computer">"#, "</header>");
    [[marked(top), marked(bar)].concat(), marked(rail)]
}

/// Over HTTP, every answer of the account and opening-balance addresses that is a page: the
/// list, the choice of what to add, an account's, a category's and a built-in account's page, the
/// forms, those refused with 422, the pages of a change and of an opening balance that met another
/// save with 409, and the confirmations, those that cannot be done yet and a refused archive
/// among them. Each marks Accounts, and nothing else, in a phone's bar and in a computer's rail;
/// the page for an account number no account has marks nothing.
///
/// Proves: SPEC decision 277: over HTTP the accounts list, the choice of what to add, an account's page, the account and opening balance forms, a form refused with 422, a clash answered with 409 and the confirmations each mark Accounts, and nothing else, in a phone's bar and in a computer's rail, while the page for an account number no account has marks nothing
#[tokio::test]
async fn the_account_pages_mark_accounts_in_every_answer() {
    let (app, mut sam) = household().await;
    let checking = app.account("Assets:Checking").await;
    let cash = app.account("Assets:Cash").await;
    let savings = app.account("Assets:Savings").await;
    let groceries = app.account("Expenses:Groceries").await;
    let opening = app.account("Equity:Opening Balances").await;
    let old = app.add_account("Assets", "Old savings", None).await;
    archive(&app, old).await;
    app.open_balance(checking, "2026-09-30", 248_015).await;
    let edit = format!("/accounts/{cash}/edit");
    let mut stale = fields(&sam.get(&edit).await);
    rename(&app, cash, "Wallet").await;
    set(&mut stale, "name", "Purse");

    let mut answers: Vec<(String, StatusCode, Reply)> = Vec::new();
    for uri in [
        String::from("/accounts"),
        String::from("/accounts?archived=shown"),
        String::from("/accounts/new"),
        String::from("/accounts/new?under=assets"),
        String::from("/accounts/new?under=expenses"),
        format!("/accounts/new?under=assets&inside={savings}"),
        format!("/accounts/{checking}"),
        format!("/accounts/{groceries}"),
        format!("/accounts/{opening}"),
        format!("/accounts/{old}"),
        format!("/accounts/{checking}/edit"),
        format!("/accounts/{old}/edit"),
        format!("/accounts/{savings}/archive"),
        format!("/accounts/{checking}/archive"),
        format!("/accounts/{old}/unarchive"),
        format!("/accounts/{savings}/opening-balance"),
        format!("/accounts/{checking}/opening-balance"),
        format!("/accounts/{checking}/opening-balance/remove"),
    ] {
        let reply = sam.get(&uri).await;
        answers.push((format!("GET {uri}"), StatusCode::OK, reply));
    }
    let entering = [("date", "2026-09-29"), ("amount", "12.00")];
    let refused = [("date", ""), ("amount", "12.00")];
    let empty = [("name", ""), ("shown_name", "Checking")];
    let (unprocessable, conflict) = (StatusCode::UNPROCESSABLE_ENTITY, StatusCode::CONFLICT);
    for (uri, form, status) in [
        (
            String::from("/accounts/new?under=assets"),
            vec![("name", "")],
            unprocessable,
        ),
        (
            format!("/accounts/{checking}/edit"),
            empty.to_vec(),
            unprocessable,
        ),
        (edit, pairs(&stale), conflict),
        (
            format!("/accounts/{checking}/archive"),
            Vec::new(),
            unprocessable,
        ),
        (
            format!("/accounts/{savings}/opening-balance"),
            refused.to_vec(),
            unprocessable,
        ),
        (
            format!("/accounts/{checking}/opening-balance"),
            entering.to_vec(),
            conflict,
        ),
        (
            format!("/accounts/{checking}/opening-balance/remove"),
            vec![("entry", "987654"), ("version", "1")],
            conflict,
        ),
    ] {
        let reply = sam.post(&uri, &form).await;
        answers.push((format!("POST {uri}"), status, reply));
    }
    for (what, status, reply) in &answers {
        assert_eq!(reply.status, *status, "status of {what}:\n{}", reply.body);
        assert_eq!(
            in_view(reply),
            [["/accounts"], ["/accounts"]],
            "what {what} marks as in view on a phone and on a computer"
        );
    }

    let unknown = sam.get("/accounts/987654").await;
    assert_unknown(&unknown, "the page of an account number no account has");
    assert_eq!(
        in_view(&unknown),
        [Vec::<String>::new(), Vec::new()],
        "what the page of an account number no account has marks as in view"
    );
}

/// The classes `owner-N` among the words of the class of the start tag `tag`.
fn owner_colours(tag: &str) -> Vec<String> {
    attribute(tag, "class")
        .unwrap_or_default()
        .split_whitespace()
        .filter(|word| word.starts_with("owner-"))
        .map(str::to_owned)
        .collect()
}

/// Seven people, in the order they were added, each signed in on the page of an account they
/// own: the initial at a phone's top has one colour, the one the account's pill has on that page,
/// on the page of the joint account that holds it and on the list, which is 1 for the first
/// person, 2 for the second and so on, and 1 again for the seventh.
///
/// Proves: SPEC decisions 138 and 277: the initial at a phone's top carries the same owner colour as the pill of an account that person owns, colour 1 for the first user, 2 for the second and 1 again for the seventh
#[tokio::test]
async fn the_initial_wears_the_colour_of_the_persons_pill() {
    let (app, sam) = household().await;
    let mut people = vec![("Sam", admin(&app).await, sam)];
    for (username, display_name) in [
        ("alex", "Alex"),
        ("robin", "Robin"),
        ("kim", "Kim"),
        ("lee", "Lee"),
        ("jo", "Jo"),
        ("max", "Max"),
    ] {
        let user = app.add_named_user(username, display_name).await;
        let client = app.signed_in(username, OTHER_PASSWORD).await;
        people.push((display_name, user.id, client));
    }
    let shelf = app.add_account("Assets", "Shelf", None).await;
    for ((name, id, mut client), colour) in people.into_iter().zip([1, 2, 3, 4, 5, 6, 1]) {
        let account = app
            .add_account("Assets:Shelf", &format!("Jar of {name}"), Some(id))
            .await;
        let expected = [format!("owner-{colour}")];
        for uri in [
            format!("/accounts/{account}"),
            format!("/accounts/{shelf}"),
            String::from("/accounts"),
        ] {
            let page = client.get(&uri).await;
            assert_eq!(page.status, StatusCode::OK, "status of {uri} for {name}");
            let top = block(&page.body, r#"<header class="bar on-phone">"#, "</header>");
            let initial = start_tags(top, "<a ")
                .into_iter()
                .find(|tag| attribute(tag, "href").as_deref() == Some("/account"))
                .unwrap_or_else(|| panic!("no initial on {uri} for {name}:\n{top}"));
            assert_eq!(
                owner_colours(initial),
                expected,
                "the colour of the initial of {name} on {uri}: {initial}"
            );
            let main = main_of(&page.body);
            let pill = start_tags(main, "<small ")
                .into_iter()
                .find(|tag| main.contains(&format!("{tag}{name}</small>")))
                .unwrap_or_else(|| panic!("no pill of {name} on {uri}:\n{main}"));
            assert_eq!(
                owner_colours(pill),
                expected,
                "the colour of the pill of {name} on {uri}: {pill}"
            );
        }
    }
}

/// The rail of the home page and of the accounts list holds one form, with one button, Sign out,
/// and no field. Sent as a browser sends it from the page, it ends the session, clears the cookie
/// and leads to the sign-in page; a request with the old cookie then leads there too.
///
/// Proves: SPEC decision 277 with INV-27: the one form of the rail, read from the home page and from the accounts list and sent as a browser sends it, ends the session and leads to the sign-in page, and the next request with the old cookie leads there too
#[tokio::test]
async fn sign_out_from_the_rail_ends_the_session() {
    let (app, first) = household().await;
    let second = app.signed_in(ADMIN, PASSWORD).await;
    for (uri, mut client) in [("/", first), ("/accounts", second)] {
        let page = client.get(uri).await;
        assert_eq!(page.status, StatusCode::OK, "status of {uri}");
        let rail = block(
            &page.body,
            r#"<header class="bar on-computer">"#,
            "</header>",
        );
        let forms = start_tags(rail, "<form");
        assert!(
            forms.len() == 1
                && attribute(forms[0], "method").as_deref() == Some("post")
                && !rail.contains("<input")
                && rail.matches("<button").count() == 1
                && rail.contains(r#"<button type="submit">Sign out</button></form>"#),
            "the rail of {uri} does not hold the one form of Sign out:\n{rail}"
        );
        let action = attribute(forms[0], "action").unwrap_or_default();
        let token = client
            .cookie
            .clone()
            .unwrap_or_else(|| panic!("the client of {uri} holds no session cookie"));
        assert!(
            app.session_of(&token).await.is_some(),
            "the session before Sign out from {uri}"
        );

        let reply = client.post(&action, &[]).await;
        assert_see_other(&reply, "/login", &format!("Sign out from {uri}"));
        assert!(
            reply.clears_the_cookie(),
            "Sign out from {uri} does not clear the cookie: {:?}",
            reply.set_cookies()
        );
        assert!(
            app.session_of(&token).await.is_none(),
            "the session after Sign out from {uri}"
        );
        client.cookie = Some(token);
        let after = client.get(uri).await;
        assert!(
            after.status == StatusCode::SEE_OTHER
                && after
                    .location()
                    .is_some_and(|to| to == "/login" || to.starts_with("/login?next=")),
            "{uri} with the old cookie answers {} and leads to {:?}",
            after.status,
            after.location()
        );
    }
}
