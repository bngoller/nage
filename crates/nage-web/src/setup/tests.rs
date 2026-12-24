//! The set-up form's check, without a server (decision 105).

use nage_core::book::BookError;
use nage_core::fold::NameError;
use nage_core::password::PasswordError;
use nage_core::setup::SetupError;
use nage_core::users::UserError;

use super::{DEFAULT_CURRENCY, SetupForm, check, unforeseen, view};
use crate::messages::Refusal;
use crate::pages::SetupProblems;

/// A form that is accepted.
fn good() -> SetupForm {
    SetupForm {
        book_name: String::from("Household"),
        currency: String::from("EUR"),
        username: String::from("sam"),
        display_name: String::from("Sam"),
        password: String::from("correct horse 42"),
        password_again: String::from("correct horse 42"),
        starter_chart: Some(String::from("on")),
    }
}

/// A form without a problem is accepted as typed: the names and the password untouched (the
/// core normalizes the names, and a password is never trimmed), the currency from the table,
/// the starter chart exactly when the tick box was sent, whatever its value.
///
/// Proves: decision 105, decision 107 (the password as typed).
#[test]
fn a_good_form_is_accepted_as_typed() {
    let mut form = good();
    form.book_name = String::from("  Our  book ");
    form.password = String::from(" eight ch ");
    form.password_again = String::from(" eight ch ");
    let accepted = check(&form).unwrap_or_else(|problems| panic!("refused: {problems:?}"));
    assert_eq!(
        accepted.book_name, "  Our  book ",
        "the book name handed on"
    );
    assert_eq!(accepted.currency.code(), "EUR", "the currency handed on");
    assert_eq!(accepted.username, "sam", "the username handed on");
    assert_eq!(accepted.display_name, "Sam", "the display name handed on");
    assert_eq!(accepted.password, " eight ch ", "the password handed on");
    assert!(accepted.starter_chart, "the ticked box is not handed on");

    for (sent, wanted) in [(None, false), (Some(""), true), (Some("off"), true)] {
        let mut form = good();
        form.starter_chart = sent.map(str::to_owned);
        let accepted = check(&form).unwrap_or_else(|problems| panic!("refused: {problems:?}"));
        assert_eq!(
            accepted.starter_chart, wanted,
            "the starter chart for a tick box sent as {sent:?}"
        );
    }
}

