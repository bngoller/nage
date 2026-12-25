//! Changing one's own password (SPEC 5.3, W14, decisions 111, 112, 116 and 117): the page at
//! `/account/password`, an accepted change, the refusals, its share of the pause after wrong
//! passwords, and the one-time message of a change that another change or a reset overtook.

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use nage_core::password::{self, PasswordError, Verification};
use nage_core::test_support::{CHEAP_HASH_PARAMS, cheap_hash};
use nage_core::users::{self, Credentials, NewUser, PasswordChangeError};
use nage_core::words::NotDone;
use nage_web::Hashing;
use nage_web::messages::{Notice, Refusal};

use common::app::{
    ADMIN, App, Client, Gate, OTHER, OTHER_PASSWORD, Options, PASSWORD, Reply, Req, WRONG_PASSWORD,
    alone_at_a_gate, assert_one_alert, attribute, control, main_of,
};
use common::start_tags;

/// The password the tests change to.
const NEW_PASSWORD: &str = "tulip window 99";

/// A change-password form.
async fn change(client: &mut Client, current: &str, new: &str, again: &str) -> Reply {
    client
        .post(
            "/account/password",
            &[
                ("current_password", current),
                ("new_password", new),
                ("new_password_again", again),
            ],
        )
        .await
}

/// Asserts that `reply` writes no password back: the three boxes hold no value and none of
/// `typed` is anywhere in the page.
fn assert_no_password_written_back(reply: &Reply, typed: &[&str], what: &str) {
    for name in ["current_password", "new_password", "new_password_again"] {
        let tag = control(&reply.body, name);
        assert_eq!(
            attribute(tag, "value"),
            None,
            "the box {name} of {what} holds a value: {tag}"
        );
    }
    for password in typed {
        assert!(
            !reply.body.contains(password),
            "{what} holds the typed password {password:?}:\n{}",
            reply.body
        );
    }
}

/// `GET /account/password` with a session answers 200 with a plain form that posts to
/// `/account/password` and asks for the current password first, then the new one twice: three
/// boxes of type `password` without a value, with the `autocomplete` values `current-password`,
/// `new-password` and `new-password`. The trail leads back to the page behind the name by the
/// display name, for a user whose display name is not the username, and the page never says the
/// username; it has no Sign out button of its own, and keeps the title `Nage`. Any user reaches
/// it, admin or not. The page goes by the username, not the display name: five wrong current
/// passwords pause a sign-in for that username, and a minute later the right current password
/// changes the password.
///
/// Proves: decision 112 (the page at `/account/password`; the current password first, then
/// the new one twice; the page checks the current password for the signed-in user's username),
/// decision 278 (the trail; nothing on the form says who is signed in; no Sign out button of
/// its own), decision 111 (the page's
/// failures count for the username), decision 105 (the `autocomplete` values), SPEC W14
/// (every user changes their own password).
#[tokio::test]
async fn the_change_password_page_asks_for_the_current_password_first() {
    let app = App::with_book().await;
    let admin = app.credentials(ADMIN).await.user.id;
    let alexandra = NewUser {
        username: String::from(OTHER),
        display_name: String::from("Alexandra"),
        password_hash: cheap_hash(OTHER_PASSWORD),
        is_admin: false,
    };
    let mut tx = app.write().await;
    users::create_user(&mut tx, Some(admin), app.clock.now(), &alexandra)
        .await
        .unwrap_or_else(|error| panic!("cannot add {OTHER}: {error}"));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("cannot commit adding {OTHER}: {error}"));
    let mut client = app.signed_in(OTHER, OTHER_PASSWORD).await;
    let reply = client.get("/account/password").await;
    assert_eq!(reply.status, StatusCode::OK, "GET /account/password status");
    let html = &reply.body;
    assert!(
        html.contains("<title>Nage</title>"),
        "the title of the change-password page:\n{html}"
    );
    let main = main_of(html);
    assert!(
        main.contains(r#"<a href="/account">Alexandra</a>"#) && !main.contains(OTHER),
        "the trail does not lead back by the display name, or the page names the username:\n{main}"
    );
    let forms = start_tags(main, "<form");
    assert_eq!(
        forms.len(),
        1,
        "forms of the change-password page itself, beside the shell: {forms:?}"
    );
    assert!(
        forms[0].contains(r#"method="post""#) && forms[0].contains(r#"action="/account/password""#),
        "the page's form does not post to /account/password: {}",
        forms[0]
    );
    assert!(
        !main.contains("Sign out"),
        "the change-password page has a Sign out button of its own:\n{main}"
    );
    assert!(
        !html.contains("hx-"),
        "the change-password page uses an htmx attribute:\n{html}"
    );
    let mut positions = Vec::new();
    for (name, autocomplete) in [
        ("current_password", "current-password"),
        ("new_password", "new-password"),
        ("new_password_again", "new-password"),
    ] {
        let tag = control(html, name);
        assert_eq!(
            attribute(tag, "type").as_deref(),
            Some("password"),
            "type of the box {name}: {tag}"
        );
        assert_eq!(
            attribute(tag, "autocomplete").as_deref(),
            Some(autocomplete),
            "autocomplete of the box {name}: {tag}"
        );
        assert_eq!(
            attribute(tag, "value"),
            None,
            "the box {name} holds a value: {tag}"
        );
        positions.push(html.find(tag).unwrap_or_default());
    }
    assert!(
        positions[0] < positions[1] && positions[1] < positions[2],
        "the boxes are not in the order current, new, new again: {positions:?}"
    );
    assert!(
        !reply.shows(&Notice::PasswordChanged.to_string()),
        "the page confirms a change nobody made:\n{html}"
    );

    for number in 1..=5 {
        let reply = change(&mut client, WRONG_PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of wrong current password {number}"
        );
    }
    let sign_in = app
        .client()
        .post(
            "/login",
            &[("username", OTHER), ("password", OTHER_PASSWORD)],
        )
        .await;
    assert_eq!(
        sign_in.status,
        StatusCode::TOO_MANY_REQUESTS,
        "status of a sign-in for alex after five wrong current passwords"
    );
    app.clock.advance(60);
    let reply = change(&mut client, OTHER_PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of the change a minute later:\n{}",
        reply.body
    );
}

/// An accepted change answers 303 to the page behind the name, and the next page opened, here the
/// change-password page, confirms the change and says that the other devices are signed out. The
/// new hash is stored (one hash made, the
/// current password verified once), `updated_by` is the user and `updated_at` the clock's
/// instant; the old password no longer signs in and the new one does; the user's session on
/// another device is refused from then on, while the one that made the change stays signed
/// in; another user's session is untouched.
///
/// Proves: SPEC 5.3 (changing one's own password revokes the user's other sessions),
/// decision 112 (the confirmation, the session in use kept), decision 278 (where it leads),
/// INV-26's Core half for the change (`updated_by`, `updated_at`), decision 93.
#[tokio::test]
async fn a_change_stores_the_new_hash_stamps_the_user_and_signs_the_other_devices_out() {
    let app = App::with_book().await;
    app.add_user(OTHER, OTHER_PASSWORD).await;
    let mut here = app.signed_in(ADMIN, PASSWORD).await;
    let mut elsewhere = app.signed_in(ADMIN, PASSWORD).await;
    let mut other = app.signed_in(OTHER, OTHER_PASSWORD).await;
    let before = app.credentials(ADMIN).await;
    assert_eq!(before.user.updated_at, None, "updated_at before the change");
    let hashes_before = app.work.hashes();
    let verifications_before = app.work.verifications();

    app.clock.advance(100);
    let reply = change(&mut here, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of the change:\n{}",
        reply.body
    );
    assert_eq!(
        reply.location(),
        Some("/account"),
        "where an accepted change leads"
    );
    assert_eq!(
        app.work.hashes(),
        hashes_before + 1,
        "hashes made by a change"
    );
    assert_eq!(
        app.work.verifications(),
        verifications_before + 1,
        "verifications of a change"
    );

    let page = here.get("/account/password").await;
    assert_eq!(
        page.status,
        StatusCode::OK,
        "GET of the change-password page after the change, on the device that made it"
    );
    assert!(
        page.shows(&Notice::PasswordChanged.to_string()),
        "the page does not confirm the change:\n{}",
        page.body
    );

    let after = app.credentials(ADMIN).await;
    assert_eq!(
        after.user.updated_by,
        Some(after.user.id),
        "who changed the user"
    );
    assert_eq!(
        after.user.updated_at,
        Some(app.clock.now()),
        "when the user was changed"
    );
    assert_ne!(after.password_hash, before.password_hash, "the stored hash");
    assert_eq!(
        password::verify(NEW_PASSWORD, &after.password_hash),
        Verification::Verified,
        "the stored hash against the new password"
    );

    let reply = elsewhere.get("/").await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "GET / on the user's other device after the change"
    );
    assert_eq!(
        other.get("/").await.status,
        StatusCode::OK,
        "GET / of another user after the change"
    );
    assert_eq!(app.session_rows().await, 2, "sessions after the change");

    let old = app
        .client()
        .post("/login", &[("username", ADMIN), ("password", PASSWORD)])
        .await;
    assert_eq!(
        old.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a sign-in with the old password"
    );
    app.signed_in(ADMIN, NEW_PASSWORD).await;
}

