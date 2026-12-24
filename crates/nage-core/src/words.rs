//! The two parts of a refusal the core words (SPEC decisions 248, 274 and 279): what was not done
//! ([`NotDone`]: Not created., Not saved., Not set up., ...) and the line, the reason and what to
//! do, which stands under its box on a form ([`TwoParts`]). The core's own sentence for a refusal,
//! its `Display`, is the two joined by one space. The account and opening balance refusals have had
//! this form since milestone 3 slice 0, the user, book, set-up and password refusals since slice
//! 0a.
//!
//! A rule about one box is a line that every act shares, and the act gives what was not done: a
//! name refused (`NameError::line`) and a password too short or too long (`PasswordError::line`)
//! read the same on every form, so the sentence of such a refusal is the line alone.
//!
//! A command at the terminal does not print the page's sentence: it has words of its own (the
//! maintainer's pick "The terminal's own words" at PLAN M2 slice 8's pause). Its first line names
//! what the command was doing ("The book was not set up", "The user was not created", "The
//! password was not changed"), which the binary supplies; the reason and what now are the
//! refusal's twin at the terminal, [`AtTheTerminal`], which each error writes beside its two
//! parts: the reason a whole sentence, and what now naming the option to change and ending "then
//! run the command again", never "Enter" or "try again".
//!
//! A failure that nobody caused (a database error, a hasher that cannot hash) is not a refusal and
//! has no parts: each error's `two_parts` and `at_the_terminal` answer `None` for it.

use std::fmt;

#[cfg(test)]
mod tests;

/// What was not done, the first part of a refusal in two parts (decision 248 as milestone 3
/// slice 0 builds it, decision 279): `Not created.`, `Not saved.`, `Not archived.`, `Not
/// unarchived.`, `Not removed.`, `Not signed in.` or `Not set up.`, each with its full stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDone {
    Created,
    Saved,
    Archived,
    Unarchived,
    Removed,
    SignedIn,
    SetUp,
}

impl NotDone {
    /// The words, with the full stop: `Not created.` and so on.
    pub const fn as_str(self) -> &'static str {
        match self {
            NotDone::Created => "Not created.",
            NotDone::Saved => "Not saved.",
            NotDone::Archived => "Not archived.",
            NotDone::Unarchived => "Not unarchived.",
            NotDone::Removed => "Not removed.",
            NotDone::SignedIn => "Not signed in.",
            NotDone::SetUp => "Not set up.",
        }
    }

    /// What was not done naming the thing, for a page that is not the form itself (the account's
    /// page after a save or a removal of its opening balance, the sign-in page after a password
    /// change that another change overtook): `Opening balance not saved.`, `New password not
    /// saved.`
    pub fn naming(self, thing: &str) -> String {
        let words = match self {
            NotDone::Created => "not created.",
            NotDone::Saved => "not saved.",
            NotDone::Archived => "not archived.",
            NotDone::Unarchived => "not unarchived.",
            NotDone::Removed => "not removed.",
            NotDone::SignedIn => "not signed in.",
            NotDone::SetUp => "not set up.",
        };
        format!("{thing} {words}")
    }

    /// The line at the top of a refused form: what was not done and how many boxes need a
    /// change, the count as a word, `Not created. Two boxes need a change.`; the largest form,
    /// set-up's, has six boxes, and any other count writes what was not done alone.
    pub fn boxes_need_a_change(self, count: usize) -> String {
        let count = match count {
            1 => "One box needs",
            2 => "Two boxes need",
            3 => "Three boxes need",
            4 => "Four boxes need",
            5 => "Five boxes need",
            6 => "Six boxes need",
            _ => return self.as_str().to_owned(),
        };
        format!("{} {count} a change.", self.as_str())
    }
}

impl fmt::Display for NotDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A refusal in two parts (decision 248 as milestone 3 slice 0 builds it): what was not done and
/// the line, which a page can show apart, the line under its box and what was not done at the
/// top. Joined by one space they are the core's own sentence (`Display`): `Not created. Type a
/// name.` A refusal that names no action (a number no account has) has the line alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwoParts {
    /// What was not done; `None` for a refusal whose sentence is the line alone.
    pub not_done: Option<NotDone>,
    /// The reason and what to do, whole sentences each with its full stop.
    pub line: String,
}

impl TwoParts {
    /// What was not done and the line.
    pub fn new(not_done: NotDone, line: impl Into<String>) -> TwoParts {
        TwoParts {
            not_done: Some(not_done),
            line: line.into(),
        }
    }

    /// A refusal whose sentence is the line alone.
    pub fn line_alone(line: impl Into<String>) -> TwoParts {
        TwoParts {
            not_done: None,
            line: line.into(),
        }
    }
}

impl fmt::Display for TwoParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.not_done {
            Some(not_done) => write!(f, "{not_done} {}", self.line),
            None => f.write_str(&self.line),
        }
    }
}

/// A refusal as a command says it at the terminal, beside the page's [`TwoParts`] (decision 150 as
/// the pause amended it): the reason after `Why:` and what to do after `What now:`, each a whole
/// sentence with its full stop. What now names the option to change (`--username`, `--by`,
/// `--data-dir`) and ends "then run the command again".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtTheTerminal {
    /// Why, a whole sentence: "The username is empty."
    pub why: String,
    /// What to do: "Give a username with --username, then run the command again."
    pub now: String,
}

impl AtTheTerminal {
    /// The reason and what to do, each a whole sentence.
    pub fn new(why: impl Into<String>, now: impl Into<String>) -> AtTheTerminal {
        AtTheTerminal {
            why: why.into(),
            now: now.into(),
        }
    }
}
