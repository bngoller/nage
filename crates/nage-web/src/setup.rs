//! The set-up page (SPEC W1 steps 1 to 3, 5.3, decision 105): `/setup` while no user exists.
//! An accepted form hashes the password first, outside any transaction, then in one write
//! transaction creates the book, the admin and the chart through `nage_core::setup::initialize`
//! and the admin's session, and answers 303 to `/` with the session cookie. Once a user
//! exists the address answers 404 with the page that says so.

use axum::extract::rejection::FormRejection;
use axum::extract::{Form, State};
use axum::http::HeaderMap;
use axum::response::Response;
use nage_core::currency::Currency;
use serde::Deserialize;

use crate::pages::{SetupProblems, SetupView};
use crate::{AppError, Ctx};

#[cfg(test)]
mod tests;

/// The currency the list preselects (W1): the set-up page keeps CAD, while `nage init` makes
/// the currency be typed (decision 113).
pub(crate) const DEFAULT_CURRENCY: &str = "CAD";

/// The set-up form as posted. A field that is missing is empty; the tick box is present only
/// when it is ticked.
#[derive(Deserialize)]
pub(crate) struct SetupForm {
    #[serde(default)]
    pub(crate) book_name: String,
    #[serde(default)]
    pub(crate) currency: String,
    #[serde(default)]
    pub(crate) username: String,
    #[serde(default)]
    pub(crate) display_name: String,
    #[serde(default)]
    pub(crate) password: String,
    #[serde(default)]
    pub(crate) password_again: String,
    #[serde(default)]
    pub(crate) starter_chart: Option<String>,
}

/// What an accepted form asks for: the names as typed (the core normalizes them), the
/// currency from the table, the password as typed and whether the starter chart is wanted.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) book_name: String,
    pub(crate) currency: Currency,
    pub(crate) username: String,
    pub(crate) display_name: String,
    pub(crate) password: String,
    pub(crate) starter_chart: bool,
}

/// Checks the whole form before anything is written and returns every problem at once, each
/// a line for its own box (decisions 105 and 279): the book name, the username and the display
/// name by the core's name rules, worded as the core words them (`BookError::Name`,
/// `UserError::Username`, `UserError::DisplayName`); the currency against the table
/// (`Refusal::UnknownCurrency`); the password by the core's rules (`PasswordError`), as typed;
/// the second password against the first (`Refusal::SetupPasswordsDiffer`). What stands at the
/// top of the refused form is [`refused`]'s.
pub(crate) fn check(form: &SetupForm) -> Result<Accepted, Box<SetupProblems>> {
    let currency = Currency::from_code(&form.currency);
    let problems = SetupProblems {
        book_name: checked_name(&form.book_name)
            .err()
            .map(|error| BookError::Name(error).to_string()),
        currency: currency
            .is_none()
            .then(|| Refusal::UnknownCurrency.to_string()),
        username: checked_name(&form.username)
            .err()
            .map(|error| UserError::Username(error).to_string()),
        display_name: checked_name(&form.display_name)
            .err()
            .map(|error| UserError::DisplayName(error).to_string()),
        password: password::check(&form.password)
            .err()
            .map(|error| error.line().to_owned()),
        password_again: (form.password_again != form.password)
            .then(|| Refusal::SetupPasswordsDiffer.to_string()),
    };
    match currency {
        Some(currency) if problems == SetupProblems::default() => Ok(Accepted {
            book_name: form.book_name.clone(),
            currency,
            username: form.username.clone(),
            display_name: form.display_name.clone(),
            password: form.password.clone(),
            starter_chart: form.starter_chart.is_some(),
        }),
        _ => Err(Box::new(problems)),
    }
}

