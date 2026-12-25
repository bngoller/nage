//! What the pages say when they refuse or confirm something, in the words of SPEC decisions 248,
//! 274 and 279 (the moments are those of decisions 105, 106, 110 to 112, 117, 118 and 124). A
//! refusal has two parts, what was not done (`nage_core::words::NotDone`) and the line, the
//! reason or what to do; a line that stands under a box is the line alone, since the top of the
//! form says what was not done, and so is the line of a page whose heading says it. The other
//! person who uses the book is "another user". The refusals the core words (a name, a password)
//! are shown as the core words them; these are the ones only a page can cause, and a change of
//! one's own password that a reset or another change overtook. The texts are public so that the
//! tests of the pages compare with them instead of repeating them.

use std::fmt;

use nage_core::users::PasswordChangeError;
use nage_core::words::{NotDone, TwoParts};

#[cfg(test)]
mod tests;

/// A refusal a page words itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `/setup` once a user exists: the line of the 404's page, whose heading says that Nage is
    /// already set up (decision 105).
    SetupClosed,
    /// The line under Currency: the set-up form named a currency that is not in the list, which
    /// the page's own list never does.
    UnknownCurrency,
    /// The line under Password again: the two password boxes of the set-up form differ.
    SetupPasswordsDiffer,
    /// A sign-in refused for its username or its password, at the top alone: the one message,
    /// which says neither whether the username exists nor which of the two was wrong (decision
    /// 106), and never how many tries are left.
    SignIn,
    /// A sign-in attempted during a pause, refused unchecked, or one whose verification ended
    /// after a pause for its username had begun (decision 111), at the top alone.
    SignInPaused { seconds: u64 },
    /// The line under Current password: the one typed on the change-password page is wrong
    /// (decision 112).
    CurrentPasswordWrong,
    /// The line under New password again: the two boxes for the new password differ.
    NewPasswordsDiffer,
    /// A change of password attempted during a pause, refused unchecked, or one whose check of
    /// the current password ended after a pause for the username had begun (decision 111), at
    /// the top alone.
    PasswordCheckPaused { seconds: u64 },
    /// A change of one's own password that a reset or another change overtook between the
    /// check of the current password and the save
    /// (`nage_core::users::PasswordChangeError::ChangedMeanwhile`, decision 112), as the
    /// sign-in page says it once, when that reset or change ended the session in use
    /// (decision 117): what was not done names the thing, since the page is not the form, and
    /// the line is the core's.
    PasswordChangedElsewhere,
    /// The same refusal as a page that knows who is signed in says it once, when the session in
    /// use stayed valid, as when the same form is sent twice in the same moment, by a double tap
    /// on the button or from two tabs (decision 117): the person is still signed in, so
    /// nothing tells them to sign in.
    PasswordChangedElsewhereSignedIn,
    /// An address no route answers, asked for with a valid session: the line of the 404's page,
    /// which never names the address (decision 118).
    NotFound,
    /// A mutating request whose `Origin` or `Referer` does not name Nage: the line of the 403's
    /// page (decision 110).
    CrossSite,
    /// A form larger than 64 KiB: the line of the 413's page (decision 110).
    FormTooLarge,
    /// The appearance form named a choice Nage does not offer, which its own buttons never do:
    /// the line of the page of the 422 of `POST /theme`.
    UnknownTheme,
    /// Above a refused form (decisions 248 and 279): what was not done (`Not created.` on the
    /// create form, `Not set up.` on the set-up form, `Not saved.` on the others) and how many
    /// boxes need a change, the count as a word, `Not created. Two boxes need a change.`;
    /// nothing was written.
    BoxesNeedAChange { not_done: NotDone, boxes: usize },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetupClosed => {
                f.write_str("Sign in to use it. If another user set it up, ask them to add you.")
            }
            Self::UnknownCurrency => f.write_str("Pick a currency from the list."),
            Self::SetupPasswordsDiffer => f.write_str("The two passwords differ."),
            Self::SignIn => {
                let line = "The username or the password is wrong.";
                write!(f, "{}", TwoParts::new(NotDone::SignedIn, line))
            }
            Self::SignInPaused { seconds } => {
                let line = paused(*seconds);
                write!(f, "{}", TwoParts::new(NotDone::SignedIn, line))
            }
            Self::CurrentPasswordWrong => f.write_str("That is not your current password."),
            Self::NewPasswordsDiffer => f.write_str("The two new passwords differ."),
            Self::PasswordCheckPaused { seconds } => {
                let line = paused(*seconds);
                write!(f, "{}", TwoParts::new(NotDone::Saved, line))
            }
            Self::PasswordChangedElsewhere => {
                // The line names no user, so the username is left empty.
                let overtaken = PasswordChangeError::ChangedMeanwhile {
                    username: String::new(),
                };
                let line = overtaken.line().unwrap_or_default();
                write!(f, "{} {line}", NotDone::Saved.naming("New password"))
            }
            Self::PasswordChangedElsewhereSignedIn => f.write_str(
                "Your password was changed once. The form arrived twice, and the second did nothing.",
            ),
            Self::NotFound => f.write_str(
                "Nage has no page at this address. The link may be old, or the address mistyped.",
            ),
            Self::CrossSite => f.write_str(
                "Nage could not tell that this form came from one of its own pages. Open the page again and send it from there.",
            ),
            Self::FormTooLarge => f.write_str(
                "A form can hold about 65,000 letters at most. Shorten what you typed and send it again.",
            ),
            Self::UnknownTheme => {
                f.write_str("Nage has no such appearance. Pick Automatic, Light or Dark.")
            }
            Self::BoxesNeedAChange { not_done, boxes } => {
                f.write_str(&not_done.boxes_need_a_change(*boxes))
            }
        }
    }
}

