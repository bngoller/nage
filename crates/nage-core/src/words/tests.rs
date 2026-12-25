//! The two parts of every refusal the core words (decisions 248, 274 and 279). The sentences are
//! held here as literal texts, never compared with the errors' own `Display` alone, so that a
//! `Display` written as the joined parts cannot compare a text with itself; the joined parts and
//! the `Display` are each compared with the literal. Every sentence is checked for full words and
//! for a place written with a colon.

use crate::accounts::AccountError;
use crate::book::BookError;
use crate::fold::NameError;
use crate::password::{HashError, PasswordError};
use crate::setup::SetupError;
use crate::users::{PasswordChangeError, UserError, UserId};

use super::{AtTheTerminal, NotDone, TwoParts};

/// The parts of `parts`, which must be a refusal's (`label` names it).
#[track_caller]
fn refusal(parts: Option<TwoParts>, label: &str) -> TwoParts {
    parts.unwrap_or_else(|| panic!("{label} has no parts, although it is a refusal"))
}

/// One refusal: its label, its two parts, the text its `Display` writes and the sentence.
type Case = (&'static str, Option<TwoParts>, String, &'static str);

/// The case of the refusal `$error`, labelled `$label`, whose sentence is `$sentence`.
macro_rules! case {
    ($label:expr, $error:expr, $sentence:expr) => {{
        let error = $error;
        let case: Case = ($label, error.two_parts(), error.to_string(), $sentence);
        case
    }};
}

