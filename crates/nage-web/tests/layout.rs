//! The layout's shell (SPEC 5.3, decisions 46, 73, 105, 116, 123 to 125, 277 and 281): which
//! pages carry the rooms and the person and which the masthead alone, what each device's block
//! holds and what it marks as in view, the mark and Nage's name in both, and that no page looked
//! at here carries an inline script, an inline style or an htmx attribute.

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use nage_core::storage::StorageOptions;
use nage_core::users;
use nage_web::messages::Refusal;

use common::app::{
    ADMIN, App, OTHER, OTHER_PASSWORD, Options, PASSWORD, Reply, Req, assert_security_headers,
    attribute, main_of,
};
use common::start_tags;

/// The start tags of the links to `href` in `html`.
fn links_to<'a>(html: &'a str, href: &str) -> Vec<&'a str> {
    let needle = format!(r#"href="{href}""#);
    start_tags(html, "<a ")
        .into_iter()
        .filter(|tag| tag.contains(&needle))
        .collect()
}

/// The brand of the top of a page, `<a class="brand" href="/">` on a page with the shell or
/// `<span class="brand">` on a page without it, from its start tag to its end tag, which must
/// hold the mark (the one inline `svg`, of class `mark`) and then Nage's name; panics unless
/// `top` holds the brand `open` exactly once.
fn brand<'a>(top: &'a str, open: &str, close: &str, what: &str) -> &'a str {
    assert_eq!(
        top.matches(open).count(),
        1,
        "brands {open} at the top of {what}:\n{top}"
    );
    let start = top.find(open).unwrap_or_default();
    let brand = top[start..].split(close).next().unwrap_or_default();
    let mark = brand.find(r#"<svg class="mark""#);
    let name = brand.find(r#"<span class="brand-name">Nage</span>"#);
    assert!(
        matches!((mark, name), (Some(mark), Some(name)) if mark < name),
        "the brand of {what} does not hold the mark and then Nage's name:\n{brand}"
    );
    assert_eq!(
        top.matches("<svg").count(),
        1,
        "drawings at the top of {what}:\n{top}"
    );
    brand
}

/// What `html` holds after `open`, which it must hold exactly once, up to the next `close`.
fn block<'a>(html: &'a str, open: &str, close: &str, what: &str) -> &'a str {
    assert_eq!(
        html.matches(open).count(),
        1,
        "blocks {open} on {what}:\n{html}"
    );
    html.split(open)
        .nth(1)
        .and_then(|rest| rest.split(close).next())
        .unwrap_or_default()
}

/// `text` as a page writes it, in an element and in an attribute alike: with the character
/// references of askama's HTML escaping, the reverse of `common::app::unescape`.
fn escaped(text: &str) -> String {
    text.replace('&', "&#38;")
        .replace('<', "&#60;")
        .replace('>', "&#62;")
        .replace('"', "&#34;")
        .replace('\'', "&#39;")
}