/// What a refused form shows again in its boxes: everything typed except the passwords, the
/// list back on [`DEFAULT_CURRENCY`] when the currency sent is not in the table.
pub(crate) fn view(form: &SetupForm) -> SetupView {
    SetupView {
        book_name: form.book_name.clone(),
        currency: Currency::from_code(&form.currency)
            .map_or(DEFAULT_CURRENCY, Currency::code)
            .to_owned(),
        username: form.username.clone(),
        display_name: form.display_name.clone(),
        starter_chart: form.starter_chart.is_some(),
    }
}

/// `GET /setup`: the empty form, [`DEFAULT_CURRENCY`] selected and the tick box ticked, while
/// no user exists; the 404 page once one does. Either page shows and clears a one-time
/// message (`flash::pending`, decision 117); a HEAD does neither.
pub(crate) async fn get_setup(
    State(ctx): State<Ctx>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let pending = flash::pending(&method, &headers);
    let message = pending.message(false);
    let secure = cookie::is_secure(&headers, ctx.state.trust_proxy);
    if ctx.has_user.load(Ordering::Relaxed) {
        let closed = SetupClosedPage {
            layout: Layout {
                message,
                ..Layout::embedded()
            },
            message: Refusal::SetupClosed.to_string(),
        };
        return Ok(pending.settle(render_with(StatusCode::NOT_FOUND, &closed), secure));
    }
    let empty = SetupView {
        book_name: String::new(),
        currency: String::from(DEFAULT_CURRENCY),
        username: String::new(),
        display_name: String::new(),
        starter_chart: true,
    };
    let mut form = page(empty, SetupProblems::default());
    form.layout.message = message;
    Ok(pending.settle(render(&form), secure))
}

/// `POST /setup`. Once a user exists: the 404 page, and nothing is read or written. A form
/// with a problem: the form again with 422, every problem at once ([`refused`]), nothing hashed
/// and nothing written. An accepted form: the password hashed, then one write transaction for
/// `initialize` and the session; a second submission that lost the race is refused there by
/// the core (`SetupError::AlreadyInitialized`), writes nothing and gets the 404 page with no
/// session; a core refusal the check did not foresee is shown under its box. Success is a 303
/// to `/` with the session cookie.
pub(crate) async fn post_setup(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    form: Result<Form<SetupForm>, FormRejection>,
) -> Result<Response, AppError> {
    if ctx.has_user.load(Ordering::Relaxed) {
        return Ok(closed());
    }
    let Form(form) = match form {
        Ok(form) => form,
        Err(rejection) => return Ok(forms::unreadable(rejection)),
    };
    let accepted = match check(&form) {
        Ok(accepted) => accepted,
        Err(problems) => return Ok(refused(&form, *problems)),
    };
    let password_hash = match ctx.state.hashing.hash(accepted.password).await? {
        Ok(hash) => hash,
        Err(error) => {
            let problems = SetupProblems {
                password: Some(error.to_string()),
                ..SetupProblems::default()
            };
            return Ok(refused(&form, problems));
        }
    };
    let now = ctx.state.clock.now()?;
    let token = cookie::new_token()?;
    let setup = Setup {
        book_name: accepted.book_name,
        currency: accepted.currency,
        admin: NewUser {
            username: accepted.username,
            display_name: accepted.display_name,
            password_hash,
            is_admin: true,
        },
        starter_chart: accepted.starter_chart,
    };
    let mut tx = ctx.state.storage.begin_write().await?;
    let admin = match initialize(&mut tx, now, &setup).await {
        Ok(initialized) => initialized.admin,
        Err(SetupError::AlreadyInitialized | SetupError::Book(BookError::AlreadyInitialized)) => {
            // Another set-up won the race for the writer; this one writes nothing.
            drop(tx);
            ctx.has_user.store(true, Ordering::Relaxed);
            return Ok(closed());
        }
        Err(error) => return Ok(refused(&form, unforeseen(error)?)),
    };
    let session = sessions::create_session(&mut tx, admin.id, now, &token.hash)
        .await
        .map_err(storage::Error::Sqlx)?;
    tx.commit().await.map_err(storage::Error::Sqlx)?;
    ctx.has_user.store(true, Ordering::Relaxed);
    let max_age = session
        .expires_at
        .as_second()
        .saturating_sub(now.as_second());
    let secure = cookie::is_secure(&headers, ctx.state.trust_proxy);
    let mut response = Redirect::to(START_PATH).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        cookie::set(&token.token, max_age, secure),
    );
    Ok(response)
}

