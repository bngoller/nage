//! The texts the pages word themselves, pinned (decisions 105, 106, 110 to 112, 117, 118, 124,
//! 248 and 279).

use super::{Notice, Refusal, wait};

/// Each refusal a page words itself reads word for word as decision 279 has it, in whole
/// sentences and full words, with no "because" and no short spoken form, and no two share a
/// text; the two confirmations say what happened. The test prints each moment with its text
/// (`cargo test -p nage-web --lib explain -- --nocapture` shows them).
///
/// Proves: decision 279 (the words of set-up, sign-in, the change-password page and the pages
/// that only say something), decisions 105, 106, 110, 111 and 112 (what each page says), decision
/// 114 ("another user"), decision 117 (the one-time messages' texts), decision 118 (what the page
/// for an unknown address says), decision 124 (what the refusal of an appearance Nage does not
/// offer says).
#[test]
fn page_refusals_explain_themselves() {
    let cases: [(&str, &str, Refusal, &str); 14] = [
        (
            "Refusal::SetupClosed",
            "Sam has set Nage up. Alex, who does not know that yet, opens the set-up address. Under the heading Nage is already set up:",
            Refusal::SetupClosed,
            "Sign in to use it. If another user set it up, ask them to add you.",
        ),
        (
            "Refusal::UnknownCurrency",
            "A set-up form that was changed by hand names the currency XXX, which the page's own list never offers. Under Currency:",
            Refusal::UnknownCurrency,
            "Pick a currency from the list.",
        ),
        (
            "Refusal::SetupPasswordsDiffer",
            "On the set-up page the password is typed as correct horse 42 the first time and correct horse 43 the second time. Under Password again:",
            Refusal::SetupPasswordsDiffer,
            "The two passwords differ.",
        ),
        (
            "Refusal::SignIn",
            "Sam signs in with a wrong password; or someone types a username nobody has; or a deactivated user types the right password.",
            Refusal::SignIn,
            "Not signed in. The username or the password is wrong.",
        ),
        (
            "Refusal::SignInPaused",
            "Five wrong passwords for sam in a row, and a sixth try follows at once.",
            Refusal::SignInPaused { seconds: 60 },
            "Not signed in. Too many wrong passwords. Wait 1 minute.",
        ),
        (
            "Refusal::CurrentPasswordWrong",
            "On the change-password page Sam mistypes the current password. Under Current password:",
            Refusal::CurrentPasswordWrong,
            "That is not your current password.",
        ),
        (
            "Refusal::NewPasswordsDiffer",
            "On the change-password page the new password is typed differently the second time. Under New password again:",
            Refusal::NewPasswordsDiffer,
            "The two new passwords differ.",
        ),
        (
            "Refusal::PasswordCheckPaused",
            "Seven wrong passwords for sam in a row, and the change-password form is sent 44 seconds into the pause of 5 minutes that the seventh started.",
            Refusal::PasswordCheckPaused { seconds: 256 },
            "Not saved. Too many wrong passwords. Wait 4 minutes and 16 seconds.",
        ),
        (
            "Refusal::PasswordChangedElsewhere",
            "Sam saves a new password on the phone in the very second in which an admin resets Sam's password at the server's terminal. The phone is sent to the sign-in page, which says once, at its top:",
            Refusal::PasswordChangedElsewhere,
            "New password not saved. Your password was changed or reset elsewhere a moment ago. Sign in with the password from that change.",
        ),
        (
            "Refusal::PasswordChangedElsewhereSignedIn",
            "Sam taps Save twice and the two sends overlap, or has the change-password page open in two tabs and sends both forms in the same moment. The first change is saved; the second send lands on the home page, still signed in, which says once, at its top:",
            Refusal::PasswordChangedElsewhereSignedIn,
            "Your password was changed once. The form arrived twice, and the second did nothing.",
        ),
        (
            "Refusal::NotFound",
            "Sam, signed in, follows an old bookmark to an address Nage has no page for, or mistypes an address.",
            Refusal::NotFound,
            "Nage has no page at this address. The link may be old, or the address mistyped.",
        ),
        (
            "Refusal::CrossSite",
            "A form is sent to Nage from a page of another site, or by a browser that does not say where the form came from.",
            Refusal::CrossSite,
            "Nage could not tell that this form came from one of its own pages. Open the page again and send it from there.",
        ),
        (
            "Refusal::FormTooLarge",
            "A whole book chapter is pasted into a box and the form is sent.",
            Refusal::FormTooLarge,
            "A form can hold about 65,000 letters at most. Shorten what you typed and send it again.",
        ),
        (
            "Refusal::UnknownTheme",
            "A form changed by hand posts the appearance sepia to Nage, which the three buttons, Automatic, Light and Dark, never send.",
            Refusal::UnknownTheme,
            "Nage has no such appearance. Pick Automatic, Light or Dark.",
        ),
    ];
    for (variant, moment, refusal, expected) in &cases {
        let message = refusal.to_string();
        println!("[{variant}] {moment} => {message}");
        assert_eq!(&message, expected, "the message of {refusal:?}");
        assert!(
            message.ends_with('.') && !message.contains("because") && !message.contains('\''),
            "the message of {refusal:?} is not whole sentences in full words: {message}"
        );
    }
    for (index, (_, _, _, text)) in cases.iter().enumerate() {
        for (_, _, other, other_text) in &cases[index + 1..] {
            assert_ne!(text, other_text, "{other:?} shares a message with another");
        }
    }

    let confirmation = Notice::PasswordChanged.to_string();
    println!(
        "[Notice::PasswordChanged] Sam changes the password on the phone while the laptop is signed in too. On the page behind the name, once, at its top: => {confirmation}"
    );
    assert_eq!(
        confirmation, "Password changed. Other devices are signed out.",
        "the confirmation of a change"
    );
    let signed_out = Notice::SignedOut.to_string();
    println!(
        "[Notice::SignedOut] Sam taps Sign out on the family tablet. The sign-in page says once, at its top: => {signed_out}"
    );
    assert_eq!(signed_out, "Signed out.", "the confirmation of a sign-out");
}

/// A wait is said in words, in seconds below a minute, in whole minutes where it is whole
/// minutes, and in both otherwise, each in the singular for one.
///
/// Proves: decision 111 (the refused form says how long to wait).
#[test]
fn a_wait_is_said_in_words() {
    for (seconds, words) in [
        (1, "1 second"),
        (2, "2 seconds"),
        (59, "59 seconds"),
        (60, "1 minute"),
        (61, "1 minute and 1 second"),
        (64, "1 minute and 4 seconds"),
        (120, "2 minutes"),
        (256, "4 minutes and 16 seconds"),
        (300, "5 minutes"),
        (600, "10 minutes"),
    ] {
        assert_eq!(wait(seconds), words, "the wait of {seconds} seconds");
    }
}
