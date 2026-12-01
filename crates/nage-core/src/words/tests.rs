//! The three parts of every refusal the core words, joined as the pages show them (decision 150,
//! assumption A6 of PLAN M2 slice 8). The sentences the pages showed before this slice are held
//! here as literal texts, never compared with the errors' own `Display` alone, so that a `Display`
//! written as the joined parts cannot compare a text with itself; the joined parts and the
//! `Display` the pages are handed are each compared with the literal. The two-part sentences of
//! milestone 3 slice 0 are each checked for full words and for a place written with a colon.

use crate::accounts::AccountError;
use crate::book::BookError;
use crate::fold::NameError;
use crate::password::{HashError, PasswordError};
use crate::setup::SetupError;
use crate::users::{PasswordChangeError, UserError, UserId};

use super::Parts;

/// The parts of `parts`, which must be a refusal's (`label` names it).
#[track_caller]
fn refusal(parts: Option<Parts>, label: &str) -> Parts {
    parts.unwrap_or_else(|| panic!("{label} has no parts, although it is a refusal"))
}

/// One refusal: its label, its parts, the text its `Display` writes (what a page is handed) and
/// the sentence the pages showed before the slice.
type Case = (&'static str, Option<Parts>, String, &'static str);

/// The case of the refusal `$error`, labelled `$label`, whose pages showed `$sentence`.
macro_rules! case {
    ($label:expr, $error:expr, $sentence:expr) => {{
        let error = $error;
        let case: Case = (
            $label,
            Option::<Parts>::from(error.parts()),
            error.to_string(),
            $sentence,
        );
        case
    }};
}

