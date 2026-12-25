//! The one-time message's codes, its cookie's text and what a page does about it, without a
//! server (decision 117).

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::IntoResponse as _;
use nage_core::accounts::AccountId;

use super::{Flash, MAX_AGE_SECONDS, Pending, clear, pending, set};
use crate::MESSAGE_COOKIE;
use crate::messages::{Notice, Refusal};
use crate::pages::Message;

/// The headers of a request that sends `cookies` in one `Cookie` header.
fn cookies(cookies: &str) -> HeaderMap {
    let mut map = HeaderMap::new();
    map.insert(
        header::COOKIE,
        HeaderValue::from_str(cookies)
            .unwrap_or_else(|error| panic!("{cookies:?} is no header value: {error}")),
    );
    map
}

/// The cookie holds one of nine fixed codes, one per message, the six account codes (the four of
/// slice 7 and the opening balance's two, decision 146) followed by a dot and the account's
/// number as Nage prints it, and only the exact value names its
/// message: another case of letters, white space around it, a code with something after it,
/// an account code without its number or with a number Nage would not print (a sign, a
/// leading zero, a number too large for 64 bits), the empty text and a sentence name none.
///
/// Proves: decision 117 and decision 137 (the cookie holds a short code from a fixed set, never
/// text; a code Nage does not know is ignored; the four account codes join the set, each with
/// the account's number in digits, the pause's P7).
#[test]
fn each_message_has_one_fixed_code_and_only_that_code_names_it() {
    let twelve = AccountId(12);
    let all = [
        Flash::PasswordChanged,
        Flash::SignedOut,
        Flash::PasswordChangedElsewhere,
        Flash::AccountCreated(twelve),
        Flash::AccountChanged(twelve),
        Flash::AccountArchived(twelve),
        Flash::AccountUnarchived(twelve),
        Flash::OpeningBalanceSaved(twelve),
        Flash::OpeningBalanceRemoved(twelve),
    ];
    let values: Vec<String> = all.into_iter().map(Flash::value).collect();
    assert_eq!(
        values,
        [
            "password-changed",
            "signed-out",
            "password-changed-elsewhere",
            "account-created.12",
            "account-changed.12",
            "account-archived.12",
            "account-unarchived.12",
            "opening-balance-saved.12",
            "opening-balance-removed.12"
        ],
        "the values of the one-time messages"
    );
    for flash in all {
        assert_eq!(
            Flash::from_code(&flash.value()),
            Some(flash),
            "the message of the value {:?}",
            flash.value()
        );
    }
    for other in [
        "account-created",
        "account-created.",
        "account-created.+12",
        "account-created.012",
        "account-created.12 ",
        "account-created.-12",
        "account-created.99999999999999999999",
        "account-created.12.3",
        "signed-out.12",
        "",
        "Signed-Out",
        "SIGNED-OUT",
        " signed-out",
        "signed-out ",
        "signed-out;",
        "signed-out-elsewhere",
        "password-changed-",
        "signed_out",
        "0",
        "Signed out.",
        "Password changed.",
    ] {
        assert_eq!(
            Flash::from_code(other),
            None,
            "the message of the text {other:?}"
        );
    }
}