/// Asserts that `page` carries the shell, once for a phone and once for a computer, each part
/// in a block marked for its device. A phone's: the top with the mark and Nage's name, together
/// one link to the home page, and the initial of `display_name` as the core reads it, a link to
/// the page behind the name that is named by the display name; and the bar called Rooms. A
/// computer's: the rail with the mark and Nage's name, the rooms, called Rooms, the display name,
/// a link to the page behind the name, and the one Sign out button of the shell, in a form that
/// posts to `/logout`. That each room, on both, and the form of Sign out carry the class their
/// sign and their look hang on, and each tab the empty element its sign stands on. That exactly the links to `in_view` are marked as in view, on both; that
/// the shell holds no Menu button and no Appearance group; and that the page stands in
/// `div.shell` with `main.content`, never in the lone column. The display name is written as
/// text ([`escaped`]) wherever the shell shows it. What the page itself holds is not looked at
/// here ([`assert_nothing_of_the_person`]).
fn assert_shell(page: &Reply, display_name: &str, in_view: Option<&str>, what: &str) {
    let html = &page.body;
    let name = escaped(display_name);
    assert!(
        !html.contains(r#"<header class="masthead">"#),
        "{what} carries the masthead of a page without rooms:\n{html}"
    );
    let top = block(html, r#"<header class="bar on-phone">"#, "</header>", what);
    let rail = block(
        html,
        r#"<header class="bar on-computer">"#,
        "</header>",
        what,
    );
    let tabs = block(
        html,
        r#"<nav class="tabs on-phone" aria-label="Rooms">"#,
        "</nav>",
        what,
    );
    let rooms = block(
        rail,
        r#"<nav class="rail" aria-label="Rooms">"#,
        "</nav>",
        what,
    );
    for header in [top, rail] {
        let link = brand(header, r#"<a class="brand" href="/">"#, "</a>", what);
        assert!(
            !link.contains("aria-current"),
            "the brand of {what} is marked as in view: {link}"
        );
    }
    for (device, list, sign) in [
        ("a phone's bar", tabs, r#"<span class="sign"></span>"#),
        ("a computer's rail", rooms, ""),
    ] {
        for (href, label, class) in [("/", "Home", "home"), ("/accounts", "Accounts", "accounts")] {
            let link = links_to(list, href).first().copied().unwrap_or_default();
            let line = format!(r#"<li class="{class}">{link}{sign}{label}</a></li>"#);
            assert_eq!(
                list.matches(&line).count(),
                1,
                "{label} in {device} on {what} with the class of its own sign, {line}:\n{list}"
            );
            assert_eq!(
                links_to(list, href).len(),
                1,
                "links to {href} in {device} on {what}:\n{list}"
            );
            assert_eq!(
                list.matches(&format!("{label}</a>")).count(),
                1,
                "rooms called {label} in {device} on {what}:\n{list}"
            );
        }
        assert_eq!(
            start_tags(list, "<a ").len(),
            2,
            "rooms in {device} on {what}:\n{list}"
        );
    }
    let me = links_to(top, "/account");
    assert!(
        me.len() == 1 && me[0].contains(&format!(r#" aria-label="{name}""#)),
        "the top of {what} does not lead to the page behind the name by the display name: {me:?}"
    );
    assert_eq!(
        top.split(me[0])
            .nth(1)
            .and_then(|rest| rest.split("</a>").next()),
        Some(users::initial(display_name).unwrap_or_default().as_str()),
        "the initial at the top of {what}:\n{top}"
    );
    assert!(
        rail.contains(&format!("<span>{name}</span></a>")),
        "the rail of {what} does not name who is signed in:\n{rail}"
    );
    for (device, links) in [
        (
            "a phone",
            [links_to(top, "/account"), start_tags(tabs, "<a ")].concat(),
        ),
        (
            "a computer",
            [links_to(rail, "/account"), start_tags(rooms, "<a ")].concat(),
        ),
    ] {
        assert_eq!(
            links.len(),
            3,
            "the rooms and the person on {device}, {what}"
        );
        let marked: Vec<&str> = links
            .into_iter()
            .filter(|tag| tag.contains(r#"aria-current="page""#))
            .collect();
        let expected = in_view.map(|href| format!(r#"href="{href}""#));
        assert!(
            marked.len() == usize::from(in_view.is_some())
                && expected
                    .iter()
                    .all(|href| marked.iter().all(|tag| tag.contains(href.as_str()))),
            "what {device} marks as in view on {what}, where {in_view:?} is: {marked:?}"
        );
    }
    let forms = start_tags(rail, "<form");
    assert!(
        forms.len() == 1
            && forms[0].contains(r#"class="sign-out""#)
            && forms[0].contains(r#"method="post""#)
            && forms[0].contains(r#"action="/logout""#),
        "the one form of the rail of {what} does not sign out: {forms:?}"
    );
    for part in [top, tabs] {
        assert!(
            !part.contains("<form"),
            "a phone's top or bar of {what} holds a form:\n{part}"
        );
    }
    for absent in ["<details", "<summary", ">Menu<", "Signed in as"] {
        assert!(!html.contains(absent), "{what} carries {absent:?}:\n{html}");
    }
    let shell = html.replacen(main_of(html), "", 1);
    assert!(
        !shell.contains("Appearance"),
        "the shell of {what} carries the Appearance group:\n{shell}"
    );
    for (wrapper, count) in [
        (r#"<div class="shell">"#, 1),
        (r#"<main class="content">"#, 1),
        (r#"<div class="lone">"#, 0),
        (r#"<main class="panel">"#, 0),
    ] {
        assert_eq!(
            html.matches(wrapper).count(),
            count,
            "{wrapper} on {what}, the signed-in page the style file lays out beside the rail:\n{html}"
        );
    }
    assert_eq!(
        rail.matches(r#"<button type="submit">Sign out</button>"#)
            .count(),
        1,
        "Sign out buttons in the rail of {what}:\n{rail}"
    );
    assert_eq!(
        shell.matches("Sign out").count(),
        1,
        "Sign out in the shell of {what} outside the rail:\n{shell}"
    );
}

/// Asserts that what `page` itself holds, inside the shell, is neither the Appearance group nor
/// a Sign out: they stand there on the page behind the name alone.
fn assert_nothing_of_the_person(page: &Reply, what: &str) {
    let main = main_of(&page.body);
    for absent in ["Appearance", "Sign out"] {
        assert!(
            !main.contains(absent),
            "{what} carries {absent:?} of its own:\n{main}"
        );
    }
}

/// Asserts that `page` carries no rooms: only the masthead, with the mark and Nage's name,
/// which are no link, and no `nav`, no link to the page behind the name, no Appearance group and
/// no Sign out; and that the page stands in the lone column, `div.lone` with `main.panel`, never
/// in `div.shell` with `main.content`.
fn assert_no_rooms(page: &Reply, what: &str) {
    for absent in [
        r#"<header class="bar"#,
        r#"href="/account""#,
        "<details",
        "<summary",
        "<nav",
        ">Menu<",
        "Appearance",
        "Sign out",
        "Signed in as",
    ] {
        assert!(
            !page.body.contains(absent),
            "{what} carries {absent:?}:\n{}",
            page.body
        );
    }
    assert_eq!(
        page.body.matches("<header").count(),
        1,
        "headers on {what}:\n{}",
        page.body
    );
    let masthead = page
        .body
        .split(r#"<header class="masthead">"#)
        .nth(1)
        .and_then(|rest| rest.split("</header>").next())
        .unwrap_or_else(|| panic!("{what} carries no masthead:\n{}", page.body));
    brand(masthead, r#"<span class="brand">"#, "</header>", what);
    assert!(
        !masthead.contains("<a "),
        "the masthead of {what} carries a link:\n{masthead}"
    );
    for (wrapper, count) in [
        (r#"<div class="lone">"#, 1),
        (r#"<main class="panel">"#, 1),
        (r#"<div class="shell">"#, 0),
        (r#"<main class="content">"#, 0),
    ] {
        assert_eq!(
            page.body.matches(wrapper).count(),
            count,
            "{wrapper} on {what}, the lone column the style file draws as one panel:\n{}",
            page.body
        );
    }
}

/// The home page, the change-password page and the page for an unknown address carry the
/// shell, once for a phone and once for a computer, with the same rooms: the mark and Nage's
/// name, together one link to the home page, Home, Accounts, and the person, by display name and
/// not by username, whose name and initial lead to the page behind the name; and in the rail the
/// Sign out button, which posts to `/logout`. The home page marks Home as the room in view, the
/// change-password page marks the person, and the page for an unknown address marks nothing.
/// None of them holds the Appearance group, and the change-password page has no Sign out button
/// of its own.
///
/// Proves: decision 277 (the two rooms in a phone's bar and a computer's rail; the person's
/// initial and name lead to the page behind the name; what is in view is marked; Sign out is a
/// button of the rail that posts to `/logout`), decision 278 (the Appearance group has left the
/// shell), decision 281 (each device's block is marked), decision 125 (the mark and the name are
/// one link to the home page).
#[tokio::test]
async fn the_pages_that_know_who_is_signed_in_carry_the_shell() {
    let app = App::with_book().await;
    app.add_named_user(OTHER, "Alexandra").await;
    let mut client = app.signed_in(OTHER, OTHER_PASSWORD).await;
    let home = client.get("/").await;
    assert_eq!(home.status, StatusCode::OK, "GET / status");
    assert_shell(&home, "Alexandra", Some("/"), "the home page");
    let password = client.get("/account/password").await;
    assert_eq!(
        password.status,
        StatusCode::OK,
        "GET /account/password status"
    );
    assert_shell(
        &password,
        "Alexandra",
        Some("/account"),
        "the change-password page",
    );
    let unknown = client.get("/no-such-page").await;
    assert_eq!(
        unknown.status,
        StatusCode::NOT_FOUND,
        "GET /no-such-page status"
    );
    assert_shell(
        &unknown,
        "Alexandra",
        None,
        "the page for an unknown address",
    );
    for (page, what) in [
        (&home, "the home page"),
        (&password, "the change-password page"),
        (&unknown, "the page for an unknown address"),
    ] {
        assert_nothing_of_the_person(page, what);
    }
}

/// The page behind the name of a user whose display name is not their username: the shell with
/// the name and the initial marked and no room, one heading, the display name, and no trail and no
/// message; one panel, labelled You, which holds in this order the line Username with the name
/// they sign in with, the Appearance group and the one line that leads on, to Change password. It
/// carries the four security headers and, like every page, no inline code and no htmx attribute.
///
/// Proves: SPEC decisions 277 and 278: the page at /account carries the shell with the person marked on both devices and no room, the display name as its heading, a panel labelled You with the username, the Appearance group and the line that leads to Change password, the four security headers, no inline code and no htmx attribute
#[tokio::test]
async fn the_page_behind_the_name_shows_who_is_signed_in() {
    let app = App::with_book().await;
    app.add_named_user(OTHER, "Alexandra").await;
    let mut client = app.signed_in(OTHER, OTHER_PASSWORD).await;
    let page = client.get("/account").await;
    let what = "the page behind the name";
    assert_eq!(page.status, StatusCode::OK, "GET /account status");
    assert_security_headers(&page, what);
    assert_shell(&page, "Alexandra", Some("/account"), what);
    assert_no_inline_code(&page, what);
    assert!(
        page.notices().is_empty(),
        "{what} says something nobody did: {:?}",
        page.notices()
    );

    let main = main_of(&page.body);
    assert!(
        main.matches("<h1").count() == 1 && main.contains("<h1>Alexandra</h1>"),
        "the heading of {what} is not the display name:\n{main}"
    );
    assert!(
        !main.contains(r#"<nav class="trail""#),
        "{what} has a trail:\n{main}"
    );
    assert_eq!(
        start_tags(main, "<section").len(),
        1,
        "panels of {what}:\n{main}"
    );
    let panel = block(
        main,
        r#"<section class="panel you" aria-labelledby="you-h">"#,
        "</section>",
        what,
    );
    let mut places = Vec::new();
    for part in [
        r#"<h3 id="you-h">You</h3>"#,
        "<dt>Username</dt><dd>alex</dd>",
        "<legend>Appearance</legend>",
        "Change password",
    ] {
        assert_eq!(
            panel.matches(part).count(),
            1,
            "{part} in the panel of {what}:\n{panel}"
        );
        places.push(panel.find(part));
    }
    assert!(
        places.is_sorted(),
        "the parts of the panel of {what} are out of order {places:?}:\n{panel}"
    );
    let line = links_to(main, "/account/password");
    assert!(
        line.len() == 1 && start_tags(main, "<a ").len() == 1,
        "{what} leads on otherwise than by one line to /account/password:\n{main}"
    );
    let words = panel
        .split(line[0])
        .nth(1)
        .and_then(|rest| rest.split("</a>").next())
        .unwrap_or_default();
    assert!(
        words.contains(">Change password<"),
        "the line that leads to /account/password does not read Change password: {words}"
    );
}

/// Users whose display name and username hold markup, quotes and an ampersand, one whose display
/// name holds a letter with its accent after an opening tag, and one whose name holds no letter
/// and no digit, each on their own page: the shell writes the display name as text in the rail and
/// as the initial's name, and the initial as the core reads it (none for the last, whose circle is
/// empty); the heading and the username's line write theirs as text; and the page has the same
/// elements as the page of a user with a plain name.
///
/// Proves: SPEC 5.3 with decision 278: a display name and a username that hold markup and quotes are written as text in the heading, the username's line, the rail, the initial and the initial's name for a screen reader, and no element comes from them
#[tokio::test]
async fn the_page_behind_the_name_writes_names_as_text() {
    /// The name of every start tag of `html`, in order.
    fn elements(html: &str) -> Vec<&str> {
        html.split('<')
            .skip(1)
            .filter(|rest| rest.starts_with(|first: char| first.is_ascii_alphabetic()))
            .map(|rest| rest.split([' ', '>']).next().unwrap_or_default())
            .collect()
    }

    let app = App::with_book().await;
    let mut admin = app.signed_in(ADMIN, PASSWORD).await;
    let plain = admin.get("/account").await;
    assert_eq!(plain.status, StatusCode::OK, "GET /account of a plain name");
    let expected = elements(&plain.body);
    for (username, display_name, initial) in [
        (
            r#"<script>x</script>"&'"#,
            r#"<img src=x onerror=y> "Al" & 'Sam'"#,
            "i",
        ),
        (
            r#"" autofocus x="1"#,
            "<\u{e9}m>\u{c9}lo\u{ef}se</\u{e9}m>",
            "\u{e9}",
        ),
        ("<b>robin</b>", r#"<"&'!>"#, ""),
    ] {
        app.add_named_user(username, display_name).await;
        let mut client = app.signed_in(username, OTHER_PASSWORD).await;
        let page = client.get("/account").await;
        let what = format!("the page behind the name {display_name:?}");
        assert_eq!(page.status, StatusCode::OK, "status of {what}");
        assert_eq!(
            users::initial(display_name).unwrap_or_default(),
            initial,
            "the initial of {display_name:?}"
        );
        assert_shell(&page, display_name, Some("/account"), &what);
        let main = main_of(&page.body);
        for text in [
            format!("<h1>{}</h1>", escaped(display_name)),
            format!("<dt>Username</dt><dd>{}</dd>", escaped(username)),
        ] {
            assert_eq!(
                main.matches(&text).count(),
                1,
                "{text} on {what}, once and as text:\n{main}"
            );
        }
        assert_eq!(elements(&page.body), expected, "the elements of {what}");
        for raw in [username, display_name] {
            assert!(
                !page.body.contains(raw),
                "{what} holds {raw:?} as it was typed:\n{}",
                page.body
            );
        }
    }
}

/// Two people signed in on the home page and on the page behind the name: Alex, whose display name
/// begins with the red A button, an emoji Unicode counts as a letter, and Elodie, who types the
/// accent of the first letter after it. A phone's top shows the letter A of Alex and not the emoji,
/// and Elodie's first letter with its accent.
///
/// Proves: SPEC decisions 277 and 291: a rendered page shows the initial A for a display name that begins with an emoji Unicode counts as a letter before Alex, and a letter with the combining accent typed after it whole
#[tokio::test]
async fn the_shells_initial_is_the_one_the_core_reads() {
    let app = App::with_book().await;
    for (username, display_name, initial) in [
        (OTHER, "\u{1F170} Alex", "A"),
        ("elodie", "E\u{301}lodie", "E\u{301}"),
    ] {
        app.add_named_user(username, display_name).await;
        let mut client = app.signed_in(username, OTHER_PASSWORD).await;
        for uri in ["/", "/account"] {
            let page = client.get(uri).await;
            let what = format!("{uri} for {display_name:?}");
            assert_eq!(page.status, StatusCode::OK, "status of {what}");
            assert_shell(&page, display_name, Some(uri), &what);
            let top = block(
                &page.body,
                r#"<header class="bar on-phone">"#,
                "</header>",
                &what,
            );
            let shown = links_to(top, "/account")
                .first()
                .and_then(|link| top.split(link).nth(1))
                .and_then(|rest| rest.split("</a>").next());
            assert_eq!(
                shown,
                Some(initial),
                "the initial at the top of {what}:\n{top}"
            );
        }
    }
}

/// The page behind the name holds one Sign out of its own, an outlined button under the panel in
/// the page's one block marked for a phone, in a form without a field. That form, sent from another
/// site or with no word of where it came from, is refused with 403 and the session goes on; sent as
/// a browser sends it from the page, it leads to the sign-in page, clears the cookie and ends the
/// session, so the old cookie then leads to the sign-in page too.
///
/// Proves: SPEC decisions 278 and 281 with INV-27: the page at /account holds one Sign out of its own, outlined, in a phone's block, whose form posts to /logout; sent, it ends the session and leads to the sign-in page, and from another site it is refused and ends nothing
#[tokio::test]
async fn sign_out_from_the_page_behind_the_name_ends_the_session() {
    let app = App::with_book().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let page = client.get("/account").await;
    assert_eq!(page.status, StatusCode::OK, "GET /account status");
    let main = main_of(&page.body);
    assert!(
        main.matches("on-phone").count() == 1 && !main.contains("on-computer"),
        "the page's own blocks for one device:\n{main}"
    );
    let (above, phone) = main
        .split_once(r#"<div class="on-phone">"#)
        .unwrap_or_else(|| panic!("the page has no block for a phone:\n{main}"));
    assert!(
        above.contains("</section>") && !above.contains("Sign out"),
        "a Sign out stands outside a phone's block, or the block above the panel's end:\n{main}"
    );
    assert_eq!(
        phone.matches("Sign out").count(),
        1,
        "Sign out in a phone's block:\n{phone}"
    );
    assert!(
        phone.contains(r#"<button type="submit" class="outline">Sign out</button>"#),
        "the page's Sign out is not an outlined button:\n{phone}"
    );
    let forms = start_tags(phone, "<form");
    assert!(
        forms.len() == 1 && forms[0].contains(r#"method="post""#) && !phone.contains("<input"),
        "the form of the page's Sign out:\n{phone}"
    );
    let action = attribute(forms[0], "action").unwrap_or_default();
    assert_eq!(action, "/logout", "where the page's Sign out posts to");

    let token = client
        .cookie
        .clone()
        .unwrap_or_else(|| panic!("the signed-in client holds no cookie"));
    for request in [
        Req::form(&action, &[]).header("origin", "http://elsewhere.test"),
        Req::form(&action, &[]).without("origin"),
    ] {
        let refused = client.send(request).await;
        assert_eq!(
            refused.status,
            StatusCode::FORBIDDEN,
            "status of a Sign out that does not name Nage as its origin"
        );
        assert!(
            refused.set_cookies().is_empty(),
            "a refused Sign out sets a cookie: {:?}",
            refused.set_cookies()
        );
        assert!(
            app.session_of(&token).await.is_some(),
            "a refused Sign out ended the session"
        );
    }

    let sent = client.post(&action, &[]).await;
    assert_eq!(
        sent.status,
        StatusCode::SEE_OTHER,
        "status of the page's Sign out:\n{}",
        sent.body
    );
    assert_eq!(sent.location(), Some("/login"), "where Sign out leads");
    assert!(
        sent.clears_the_cookie(),
        "Sign out does not clear the cookie: {:?}",
        sent.set_cookies()
    );
    assert_eq!(app.session_rows().await, 0, "sessions after Sign out");
    client.cookie = Some(token);
    let after = client.get("/account").await;
    assert_eq!(
        (after.status, after.location()),
        (StatusCode::SEE_OTHER, Some("/login?next=%2Faccount")),
        "GET /account with the cookie of the ended session"
    );
}

/// An accepted change of one's own password answers 303 to the page behind the name with one
/// cookie, the message's, which holds its code. A HEAD of that page sent first, as a link checker
/// may, answers 200 with no body and leaves the message waiting. The GET after it says once, as a
/// status above the heading, that the password was changed and the other devices are signed out, and
/// clears the cookie; the same page again, the change-password page and the home page then say
/// nothing. A message that page does not show, a code Nage does not know, a sign-out's or an
/// account's, it clears all the same, and so does the page for an unknown address (decision 117).
/// Behind a trusted proxy the cookie is cleared with `Secure` over https and without it
/// over http, as it was set.
///
/// Proves: SPEC decisions 112, 117 and 278: an accepted change answers 303 to /account with one cookie, the message's code and never text; a HEAD of /account sent before its GET shows nothing and clears nothing; the GET after it says Password changed. Other devices are signed out. once, as a status above its heading, and neither its reload, the change-password page nor the home page says it again
#[tokio::test]
async fn an_accepted_change_is_confirmed_once_on_the_page_behind_the_name() {
    const CONFIRMATION: &str = "Password changed. Other devices are signed out.";
    let app = App::with_book().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let changed = client
        .post(
            "/account/password",
            &[
                ("current_password", PASSWORD),
                ("new_password", "tulip window 99"),
                ("new_password_again", "tulip window 99"),
            ],
        )
        .await;
    assert_eq!(
        (changed.status, changed.location()),
        (StatusCode::SEE_OTHER, Some("/account")),
        "the answer to an accepted change:\n{}",
        changed.body
    );
    assert_eq!(
        changed.set_cookies().len(),
        1,
        "cookies of an accepted change: {:?}",
        changed.set_cookies()
    );
    assert_eq!(
        changed.message_cookie().map(|(value, _)| value).as_deref(),
        Some("password-changed"),
        "the message of an accepted change"
    );

    let head = client.head("/account").await;
    assert_eq!(head.status, StatusCode::OK, "HEAD /account status");
    assert_eq!(head.body, "", "the body of a HEAD of /account");
    assert!(
        head.set_cookies().is_empty(),
        "a HEAD of /account sets a cookie: {:?}",
        head.set_cookies()
    );

    let page = client.get("/account").await;
    assert_eq!(page.status, StatusCode::OK, "GET /account status");
    assert_eq!(
        page.notices(),
        [(String::from("status"), String::from(CONFIRMATION))],
        "the messages of the page an accepted change leads to:\n{}",
        page.body
    );
    let notice = page.body.find(r#"<p class="notice""#);
    assert!(
        notice.is_some() && notice < page.body.find("<h1"),
        "the confirmation does not stand above the heading:\n{}",
        page.body
    );
    assert!(
        page.clears_the_message(),
        "the page that confirms the change does not clear the message: {:?}",
        page.set_cookies()
    );

    for uri in ["/account", "/account/password", "/"] {
        let later = client.get(uri).await;
        assert_eq!(later.status, StatusCode::OK, "status of {uri} afterwards");
        assert!(
            later.notices().is_empty() && !later.shows(CONFIRMATION),
            "{uri} says it again:\n{}",
            later.body
        );
        assert!(
            later.set_cookies().is_empty(),
            "{uri} sets a cookie afterwards: {:?}",
            later.set_cookies()
        );
    }

    for uri in ["/account", "/no-such-page"] {
        for value in [
            "zzyzx-made-up",
            "signed-out",
            "account-created.1",
            "opening-balance-saved.1",
        ] {
            client.message = Some(value.to_owned());
            let page = client.get(uri).await;
            assert!(
                page.notices().is_empty() && page.clears_the_message(),
                "{uri} shows or leaves waiting the message {value}: {:?}, {:?}",
                page.notices(),
                page.set_cookies()
            );
        }
    }

    let behind_a_proxy = App::start_with(Options {
        trust_proxy: true,
        ..Options::default()
    })
    .await;
    behind_a_proxy.set_up().await;
    let mut client = behind_a_proxy.signed_in(ADMIN, PASSWORD).await;
    for (proto, secure) in [("https", true), ("http", false)] {
        client.message = Some(String::from("password-changed"));
        let page = client
            .send(Req::get("/account").header("x-forwarded-proto", proto))
            .await;
        assert!(
            page.clears_the_message(),
            "the page behind a proxy over {proto} does not clear the message: {:?}",
            page.set_cookies()
        );
        assert_eq!(
            page.message_cookie()
                .map(|(_, attributes)| attributes.iter().any(|name| name == "Secure")),
            Some(secure),
            "Secure on the cleared message behind a proxy over {proto}"
        );
    }
}

/// The pages that know no signed-in user carry no rooms, only the masthead with the mark and
/// Nage's name, which are no link, and keep their single button or link: the
/// sign-in page; the set-up page and, once a user exists, its closed page;
/// the 403 page of the Origin check; the 413 page of the body limit; the 422 page that
/// refuses an appearance Nage does not offer, although a signed-in person sees it; and
/// the busy page, whose one link reads Home, leads to `/` and has the class `button`. (A
/// refused sign-in is looked at in `sign_in.rs`.)
///
/// Proves: decision 277 and decision 125 (the sign-in page, the set-up page and its closed
/// page, the 403, 413 and 422 refusal pages and the busy page carry no rooms, also to a person
/// who is signed in, and the mark and the name are no link there; the busy page keeps its link
/// to the home page), decision 279 (that link reads Home), decision 124 (the 422 page
/// is a refusal page like the others, without rooms), decision 123 (the busy page's way back
/// looks like a button).
#[tokio::test]
async fn the_pages_without_a_signed_in_user_carry_no_rooms() {
    let fresh = App::start().await;
    let setup = fresh.client().get("/setup").await;
    assert_eq!(setup.status, StatusCode::OK, "GET /setup on a fresh server");
    assert_no_rooms(&setup, "the set-up page");

    let app = App::start_with(Options {
        storage: Some(StorageOptions {
            write_queue: Duration::from_millis(100),
            ..StorageOptions::default()
        }),
        ..Options::default()
    })
    .await;
    app.set_up().await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let closed = client.get("/setup").await;
    assert_eq!(
        closed.status,
        StatusCode::NOT_FOUND,
        "GET /setup once set up"
    );
    assert_no_rooms(&closed, "the closed set-up page, asked for with a session");

    let sign_in = app.client().get("/login").await;
    assert_eq!(sign_in.status, StatusCode::OK, "GET /login status");
    assert_no_rooms(&sign_in, "the sign-in page");

    let cross_site = client
        .send(Req::form("/logout", &[]).header("origin", "http://elsewhere.test"))
        .await;
    assert_eq!(
        cross_site.status,
        StatusCode::FORBIDDEN,
        "status of a cross-site sign-out"
    );
    assert_no_rooms(&cross_site, "the 403 page, sent with a session");
    let too_large = client
        .send(Req::form("/logout", &[]).header("content-length", "65537"))
        .await;
    assert_eq!(
        too_large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "status of a form that declares 65,537 bytes"
    );
    assert_no_rooms(&too_large, "the 413 page, sent with a session");

    let held = app.write().await;
    let busy = client.post("/logout", &[]).await;
    drop(held);
    assert_eq!(
        busy.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "status of a sign-out while the writer is held"
    );
    assert!(
        busy.shows("Nage is busy"),
        "the busy answer is not the busy page:\n{}",
        busy.body
    );
    assert_no_rooms(&busy, "the busy page, sent with a session");
    let links = start_tags(&busy.body, "<a ");
    assert_eq!(
        links,
        [r#"<a class="button" href="/">"#],
        "the links of the busy page:\n{}",
        busy.body
    );
    assert!(
        busy.body.contains(r#"<a class="button" href="/">Home</a>"#),
        "the busy page does not keep its link to the home page, as a button:\n{}",
        busy.body
    );

    let unknown_appearance = client
        .post("/theme", &[("theme", "sepia"), ("back", "/")])
        .await;
    assert_eq!(
        unknown_appearance.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "status of an appearance Nage does not offer"
    );
    assert!(
        unknown_appearance.shows(&Refusal::UnknownTheme.to_string()),
        "the 422 answer is not the page that refuses an appearance:\n{}",
        unknown_appearance.body
    );
    assert_no_rooms(
        &unknown_appearance,
        "the 422 page that refuses an appearance, sent with a session",
    );
}

/// No page this slice adds or changes carries an inline script, an inline style, a style
/// attribute, an `hx-on` attribute or any other htmx attribute, and each keeps the htmx
/// configuration tag as decision 40 set it and the title Nage, the one title of the page,
/// and draws the mark once for each device its layout has a block for, hidden from screen
/// readers: the home page with balances and in
/// its empty state, the page for an unknown address, the change-password page with a one-time
/// message, the sign-in page with the message of a sign-out, the 403, 413 and 422
/// pages, and the set-up page and its closed page. The busy page is not looked at here:
/// `busy.rs` keeps milestone 1's own check of its scripts and styles.
///
/// Proves: SPEC 5.3 (no inline scripts, no inline styles, no `hx-on`), decision 40 (the htmx
/// meta configuration stays as it is), decision 73 (the title), decision 116 and decision 277
/// (no element of these pages carries an htmx attribute; the shell needs no script), decision
/// 125 (the mark, drawn inline with no title and no style attribute, hidden from screen
/// readers).
#[tokio::test]
async fn the_pages_of_this_slice_carry_no_inline_code_and_no_htmx_attribute() {
    let app = App::with_book().await;
    let checking = app.account("Assets:Checking").await;
    app.open_balance(checking, "2027-01-01", 248_015).await;
    let mut client = app.signed_in(ADMIN, PASSWORD).await;
    let mut pages = vec![
        ("the home page", client.get("/").await),
        (
            "the page for an unknown address",
            client.get("/nowhere").await,
        ),
        (
            "the change-password page",
            client.get("/account/password").await,
        ),
    ];
    // The message an accepted change leaves, held as the browser holds it.
    client.message = Some(String::from("password-changed"));
    let confirmed = client.get("/account/password").await;
    assert_eq!(
        confirmed.notices().len(),
        1,
        "the messages of the change-password page with a waiting confirmation:\n{}",
        confirmed.body
    );
    pages.push((
        "the change-password page with a one-time message",
        confirmed,
    ));
    pages.push((
        "the 403 page",
        client
            .send(Req::form("/logout", &[]).header("origin", "http://elsewhere.test"))
            .await,
    ));
    pages.push((
        "the 413 page",
        client
            .send(Req::form("/logout", &[]).header("content-length", "65537"))
            .await,
    ));
    pages.push((
        "the 422 page that refuses an appearance",
        client
            .post("/theme", &[("theme", "sepia"), ("back", "/")])
            .await,
    ));
    pages.push(("the closed set-up page", app.client().get("/setup").await));
    let signed_out = client.post("/logout", &[]).await;
    assert_eq!(
        signed_out.status,
        StatusCode::SEE_OTHER,
        "status of the sign-out"
    );
    pages.push((
        "the sign-in page after a sign-out",
        client.get("/login").await,
    ));
    let empty = App::start().await;
    empty.set_up_as(false).await;
    pages.push((
        "the home page in its empty state",
        empty.signed_in(ADMIN, PASSWORD).await.get("/").await,
    ));
    pages.push((
        "the set-up page",
        App::start().await.client().get("/setup").await,
    ));
    let statuses: Vec<_> = pages
        .iter()
        .map(|(what, page)| (*what, page.status))
        .collect();
    assert_eq!(
        statuses,
        [
            ("the home page", StatusCode::OK),
            ("the page for an unknown address", StatusCode::NOT_FOUND),
            ("the change-password page", StatusCode::OK),
            (
                "the change-password page with a one-time message",
                StatusCode::OK
            ),
            ("the 403 page", StatusCode::FORBIDDEN),
            ("the 413 page", StatusCode::PAYLOAD_TOO_LARGE),
            (
                "the 422 page that refuses an appearance",
                StatusCode::UNPROCESSABLE_ENTITY
            ),
            ("the closed set-up page", StatusCode::NOT_FOUND),
            ("the sign-in page after a sign-out", StatusCode::OK),
            ("the home page in its empty state", StatusCode::OK),
            ("the set-up page", StatusCode::OK),
        ],
        "the pages looked at"
    );
    for (what, page) in &pages {
        assert_no_inline_code(page, what);
    }
}

/// Asserts that `page` carries no inline script, no inline style, no style attribute and no htmx
/// attribute, the htmx configuration tag as decision 40 set it, the one title Nage, and the mark
/// once for each device its layout has a block for, hidden from screen readers.
fn assert_no_inline_code(page: &Reply, what: &str) {
    const HTMX_CONFIG: &str =
        r#"<meta name="htmx-config" content='{"allowEval":false,"includeIndicatorStyles":false}'>"#;
    let html = &page.body;
    assert!(
        html.contains(HTMX_CONFIG),
        "{what} does not carry {HTMX_CONFIG}:\n{html}"
    );
    assert_eq!(
        (
            html.matches("<title").count(),
            html.contains("<title>Nage</title>")
        ),
        (1, true),
        "the titles of {what}, the mark's none among them:\n{html}"
    );
    // A page with the shell draws the mark once for each device, in that device's block.
    let marks = if html.contains(r#"<div class="shell">"#) {
        2
    } else {
        1
    };
    let drawings = start_tags(html, "<svg");
    assert!(
        drawings.len() == marks
            && drawings.iter().all(|drawing| {
                drawing.contains(r#"class="mark""#) && drawing.contains(r#"aria-hidden="true""#)
            }),
        "{what} does not draw the mark {marks} time(s), hidden from screen readers, and nothing else: {drawings:?}"
    );
    let lower = html.to_ascii_lowercase();
    let scripts = start_tags(&lower, "<script");
    assert_eq!(scripts.len(), 1, "script tags on {what}: {scripts:?}");
    assert!(
        scripts[0].contains(" src=\"/static/"),
        "{what} has an inline script `{}`",
        scripts[0]
    );
    for forbidden in [
        "<style",
        " style=",
        "hx-on",
        " hx-",
        "data-hx-",
        "javascript:",
    ] {
        assert!(
            !lower.contains(forbidden),
            "{what} carries {forbidden:?}:\n{html}"
        );
    }
}