/// Every refusal the core words, by user, book, password, password change and set-up, joined
/// to the sentence the pages showed before the slice, held below as a literal text, and its
/// `Display`, which the pages are handed, equal to the same literal; and the failures nobody
/// caused (a database error, a corrupt book row, a hasher that cannot hash, an account the
/// set-up could not create) have no parts. The literal texts are the `Display` texts of the base,
/// copied by hand.
///
/// Proves: decision 150 (every core refusal's parts join to the sentence the pages showed before the slice, held as literal texts; assumption A6)
#[test]
fn every_refusal_joins_to_todays_sentence() {
    let alex = || String::from("alex");
    let cases: Vec<Case> = vec![
        case!(
            "UserError::PasswordHashEmpty",
            UserError::PasswordHashEmpty,
            "The user was not created because no password was given, and every user needs one to sign in. Enter a password, then try again."
        ),
        case!(
            "UserError::FirstUserMustBeAdmin",
            UserError::FirstUserMustBeAdmin,
            "The user was not created because the first user of a book must be an admin, since only an admin can add the other users. Create the first user as an admin."
        ),
        case!(
            "UserError::CreatorRequired",
            UserError::CreatorRequired,
            "The user was not created because no admin was named as the one adding them, and every user after the first is added by an admin. Name the admin who is adding this user, then try again."
        ),
        case!(
            "UserError::NoSuchCreator",
            UserError::NoSuchCreator,
            "The user was not created because the admin named as the one adding them does not exist. Name an existing admin, then try again."
        ),
        case!(
            "UserError::CreatorNotAdmin",
            UserError::CreatorNotAdmin { username: alex() },
            "The user was not created because alex, who was named as the one adding them, is not an active admin, and only an active admin can add users. Name an active admin, then try again."
        ),
        case!(
            "UserError::UsernameTaken",
            UserError::UsernameTaken,
            "The user was not created because another user already has this username; usernames that differ only in capitals or extra spaces count as the same. Choose a different username, then try again."
        ),
        case!(
            "BookError::AlreadyInitialized",
            BookError::AlreadyInitialized,
            "The book was not set up because Nage already holds a book here, and a book is set up only once, since its currency never changes. Sign in to use that book; to start another one, run Nage with a new, empty data directory."
        ),
        case!(
            "PasswordError::TooShort",
            PasswordError::TooShort,
            "This password cannot be used because it has fewer than 10 characters, and a short password is easy to guess. Choose one with at least 10 characters; a few words in a row work well."
        ),
        case!(
            "PasswordError::TooLong",
            PasswordError::TooLong,
            "This password cannot be used because it is longer than 1,024 bytes, about a thousand letters, which is the most Nage accepts. Choose a shorter one."
        ),
        case!(
            "HashError::Password(TooShort)",
            HashError::Password(PasswordError::TooShort),
            "This password cannot be used because it has fewer than 10 characters, and a short password is easy to guess. Choose one with at least 10 characters; a few words in a row work well."
        ),
        case!(
            "PasswordChangeError::NoSuchUser",
            PasswordChangeError::NoSuchUser { user: UserId(7) },
            "The password was not changed because the user it belongs to does not exist (user number 7). Check which user was meant, then try again."
        ),
        case!(
            "PasswordChangeError::Deactivated",
            PasswordChangeError::Deactivated { username: alex() },
            "The password was not changed because alex has been deactivated, and a deactivated user cannot sign in or change a password. Ask an admin to reactivate alex first."
        ),
        case!(
            "PasswordChangeError::ChangedMeanwhile",
            PasswordChangeError::ChangedMeanwhile { username: alex() },
            "The password was not changed because alex's password was changed or reset somewhere else a moment ago, after the current password had been checked. Sign in again with the password that is valid now, then change it if you still want to."
        ),
        case!(
            "PasswordChangeError::NoSuchAdmin",
            PasswordChangeError::NoSuchAdmin { admin: UserId(3) },
            "The password was not changed because the admin named as the one resetting it does not exist (user number 3). Name an existing admin, then try again."
        ),
        case!(
            "PasswordChangeError::NotAnAdmin",
            PasswordChangeError::NotAnAdmin { username: alex() },
            "The password was not changed because alex, who was named as the one resetting it, is not an active admin, and only an active admin can reset a password. Name an active admin, then try again."
        ),
        case!(
            "PasswordChangeError::PasswordHashEmpty",
            PasswordChangeError::PasswordHashEmpty,
            "The password was not changed because no new password was given, and every user needs one to sign in. Enter a new password, then try again."
        ),
        case!(
            "SetupError::AlreadyInitialized",
            SetupError::AlreadyInitialized,
            "The book was not set up because Nage already holds a book here, and a book is set up only once, since its currency never changes. Sign in to use that book; to start another one, run Nage with a new, empty data directory."
        ),
        case!(
            "SetupError::User(UsernameTaken)",
            SetupError::User(UserError::UsernameTaken),
            "The user was not created because another user already has this username; usernames that differ only in capitals or extra spaces count as the same. Choose a different username, then try again."
        ),
    ];
    for (label, parts, display, sentence) in cases {
        let parts = refusal(parts, label);
        assert_eq!(parts.joined(), sentence, "the joined parts of {label}");
        assert_eq!(
            display, sentence,
            "the Display of {label}, as a page shows it"
        );
    }

    let not_refusals = [
        (
            "UserError::Database",
            UserError::Database(sqlx::Error::RowNotFound)
                .parts()
                .is_some(),
        ),
        (
            "BookError::Corrupt",
            BookError::Corrupt(String::from("minor_digits is 9"))
                .parts()
                .is_some(),
        ),
        (
            "BookError::Database",
            BookError::Database(sqlx::Error::RowNotFound)
                .parts()
                .is_some(),
        ),
        (
            "HashError::Hasher",
            HashError::Hasher(String::from("no salt")).parts().is_some(),
        ),
        (
            "PasswordChangeError::Database",
            PasswordChangeError::Database(sqlx::Error::RowNotFound)
                .parts()
                .is_some(),
        ),
        (
            "SetupError::Account",
            SetupError::Account(AccountError::from(sqlx::Error::RowNotFound))
                .parts()
                .is_some(),
        ),
        (
            "SetupError::Database",
            SetupError::Database(sqlx::Error::RowNotFound)
                .parts()
                .is_some(),
        ),
    ];
    for (label, has_parts) in not_refusals {
        assert!(!has_parts, "{label} has parts, although nobody caused it");
    }

    // A name refused gives the line under its box, the same line every name box shows
    // (milestone 3 slice 0), and has no three parts.
    let names: [(&str, Option<Parts>, String, &str); 7] = [
        (
            "UserError::Username(Empty)",
            UserError::Username(NameError::Empty).parts(),
            UserError::Username(NameError::Empty).to_string(),
            "Type a name.",
        ),
        (
            "UserError::Username(TooLong)",
            UserError::Username(NameError::TooLong { chars: 70 }).parts(),
            UserError::Username(NameError::TooLong { chars: 70 }).to_string(),
            "A name can have up to 64 characters. This one has 70.",
        ),
        (
            "UserError::Username(Control)",
            UserError::Username(NameError::Control).parts(),
            UserError::Username(NameError::Control).to_string(),
            "This name holds a sign that cannot be shown, such as a tab. Type it again.",
        ),
        (
            "UserError::DisplayName(Colon)",
            UserError::DisplayName(NameError::Colon).parts(),
            UserError::DisplayName(NameError::Colon).to_string(),
            "A name cannot hold a colon (:). Use a dash.",
        ),
        (
            "UserError::DisplayName(MiddleDot)",
            UserError::DisplayName(NameError::MiddleDot).parts(),
            UserError::DisplayName(NameError::MiddleDot).to_string(),
            "A name cannot hold the sign ·. Use a dash.",
        ),
        (
            "BookError::Name(Angle)",
            BookError::Name(NameError::Angle).parts(),
            BookError::Name(NameError::Angle).to_string(),
            "A name cannot hold the sign ›. Use a dash.",
        ),
        (
            "SetupError::Book(Name(Colon))",
            SetupError::Book(BookError::Name(NameError::Colon)).parts(),
            SetupError::Book(BookError::Name(NameError::Colon)).to_string(),
            "A name cannot hold a colon (:). Use a dash.",
        ),
    ];
    for (label, parts, display, line) in names {
        assert!(parts.is_none(), "{label} has three parts");
        assert_eq!(display, line, "the Display of {label}, as a page shows it");
    }
}