/// The line of a refusal during a pause, the same at the sign-in and on the change-password
/// form (decision 111): why, and how long to wait.
fn paused(seconds: u64) -> String {
    format!("Too many wrong passwords. Wait {}.", wait(seconds))
}

/// A confirmation a page shows, once (decision 117). The line after a change names the thing
/// (milestone 3 slice 0, words.md section 7): an account or a category by the name it has now,
/// bare, as its page names it in its heading, `Holiday fund created.`
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// One's own password was changed and the other devices were signed out (decision 112):
    /// on the page behind the name, after an accepted change (decision 278).
    PasswordChanged,
    /// The person signed out (decision 106): on the sign-in page, so that a sign-out on a
    /// shared device is seen to have worked.
    SignedOut,
    /// An account or category was created (decision 132): on its page, `name` its own name.
    AccountCreated { name: String },
    /// An account or category was changed (decision 134): on its page, `name` the name it has
    /// now.
    AccountChanged { name: String },
    /// An account or category was archived (decision 135): on its page.
    AccountArchived { name: String },
    /// An account or category was unarchived (decision 135): on its page.
    AccountUnarchived { name: String },
    /// An account's opening balance was entered or changed (decision 146): on its page.
    OpeningBalanceSaved,
    /// An account's opening balance was removed (decision 146): on its page.
    OpeningBalanceRemoved,
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PasswordChanged => f.write_str("Password changed. Other devices are signed out."),
            Self::SignedOut => f.write_str("Signed out."),
            Self::AccountCreated { name } => write!(f, "{name} created."),
            Self::AccountChanged { name } => write!(f, "{name} changed."),
            Self::AccountArchived { name } => write!(f, "{name} archived."),
            Self::AccountUnarchived { name } => write!(f, "{name} unarchived."),
            Self::OpeningBalanceSaved => f.write_str("Opening balance saved."),
            Self::OpeningBalanceRemoved => f.write_str("Opening balance removed."),
        }
    }
}

/// How long to wait, in words (decision 111: a refused form says it, since browsers ignore
/// `Retry-After` on a page): `1 second`, `8 seconds`, `1 minute`, `4 minutes and 16 seconds`,
/// `10 minutes`.
pub fn wait(seconds: u64) -> String {
    let unit = |count: u64, word: &str| {
        if count == 1 {
            format!("1 {word}")
        } else {
            format!("{count} {word}s")
        }
    };
    match (seconds / 60, seconds % 60) {
        (0, rest) => unit(rest, "second"),
        (minutes, 0) => unit(minutes, "minute"),
        (minutes, rest) => format!("{} and {}", unit(minutes, "minute"), unit(rest, "second")),
    }
}