/// Both passwords of a change are taken exactly as typed. A user whose password has a space at each
/// end types it so as the current one, and is refused without the spaces; the new one, with a space
/// at each end as well, is saved with them: signing in works with the spaces and not without them.
///
/// Proves: SPEC 5.3 and decision 107 (a password is verified and saved as typed, never trimmed),
/// through the change-password page.
#[tokio::test]
async fn a_change_takes_both_passwords_as_typed() {
    let app = App::with_book().await;
    let (current, new) = (" battery staple 7 ", " tulip window 99 ");
    app.add_user(OTHER, current).await;
    let mut client = app.signed_in(OTHER, current).await;
    let refused = change(&mut client, current.trim(), new, new).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a change whose current password lacks its spaces"
    );
    assert_eq!(
        refused.refused_boxes(),
        [(
            String::from("current_password"),
            Refusal::CurrentPasswordWrong.to_string()
        )],
        "the boxes of a change whose current password lacks its spaces"
    );
    let reply = change(&mut client, current, new, new).await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of a change whose passwords have a space at each end:\n{}",
        reply.body
    );
    let trimmed = app
        .client()
        .post("/login", &[("username", OTHER), ("password", new.trim())])
        .await;
    assert_eq!(
        trimmed.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a sign-in with the new password without its spaces"
    );
    app.signed_in(OTHER, new).await;
}

/// A refused change shows every problem at once, with 422: a wrong current password, a new password
/// of nine characters and a second box that differs give the count and three problems together.
/// The current password is verified whatever else the form holds; nothing is hashed and nothing is
/// written: the stored hash, the stamps and the user's other session stay as they were, and no
/// password is written back. With the right current password and a second box that differs, only
/// that one problem is shown.
///
/// Proves: decision 112 (the current password first; the new one meets decision 107's rules;
/// the form follows decision 105's rules), decision 105 (every problem at once, 422, the
/// passwords never written back), INV-28.
#[tokio::test]
async fn a_refused_change_shows_every_problem_at_once_and_writes_nothing() {
    let app = App::with_book().await;
    let mut here = app.signed_in(ADMIN, PASSWORD).await;
    let mut elsewhere = app.signed_in(ADMIN, PASSWORD).await;
    let before = app.credentials(ADMIN).await;
    let hashes_before = app.work.hashes();
    let verifications_before = app.work.verifications();

    let reply = change(&mut here, WRONG_PASSWORD, "Zq7!xw-p9", "Vb3?other-pw").await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a change with three problems"
    );
    for (what, message) in [
        (
            "what was not done and the count",
            Refusal::BoxesNeedAChange {
                not_done: NotDone::Saved,
                boxes: 3,
            }
            .to_string(),
        ),
        (
            "the current password's problem",
            Refusal::CurrentPasswordWrong.to_string(),
        ),
        (
            "the new password's problem",
            PasswordError::TooShort.to_string(),
        ),
        (
            "the second box's problem",
            Refusal::NewPasswordsDiffer.to_string(),
        ),
    ] {
        assert!(
            reply.shows(&message),
            "the refused change does not show {what} ({message}):\n{}",
            reply.body
        );
    }
    assert_no_password_written_back(
        &reply,
        &[WRONG_PASSWORD, "Zq7!xw-p9", "Vb3?other-pw"],
        "the refused change",
    );
    assert_eq!(
        app.work.verifications(),
        verifications_before + 1,
        "verifications of a refused change"
    );
    assert_eq!(
        app.work.hashes(),
        hashes_before,
        "hashes made by a refused change"
    );

    let reply = change(&mut here, PASSWORD, NEW_PASSWORD, "tulip window 98").await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a change whose second box differs"
    );
    assert!(
        reply.shows(&Refusal::NewPasswordsDiffer.to_string()),
        "the second box's problem is not shown:\n{}",
        reply.body
    );
    for absent in [
        Refusal::CurrentPasswordWrong.to_string(),
        PasswordError::TooShort.to_string(),
    ] {
        assert!(
            !reply.shows(&absent),
            "a box without a problem shows one ({absent}):\n{}",
            reply.body
        );
    }
    assert_no_password_written_back(
        &reply,
        &[PASSWORD, NEW_PASSWORD, "tulip window 98"],
        "the change whose second box differs",
    );

    let after = app.credentials(ADMIN).await;
    assert_eq!(after, before, "the user after two refused changes");
    assert_eq!(
        elsewhere.get("/").await.status,
        StatusCode::OK,
        "GET / on the user's other device after two refused changes"
    );
    assert_eq!(
        app.session_rows().await,
        2,
        "sessions after two refused changes"
    );
}