/// The two codes of the opening balance carry the account's number in digits like the four
/// account codes, are read back exactly from their cookie's value, and show once on that
/// account's page only, in the words of their notices: never on another account's page and
/// never on a page that is not an account's, and each such page clears them all the same.
///
/// Proves: Decision 146 amending 117 and 137: opening-balance-saved and opening-balance-removed travel with the account's number in digits, read back exactly, and show once on that account's page only.
#[test]
fn the_opening_balance_messages_show_only_on_their_accounts_page() {
    let twelve = AccountId(12);
    let thirteen = AccountId(13);
    for (flash, value, notice) in [
        (
            Flash::OpeningBalanceSaved(twelve),
            "opening-balance-saved.12",
            Notice::OpeningBalanceSaved,
        ),
        (
            Flash::OpeningBalanceRemoved(twelve),
            "opening-balance-removed.12",
            Notice::OpeningBalanceRemoved,
        ),
    ] {
        assert_eq!(flash.account(), Some(twelve), "the account of {value}");
        assert_eq!(flash.value(), value, "the cookie's value of {flash:?}");
        assert_eq!(
            Flash::from_code(value),
            Some(flash),
            "the message of {value}"
        );
        let set_value = set(flash, false);
        assert_eq!(
            set_value.to_str().ok(),
            Some(
                format!("{MESSAGE_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={MAX_AGE_SECONDS}")
                    .as_str()
            ),
            "the cookie that stores {value}"
        );
        for other in [
            format!("{value} "),
            format!("{value}.3"),
            value.replace(".12", ".012"),
            value.replace(".12", ".+12"),
            value.replace(".12", ""),
            value.to_uppercase(),
        ] {
            assert_eq!(Flash::from_code(&other), None, "the message of {other:?}");
        }
        let sent = pending(&Method::GET, &cookies(&format!("{MESSAGE_COOKIE}={value}")));
        assert_eq!(sent.flash, Some(flash), "the message sent as {value}");
        assert!(sent.clear, "a page does not clear {value}");
        assert_eq!(
            sent.account_message(twelve, "Chequing"),
            Some(Message {
                text: notice.to_string(),
                alert: false,
            }),
            "the page of account 12 does not show {value}"
        );
        assert_eq!(
            sent.account_message(thirteen, "Savings"),
            None,
            "the page of account 13 shows {value}"
        );
        assert_eq!(
            sent.message(true),
            None,
            "a page of no account shows {value}"
        );
        assert_eq!(sent.message(false), None, "a signed-out page shows {value}");
    }
    assert_eq!(
        Notice::OpeningBalanceSaved.to_string(),
        "Opening balance saved.",
        "the saved line"
    );
    assert_eq!(
        Notice::OpeningBalanceRemoved.to_string(),
        "Opening balance removed.",
        "the removed line"
    );
}

/// The cookie that stores a message is `nage_message=<code>` with `Path=/`, `HttpOnly`,
/// `SameSite=Lax` and a `Max-Age` of 60 seconds, and the one that clears it is the same with
/// an empty value and `Max-Age=0`; each carries `Secure` exactly when asked to.
///
/// Proves: decision 117 (the cookie's name and attributes: `Path=/`, `HttpOnly`,
/// `SameSite=Lax`, `Secure` when it is asked for, and a short lifetime).
#[test]
fn the_message_cookie_is_written_with_its_attributes() {
    assert_eq!(MESSAGE_COOKIE, "nage_message", "the cookie's name");
    assert_eq!(MAX_AGE_SECONDS, 60, "the cookie's lifetime in seconds");
    assert_eq!(
        set(Flash::SignedOut, false),
        "nage_message=signed-out; Path=/; HttpOnly; SameSite=Lax; Max-Age=60",
        "the cookie of a sign-out"
    );
    assert_eq!(
        set(Flash::PasswordChanged, true),
        "nage_message=password-changed; Path=/; HttpOnly; SameSite=Lax; Max-Age=60; Secure",
        "the cookie of a change behind a trusted HTTPS proxy"
    );
    assert_eq!(
        set(Flash::PasswordChangedElsewhere, false),
        "nage_message=password-changed-elsewhere; Path=/; HttpOnly; SameSite=Lax; Max-Age=60",
        "the cookie of an overtaken change"
    );
    assert_eq!(
        clear(false),
        "nage_message=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0",
        "the cookie that clears the message"
    );
    assert_eq!(
        clear(true),
        "nage_message=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure",
        "the cookie that clears the message behind a trusted HTTPS proxy"
    );
}

