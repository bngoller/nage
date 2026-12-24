//! The page behind a person's name (decision 278): `/account`, behind the sign-in, with who is
//! signed in, the Appearance group, the way to Change password and, on a phone, Sign out. Not to
//! be confused with the module `account`, which is the change of one's own password at
//! `/account/password`.

use axum::Extension;
use axum::extract::State;
use axum::http::{HeaderMap, Method};
use axum::response::Response;
use nage_core::sessions::SignedIn;

use crate::pages::{InView, Layout, Message, Shell, YouPage, render};
use crate::{Ctx, cookie, flash};

/// `GET /account`: the page behind the signed-in user's name, with that name marked in the
/// shell. The page shows and clears a one-time message (`flash::pending`), the confirmation of
/// a change of password among them (`Notice::PasswordChanged`), so a reload does not show it
/// again; a HEAD does neither. The Appearance form holds this page's own address in `back`, never
/// the request's text, so a choice returns here (`theme::post_theme`).
pub(crate) async fn get_you(
    State(ctx): State<Ctx>,
    Extension(signed_in): Extension<SignedIn>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let pending = flash::pending(&method, &headers);
    let page = page(&signed_in, pending.message(true));
    let secure = cookie::is_secure(&headers, ctx.state.trust_proxy);
    pending.settle(render(&page), secure)
}

/// The page of the signed-in user with `message` at its top.
fn page(signed_in: &SignedIn, message: Option<Message>) -> YouPage {
    YouPage {
        layout: Layout {
            shell: Some(Shell::of(signed_in, Some(InView::Person))),
            message,
            ..Layout::embedded()
        },
        display_name: signed_in.user.display_name.clone(),
        username: signed_in.user.username.clone(),
    }
}