/// An accepted change answers 303 to the page behind the name and sets one cookie, the one-time
/// message's: the fixed code and nothing of the confirmation's words, for the whole site, out of
/// a script's reach and for a minute. The session in use keeps its cookie and stays valid. No
/// page is opened afterwards.
///
/// Proves: SPEC decisions 112, 117 and 278: an accepted change answers 303 to /account and sets exactly one cookie, the message's, which holds the code password-changed and never text, with Path=/, HttpOnly, SameSite=Lax and a short lifetime; the session cookie in use stays as it was; the test opens no page afterwards
#[tokio::test]
async fn an_accepted_change_leads_to_the_page_behind_the_name_with_one_message_cookie() {
    let app = App::with_book().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let token = client
        .cookie
        .clone()
        .unwrap_or_else(|| panic!("the signed-in client holds no cookie"));
    let reply = change(&mut client, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of the change:\n{}",
        reply.body
    );
    assert_eq!(
        reply.location(),
        Some("/account"),
        "where an accepted change leads"
    );
    assert_eq!(
        reply.message_cookie(),
        Some((
            String::from("password-changed"),
            ["HttpOnly", "Max-Age=60", "Path=/", "SameSite=Lax"]
                .map(str::to_owned)
                .to_vec()
        )),
        "the message cookie of an accepted change"
    );
    assert_eq!(
        reply.set_cookies().len(),
        1,
        "the cookies an accepted change sets: {:?}",
        reply.set_cookies()
    );
    assert_eq!(
        client.cookie.as_deref(),
        Some(token.as_str()),
        "the session cookie after the change"
    );
    assert!(
        app.session_of(&token).await.is_some(),
        "the session that made the change is no longer valid"
    );
}