/// Every problem of a form is found at once, each a line for its own box in the words of the
/// rule it breaks; a form with one problem names that one alone. What
/// a refused form shows again is everything typed except the passwords, with the list back
/// on CAD when the currency sent is not in the table. A second password with a space more
/// differs. A refusal of the core that the check did not foresee is its line alone, under the box
/// it is about, and one no box can be the cause of is a failure.
///
/// Proves: decision 105 (checked whole, every problem at once, a problem with one box under
/// that box; what was typed is kept), decision 114 (the core's messages as they stand).
#[test]
fn every_problem_of_a_form_is_found_at_once() {
    let form = SetupForm {
        book_name: String::from(" \t "),
        currency: String::from("eur"),
        username: "u".repeat(65),
        display_name: String::from("Sam\nthe admin"),
        password: String::from("123456789"),
        password_again: String::from("1234567890"),
        starter_chart: None,
    };
    let problems = check(&form).map(|_| ()).unwrap_err();
    assert_eq!(
        *problems,
        SetupProblems {
            book_name: Some(BookError::Name(NameError::Empty).to_string()),
            currency: Some(Refusal::UnknownCurrency.to_string()),
            username: Some(UserError::Username(NameError::TooLong { chars: 65 }).to_string()),
            display_name: Some(UserError::DisplayName(NameError::Control).to_string()),
            password: Some(PasswordError::TooShort.to_string()),
            password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
        },
        "the problems of a form with one in every box"
    );
    let shown = view(&form);
    assert_eq!(shown.book_name, " \t ", "the book name shown again");
    assert_eq!(shown.currency, DEFAULT_CURRENCY, "the currency shown again");
    assert_eq!(shown.username, "u".repeat(65), "the username shown again");
    assert_eq!(
        shown.display_name, "Sam\nthe admin",
        "the display name shown again"
    );
    assert!(!shown.starter_chart, "the tick box shown again");

    let mut one = good();
    one.password_again = String::from("correct horse 43");
    let problems = check(&one).map(|_| ()).unwrap_err();
    assert_eq!(
        *problems,
        SetupProblems {
            password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
            ..SetupProblems::default()
        },
        "the problems of a form whose second password differs"
    );
    let shown = view(&one);
    assert_eq!(shown.currency, "EUR", "the currency a refused form keeps");
    assert!(shown.starter_chart, "the tick a refused form keeps");

    let mut long = good();
    long.password = "p".repeat(1025);
    long.password_again = long.password.clone();
    let problems = check(&long).map(|_| ()).unwrap_err();
    assert_eq!(
        problems.password,
        Some(PasswordError::TooLong.to_string()),
        "the problem of a password of 1,025 bytes"
    );
    assert_eq!(
        problems.password_again, None,
        "the second box of a password typed the same twice"
    );

    let mut spaced = good();
    spaced.password_again.push(' ');
    let problems = check(&spaced).map(|_| ()).unwrap_err();
    assert_eq!(
        *problems,
        SetupProblems {
            password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
            ..SetupProblems::default()
        },
        "the problems of a form whose second password has a space more"
    );

    let line = |text: &str| Some(text.to_owned());
    for (error, expected) in [
        (
            SetupError::Book(BookError::Name(NameError::Empty)),
            SetupProblems {
                book_name: line("Type a name."),
                ..SetupProblems::default()
            },
        ),
        (
            SetupError::User(UserError::Username(NameError::Empty)),
            SetupProblems {
                username: line("Type a name."),
                ..SetupProblems::default()
            },
        ),
        (
            SetupError::User(UserError::UsernameTaken),
            SetupProblems {
                username: line(
                    "Another user has this username. Capitals and extra spaces do not count. Pick another.",
                ),
                ..SetupProblems::default()
            },
        ),
        (
            SetupError::User(UserError::DisplayName(NameError::Empty)),
            SetupProblems {
                display_name: line("Type a name."),
                ..SetupProblems::default()
            },
        ),
    ] {
        let what = format!("{error:?}");
        let problems = unforeseen(error)
            .unwrap_or_else(|error| panic!("{what} is a failure, not a refusal: {error:?}"));
        assert_eq!(problems, expected, "the boxes of the core's refusal {what}");
    }
    assert!(
        unforeseen(SetupError::User(UserError::PasswordHashEmpty)).is_err(),
        "a refusal no box can be the cause of is shown on the form"
    );
}

/// A form with the angle or the middle dot in the book name, the username or the display name
/// is refused, the shared name line naming the sign as itself under that box alone, with no line
/// under any other box; the colon's line stays as it reads; signs that only look like the two, a
/// bullet and a guillemet, are taken.
///
/// Proves: INV-10 as amended and words.md section 3: the set-up form with the angle or the middle dot in the book name, the username or the display name is refused, the shared name line naming the sign as itself under that box alone
#[test]
fn a_name_with_the_angle_or_the_middle_dot_is_refused_under_its_box() {
    let signs = [
        ("Our › book", "A name cannot hold the sign ›. Use a dash."),
        ("Our · book", "A name cannot hold the sign ·. Use a dash."),
        ("Our: book", "A name cannot hold a colon (:). Use a dash."),
    ];
    for (typed, line) in signs {
        for name_box in ["book_name", "username", "display_name"] {
            let mut form = good();
            let mut expected = SetupProblems::default();
            match name_box {
                "book_name" => {
                    form.book_name = typed.to_owned();
                    expected.book_name = Some(line.to_owned());
                }
                "username" => {
                    form.username = typed.to_owned();
                    expected.username = Some(line.to_owned());
                }
                _ => {
                    form.display_name = typed.to_owned();
                    expected.display_name = Some(line.to_owned());
                }
            }
            let problems = check(&form).map(|_| ()).unwrap_err();
            assert_eq!(
                *problems, expected,
                "the problems of a form with {typed:?} as its {name_box}"
            );
            let shown = view(&form);
            assert_eq!(
                (shown.book_name, shown.username, shown.display_name),
                (form.book_name, form.username, form.display_name),
                "the names a refused form shows again"
            );
        }
    }
    for lookalike in ["Sam • Alex", "Our « book »"] {
        let mut form = good();
        form.book_name = lookalike.to_owned();
        form.display_name = lookalike.to_owned();
        assert!(
            check(&form).is_ok(),
            "a name with a sign that only looks like the angle or the middle dot is refused: {lookalike:?}"
        );
    }
}