/// On a GET a page shows the message whose code the request's `nage_message` cookie holds and
/// clears the cookie, whatever other cookies stand beside it and whichever comes first, in one
/// `Cookie` header or in the second of two; a value that is no code is shown as nothing and
/// cleared all the same; without the cookie nothing is shown and nothing cleared, and a cookie
/// whose name only resembles the message's is not it. Of two cookies of that name the first
/// counts. On a HEAD and on a POST nothing is shown and nothing cleared, whatever the cookie
/// holds. A page answered with 200 or 404 clears a cookie that was sent; one that could not be
/// rendered, a 500, leaves it.
///
/// Proves: decision 117 (a page that reads the message shows it on a GET and clears the
/// cookie; a HEAD reads nothing; a code Nage does not know is ignored and cleared; a failure
/// leaves the message as it is).
#[test]
fn a_get_shows_and_clears_the_message_and_no_other_method_reads_it() {
    let shown = |flash| Pending {
        flash: Some(flash),
        clear: true,
    };
    let only_cleared = Pending {
        flash: None,
        clear: true,
    };
    let untouched = Pending {
        flash: None,
        clear: false,
    };
    for (sent, expected) in [
        ("nage_message=signed-out", shown(Flash::SignedOut)),
        (
            "nage_session=abc; nage_message=password-changed",
            shown(Flash::PasswordChanged),
        ),
        (
            "nage_message=password-changed-elsewhere; nage_session=abc",
            shown(Flash::PasswordChangedElsewhere),
        ),
        (
            "nage_message=signed-out; nage_message=password-changed",
            shown(Flash::SignedOut),
        ),
        ("nage_message=", only_cleared),
        ("nage_message=nothing-nage-knows", only_cleared),
        ("nage_session=abc; nage_message=Signed-Out", only_cleared),
        ("nage_session=abc", untouched),
        ("xnage_message=signed-out", untouched),
        ("nage_message2=signed-out", untouched),
    ] {
        assert_eq!(
            pending(&Method::GET, &cookies(sent)),
            expected,
            "what a GET does with the cookies {sent:?}"
        );
    }
    let mut two = HeaderMap::new();
    for value in ["nage_session=abc", "nage_message=signed-out"] {
        two.append(header::COOKIE, HeaderValue::from_static(value));
    }
    assert_eq!(
        pending(&Method::GET, &two),
        shown(Flash::SignedOut),
        "what a GET does with the message in the second of two Cookie headers"
    );
    assert_eq!(
        pending(&Method::GET, &HeaderMap::new()),
        untouched,
        "what a GET without a Cookie header does"
    );
    for method in [Method::HEAD, Method::POST] {
        assert_eq!(
            pending(&method, &cookies("nage_message=signed-out")),
            untouched,
            "what a {method} does with a message"
        );
    }
    for (pending, status, cookies) in [
        (shown(Flash::SignedOut), StatusCode::OK, vec![clear(false)]),
        (
            shown(Flash::SignedOut),
            StatusCode::NOT_FOUND,
            vec![clear(false)],
        ),
        (only_cleared, StatusCode::OK, vec![clear(false)]),
        (
            shown(Flash::SignedOut),
            StatusCode::INTERNAL_SERVER_ERROR,
            vec![],
        ),
        (untouched, StatusCode::OK, vec![]),
    ] {
        let answer = pending.settle(status.into_response(), false);
        let set: Vec<HeaderValue> = answer
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .cloned()
            .collect();
        assert_eq!(
            set, cookies,
            "the cookies of a page of status {status} with {pending:?}"
        );
    }
}

/// Each message is shown in its own words, and only where it is true: the confirmation of a
/// change as a status on a page with a signed-in user and on no other; that of a sign-out as a
/// status on a page without one and on no other; the overtaken change as an alert on either,
/// in the words for a page without a signed-in user and in those for a page with one.
///
/// Proves: decision 117 (what each one-time message says; a message shows only where it is
/// true, the sign-out's on a page without a signed-in user and the change's on a page with
/// one; the overtaken change's in the words for a page without a signed-in user and in those
/// for a person still signed in), decision 112.
#[test]
fn each_message_is_shown_in_its_own_words() {
    let status = |text: String| Some(Message { text, alert: false });
    let alert = |text: String| Some(Message { text, alert: true });
    assert_eq!(
        Flash::PasswordChanged.shown(true),
        status(Notice::PasswordChanged.to_string()),
        "the confirmation of a change on a page with a signed-in user"
    );
    assert_eq!(
        Flash::PasswordChanged.shown(false),
        None,
        "the confirmation of a change on a page without a signed-in user"
    );
    assert_eq!(
        Flash::SignedOut.shown(false),
        status(Notice::SignedOut.to_string()),
        "the confirmation of a sign-out on a page without a signed-in user"
    );
    assert_eq!(
        Flash::SignedOut.shown(true),
        None,
        "the confirmation of a sign-out on a page with a signed-in user"
    );
    assert_eq!(
        Flash::PasswordChangedElsewhere.shown(false),
        alert(Refusal::PasswordChangedElsewhere.to_string()),
        "the overtaken change on the sign-in page"
    );
    assert_eq!(
        Flash::PasswordChangedElsewhere.shown(true),
        alert(Refusal::PasswordChangedElsewhereSignedIn.to_string()),
        "the overtaken change on a page of a person still signed in"
    );
}

