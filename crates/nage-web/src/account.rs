//! Changing one's own password (SPEC 5.3, W14, decisions 112, 116 and 117):
//! `/account/password`, behind the sign-in. The page asks for the current password, then the
//! new one twice, in the shell with the person's name marked (decision 277).

use axum::Extension;
use axum::extract::rejection::FormRejection;
use axum::extract::{Form, State};
use axum::http::HeaderMap;
use axum::response::Response;
use nage_core::sessions::SignedIn;
use serde::Deserialize;

use crate::pages::PasswordProblems;
use crate::{AppError, Ctx};

#[cfg(test)]
mod tests;

/// Where an accepted change leads: the page behind the name (decision 278), which then confirms
/// the change once, as a one-time message (`Flash::PasswordChanged`, decision 117); the address
/// holds no marker.
pub(crate) const CHANGED_LOCATION: &str = "/account";

/// Where a change leads that a reset or another change overtook between the check of the
/// current password and the save (decision 112): the sign-in page, with the one-time message
/// `Flash::PasswordChangedElsewhere` (decision 117). When the reset or the other change ended
/// the session in use, the session rule clears its cookie at that next request and the
/// sign-in page says that the password was not changed; when the session stayed valid, the
/// sign-in page sends the person on (decision 118) and the home page says so.
pub(crate) const CHANGED_ELSEWHERE_LOCATION: &str = "/login";

/// The change-password form as posted. A field that is missing is empty.
#[derive(Deserialize)]
pub(crate) struct PasswordForm {
    #[serde(default)]
    pub(crate) current_password: String,
    #[serde(default)]
    pub(crate) new_password: String,
    #[serde(default)]
    pub(crate) new_password_again: String,
}

/// The problems of the new password alone, each a line for its own box: the new password by the
/// core's rules (`PasswordError`), as typed, and the second box against the first
/// (`Refusal::NewPasswordsDiffer`). Whether the current password is right is the handler's
/// to find out, since that costs a verification.
pub(crate) fn check_new(form: &PasswordForm) -> PasswordProblems {
    PasswordProblems {
        new: password::check(&form.new_password)
            .err()
            .map(|error| error.line().to_owned()),
        again: (form.new_password_again != form.new_password)
            .then(|| Refusal::NewPasswordsDiffer.to_string()),
        ..PasswordProblems::default()
    }
}

/// `GET /account/password`: the form for the signed-in user, in the shell with the person's
/// name marked as in view. The page shows and clears a one-time message
/// (`flash::pending`) like every page that knows who is signed in; a HEAD does neither. An
/// accepted change leads to the page behind the name, which confirms it.
pub(crate) async fn get_password(
    State(ctx): State<Ctx>,
    Extension(signed_in): Extension<SignedIn>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let pending = flash::pending(&method, &headers);
    let message = pending.message(true);
    let form = page(&signed_in, message, PasswordProblems::default());
    let secure = cookie::is_secure(&headers, ctx.state.trust_proxy);
    pending.settle(render(&form), secure)
}