/// Whether `sentence` names a place with a colon: a colon with a letter or a digit right before
/// it and right after it, as in `Assets:Checking` (a label's colon has a space after it, and the
/// name line's `(:)` has brackets).
fn holds_a_colon_place(sentence: &str) -> bool {
    let signs: Vec<char> = sentence.chars().collect();
    signs
        .windows(3)
        .any(|three| three[1] == ':' && three[0].is_alphanumeric() && three[2].is_alphanumeric())
}

/// Every sentence of the account, name and opening balance refusals, each with its label: every
/// variant of each in every wording it has (an account's and a category's, each action, a name in
/// use archived or not, with capitals or not, on a move or not, each way a balance stands), the
/// lines and the sentences joined, the form's top in each count, the opening balance's boxes in
/// books of none, two and three decimals.
fn core_sentences() -> Vec<(String, String)> {
    use crate::accounts::{AccountError, Action, FormRefusals, Kind, Refused, Word};
    use crate::date::DateError;
    use crate::money::{MinorDigits, Money, ParseMoneyError};
    use crate::transactions::{
        OpeningBalance, OpeningBalanceError, OpeningBoxRefusal, OpeningClash, TransactionId,
    };

    use super::NotDone;

    let mut sentences: Vec<(String, String)> = Vec::new();
    let mut add = |label: String, sentence: String| sentences.push((label, sentence));

    let refused = |word: Word, name: Option<&str>, action: Action| Refused {
        word,
        name: name.map(String::from),
        action,
    };
    let words = [Word::Account, Word::Category];
    let actions = [
        Action::Created,
        Action::Renamed,
        Action::Moved,
        Action::Changed,
        Action::Archived,
        Action::Unarchived,
    ];
    let name_errors = [
        NameError::Empty,
        NameError::TooLong { chars: 71 },
        NameError::Control,
        NameError::Colon,
        NameError::Angle,
        NameError::MiddleDot,
    ];
    let mut accounts: Vec<AccountError> = Vec::new();
    for word in words {
        for action in actions {
            let named = || refused(word, Some("Savings"), action);
            for error in name_errors {
                accounts.push(AccountError::Name {
                    refused: refused(word, None, action),
                    error,
                });
            }
            for archived in [false, true] {
                for capitals in [false, true] {
                    for moves in [false, true] {
                        accounts.push(AccountError::NameTaken {
                            refused: named(),
                            holder: String::from("Wallet · Alex"),
                            name: String::from("Coins"),
                            archived,
                            capitals,
                            moves,
                        });
                    }
                }
            }
            accounts.push(AccountError::PlaceNotListed { refused: named() });
            accounts.push(AccountError::OwnerNotListed { refused: named() });
            accounts.push(AccountError::ParentArchived {
                refused: named(),
                parent: String::from("Old savings"),
            });
            accounts.push(AccountError::Section {
                refused: refused(word, Some("Assets"), action),
            });
            accounts.push(AccountError::BuiltIn {
                refused: refused(word, Some("Opening Balances"), action),
            });
            for itself in [false, true] {
                accounts.push(AccountError::MoveUnderDescendant {
                    refused: named(),
                    itself,
                });
            }
            for inside in [false, true] {
                accounts.push(AccountError::TooDeep {
                    refused: named(),
                    depth: 7,
                    inside,
                    section: String::from("Expenses"),
                });
            }
            accounts.push(AccountError::KindMismatch {
                refused: named(),
                section: String::from("Assets"),
            });
            accounts.push(AccountError::OwnerNotAllowed { refused: named() });
        }
    }
    for kind in Kind::ALL {
        accounts.push(AccountError::ArchivedMeanwhile { kind });
        for minor in [245_000, -3_520] {
            accounts.push(AccountError::BalanceNotZero {
                kind,
                balance: Money::from_minor(minor),
                digits: MinorDigits::TWO,
            });
        }
    }
    accounts.push(AccountError::NoSuchAccount);
    accounts.push(AccountError::ChildrenNotArchived {
        child: String::from("Emergency fund · Sam"),
    });
    accounts.push(AccountError::AlreadyArchived);
    accounts.push(AccountError::NotArchived);
    accounts.push(AccountError::ParentArchivedUnarchiveFirst {
        parent: String::from("Old savings"),
    });
    for error in &accounts {
        add(format!("{error:?}"), error.to_string());
        if let Some(line) = error.line() {
            add(format!("the line of {error:?}"), line);
        }
    }
    for not_done in [NotDone::Created, NotDone::Saved] {
        for count in 1..=3 {
            let refusals = FormRefusals {
                name: Some(AccountError::Name {
                    refused: refused(
                        Word::Account,
                        None,
                        match not_done {
                            NotDone::Created => Action::Created,
                            _ => Action::Renamed,
                        },
                    ),
                    error: NameError::Empty,
                }),
                inside: (count > 1).then(|| AccountError::PlaceNotListed {
                    refused: refused(Word::Account, None, Action::Moved),
                }),
                owner: (count > 2).then(|| AccountError::OwnerNotListed {
                    refused: refused(Word::Account, None, Action::Changed),
                }),
                ..FormRefusals::default()
            };
            add(
                format!("the top of a form refused in {count} box(es), {not_done:?}"),
                refusals.top_line().unwrap_or_default(),
            );
            add(
                format!("a form refused in {count} box(es), {not_done:?}"),
                refusals.to_string(),
            );
        }
    }

    for error in name_errors {
        add(format!("the name line of {error:?}"), error.line());
        add(
            format!("UserError::Username({error:?})"),
            UserError::Username(error).to_string(),
        );
        add(
            format!("UserError::DisplayName({error:?})"),
            UserError::DisplayName(error).to_string(),
        );
        add(
            format!("BookError::Name({error:?})"),
            BookError::Name(error).to_string(),
        );
        add(
            format!("SetupError::Book(Name({error:?}))"),
            SetupError::Book(BookError::Name(error)).to_string(),
        );
    }

    let day = |text: &str| -> crate::date::Date {
        text.parse()
            .unwrap_or_else(|error| panic!("{text:?}: {error}"))
    };
    let entry = OpeningBalance {
        id: TransactionId(4321),
        account: crate::accounts::AccountId(12),
        date: day("2026-09-30"),
        amount: Money::from_minor(250_000),
        version: 3,
    };
    let checking = || String::from("Chequing");
    let mut opening: Vec<OpeningBalanceError> = vec![
        OpeningBalanceError::NotInitialized,
        OpeningBalanceError::NoSuchAccount {
            account: crate::accounts::AccountId(987_654),
        },
        OpeningBalanceError::NotAssetOrLiability {
            account: String::from("Groceries"),
            kind: Kind::Expense,
        },
        OpeningBalanceError::RootAccount {
            account: String::from("Liabilities"),
        },
        OpeningBalanceError::ZeroAmount {
            account: checking(),
        },
        OpeningBalanceError::AlreadyExists {
            account: checking(),
            existing: entry,
            digits: MinorDigits::TWO,
        },
        OpeningBalanceError::DateAfterToday {
            account: checking(),
            date: day("2026-11-17"),
            today: day("2026-11-16"),
        },
        OpeningBalanceError::NoSuchOpeningBalance {
            id: TransactionId(4321),
        },
        OpeningBalanceError::AlreadyRemoved {
            id: TransactionId(4321),
        },
        OpeningBalanceError::Stale {
            account: checking(),
            saved: entry,
            digits: MinorDigits::TWO,
        },
        OpeningBalanceError::RemoveStale {
            account: checking(),
            saved: entry,
            digits: MinorDigits::TWO,
        },
        OpeningBalanceError::Corrupt,
    ];
    for digits in [MinorDigits::ZERO, MinorDigits::TWO, MinorDigits::THREE] {
        opening.push(OpeningBalanceError::TooLarge {
            account: checking(),
            digits,
        });
    }
    for not_done in [NotDone::Saved, NotDone::Removed] {
        opening.push(OpeningBalanceError::ArchivedAccount {
            account: checking(),
            not_done,
        });
        opening.push(OpeningBalanceError::ArchivedMeanwhile {
            account: checking(),
            not_done,
        });
    }
    for error in &opening {
        add(format!("{error:?}"), error.to_string());
        if let Some(line) = error.line() {
            add(format!("the line of {error:?}"), line);
        }
    }
    let mut boxes = vec![
        OpeningBoxRefusal::DateAfterToday {
            today: day("2026-11-16"),
        },
        OpeningBoxRefusal::Decimals {
            currency: String::from("CAD"),
            allowed: 2,
        },
        OpeningBoxRefusal::Decimals {
            currency: String::from("JPY"),
            allowed: 0,
        },
        OpeningBoxRefusal::TwoSigns,
        OpeningBoxRefusal::Zero,
    ];
    for error in [
        DateError::Empty,
        DateError::Format,
        DateError::Invalid,
        DateError::OutOfRange,
    ] {
        boxes.push(OpeningBoxRefusal::Date(error));
    }
    for digits in [MinorDigits::ZERO, MinorDigits::TWO, MinorDigits::THREE] {
        boxes.push(OpeningBoxRefusal::TooLarge { digits });
        for error in [
            ParseMoneyError::Empty,
            ParseMoneyError::UnexpectedCharacter,
            ParseMoneyError::MisplacedComma,
            ParseMoneyError::MisplacedPoint,
            ParseMoneyError::TooManyDecimals {
                allowed: digits.get(),
            },
            ParseMoneyError::Overflow,
        ] {
            boxes.push(OpeningBoxRefusal::Amount { error, digits });
        }
    }
    for refusal in &boxes {
        add(format!("{refusal:?}"), refusal.to_string());
        add(format!("the line of {refusal:?}"), refusal.line());
    }
    let clashes = [
        OpeningClash::Changed {
            account: checking(),
            saved: entry,
            digits: MinorDigits::TWO,
        },
        OpeningClash::Removed {
            account: checking(),
        },
        OpeningClash::Entered {
            account: checking(),
            saved: entry,
            digits: MinorDigits::TWO,
        },
        OpeningClash::RemoveChanged {
            account: checking(),
            saved: entry,
            digits: MinorDigits::TWO,
        },
    ];
    for clash in &clashes {
        add(format!("{clash:?}"), clash.to_string());
    }
    sentences
}