/// Every way the three boxes can be refused, one, two and all three of them: the answer is the
/// form with 422, at its top, between the trail and the heading, one alert with what was not done
/// and the count of exactly the refused boxes, and each refused box, and no other, marked with its
/// own line under it, a line that stands nowhere else. The page is in the shell, the person marked
/// by the initial of a phone and by the name of a computer. No cookie is set, no hash made and
/// the user stays as stored.
///
/// Proves: SPEC decisions 112 and 279: a change refused in one, two and three boxes answers 422 with one alert, after the trail and above the heading, that says Not saved. and counts exactly the refused boxes, each line once and under its own box, aria-invalid on those boxes and no other, in the shell with the person marked on both devices, and no cookie
#[tokio::test]
async fn a_refused_change_counts_its_boxes_and_puts_each_line_under_its_box() {
    let app = App::with_book().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let before = app.credentials(ADMIN).await;
    let hashes_before = app.work.hashes();
    for (current, new, again) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, false),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ] {
        let what = format!("a change refused in current {current}, new {new}, again {again}");
        let typed_new = if new { "123456789" } else { NEW_PASSWORD };
        let reply = change(
            &mut client,
            if current { WRONG_PASSWORD } else { PASSWORD },
            typed_new,
            if again { "tulip window 98" } else { typed_new },
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of {what}"
        );
        let expected: Vec<(String, String)> = [
            (
                current,
                "current_password",
                "That is not your current password.",
            ),
            (
                new,
                "new_password",
                "Too short. Use at least 10 characters.",
            ),
            (again, "new_password_again", "The two new passwords differ."),
        ]
        .into_iter()
        .filter(|(refused, _, _)| *refused)
        .map(|(_, name, line)| (name.to_owned(), line.to_owned()))
        .collect();
        let top = match expected.len() {
            1 => "Not saved. One box needs a change.",
            2 => "Not saved. Two boxes need a change.",
            _ => "Not saved. Three boxes need a change.",
        };
        assert_one_alert(&reply, top, &what);
        assert!(
            reply.body.contains(r#"<nav class="trail""#),
            "{what} has no trail:\n{}",
            reply.body
        );
        assert_eq!(reply.refused_boxes(), expected, "the boxes of {what}");
        for (_, line) in &expected {
            assert_eq!(
                reply.text().matches(line.as_str()).count(),
                1,
                "how often {what} says {line:?}:\n{}",
                reply.body
            );
        }
        let marked: Vec<&str> = start_tags(&reply.body, "<a ")
            .into_iter()
            .filter(|tag| tag.contains(r#"aria-current="page""#))
            .collect();
        assert!(
            matches!(marked.as_slice(), [phone, computer]
                if phone.contains(r#"class="me "#)
                    && computer.contains(r#"class="who""#)
                    && marked.iter().all(|tag| tag.contains(r#"href="/account""#))),
            "what the shell of {what} marks as in view: {marked:?}"
        );
        assert!(
            reply.set_cookies().is_empty(),
            "{what} sets a cookie: {:?}",
            reply.set_cookies()
        );
    }
    assert_eq!(
        app.credentials(ADMIN).await,
        before,
        "the user after the refused changes"
    );
    assert_eq!(
        app.work.hashes(),
        hashes_before,
        "hashes made by the refused changes"
    );
}

/// A change whose user is deactivated while the current password is being checked (the check is
/// held open by the hashing double until the deactivation is committed) is refused by the core
/// inside the save, though every box was right: 422, and at the top alone what was not done and
/// the core's line, with no count and no box marked. No cookie is set, and nothing is written:
/// the user and their two sessions stay as the deactivation left them.
///
/// Proves: SPEC decisions 112 and 279 with INV-28: a change whose user was deactivated while the current password was checked answers 422 with Not saved. and the core's line at the top alone, no count, no box marked, no message set, and the stored hash stays
#[tokio::test]
async fn a_change_the_core_refuses_says_why_at_the_top_alone() {
    let gate = Gate::unarmed();
    let held = Arc::clone(&gate);
    let hashing = Hashing::new(
        |password| password::hash(CHEAP_HASH_PARAMS, password),
        move |password, stored_hash| {
            held.pass();
            password::verify(password, stored_hash)
        },
    );
    let app = App::start_with(Options {
        hashing: Some(hashing),
        ..Options::default()
    })
    .await;
    app.set_up().await;
    let other = app.add_user(OTHER, OTHER_PASSWORD).await;
    let mut client = app.signed_in(OTHER, OTHER_PASSWORD).await;
    app.signed_in(OTHER, OTHER_PASSWORD).await;
    let hash_before = app.credentials(OTHER).await.password_hash;
    gate.arm();
    let (reply, (credentials, sessions)) = tokio::join!(
        change(&mut client, OTHER_PASSWORD, NEW_PASSWORD, NEW_PASSWORD),
        async {
            gate.wait_entered(1).await;
            app.deactivate(other.id).await;
            let left = (app.credentials(OTHER).await, app.session_rows().await);
            gate.open();
            left
        }
    );
    let what = "a change whose user was deactivated meanwhile";
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of {what}"
    );
    assert_one_alert(
        &reply,
        "Not saved. alex is deactivated. Ask an admin.",
        what,
    );
    assert_eq!(reply.refused_boxes(), [], "the boxes of {what}");
    assert!(
        !reply.shows("a change."),
        "{what} counts boxes:\n{}",
        reply.body
    );
    assert!(
        reply.set_cookies().is_empty(),
        "{what} sets a cookie: {:?}",
        reply.set_cookies()
    );
    let after = app.credentials(OTHER).await;
    assert_eq!(
        after.password_hash, hash_before,
        "the stored hash after {what}"
    );
    assert_eq!(after, credentials, "the user after {what}");
    assert_eq!(
        app.session_rows().await,
        sessions,
        "the sessions after {what}"
    );
}

/// A wrong current password counts toward the pause for the user's username, with the wrong
/// passwords typed at the sign-in page: after three there and two here, the next change is
/// refused with 429, a `Retry-After` of 60 seconds and the form saying how long to wait,
/// without the current password being checked, though it is right this time; a sign-in for
/// that username is paused as well. A minute later the change is accepted. Twelve wrong
/// current passwords sent together after that get no more checked answers than twelve sent
/// one after another, since the pause is decided again when each verification ends: five are
/// answered 422, and seven 429 with a `Retry-After` of 60 seconds and the form saying how
/// long to wait. A minute later a sixth wrong one starts the pause of two minutes: a change
/// sent during it, also one whose new password is too short and one whose two new passwords
/// differ, is refused unchecked with 429 and a `Retry-After` of 120 seconds, Wait 2 minutes.
/// at the top alone and no box marked.
///
/// Proves: decision 111 (a wrong current password on the change-password page counts for
/// the signed-in user's username; a paused attempt is refused unchecked with 429; attempts
/// sent together are held to the same number of checked answers as attempts sent one after
/// another), decision 112, SPEC 5.3's rate limit as decision 111 amends it.
#[tokio::test]
async fn a_wrong_current_password_counts_toward_the_pause() {
    let app = App::with_book().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    for number in 1..=3 {
        let reply = app
            .client()
            .post(
                "/login",
                &[("username", "SAM"), ("password", WRONG_PASSWORD)],
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of wrong sign-in {number}"
        );
    }
    for number in 1..=2 {
        let reply = change(&mut client, WRONG_PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "status of wrong current password {number}"
        );
        assert!(
            reply.shows(&Refusal::CurrentPasswordWrong.to_string()),
            "wrong current password {number} is not named:\n{}",
            reply.body
        );
    }
    let before = app.credentials(ADMIN).await;
    let verifications_before = app.work.verifications();

    let paused = change(&mut client, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        paused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "status of a change during the pause"
    );
    assert_eq!(
        paused.header("retry-after"),
        Some("60"),
        "Retry-After of a change during the pause"
    );
    assert!(
        paused.shows(&Refusal::PasswordCheckPaused { seconds: 60 }.to_string()),
        "the paused change does not say how long to wait:\n{}",
        paused.body
    );
    assert_no_password_written_back(&paused, &[PASSWORD, NEW_PASSWORD], "the paused change");
    assert_eq!(
        app.work.verifications(),
        verifications_before,
        "verifications of a change during the pause"
    );
    assert_eq!(
        app.credentials(ADMIN).await,
        before,
        "the user after a change during the pause"
    );
    let sign_in = app
        .client()
        .post("/login", &[("username", ADMIN), ("password", PASSWORD)])
        .await;
    assert_eq!(
        sign_in.status,
        StatusCode::TOO_MANY_REQUESTS,
        "status of a sign-in for the username during the pause"
    );

    app.clock.advance(60);
    let reply = change(&mut client, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of the change a minute later:\n{}",
        reply.body
    );

    let wrong = || {
        let mut device = app.client();
        device.cookie = client.cookie.clone();
        async move {
            change(
                &mut device,
                WRONG_PASSWORD,
                "tulip window 98",
                "tulip window 98",
            )
            .await
        }
    };
    let (a, b, c, d, e, f, g, h, i, j, k, l) = tokio::join!(
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong(),
        wrong()
    );
    let replies = [a, b, c, d, e, f, g, h, i, j, k, l];
    let wait = Refusal::PasswordCheckPaused { seconds: 60 }.to_string();
    let checked = replies
        .iter()
        .filter(|reply| reply.status == StatusCode::UNPROCESSABLE_ENTITY)
        .count();
    let waiting = replies
        .iter()
        .filter(|reply| {
            reply.status == StatusCode::TOO_MANY_REQUESTS
                && reply.header("retry-after") == Some("60")
                && reply.shows(&wait)
        })
        .count();
    assert_eq!(
        (checked, waiting),
        (5, 7),
        "answers 422 and 429 to twelve wrong current passwords sent together"
    );

    app.clock.advance(60);
    let sixth = change(&mut client, WRONG_PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        sixth.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of the sixth wrong current password, a minute later"
    );
    let verifications_before = app.work.verifications();
    for (new, again, what) in [
        (
            "tulip window 98",
            "tulip window 98",
            "a change during the pause of two minutes",
        ),
        (
            "123456789",
            "123456789",
            "a change to a short password during the pause of two minutes",
        ),
        (
            "tulip window 98",
            "tulip window 97",
            "a change to two passwords that differ during the pause of two minutes",
        ),
    ] {
        let reply = change(&mut client, NEW_PASSWORD, new, again).await;
        assert_eq!(
            (reply.status, reply.header("retry-after")),
            (StatusCode::TOO_MANY_REQUESTS, Some("120")),
            "status and Retry-After of {what}:\n{}",
            reply.body
        );
        assert_one_alert(
            &reply,
            "Not saved. Too many wrong passwords. Wait 2 minutes.",
            what,
        );
        assert_eq!(reply.refused_boxes(), [], "the boxes of {what}");
        assert_no_password_written_back(&reply, &[NEW_PASSWORD, new, again], what);
    }
    assert_eq!(
        app.work.verifications(),
        verifications_before,
        "verifications of the changes during the pause of two minutes"
    );
}

/// The right current password of a change that was let through before the pause for the username
/// began, and whose check ends during it, changes nothing: its verification is held open by the
/// hashing double until five wrong sign-ins have started the pause, and the change is then answered
/// as one during the pause, with 429, the wait as the one alert at the top, no box marked and no
/// cookie, and the user stays as stored. A minute later the same form is accepted, so the attempt
/// did not count.
///
/// Proves: decision 111 (a change whose check of the current password ends after a pause for the username began is answered as one during the pause, whatever that password, saves nothing and does not count)
#[tokio::test]
async fn a_right_current_password_whose_check_ends_during_a_pause_changes_nothing() {
    let gate = Gate::unarmed();
    let held = Arc::clone(&gate);
    let hashing = Hashing::new(
        |password| password::hash(CHEAP_HASH_PARAMS, password),
        move |password, stored_hash| {
            // The wrong passwords pass freely while the right one is held.
            if password == PASSWORD {
                held.pass();
            }
            password::verify(password, stored_hash)
        },
    );
    let app = App::start_with(Options {
        hashing: Some(hashing),
        ..Options::default()
    })
    .await;
    app.set_up().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let before = app.credentials(ADMIN).await;
    // The wrong sign-ins need a permit each while the change holds one.
    let alone = alone_at_a_gate().await;
    gate.arm();
    let (reply, ()) = tokio::join!(
        change(&mut client, PASSWORD, NEW_PASSWORD, NEW_PASSWORD),
        async {
            gate.wait_entered(1).await;
            for number in 1..=5 {
                let wrong = app
                    .client()
                    .post(
                        "/login",
                        &[("username", ADMIN), ("password", WRONG_PASSWORD)],
                    )
                    .await;
                assert_eq!(
                    wrong.status,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "status of wrong sign-in {number}"
                );
            }
            gate.open();
        }
    );
    drop(alone);
    let what = "a change whose right current password was checked before the pause";
    assert_eq!(
        reply.status,
        StatusCode::TOO_MANY_REQUESTS,
        "status of {what}"
    );
    assert_eq!(
        reply.header("retry-after"),
        Some("60"),
        "Retry-After of {what}"
    );
    assert_one_alert(
        &reply,
        "Not saved. Too many wrong passwords. Wait 1 minute.",
        what,
    );
    assert_eq!(reply.refused_boxes(), [], "the boxes of {what}");
    assert!(
        reply.set_cookies().is_empty(),
        "{what} sets a cookie: {:?}",
        reply.set_cookies()
    );
    assert_eq!(
        app.credentials(ADMIN).await,
        before,
        "the user after {what}"
    );

    app.clock.advance(60);
    let reply = change(&mut client, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of the change a minute later:\n{}",
        reply.body
    );
}

/// What a change of password left behind whose check of the current password ended in a pause
/// begun meanwhile ([`change_checked_into_a_pause`]).
struct CheckedIntoAPause {
    app: App,
    reply: Reply,
    /// The admin with the stored hash, as they were before the change was sent.
    before: Credentials,
}

/// Sends the change of `current` into `new`, with `again` in the box New password again, as the
/// admin, and holds its check of `current` inside the hashing double until wrong sign-ins, whose own
/// checks pass freely, have started a pause for the username: `failures` of them, five or six, the
/// first five in the instant the change was sent, which start the pause of one minute, and the sixth
/// once that minute has passed, which starts one of two. `current` is not [`WRONG_PASSWORD`], which
/// the sign-ins type.
async fn change_checked_into_a_pause(
    current: &'static str,
    (new, again): (&str, &str),
    failures: usize,
) -> CheckedIntoAPause {
    let gate = Gate::unarmed();
    let held = Arc::clone(&gate);
    let hashing = Hashing::new(
        |password| password::hash(CHEAP_HASH_PARAMS, password),
        move |password, stored_hash| {
            if password == current {
                held.pass();
            }
            password::verify(password, stored_hash)
        },
    );
    let app = App::start_with(Options {
        hashing: Some(hashing),
        ..Options::default()
    })
    .await;
    app.set_up().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let before = app.credentials(ADMIN).await;
    // The wrong sign-ins need a permit each while the change holds one.
    let alone = alone_at_a_gate().await;
    gate.arm();
    let (reply, ()) = tokio::join!(change(&mut client, current, new, again), async {
        gate.wait_entered(1).await;
        for number in 1..=failures {
            if number > 5 {
                app.clock.advance(60);
            }
            let wrong = app
                .client()
                .post(
                    "/login",
                    &[("username", ADMIN), ("password", WRONG_PASSWORD)],
                )
                .await;
            assert_eq!(
                wrong.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "status of wrong sign-in {number}"
            );
        }
        gate.open();
    });
    drop(alone);
    CheckedIntoAPause { app, reply, before }
}

/// Asserts that the change `what` was answered as one during a pause of `seconds`, which the page
/// writes as `wait`: 429 with that `Retry-After`, the pause as the one alert at the top, no box
/// marked, no cookie, no password written back, and the user as they were stored.
async fn assert_the_pause_alone(
    checked: &CheckedIntoAPause,
    seconds: &str,
    wait: &str,
    typed: &[&str],
    what: &str,
) {
    let reply = &checked.reply;
    assert_eq!(
        reply.status,
        StatusCode::TOO_MANY_REQUESTS,
        "status of {what}:\n{}",
        reply.body
    );
    assert_eq!(
        reply.header("retry-after"),
        Some(seconds),
        "Retry-After of {what}"
    );
    assert_one_alert(
        reply,
        &format!("Not saved. Too many wrong passwords. {wait}"),
        what,
    );
    assert_eq!(reply.refused_boxes(), [], "the boxes of {what}");
    assert!(
        reply.set_cookies().is_empty(),
        "{what} sets a cookie: {:?}",
        reply.set_cookies()
    );
    assert_no_password_written_back(reply, typed, what);
    assert_eq!(
        checked.app.credentials(ADMIN).await,
        checked.before,
        "the user after {what}"
    );
}

/// A right current password with a new one of nine characters and another one typed again, its check
/// ended by a pause that five wrong sign-ins began meanwhile: the pause stands at the top alone, and
/// nothing says that the new password is too short or that the two differ. The right password does
/// not lift the pause: a sign-in right after it is made to wait the same minute, unchecked.
///
/// Proves: SPEC decisions 111, 112 and 291: a right current password with a new one that is too short, whose check ends during a pause begun meanwhile, answers 429 with the pause at the top alone, no box marked, no cookie and nothing saved
#[tokio::test]
async fn a_right_current_password_checked_into_a_pause_shows_the_pause_alone() {
    let new = ("123456789", "987654321");
    let checked = change_checked_into_a_pause(PASSWORD, new, 5).await;
    assert_the_pause_alone(
        &checked,
        "60",
        "Wait 1 minute.",
        &[PASSWORD, new.0, new.1],
        "a right current password with two short new ones, checked into a pause",
    )
    .await;

    let verifications = checked.app.work.verifications();
    let next = checked
        .app
        .client()
        .post("/login", &[("username", ADMIN), ("password", PASSWORD)])
        .await;
    assert_eq!(
        (next.status, next.header("retry-after")),
        (StatusCode::TOO_MANY_REQUESTS, Some("60")),
        "a sign-in right after the right password was checked into the pause"
    );
    assert_eq!(
        checked.app.work.verifications(),
        verifications,
        "the passwords checked during the pause"
    );
}

/// A wrong current password with a new one of nine characters and another one typed again, its
/// check ended by the pause of two minutes that the sixth wrong sign-in began meanwhile: that pause
/// stands at the top alone with its own wait, and nothing says that the current password is wrong,
/// the new one too short or that the two differ.
///
/// Proves: SPEC decisions 111, 112 and 291: a wrong current password with a new one that is too short, whose check ends during a pause of two minutes begun meanwhile, answers 429 with Retry-After 120 and Wait 2 minutes., the pause at the top alone, no box marked, no cookie and nothing saved
#[tokio::test]
async fn a_wrong_current_password_checked_into_a_pause_shows_the_pause_alone() {
    const WRONG_CURRENT: &str = "nobody has this one";
    let new = ("123456789", "987654321");
    let checked = change_checked_into_a_pause(WRONG_CURRENT, new, 6).await;
    assert_the_pause_alone(
        &checked,
        "120",
        "Wait 2 minutes.",
        &[WRONG_CURRENT, new.0, new.1],
        "a wrong current password with two short new ones, checked into a pause",
    )
    .await;
}

/// A change with every box right, its check ended by the pause of two minutes that the sixth wrong
/// sign-in began meanwhile: it says to wait those two minutes, not the one minute of the first
/// pause.
///
/// Proves: SPEC decisions 111, 112 and 291: a right current password whose check ends during a pause of two minutes answers 429 with Retry-After 120 and Wait 2 minutes., the wait of the pause in force and never a fixed one
#[tokio::test]
async fn a_check_that_ends_in_a_longer_pause_shows_that_pauses_wait() {
    let new = (NEW_PASSWORD, NEW_PASSWORD);
    let checked = change_checked_into_a_pause(PASSWORD, new, 6).await;
    assert_the_pause_alone(
        &checked,
        "120",
        "Wait 2 minutes.",
        &[PASSWORD, NEW_PASSWORD],
        "a right current password checked into the second pause",
    )
    .await;
}

/// A right current password forgets the username's failures, as a sign-in that succeeds
/// does, even when the change itself is refused for its new password: after four wrong
/// sign-ins and such a change, four more wrong sign-ins leave four remembered, so the right
/// password then signs in.
///
/// Proves: decision 111 (a success forgets the username's failures; the change-password
/// page's check counts like the sign-in's).
#[tokio::test]
async fn a_right_current_password_forgets_the_failures() {
    let app = App::with_book().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let wrong_sign_ins = |app: &App| {
        let mut anonymous = app.client();
        async move {
            for number in 1..=4 {
                let reply = anonymous
                    .post(
                        "/login",
                        &[("username", ADMIN), ("password", WRONG_PASSWORD)],
                    )
                    .await;
                assert_eq!(
                    reply.status,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "status of wrong sign-in {number}"
                );
            }
        }
    };
    wrong_sign_ins(&app).await;
    let reply = change(&mut client, PASSWORD, "123456789", "123456789").await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of a change with the right current password and a short new one"
    );
    assert!(
        !reply.shows(&Refusal::CurrentPasswordWrong.to_string()),
        "the right current password is called wrong:\n{}",
        reply.body
    );
    wrong_sign_ins(&app).await;
    app.signed_in(ADMIN, PASSWORD).await;
}

/// One's own change is refused when the password was reset while the current one was being
/// verified (the verification is held open by the hashing double until an admin's reset is
/// committed, so the reset lands in the same second): the core's second check inside the save
/// refuses it and the hash the reset stored stays. The change is sent by HTTPS through a
/// trusted proxy. The answer is a 303 to the sign-in page, with no marker in the address; it
/// sets one cookie, the one-time message's, `nage_message=password-changed-elsewhere` with
/// `HttpOnly`, `Max-Age=60`, `Path=/`, `SameSite=Lax` and `Secure`, and leaves the session
/// cookie as it is. The sign-in page then says once, at its top and as an alert, that the new
/// password was not saved and that the password was changed or reset elsewhere, what was not done
/// naming the thing, never in the words for a person still signed in; the same
/// answer clears both cookies, the message's and the session's, whose session the reset
/// ended. A reload says nothing, and neither does the old marker in the address.
///
/// Proves: decision 112 (the current password is verified before the change's one write
/// transaction; the second check inside the save, the reset standing; the person is sent to
/// the sign-in page, which says so), decision 117 (the refusal of an overtaken change travels
/// as a one-time message, its cookie carrying `Path=/`, `HttpOnly`, `SameSite=Lax`,
/// `Max-Age=60` and `Secure` by decision 108's rule, and shows on the sign-in page when the
/// reset ended the session in use; an answer that clears the message's cookie still has a
/// cookie that names no valid session cleared), decision 108 (an ended session's cookie is
/// cleared at the next request), INV-28.
#[tokio::test]
async fn a_change_overtaken_by_a_reset_leads_to_the_sign_in_page_which_says_so() {
    let gate = Gate::unarmed();
    let held = Arc::clone(&gate);
    let hashing = Hashing::new(
        |password| password::hash(CHEAP_HASH_PARAMS, password),
        move |password, stored_hash| {
            held.pass();
            password::verify(password, stored_hash)
        },
    );
    let app = App::start_with(Options {
        hashing: Some(hashing),
        trust_proxy: true,
        ..Options::default()
    })
    .await;
    let admin = app.set_up().await.admin.id;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let reset_hash = cheap_hash(OTHER_PASSWORD);
    gate.arm();
    let (reply, ()) = tokio::join!(
        client.send(
            Req::form(
                "/account/password",
                &[
                    ("current_password", PASSWORD),
                    ("new_password", NEW_PASSWORD),
                    ("new_password_again", NEW_PASSWORD),
                ],
            )
            .header("x-forwarded-proto", "https"),
        ),
        async {
            gate.wait_entered(1).await;
            let mut tx = app.write().await;
            users::reset_password(&mut tx, admin, app.clock.now(), admin, &reset_hash)
                .await
                .unwrap_or_else(|error| panic!("cannot reset the password: {error}"));
            tx.commit()
                .await
                .unwrap_or_else(|error| panic!("cannot commit the reset: {error}"));
            gate.open();
        }
    );
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of a change overtaken by a reset:\n{}",
        reply.body
    );
    assert_eq!(
        reply.location(),
        Some("/login"),
        "where a change overtaken by a reset leads"
    );
    assert_eq!(
        reply.message_cookie(),
        Some((
            String::from("password-changed-elsewhere"),
            ["HttpOnly", "Max-Age=60", "Path=/", "SameSite=Lax", "Secure"]
                .map(str::to_owned)
                .to_vec()
        )),
        "the message cookie of the overtaken change"
    );
    assert_eq!(
        reply.set_cookies().len(),
        1,
        "the overtaken change sets or clears another cookie: {:?}",
        reply.set_cookies()
    );
    assert_eq!(
        app.credentials(ADMIN).await.password_hash,
        reset_hash,
        "the stored hash after the overtaken change"
    );

    let notice = Refusal::PasswordChangedElsewhere.to_string();
    let core = PasswordChangeError::ChangedMeanwhile {
        username: String::from(ADMIN),
    }
    .to_string();
    let page = client.get("/login").await;
    assert_eq!(
        page.status,
        StatusCode::OK,
        "status of the sign-in page after the overtaken change"
    );
    assert_eq!(
        page.notices(),
        [(String::from("alert"), notice.clone())],
        "the notices of the sign-in page after the overtaken change:\n{}",
        page.body
    );
    for (what, other) in [
        ("the core's message", core),
        (
            "the message for a person still signed in",
            Refusal::PasswordChangedElsewhereSignedIn.to_string(),
        ),
    ] {
        assert!(
            !page.shows(&other),
            "the sign-in page shows {what}:\n{}",
            page.body
        );
    }
    assert!(
        page.clears_the_message(),
        "the sign-in page does not clear the message's cookie: {:?}",
        page.set_cookies()
    );
    assert!(
        page.clears_the_cookie(),
        "the sign-in page does not clear the cookie of the ended session: {:?}",
        page.set_cookies()
    );
    for uri in ["/login", "/login?changed-elsewhere"] {
        let again = client.get(uri).await;
        assert!(
            again.notices().is_empty(),
            "GET {uri} afterwards says something:\n{}",
            again.body
        );
    }
}

/// One's own change is refused as well when another change of the same session overtook it,
/// as when the same form is sent twice in the same moment, by a double tap on the button or
/// from two tabs (the verification is held open
/// until the other change, which keeps the session in use, is committed). The answer is the
/// same 303 to the sign-in page with the one-time message; but the session is still valid,
/// so the sign-in page sends the person on to the home page without touching the message,
/// and the home page says once, at its top and as an alert, that the password was changed
/// once, in the words for a person still signed in: nothing tells them to sign in. A
/// reload says nothing.
///
/// Proves: decision 117 (the refusal of an overtaken change shows on the home page when the
/// session in use stayed valid, as when the same form is sent twice in the same moment),
/// decision 118 (a person already signed in is sent on from the sign-in page),
/// decision 112.
#[tokio::test]
async fn a_change_overtaken_in_another_tab_says_so_on_the_home_page() {
    let gate = Gate::unarmed();
    let held = Arc::clone(&gate);
    let hashing = Hashing::new(
        |password| password::hash(CHEAP_HASH_PARAMS, password),
        move |password, stored_hash| {
            held.pass();
            password::verify(password, stored_hash)
        },
    );
    let app = App::start_with(Options {
        hashing: Some(hashing),
        ..Options::default()
    })
    .await;
    app.set_up().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let token = client
        .cookie
        .clone()
        .unwrap_or_else(|| panic!("the signed-in client holds no cookie"));
    let session = app
        .session_of(&token)
        .await
        .unwrap_or_else(|| panic!("the client's session is not valid"))
        .session
        .id;
    let credentials = app.credentials(ADMIN).await;
    let other_hash = cheap_hash(OTHER_PASSWORD);
    gate.arm();
    let (reply, ()) = tokio::join!(
        change(&mut client, PASSWORD, NEW_PASSWORD, NEW_PASSWORD),
        async {
            gate.wait_entered(1).await;
            let mut tx = app.write().await;
            users::change_own_password(
                &mut tx,
                &credentials,
                app.clock.now(),
                &other_hash,
                session,
            )
            .await
            .unwrap_or_else(|error| panic!("cannot change the password in the other tab: {error}"));
            tx.commit()
                .await
                .unwrap_or_else(|error| panic!("cannot commit the other tab's change: {error}"));
            gate.open();
        }
    );
    assert_eq!(
        reply.status,
        StatusCode::SEE_OTHER,
        "status of a change overtaken in another tab:\n{}",
        reply.body
    );
    assert_eq!(
        reply.location(),
        Some("/login"),
        "where a change overtaken in another tab leads"
    );
    assert_eq!(
        app.credentials(ADMIN).await.password_hash,
        other_hash,
        "the stored hash after the overtaken change"
    );

    let sent_on = client.get("/login").await;
    assert_eq!(
        sent_on.status,
        StatusCode::SEE_OTHER,
        "GET /login with the session that stayed valid"
    );
    assert_eq!(
        sent_on.location(),
        Some("/"),
        "where the sign-in page sends a person already signed in"
    );
    assert!(
        sent_on.set_cookies().is_empty(),
        "the 303 from the sign-in page sets or clears a cookie: {:?}",
        sent_on.set_cookies()
    );
    let home = client.get("/").await;
    assert_eq!(
        home.status,
        StatusCode::OK,
        "GET / after the overtaken change"
    );
    assert_eq!(
        home.notices(),
        [(
            String::from("alert"),
            Refusal::PasswordChangedElsewhereSignedIn.to_string()
        )],
        "the notices of the home page after the overtaken change:\n{}",
        home.body
    );
    assert!(
        !home.shows(&Refusal::PasswordChangedElsewhere.to_string()),
        "the home page tells a person who is signed in to sign in:\n{}",
        home.body
    );
    assert!(
        home.clears_the_message(),
        "the home page does not clear the message's cookie: {:?}",
        home.set_cookies()
    );
    let reload = client.get("/").await;
    assert!(
        reload.notices().is_empty(),
        "the home page, reloaded, says something:\n{}",
        reload.body
    );
}

/// One change form sent twice in one moment, as by a double tap: both requests are held inside the
/// check of the current password until both have reached it, so each passes it. One is saved and
/// leads to the page behind the name; the other writes nothing and leads to the sign-in page, which
/// sends the person, still signed in, on to the home page. The home page says once, as an alert,
/// that the password was changed once; neither a reload nor another page says it again. The new
/// password is the stored one, and the session in use is the only one left.
///
/// Proves: SPEC decisions 112, 117 and 278 with INV-28: of the same change form sent twice in one moment, both checked before either is saved, the first is saved and leads to /account and the second writes nothing and leads to /login; the home page, which the person still signed in reaches from there, says once, as an alert, that the password was changed once, and no later page says it
#[tokio::test]
async fn a_change_form_sent_twice_changes_the_password_once_and_says_so_once() {
    let gate = Gate::unarmed();
    let held = Arc::clone(&gate);
    let hashing = Hashing::new(
        |password| password::hash(CHEAP_HASH_PARAMS, password),
        move |password, stored_hash| {
            held.pass();
            password::verify(password, stored_hash)
        },
    );
    let app = App::start_with(Options {
        hashing: Some(hashing),
        ..Options::default()
    })
    .await;
    app.set_up().await;
    app.signed_in(ADMIN, PASSWORD).await;
    let mut first = app.signed_in(ADMIN, PASSWORD).await;
    let mut second = app.client();
    second.cookie = first.cookie.clone();
    // The second form needs a permit while the first holds one.
    let alone = alone_at_a_gate().await;
    gate.arm();
    let (first_reply, second_reply, ()) = tokio::join!(
        change(&mut first, PASSWORD, NEW_PASSWORD, NEW_PASSWORD),
        change(&mut second, PASSWORD, NEW_PASSWORD, NEW_PASSWORD),
        async {
            gate.wait_entered(2).await;
            gate.open();
        }
    );
    drop(alone);
    let (saved, overtaken, mut person) = if first_reply.location() == Some("/account") {
        (first_reply, second_reply, second)
    } else {
        (second_reply, first_reply, first)
    };
    for (reply, location, code, what) in [
        (
            &saved,
            "/account",
            "password-changed",
            "the form that was saved",
        ),
        (
            &overtaken,
            "/login",
            "password-changed-elsewhere",
            "the form that arrived second",
        ),
    ] {
        assert_eq!(
            (reply.status, reply.location()),
            (StatusCode::SEE_OTHER, Some(location)),
            "the answer to {what}:\n{}",
            reply.body
        );
        assert_eq!(
            reply.message_cookie().map(|(code, _)| code).as_deref(),
            Some(code),
            "the message of {what}"
        );
    }
    assert_eq!(
        password::verify(NEW_PASSWORD, &app.credentials(ADMIN).await.password_hash),
        Verification::Verified,
        "the stored hash against the new password"
    );
    assert_eq!(
        app.session_rows().await,
        1,
        "sessions after the form sent twice"
    );

    let sent_on = person.get("/login").await;
    assert_eq!(
        (sent_on.status, sent_on.location()),
        (StatusCode::SEE_OTHER, Some("/")),
        "where the sign-in page sends the person still signed in"
    );
    let home = person.get("/").await;
    assert_eq!(home.status, StatusCode::OK, "GET / afterwards");
    assert_one_alert(
        &home,
        "Your password was changed once. The form arrived twice, and the second did nothing.",
        "the home page after the form sent twice",
    );
    for uri in ["/", "/account/password", "/accounts"] {
        let later = person.get(uri).await;
        assert_eq!(later.status, StatusCode::OK, "GET {uri} later");
        assert!(
            later.notices().is_empty(),
            "GET {uri} later says something:\n{}",
            later.body
        );
    }
}