/// `POST /account/password` (decision 112). A pause for the user's username refuses first,
/// with 429, a `Retry-After` and the form saying how long to wait, nothing checked. Otherwise
/// the current password is verified, in a blocking thread, whatever else the form holds, and
/// the pause is decided again (decision 111): when a pause for the user's username has begun
/// meanwhile, the change is answered as one during the pause, whatever the current password,
/// and neither counted nor forgetting; otherwise a miss is remembered as a failure for the
/// user's username and a match forgets its failures. A wrong current password and the
/// problems of the new one are shown together, each under its box, with 422 ([`refused`]), and
/// nothing is written. An accepted change hashes the new password, then one write transaction
/// stores it, stamps the user and ends the user's other sessions while keeping the one in use
/// (`nage_core::users::change_own_password`), which checks again inside the save that the
/// stored hash is still the one verified. When it is not (`ChangedMeanwhile`: the password was
/// changed or reset after the current one was checked), the other change or the reset stands and
/// the answer is a 303 to [`CHANGED_ELSEWHERE_LOCATION`] with the one-time message
/// `Flash::PasswordChangedElsewhere`, the session cookie left as it is; the core's other
/// refusals are shown at the top alone with 422. Success is a 303 to [`CHANGED_LOCATION`] with
/// the one-time message `Flash::PasswordChanged`. No other answer of this route sets a
/// one-time message (decision 117, INV-28).
pub(crate) async fn post_password(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    Extension(signed_in): Extension<SignedIn>,
    form: Result<Form<PasswordForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = match form {
        Ok(form) => form,
        Err(rejection) => return Ok(forms::unreadable(rejection)),
    };
    let now = ctx.state.clock.now()?;
    let secure = cookie::is_secure(&headers, ctx.state.trust_proxy);
    let paused = |seconds: u64| {
        let top = Refusal::PasswordCheckPaused { seconds }.to_string();
        let mut response = refused(
            StatusCode::TOO_MANY_REQUESTS,
            &signed_in,
            Some(top),
            PasswordProblems::default(),
        );
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        response
    };
    let username = signed_in.user.username.as_str();
    if let Err(seconds) = ctx.lockout.check(username, now) {
        return Ok(paused(seconds));
    }
    let not_saved = |top: Option<String>, problems: PasswordProblems| {
        refused(StatusCode::UNPROCESSABLE_ENTITY, &signed_in, top, problems)
    };
    // The signed-in user with the stored hash, read by the username as stored.
    let found = {
        let mut read = ctx.state.storage.begin_read().await?;
        users::user_by_username(&mut read, username)
            .await
            .map_err(storage::Error::Sqlx)?
            .filter(|credentials| credentials.user.id == signed_in.user.id)
    };
    let stored_hash = found
        .as_ref()
        .map(|credentials| credentials.password_hash.clone());
    let verified = ctx
        .state
        .hashing
        .verify(form.current_password.clone(), stored_hash)
        .await?;
    let mut problems = check_new(&form);
    if verified {
        if let Err(seconds) = ctx.lockout.settle(username, now, Attempt::Succeeded) {
            return Ok(paused(seconds));
        }
    } else {
        let user_found = found.is_some();
        let failed = Attempt::Failed { user_found };
        if let Err(seconds) = ctx.lockout.settle(username, now, failed) {
            return Ok(paused(seconds));
        }
        problems.current = Some(Refusal::CurrentPasswordWrong.to_string());
    }
    let credentials = match found {
        Some(credentials) if problems == PasswordProblems::default() => credentials,
        _ => return Ok(not_saved(None, problems)),
    };
    let new_hash = match ctx.state.hashing.hash(form.new_password).await? {
        Ok(hash) => hash,
        Err(error) => {
            let problems = PasswordProblems {
                new: Some(error.to_string()),
                ..PasswordProblems::default()
            };
            return Ok(not_saved(None, problems));
        }
    };
    let mut tx = ctx.state.storage.begin_write().await?;
    match users::change_own_password(&mut tx, &credentials, now, &new_hash, signed_in.session.id)
        .await
    {
        Ok(_) => {}
        Err(PasswordChangeError::ChangedMeanwhile { .. }) => {
            // The other change or the reset stands; this transaction wrote nothing.
            return Ok(with_message(
                CHANGED_ELSEWHERE_LOCATION,
                Flash::PasswordChangedElsewhere,
                secure,
            ));
        }
        Err(PasswordChangeError::Database(error)) => {
            return Err(storage::Error::Sqlx(error).into());
        }
        Err(refusal) => {
            // What was not done and the refusal's line: it belongs to no box.
            let top = Some(refusal.to_string());
            return Ok(not_saved(top, PasswordProblems::default()));
        }
    }
    tx.commit().await.map_err(storage::Error::Sqlx)?;
    Ok(with_message(
        CHANGED_LOCATION,
        Flash::PasswordChanged,
        secure,
    ))
}

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect};
use nage_core::password;
use nage_core::storage;
use nage_core::users::{self, PasswordChangeError};
use nage_core::words::NotDone;

use crate::accounts::alert;
use crate::flash::{self, Flash};
use crate::lockout::Attempt;
use crate::messages::Refusal;
use crate::pages::{InView, Layout, Message, PasswordPage, Shell, render, render_with};
use crate::{cookie, forms};

/// The change-password page for the signed-in user, in the shell with the person's name marked,
/// with `message` at the top and `problems` under its boxes.
fn page(
    signed_in: &SignedIn,
    message: Option<Message>,
    problems: PasswordProblems,
) -> PasswordPage {
    let layout = Layout {
        shell: Some(Shell::of(signed_in, Some(InView::Person))),
        message,
        ..Layout::embedded()
    };
    PasswordPage::new(layout, &signed_in.user.display_name, problems)
}

/// The answer to a refused change of password (decisions 112 and 279): `status` with the form
/// again, each line of `problems` under its own box and no password in any. At the top, as an
/// alert, stands `top`, a refusal that belongs to no box (a pause, a refusal of the core), whole
/// and without a count; and when there is none, what was not done and the count of exactly the
/// refused boxes, one to three (`Refusal::BoxesNeedAChange` with `NotDone::Saved`): Not saved.
/// Two boxes need a change. No cookie is set.
fn refused(
    status: StatusCode,
    signed_in: &SignedIn,
    top: Option<String>,
    problems: PasswordProblems,
) -> Response {
    let top = top.unwrap_or_else(|| {
        Refusal::BoxesNeedAChange {
            not_done: NotDone::Saved,
            boxes: refused_boxes(&problems),
        }
        .to_string()
    });
    render_with(status, &page(signed_in, alert(top), problems))
}

/// How many boxes `problems` refuses: those with a line under them, which the page marks. It
/// names every box, so that a box added to the form cannot be left out of the count.
fn refused_boxes(problems: &PasswordProblems) -> usize {
    let PasswordProblems {
        current,
        new,
        again,
    } = problems;
    [current, new, again].into_iter().flatten().count()
}

/// A 303 to `location` that sets the one-time message `flash` and no other cookie.
fn with_message(location: &'static str, flash: Flash, secure: bool) -> Response {
    let mut response = Redirect::to(location).into_response();
    response
        .headers_mut()
        .append(header::SET_COOKIE, flash::set(flash, secure));
    response
}

use axum::http::Method;