/// No sentence of the account, name and opening balance refusals, nor any of their lines, holds
/// a short spoken form (an apostrophe of any kind, as in can't or isn't: full words, cannot and
/// is not) or names a place with a colon (Assets:Checking): every one is a whole sentence that
/// ends with a full stop, and the self-check of the colon rule finds a place's colon and lets a
/// label's and the name line's pass.
///
/// Proves: Words.md sections 1 and 2 with decision D7: no sentence of the account, name and opening balance refusals holds a short spoken form such as an apostrophe contraction, and none names a place with a colon
#[test]
fn no_core_sentence_holds_a_short_spoken_form_or_a_colon_place() {
    assert!(holds_a_colon_place(
        "Not saved. Assets:Checking is archived."
    ));
    assert!(holds_a_colon_place("Expenses:Groceries:Food"));
    assert!(!holds_a_colon_place(
        "A name cannot hold a colon (:). Use a dash."
    ));
    assert!(!holds_a_colon_place("For a file from 1 Oct: 30 Sep."));

    let sentences = core_sentences();
    assert!(
        sentences.len() > 400,
        "only {} sentences were gathered",
        sentences.len()
    );
    for (label, sentence) in &sentences {
        assert!(
            !sentence.contains('\'') && !sentence.contains('\u{2019}'),
            "{label} holds a short spoken form: {sentence}"
        );
        assert!(
            !holds_a_colon_place(sentence),
            "{label} names a place with a colon: {sentence}"
        );
        assert!(
            !sentence.is_empty() && sentence.ends_with('.') && !sentence.contains(".."),
            "{label} is not a whole sentence: {sentence:?}"
        );
    }
}