/// Every refusal the core words, by user, book, password change and set-up, its two parts joined
/// to the sentence held below as a literal text, and its `Display` equal to the same literal; a
/// password refused is its line alone; and the failures nobody caused (a database error, a corrupt
/// book row, a hasher that cannot hash, an account the set-up could not create) have no parts.
///
/// Proves: decision 279 (every core refusal's two parts join to its sentence, held as literal texts)
#[test]
fn every_refusal_joins_to_todays_sentence() {
    let alex = || String::from("alex");
    let cases: Vec<Case> = vec![
        case!(
            "UserError::PasswordHashEmpty",
            UserError::PasswordHashEmpty,
            "Not created. Type a password."
        ),
        case!(
            "UserError::FirstUserMustBeAdmin",
            UserError::FirstUserMustBeAdmin,
            "Not created. The first user must be an admin."
        ),
        case!(
            "UserError::CreatorRequired",
            UserError::CreatorRequired,
            "Not created. Name the admin who adds this user."
        ),
        case!(
            "UserError::NoSuchCreator",
            UserError::NoSuchCreator,
            "Not created. The admin named as adding this user does not exist."
        ),
        case!(
            "UserError::CreatorNotAdmin",
            UserError::CreatorNotAdmin { username: alex() },
            "Not created. alex is not an active admin. Only an active admin adds users."
        ),
        case!(
            "UserError::UsernameTaken",
            UserError::UsernameTaken,
            "Not created. Another user has this username. Capitals and extra spaces do not count. Pick another."
        ),
        case!(
            "BookError::AlreadyInitialized",
            BookError::AlreadyInitialized,
            "Not set up. Nage already has its book. Sign in to use it."
        ),
        case!(
            "PasswordChangeError::NoSuchUser",
            PasswordChangeError::NoSuchUser { user: UserId(7) },
            "Not saved. No user has the number 7."
        ),
        case!(
            "PasswordChangeError::Deactivated",
            PasswordChangeError::Deactivated { username: alex() },
            "Not saved. alex is deactivated. Ask an admin."
        ),
        case!(
            "PasswordChangeError::ChangedMeanwhile",
            PasswordChangeError::ChangedMeanwhile { username: alex() },
            "Not saved. Your password was changed or reset elsewhere a moment ago. Sign in with the password from that change."
        ),
        case!(
            "PasswordChangeError::NoSuchAdmin",
            PasswordChangeError::NoSuchAdmin { admin: UserId(3) },
            "Not saved. No admin has the number 3."
        ),
        case!(
            "PasswordChangeError::NotAnAdmin",
            PasswordChangeError::NotAnAdmin { username: alex() },
            "Not saved. alex is not an active admin. Only an active admin resets a password."
        ),
        case!(
            "PasswordChangeError::PasswordHashEmpty",
            PasswordChangeError::PasswordHashEmpty,
            "Not saved. Type a new password."
        ),
        case!(
            "SetupError::AlreadyInitialized",
            SetupError::AlreadyInitialized,
            "Not set up. Nage already has its book. Sign in to use it."
        ),
        case!(
            "SetupError::User(UsernameTaken)",
            SetupError::User(UserError::UsernameTaken),
            "Not created. Another user has this username. Capitals and extra spaces do not count. Pick another."
        ),
    ];
    for (label, parts, display, sentence) in cases {
        let parts = refusal(parts, label);
        assert_eq!(parts.to_string(), sentence, "the joined parts of {label}");
        assert_eq!(display, sentence, "the Display of {label}");
    }

    for (error, line) in [
        (
            PasswordError::TooShort,
            "Too short. Use at least 10 characters.",
        ),
        (
            PasswordError::TooLong,
            "Too long. The most is about a thousand letters.",
        ),
    ] {
        assert_eq!(error.line(), line, "the line of {error:?}");
        assert_eq!(error.to_string(), line, "the Display of {error:?}");
        let hash = HashError::Password(error);
        assert_eq!(hash.line(), Some(line), "the line of {hash:?}");
        assert_eq!(hash.to_string(), line, "the Display of {hash:?}");
    }

    let not_refusals = [
        (
            "UserError::Database",
            UserError::Database(sqlx::Error::RowNotFound)
                .two_parts()
                .is_some(),
        ),
        (
            "BookError::Corrupt",
            BookError::Corrupt(String::from("minor_digits is 9"))
                .two_parts()
                .is_some(),
        ),
        (
            "BookError::Database",
            BookError::Database(sqlx::Error::RowNotFound)
                .two_parts()
                .is_some(),
        ),
        (
            "HashError::Hasher",
            HashError::Hasher(String::from("no salt")).line().is_some(),
        ),
        (
            "PasswordChangeError::Database",
            PasswordChangeError::Database(sqlx::Error::RowNotFound)
                .two_parts()
                .is_some(),
        ),
        (
            "SetupError::Account",
            SetupError::Account(AccountError::from(sqlx::Error::RowNotFound))
                .two_parts()
                .is_some(),
        ),
        (
            "SetupError::Database",
            SetupError::Database(sqlx::Error::RowNotFound)
                .two_parts()
                .is_some(),
        ),
    ];
    for (label, has_parts) in not_refusals {
        assert!(!has_parts, "{label} has parts, although nobody caused it");
    }

    // A name refused gives the line under its box, the same line every name box shows
    // (milestone 3 slice 0), and leaves what was not done to the form.
    let names: [Case; 7] = [
        case!(
            "UserError::Username(Empty)",
            UserError::Username(NameError::Empty),
            "Type a name."
        ),
        case!(
            "UserError::Username(TooLong)",
            UserError::Username(NameError::TooLong { chars: 70 }),
            "A name can have up to 64 characters. This one has 70."
        ),
        case!(
            "UserError::Username(Control)",
            UserError::Username(NameError::Control),
            "This name holds a sign that cannot be shown, such as a tab. Type it again."
        ),
        case!(
            "UserError::DisplayName(Colon)",
            UserError::DisplayName(NameError::Colon),
            "A name cannot hold a colon (:). Use a dash."
        ),
        case!(
            "UserError::DisplayName(MiddleDot)",
            UserError::DisplayName(NameError::MiddleDot),
            "A name cannot hold the sign ·. Use a dash."
        ),
        case!(
            "BookError::Name(Angle)",
            BookError::Name(NameError::Angle),
            "A name cannot hold the sign ›. Use a dash."
        ),
        case!(
            "SetupError::Book(Name(Colon))",
            SetupError::Book(BookError::Name(NameError::Colon)),
            "A name cannot hold a colon (:). Use a dash."
        ),
    ];
    for (label, parts, display, line) in names {
        assert_eq!(parts, Some(TwoParts::line_alone(line)), "{label}");
        assert_eq!(display, line, "the Display of {label}");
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
/// use archived or not, with capitals or not, with each ending, each way a balance stands), the
/// lines and the sentences joined, the form's top in each count, the opening balance's boxes in
/// books of none, two and three decimals.
fn core_sentences() -> Vec<(String, String)> {
    use crate::accounts::{AccountError, Action, FormRefusals, Kind, Offers, Refused, Word};
    use crate::date::DateError;
    use crate::money::{MinorDigits, Money, ParseMoneyError};
    use crate::transactions::{
        OpeningBalance, OpeningBalanceError, OpeningBoxRefusal, OpeningClash, TransactionId,
    };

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
                    for offers in [
                        Offers::Name,
                        Offers::NameOrPlace,
                        Offers::NameOrOwner,
                        Offers::NamePlaceOrOwner,
                        Offers::OwnerOrName,
                    ] {
                        accounts.push(AccountError::NameTaken {
                            refused: named(),
                            holder: String::from("Wallet · Alex"),
                            name: String::from("Coins · Joint"),
                            archived,
                            capitals,
                            offers,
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

/// The top of a refused form, each text held as a literal: one to six boxes, the count as a word
/// and one box in the singular, after Not set up. and after Not saved.; no box, seven and more
/// write what was not done alone.
///
/// Proves: SPEC decision 279: the top line of a refused form counts one to six boxes as words, word for word after Not set up. and Not saved., and any other count, none and seven among them, writes what was not done alone
#[test]
fn the_top_line_counts_one_to_six_boxes() {
    for (count, set_up, saved) in [
        (
            1,
            "Not set up. One box needs a change.",
            "Not saved. One box needs a change.",
        ),
        (
            2,
            "Not set up. Two boxes need a change.",
            "Not saved. Two boxes need a change.",
        ),
        (
            3,
            "Not set up. Three boxes need a change.",
            "Not saved. Three boxes need a change.",
        ),
        (
            4,
            "Not set up. Four boxes need a change.",
            "Not saved. Four boxes need a change.",
        ),
        (
            5,
            "Not set up. Five boxes need a change.",
            "Not saved. Five boxes need a change.",
        ),
        (
            6,
            "Not set up. Six boxes need a change.",
            "Not saved. Six boxes need a change.",
        ),
    ] {
        assert_eq!(NotDone::SetUp.boxes_need_a_change(count), set_up);
        assert_eq!(NotDone::Saved.boxes_need_a_change(count), saved);
    }
    for count in [0, 7, 8, 12, usize::MAX] {
        assert_eq!(
            NotDone::SetUp.boxes_need_a_change(count),
            "Not set up.",
            "{count} boxes"
        );
        assert_eq!(
            NotDone::Saved.boxes_need_a_change(count),
            "Not saved.",
            "{count} boxes"
        );
    }
}

/// The two words for what was not done that the way in adds, each as it stands alone with its
/// full stop and as it follows a thing it names; and the line the sign-in page shows after a
/// change of password that another change overtook, which names the new password.
///
/// Proves: SPEC decision 279: Not signed in. and Not set up. each with the full stop, their form that names a thing, and New password not saved. before the line of a change that another change overtook
#[test]
fn not_signed_in_and_not_set_up_are_written_out_and_name_a_thing() {
    for (not_done, alone, naming) in [
        (NotDone::SignedIn, "Not signed in.", "Sam not signed in."),
        (NotDone::SetUp, "Not set up.", "Sam not set up."),
    ] {
        assert_eq!(not_done.as_str(), alone);
        assert_eq!(not_done.to_string(), alone);
        assert_eq!(not_done.naming("Sam"), naming);
    }
    assert_eq!(
        NotDone::Saved.naming("New password"),
        "New password not saved."
    );
    let overtaken = PasswordChangeError::ChangedMeanwhile {
        username: String::from("sam"),
    };
    assert_eq!(
        format!(
            "{} {}",
            NotDone::Saved.naming("New password"),
            overtaken.line().unwrap_or_default()
        ),
        "New password not saved. Your password was changed or reset elsewhere a moment ago. Sign in with the password from that change."
    );
}

/// Every way a name is refused.
const NAME_ERRORS: [NameError; 6] = [
    NameError::Empty,
    NameError::TooLong { chars: 70 },
    NameError::Control,
    NameError::Colon,
    NameError::Angle,
    NameError::MiddleDot,
];

/// Every refusal of the way in, labelled, with its two parts, its line and its `Display`: every
/// variant of the password, user, book, password change and set-up refusals, the set-up's own and
/// those it passes on. The username they name begins with a capital, so that every sentence does.
fn way_in_refusals() -> Vec<(String, Option<TwoParts>, Option<String>, String)> {
    let alex = || String::from("Alex");
    let mut refusals = Vec::new();

    for error in [PasswordError::TooShort, PasswordError::TooLong] {
        let hash = HashError::Password(error);
        for (label, line, display) in [
            (format!("{error:?}"), Some(error.line()), error.to_string()),
            (format!("{hash:?}"), hash.line(), hash.to_string()),
        ] {
            let line = line.map(String::from);
            refusals.push((label, line.clone().map(TwoParts::line_alone), line, display));
        }
    }

    let user_errors = || {
        let mut errors = vec![
            UserError::PasswordHashEmpty,
            UserError::FirstUserMustBeAdmin,
            UserError::CreatorRequired,
            UserError::NoSuchCreator,
            UserError::CreatorNotAdmin { username: alex() },
            UserError::UsernameTaken,
        ];
        for error in NAME_ERRORS {
            errors.push(UserError::Username(error));
            errors.push(UserError::DisplayName(error));
        }
        errors
    };
    let book_errors = || {
        let mut errors = vec![BookError::AlreadyInitialized];
        errors.extend(NAME_ERRORS.map(BookError::Name));
        errors
    };
    for error in user_errors() {
        refusals.push((
            format!("UserError::{error:?}"),
            error.two_parts(),
            error.line(),
            error.to_string(),
        ));
    }
    for error in book_errors() {
        refusals.push((
            format!("BookError::{error:?}"),
            error.two_parts(),
            error.line(),
            error.to_string(),
        ));
    }
    let set_up = [SetupError::AlreadyInitialized]
        .into_iter()
        .chain(user_errors().into_iter().map(SetupError::User))
        .chain(book_errors().into_iter().map(SetupError::Book));
    for error in set_up {
        refusals.push((
            format!("SetupError::{error:?}"),
            error.two_parts(),
            error.line(),
            error.to_string(),
        ));
    }
    for error in [
        PasswordChangeError::NoSuchUser { user: UserId(7) },
        PasswordChangeError::Deactivated { username: alex() },
        PasswordChangeError::ChangedMeanwhile { username: alex() },
        PasswordChangeError::NoSuchAdmin { admin: UserId(3) },
        PasswordChangeError::NotAnAdmin { username: alex() },
        PasswordChangeError::PasswordHashEmpty,
    ] {
        refusals.push((
            format!("PasswordChangeError::{error:?}"),
            error.two_parts(),
            error.line(),
            error.to_string(),
        ));
    }
    refusals
}

/// What keeps `text` from being whole sentences in full words, if anything: an apostrophe of any
/// kind, the word because, a sentence that does not begin with a capital or that does not end with
/// one full stop.
fn not_in_full_words(text: &str) -> Option<&'static str> {
    if text.contains(['\'', '`', '\u{2018}', '\u{2019}', '\u{02BC}', '\u{00B4}']) {
        return Some("an apostrophe");
    }
    if text.to_lowercase().contains("because") {
        return Some("the word because");
    }
    let Some(sentences) = text.strip_suffix('.') else {
        return Some("no full stop at its end");
    };
    if sentences.split(". ").any(|sentence| {
        !sentence.starts_with(char::is_uppercase) || sentence.ends_with(['.', ' ', ',', ';'])
    }) {
        return Some("a sentence that is not whole");
    }
    None
}

/// Every refusal of the way in, its line and its joined sentence, is whole sentences in full
/// words: no apostrophe of any kind, no because, a capital at each sentence's start and one full
/// stop at its end; the line is the second of its two parts, and the joined parts are what
/// `Display` writes. The rule is checked on itself first.
///
/// Proves: SPEC decisions 248 and 279: every variant of the password, user, book, password change and set-up refusals, its line and its joined sentence, is whole sentences in full words, with no apostrophe and no because
#[test]
fn no_refusal_of_the_way_in_holds_a_short_spoken_form() {
    for bad in [
        "It can't be used.",
        "It can\u{2019}t be used.",
        "Not saved because it is short.",
        "Too short",
        "Too short. use more.",
        "Too short.. Use more.",
        "",
    ] {
        assert!(not_in_full_words(bad).is_some(), "{bad:?} passes");
    }
    assert_eq!(not_in_full_words("Too short. Use at least 10."), None);

    let refusals = way_in_refusals();
    assert_eq!(refusals.len(), 61, "the refusals gathered");
    for (label, parts, line, display) in refusals {
        let parts = refusal(parts, &label);
        assert_eq!(line.as_ref(), Some(&parts.line), "the line of {label}");
        assert_eq!(parts.to_string(), display, "the joined parts of {label}");
        for text in [&parts.line, &display] {
            assert_eq!(not_in_full_words(text), None, "{label}: {text}");
        }
    }
}

/// The reason and the what now of every refusal a command prints, each held as a literal text: a
/// username, a display name and a book name refused in each way, a username that is taken, an
/// acting user who is not an active admin (adding a user and resetting a password), a second
/// set-up and the two password rules; the same through the error that passes a refusal on. A
/// refusal no command meets, and a failure nobody caused, has no twin.
///
/// Proves: SPEC decisions 150 and 279: the reason and the what now of every refusal a command prints are held as literal texts and stay word for word, and a refusal no command meets has no twin
#[test]
fn every_terminal_twin_keeps_its_words() {
    let alex = || String::from("alex");
    let names = [
        (
            NameError::Empty,
            [
                (
                    "The username is empty.",
                    "Give a username with --username, then run the command again.",
                ),
                (
                    "The display name is empty.",
                    "Give a display name with --display-name, then run the command again.",
                ),
                (
                    "The book name is empty.",
                    "Give a book name with --book-name, then run the command again.",
                ),
            ],
        ),
        (
            NameError::TooLong { chars: 70 },
            [
                (
                    "The username is longer than 64 characters (it has 70).",
                    "Give a shorter username with --username, then run the command again.",
                ),
                (
                    "The display name is longer than 64 characters (it has 70).",
                    "Give a shorter display name with --display-name, then run the command again.",
                ),
                (
                    "The book name is longer than 64 characters (it has 70).",
                    "Give a shorter book name with --book-name, then run the command again.",
                ),
            ],
        ),
        (
            NameError::Control,
            [
                (
                    "The username contains a tab, a line break or another character that cannot be shown.",
                    "Give the username with --username on one line, without a tab or another character that cannot be shown, then run the command again.",
                ),
                (
                    "The display name contains a tab, a line break or another character that cannot be shown.",
                    "Give the display name with --display-name on one line, without a tab or another character that cannot be shown, then run the command again.",
                ),
                (
                    "The book name contains a tab, a line break or another character that cannot be shown.",
                    "Give the book name with --book-name on one line, without a tab or another character that cannot be shown, then run the command again.",
                ),
            ],
        ),
        (
            NameError::Colon,
            [
                (
                    "The username contains a colon (:).",
                    "Give the username with --username without the colon, then run the command again.",
                ),
                (
                    "The display name contains a colon (:).",
                    "Give the display name with --display-name without the colon, then run the command again.",
                ),
                (
                    "The book name contains a colon (:).",
                    "Give the book name with --book-name without the colon, then run the command again.",
                ),
            ],
        ),
        (
            NameError::Angle,
            [
                (
                    "The username contains the sign ›.",
                    "Give the username with --username without that sign, then run the command again.",
                ),
                (
                    "The display name contains the sign ›.",
                    "Give the display name with --display-name without that sign, then run the command again.",
                ),
                (
                    "The book name contains the sign ›.",
                    "Give the book name with --book-name without that sign, then run the command again.",
                ),
            ],
        ),
        (
            NameError::MiddleDot,
            [
                (
                    "The username contains the sign ·.",
                    "Give the username with --username without that sign, then run the command again.",
                ),
                (
                    "The display name contains the sign ·.",
                    "Give the display name with --display-name without that sign, then run the command again.",
                ),
                (
                    "The book name contains the sign ·.",
                    "Give the book name with --book-name without that sign, then run the command again.",
                ),
            ],
        ),
    ];
    for (error, [username, display_name, book_name]) in names {
        for (twins, (why, now)) in [
            (
                [
                    UserError::Username(error).at_the_terminal(),
                    SetupError::User(UserError::Username(error)).at_the_terminal(),
                ],
                username,
            ),
            (
                [
                    UserError::DisplayName(error).at_the_terminal(),
                    SetupError::User(UserError::DisplayName(error)).at_the_terminal(),
                ],
                display_name,
            ),
            (
                [
                    BookError::Name(error).at_the_terminal(),
                    SetupError::Book(BookError::Name(error)).at_the_terminal(),
                ],
                book_name,
            ),
        ] {
            for twin in twins {
                assert_eq!(twin, Some(AtTheTerminal::new(why, now)), "{error:?}");
            }
        }
    }

    let taken = (
        "Another user already has this username; usernames that differ only in capitals or extra spaces count as the same.",
        "Give a different username with --username, then run the command again.",
    );
    let not_admin = (
        "alex, who was named with --by, is not an active admin, and only an active admin can add users.",
        "Name an active admin with --by, then run the command again.",
    );
    let not_admin_reset = (
        "alex, who was named with --by, is not an active admin, and only an active admin can reset a password.",
        "Name an active admin with --by, then run the command again.",
    );
    let set_up_already = (
        "A book is already set up in this data folder.",
        "Sign in to use that book; to start another one, name a new, empty data folder with --data-dir, then run the command again.",
    );
    let too_short = (
        "The password has fewer than 10 characters, and a short password is easy to guess.",
        "Choose a password of at least 10 characters (a few words in a row work well), then run the command again.",
    );
    let too_long = (
        "The password is longer than 1,024 bytes, about a thousand letters, which is the most Nage accepts.",
        "Choose a shorter password, then run the command again.",
    );
    for (label, twin, (why, now)) in [
        (
            "UserError::UsernameTaken",
            UserError::UsernameTaken.at_the_terminal(),
            taken,
        ),
        (
            "SetupError::User(UsernameTaken)",
            SetupError::User(UserError::UsernameTaken).at_the_terminal(),
            taken,
        ),
        (
            "UserError::CreatorNotAdmin",
            UserError::CreatorNotAdmin { username: alex() }.at_the_terminal(),
            not_admin,
        ),
        (
            "PasswordChangeError::NotAnAdmin",
            PasswordChangeError::NotAnAdmin { username: alex() }.at_the_terminal(),
            not_admin_reset,
        ),
        (
            "BookError::AlreadyInitialized",
            BookError::AlreadyInitialized.at_the_terminal(),
            set_up_already,
        ),
        (
            "SetupError::AlreadyInitialized",
            SetupError::AlreadyInitialized.at_the_terminal(),
            set_up_already,
        ),
        (
            "SetupError::Book(AlreadyInitialized)",
            SetupError::Book(BookError::AlreadyInitialized).at_the_terminal(),
            set_up_already,
        ),
        (
            "PasswordError::TooShort",
            Some(PasswordError::TooShort.at_the_terminal()),
            too_short,
        ),
        (
            "HashError::Password(TooShort)",
            HashError::Password(PasswordError::TooShort).at_the_terminal(),
            too_short,
        ),
        (
            "PasswordError::TooLong",
            Some(PasswordError::TooLong.at_the_terminal()),
            too_long,
        ),
        (
            "HashError::Password(TooLong)",
            HashError::Password(PasswordError::TooLong).at_the_terminal(),
            too_long,
        ),
    ] {
        assert_eq!(twin, Some(AtTheTerminal::new(why, now)), "{label}");
    }

    let row = || sqlx::Error::RowNotFound;
    for (label, twin) in [
        (
            "UserError::PasswordHashEmpty",
            UserError::PasswordHashEmpty.at_the_terminal(),
        ),
        (
            "UserError::FirstUserMustBeAdmin",
            UserError::FirstUserMustBeAdmin.at_the_terminal(),
        ),
        (
            "UserError::CreatorRequired",
            UserError::CreatorRequired.at_the_terminal(),
        ),
        (
            "UserError::NoSuchCreator",
            UserError::NoSuchCreator.at_the_terminal(),
        ),
        (
            "UserError::Database",
            UserError::Database(row()).at_the_terminal(),
        ),
        (
            "PasswordChangeError::NoSuchUser",
            PasswordChangeError::NoSuchUser { user: UserId(7) }.at_the_terminal(),
        ),
        (
            "PasswordChangeError::Deactivated",
            PasswordChangeError::Deactivated { username: alex() }.at_the_terminal(),
        ),
        (
            "PasswordChangeError::ChangedMeanwhile",
            PasswordChangeError::ChangedMeanwhile { username: alex() }.at_the_terminal(),
        ),
        (
            "PasswordChangeError::NoSuchAdmin",
            PasswordChangeError::NoSuchAdmin { admin: UserId(3) }.at_the_terminal(),
        ),
        (
            "PasswordChangeError::PasswordHashEmpty",
            PasswordChangeError::PasswordHashEmpty.at_the_terminal(),
        ),
        (
            "PasswordChangeError::Database",
            PasswordChangeError::Database(row()).at_the_terminal(),
        ),
        (
            "BookError::Corrupt",
            BookError::Corrupt(String::from("minor_digits is 9")).at_the_terminal(),
        ),
        (
            "BookError::Database",
            BookError::Database(row()).at_the_terminal(),
        ),
        (
            "HashError::Hasher",
            HashError::Hasher(String::from("no salt")).at_the_terminal(),
        ),
        (
            "SetupError::Account",
            SetupError::Account(AccountError::from(row())).at_the_terminal(),
        ),
        (
            "SetupError::Database",
            SetupError::Database(row()).at_the_terminal(),
        ),
    ] {
        assert_eq!(twin, None, "{label} has words at the terminal");
    }
}