/// Each of the four account messages shows, as a status, on the page of the account whose
/// number it carries, worded "account" or "category" by that account's section, and on no
/// other: not on another account's page, and not on a page that is no account's, with or
/// without a signed-in user. The three other messages are tied to no account: pending on an
/// account's page, each shows there as on every other page of a signed-in user.
///
/// Proves: Decision 137 amending 117 with P7: the four account codes show on the page of the account whose number they carry, in account or category words, and not on another account's page or any other; the three older codes show on an account's page as on every other page.
#[test]
fn the_account_messages_show_only_on_the_accounts_page() {
    /// The confirmation an account message words for the account or category it names.
    type NoticeOf = fn(String) -> Notice;
    let twelve = AccountId(12);
    let thirteen = AccountId(13);
    let status = |notice: Notice| {
        Some(Message {
            text: notice.to_string(),
            alert: false,
        })
    };
    let cases: [(Flash, NoticeOf); 4] = [
        (Flash::AccountCreated(twelve), |name| {
            Notice::AccountCreated { name }
        }),
        (Flash::AccountChanged(twelve), |name| {
            Notice::AccountChanged { name }
        }),
        (Flash::AccountArchived(twelve), |name| {
            Notice::AccountArchived { name }
        }),
        (Flash::AccountUnarchived(twelve), |name| {
            Notice::AccountUnarchived { name }
        }),
    ];
    for (flash, notice) in cases {
        for name in ["Chequing", "Groceries"] {
            assert_eq!(
                flash.shown_on_account(twelve, name),
                status(notice(name.to_owned())),
                "{flash:?} on the page of its own {name}"
            );
            let pending = Pending {
                flash: Some(flash),
                clear: true,
            };
            assert_eq!(
                pending.account_message(twelve, name),
                status(notice(name.to_owned())),
                "{flash:?} pending on the page of its own {name}"
            );
            assert_eq!(
                pending.account_message(thirteen, name),
                None,
                "{flash:?} pending on the page of another than {name}"
            );
            assert_eq!(
                flash.shown_on_account(thirteen, name),
                None,
                "{flash:?} on the page of another than {name}"
            );
        }
        for signed_in in [true, false] {
            assert_eq!(
                flash.shown(signed_in),
                None,
                "{flash:?} on a page that is no account's (signed in: {signed_in})"
            );
            let pending = Pending {
                flash: Some(flash),
                clear: true,
            };
            assert_eq!(
                pending.message(signed_in),
                None,
                "{flash:?} pending on a page that is no account's (signed in: {signed_in})"
            );
        }
    }
    for flash in Flash::FIXED {
        assert_eq!(
            flash.shown_on_account(twelve, "Chequing"),
            None,
            "{flash:?} as an account message"
        );
        for name in ["Chequing", "Groceries"] {
            let pending = Pending {
                flash: Some(flash),
                clear: true,
            };
            assert_eq!(
                pending.account_message(twelve, name),
                flash.shown(true),
                "{flash:?} pending on the page of {name}, as on every other page"
            );
        }
    }
    assert!(
        Pending {
            flash: Some(Flash::PasswordChanged),
            clear: true,
        }
        .account_message(twelve, "Chequing")
        .is_some(),
        "the change of one's own password shows on an account's page"
    );
}