use std::sync::atomic::Ordering;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect};
use nage_core::book::BookError;
use nage_core::currency::CURRENCIES;
use nage_core::fold::checked_name;
use nage_core::password;
use nage_core::sessions;
use nage_core::setup::{Setup, SetupError, initialize};
use nage_core::storage;
use nage_core::users::{NewUser, UserError};
use nage_core::words::NotDone;

use crate::accounts::alert;
use crate::messages::Refusal;
use crate::pages::{Layout, SetupClosedPage, SetupPage, render, render_with};
use crate::{cookie, forms};

/// Where an accepted set-up leads: the start page, signed in.
const START_PATH: &str = "/";

/// The set-up page with `form` in its boxes and `problems` under them.
fn page(form: SetupView, problems: SetupProblems) -> SetupPage {
    SetupPage {
        layout: Layout::embedded(),
        currencies: CURRENCIES,
        form,
        problems,
    }
}

/// The answer to a refused set-up form (decisions 105 and 279): 422 with the form again, what was
/// typed in its boxes but the passwords ([`view`]), each line of `problems` under its own box, and
/// at the top, as an alert, what was not done and the count of exactly those boxes, one to six
/// (`Refusal::BoxesNeedAChange` with `NotDone::SetUp`): Not set up. Two boxes need a change. No
/// cookie is set.
fn refused(form: &SetupForm, problems: SetupProblems) -> Response {
    let top = Refusal::BoxesNeedAChange {
        not_done: NotDone::SetUp,
        boxes: refused_boxes(&problems),
    };
    let mut refused = page(view(form), problems);
    refused.layout.message = alert(top.to_string());
    render_with(StatusCode::UNPROCESSABLE_ENTITY, &refused)
}

/// How many boxes `problems` refuses: those with a line under them, which the page marks. It
/// names every box, so that a box added to the form cannot be left out of the count.
fn refused_boxes(problems: &SetupProblems) -> usize {
    let SetupProblems {
        book_name,
        currency,
        username,
        display_name,
        password,
        password_again,
    } = problems;
    [
        book_name,
        currency,
        username,
        display_name,
        password,
        password_again,
    ]
    .into_iter()
    .flatten()
    .count()
}

/// The answer once a user exists: 404 with the page that says Nage is already set up
/// (decision 105).
fn closed() -> Response {
    render_with(
        StatusCode::NOT_FOUND,
        &SetupClosedPage {
            layout: Layout::embedded(),
            message: Refusal::SetupClosed.to_string(),
        },
    )
}

/// A refusal of `initialize` that [`check`] did not foresee, its line under the box it is about,
/// never what was not done, which stands at the top ([`refused`]). A database failure, and a
/// refusal no box of the form can be the cause of, are the error.
fn unforeseen(error: SetupError) -> Result<SetupProblems, AppError> {
    let mut problems = SetupProblems::default();
    match error {
        SetupError::Book(BookError::Database(error))
        | SetupError::User(UserError::Database(error))
        | SetupError::Database(error) => return Err(storage::Error::Sqlx(error).into()),
        SetupError::Book(error @ BookError::Name(_)) => problems.book_name = error.line(),
        SetupError::User(error @ (UserError::Username(_) | UserError::UsernameTaken)) => {
            problems.username = error.line();
        }
        SetupError::User(error @ UserError::DisplayName(_)) => {
            problems.display_name = error.line();
        }
        other => return Err(AppError::Internal(format!("set-up failed: {other}"))),
    }
    Ok(problems)
}

use axum::http::Method;

use crate::flash;
