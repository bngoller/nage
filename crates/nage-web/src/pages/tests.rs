//! Every page in every state, rendered from its template with made-up details and written out in
//! plain text in the HTML's order, which is the computer's order and the order a keyboard meets
//! (decision 130, the pause's P10; a phone's design moves a section's New line and the opening
//! balance's Remove in the style file, which the browser suite proves): the trail, the message
//! at the top, the heading and each label, help line, box and button in order, and on the home
//! page each balance line with its amount at the right, the width a phone's. A page is written
//! out as one device shows it, without the blocks marked for the other, and without the shell
//! around it (decision 281), whose own text is written out once for each device.
//! The renderings are file snapshots beside this file (decisions 60 and 115), so a change of
//! wording shows as a changed snapshot. The structure the look styles (the boxes' field
//! wrappers and `aria-invalid`) is read from the HTML itself; the shell's classes are held over
//! HTTP, by `tests/layout.rs`, and beside the style file, by `tests/look.rs`.

use askama::Template;
use nage_core::accounts::{
    AccountBoxes, AccountError, AccountId, Action, BoxName, Clash, Kind, Offers, Refused,
    SystemKey, Word,
};
use nage_core::book::BookError;
use nage_core::chart::{
    AccountView, Chart, ChartLine, ChartSection, EditForm, NewForm, OpeningFact, OtherRow, Owner,
    OwnerChoice, OwnerTag, Place, Row, TrailStep,
};
use nage_core::currency::CURRENCIES;
use nage_core::date::{Date, DateError};
use nage_core::fold::{self, NameError};
use nage_core::home::{
    AccountLine, Group, GroupHeading, Home, HomeBalances, Line, OtherLine, Section,
};
use nage_core::money::ParseMoneyError;
use nage_core::money::{MinorDigits, Money};
use nage_core::password::PasswordError;
use nage_core::transactions::{
    OpeningBalance, OpeningBalanceError, OpeningBoxRefusal, OpeningClash, TransactionId,
};
use nage_core::users::{UserError, UserId};
use nage_core::words::NotDone;

use super::{
    AccountClashPage, AccountConfirmPage, AccountEditPage, AccountNewPage, AccountPage,
    AccountProblems, AccountTyped, AccountsPage, BusyPage, CROSS_SITE_HEADING, HomePage, InView,
    Layout, LoginPage, Message, NewWhatPage, NotFoundPage, OpeningAccount, OpeningBalanceClashPage,
    OpeningBalancePage, OpeningBalanceRemovePage, OpeningProblems, OpeningTyped, PasswordPage,
    PasswordProblems, RefusalPage, SetupClosedPage, SetupPage, SetupProblems, SetupView, Shell,
    TOO_LARGE_HEADING, YouPage, shown_from_saved,
};
use crate::messages::{Notice, Refusal};
use crate::theme::Theme;

/// How wide a box is drawn, in characters.
const BOX: usize = 24;

/// How wide a phone's page is drawn, in characters: every balance line ends here.
const WIDTH: usize = 46;

/// The device a page is written out for (decision 281): a phone, below 48rem, or a computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Device {
    Phone,
    Computer,
}

impl Device {
    /// The class that marks a block only the other device shows.
    fn others_marker(self) -> &'static str {
        match self {
            Self::Phone => "on-computer",
            Self::Computer => "on-phone",
        }
    }
}

/// The first tag of `html`: where it begins, where what follows it begins, its name (`/li` for
/// an end tag) and its attributes.
fn next_tag(html: &str) -> Option<(usize, usize, &str, &str)> {
    let start = html.find('<')?;
    let end = html[start..]
        .find('>')
        .map_or(html.len() - 1, |index| index + start);
    let tag = &html[start + 1..end];
    let (name, attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
    Some((start, end + 1, name, attributes))
}

/// `html` as `device` shows it: without each element whose class holds the other device's
/// marker, its whole content included, elements of the same name inside it counted.
fn for_device(html: &str, device: Device) -> String {
    let mut kept = String::new();
    let mut rest = html;
    while let Some((start, after, name, attributes)) = next_tag(rest) {
        if name.starts_with('/') || !has_class(attributes, device.others_marker()) {
            kept.push_str(&rest[..after]);
            rest = &rest[after..];
            continue;
        }
        kept.push_str(&rest[..start]);
        rest = &rest[after..];
        let end_tag = format!("/{name}");
        let mut open = 1_usize;
        while open > 0 {
            let (_, after, inner, _) = next_tag(rest)
                .unwrap_or_else(|| panic!("a block of the other device never ends:\n{html}"));
            if inner == name {
                open += 1;
            } else if inner == end_tag {
                open -= 1;
            }
            rest = &rest[after..];
        }
    }
    kept.push_str(rest);
    kept
}

/// `html` cut at its one `main` element: what stands before it, inside it and after it.
fn cut_at_main(html: &str) -> (&str, &str, &str) {
    let cut = html.split_once("<main").and_then(|(before, rest)| {
        let (_, rest) = rest.split_once('>')?;
        let (main, after) = rest.split_once("</main>")?;
        Some((before, main, after))
    });
    cut.unwrap_or_else(|| panic!("the page has no main element:\n{html}"))
}

/// `text` with its white space collapsed and the character references askama writes turned
/// back into their characters.
fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&#60;", "<")
        .replace("&#62;", ">")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&#38;", "&")
}

/// The value of attribute `name` in the attributes of a start tag.
fn attribute(attributes: &str, name: &str) -> Option<String> {
    let needle = format!(r#"{name}=""#);
    let start = attributes.find(&needle)? + needle.len();
    let end = attributes[start..].find('"')? + start;
    Some(plain(&attributes[start..end]))
}

/// A box that holds `value`.
fn drawn_box(value: &str) -> String {
    let filler = "_".repeat(BOX.saturating_sub(value.chars().count()).max(2));
    format!("[ {value}{filler} ]")
}

/// `left` at the left and `right` at the right of a line [`WIDTH`] wide, set in by `indent`.
/// A `left` too long for the line wraps onto further lines, as a long account name wraps on a
/// phone instead of widening the page; `right` stays on the first line.
fn row(indent: usize, left: &str, right: &str) -> String {
    let room = WIDTH
        .saturating_sub(indent + right.chars().count() + 2)
        .max(8);
    let mut pieces: Vec<String> = Vec::new();
    for word in left.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        while word.len() > room {
            pieces.push(word.drain(..room).collect());
        }
        let word: String = word.into_iter().collect();
        match pieces.last_mut() {
            Some(last) if last.chars().count() + 1 + word.chars().count() <= room => {
                last.push(' ');
                last.push_str(&word);
            }
            _ => pieces.push(word),
        }
    }
    let pad = " ".repeat(indent);
    let mut lines = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        if index == 0 {
            let gap = " ".repeat(room.saturating_sub(piece.chars().count()) + 2);
            lines.push(format!("{pad}{piece}{gap}{right}"));
        } else {
            lines.push(format!("{pad}{piece}"));
        }
    }
    lines.join("\n")
}

/// A name with its amount, as a section's heading, an account's line and the Net worth line
/// carry them.
#[derive(Default)]
struct Figure {
    name: String,
    owner: Option<String>,
    amount: Option<String>,
}

/// Whether the start tag's `attributes` carry `class` among the words of their class.
fn has_class(attributes: &str, class: &str) -> bool {
    attribute(attributes, "class")
        .is_some_and(|classes| classes.split_whitespace().any(|word| word == class))
}

/// The level a line's `level-N` class names, 1 when it names none.
fn level_of(attributes: &str) -> usize {
    attributes
        .split("level-")
        .nth(1)
        .map(|rest| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(1)
}

/// Writes the heading of a section of the list (decision 131) that `pending` holds, with the
/// total `amount` at its right, once its line is complete.
fn flush_heading(
    lines: &mut Vec<String>,
    pending: &mut Option<String>,
    amount: &mut Option<String>,
) {
    if let Some(name) = pending.take() {
        let total = amount.take().unwrap_or_default();
        lines.push(format!("\n{}", row(0, &format!("### {name}"), &total)));
    }
}

/// Clears `text`, which holds no words when it is cleared `at` a tag: words that stand in no
/// element the text writes out fail here and are never left out unseen.
#[track_caller]
fn clear_blank(text: &mut String, at: &str) {
    let words = plain(text);
    assert!(
        words.is_empty(),
        "the page's text would leave {words:?} out, before <{at}>"
    );
    text.clear();
}

/// The page `html` as plain text, as `device` shows it: without the blocks of the other device
/// and without the shell around the page, so that it begins with the page's trail, its message
/// or its heading; `# ` before the heading; a notice between `>>` and `<<`; each label on its
/// own line, a box drawn as `[ ____ ]` with what it holds (a password box never holds
/// anything), the currency list as `[ CAD v ]`, a tick box as `[x]` or `[ ]` before its label;
/// a help line indented; a problem under its box after `!`; a button as `( … )`; a link as
/// `-> …`; the Appearance group as one line, its legend with a colon and then its buttons,
/// `(chosen)` after the one in force; a section's heading after `## ` with its total at the
/// right; a group's or a panel's heading with a colon; an account's line, and an Other line,
/// with its amount at the right, set in by its level, the owner's name after the account's in
/// the parentheses the page writes; the Net worth line under a rule. Hidden fields are not
/// shown.
///
/// The pages of a place (decision 130) add: the trail as `Trail: ` and its steps joined by
/// ` > `; a pill as `[…]` after what it marks; a link drawn as a button as `( … )`, and a link
/// of its own line (a section's New line, a way back) as `-> …`; a section of the list after
/// `### ` with its total at the right; a row of a list as `-> ` and its name, set in by its
/// level, with its pills and its amount at the right, and the Other line without the arrow; a
/// fact as `Label: value`; a list of choices as `[ chosen v ]` with every choice on the line
/// under it after `choices: `, the first one chosen when none is marked, as a browser shows it;
/// each choice of the page "What do you want to add?" as its link with its second line under it.
///
/// Panics on words it would leave out: any that stand in an element it does not write out, such as
/// a `div` or a `span` of no line, so that a page's text is every word of the page.
fn as_text(html: &str, device: Device) -> String {
    let html = for_device(html, device);
    let mut lines: Vec<String> = Vec::new();
    let mut rest = cut_at_main(&html).1;
    let mut element: Option<(&str, &str)> = None;
    let mut text = String::new();
    let mut tick: Option<bool> = None;
    let mut options = 0_usize;
    let mut selected = String::new();
    let mut in_trail = false;
    // The Appearance group's legend and its buttons so far, while the renderer is inside it.
    let mut group: Option<(String, Vec<String>)> = None;
    let mut item: Option<&str> = None;
    let mut figure = Figure::default();
    let mut span = "";
    let mut crumbs: Vec<String> = Vec::new();
    let mut tag_open = false;
    let mut link: Option<bool> = None;
    let mut heading: Option<String> = None;
    let mut rows_list = false;
    let mut choose_list = false;
    let mut label = String::new();
    let mut select_name = String::new();
    let mut choices: Vec<String> = Vec::new();
    let mut in_fact = false;
    while let Some((start, after, name, attributes)) = next_tag(rest) {
        text.push_str(&rest[..start]);
        rest = &rest[after..];
        // A paragraph's spans (the account's place, the confirmation's figure line) and a fact's
        // (the opening balance's figure and its day) are its words; the Net worth line alone
        // reads its spans as a name and an amount.
        let in_place =
            matches!(element, Some(("p", open)) if !open.contains("net-worth")) || in_fact;
        match name {
            "nav" if attributes.contains(r#"class="trail""#) => {
                in_trail = true;
                crumbs.clear();
            }
            "li" if in_trail => clear_blank(&mut text, name),
            "/li" if in_trail => {
                crumbs.push(plain(&text));
                text.clear();
            }
            "/nav" if in_trail => {
                lines.push(format!("Trail: {}\n", crumbs.join(" > ")));
                in_trail = false;
                clear_blank(&mut text, name);
            }
            _ if in_trail => {}
            "small" if has_class(attributes, "tag") => {
                text.push_str(" [");
                tag_open = true;
            }
            "/small" if tag_open => {
                text.push(']');
                tag_open = false;
            }
            "span" | "/span" if in_place => {}
            "a" if has_class(attributes, "button") => {
                flush_heading(&mut lines, &mut heading, &mut figure.amount);
                link = Some(true);
                clear_blank(&mut text, name);
            }
            "a" if has_class(attributes, "add") || has_class(attributes, "back") => {
                flush_heading(&mut lines, &mut heading, &mut figure.amount);
                link = Some(false);
                clear_blank(&mut text, name);
            }
            "/a" if link.is_some() => {
                let words = plain(&text);
                if link.take() == Some(true) {
                    lines.push(format!("\n( {words} )\n"));
                } else {
                    lines.push(format!("-> {words}"));
                }
                text.clear();
            }
            "/div" if heading.is_some() => {
                flush_heading(&mut lines, &mut heading, &mut figure.amount);
            }
            "ul" => {
                rows_list = has_class(attributes, "rows");
                choose_list = has_class(attributes, "choose");
                if choose_list {
                    lines.push(String::new());
                }
            }
            "/ul" => {
                if rows_list {
                    lines.push(String::new());
                }
                rows_list = false;
                choose_list = false;
            }
            "li" if rows_list || choose_list => {
                item = Some(attributes);
                figure = Figure::default();
                span = "";
                clear_blank(&mut text, name);
            }
            "span" if rows_list => {
                if has_class(attributes, "amount") {
                    figure.name = plain(&text);
                    span = attributes;
                    text.clear();
                }
            }
            "/span" if rows_list => {
                if span.contains("amount") {
                    figure.amount = Some(plain(&text));
                    span = "";
                    text.clear();
                }
            }
            "/li" if rows_list => {
                let level = level_of(item.take().unwrap_or_default());
                let line = if figure.name.is_empty() {
                    let words = plain(&text);
                    text.clear();
                    words
                } else {
                    figure.name.clone()
                };
                let amount = figure.amount.clone().unwrap_or_default();
                lines.push(row(level * 2, &line, &amount));
                clear_blank(&mut text, name);
            }
            "/strong" if choose_list => {
                figure.name = plain(&text);
                text.clear();
            }
            "span" if choose_list => clear_blank(&mut text, name),
            "/span" if choose_list => {
                figure.owner = Some(plain(&text));
                text.clear();
            }
            "/li" if choose_list => {
                item = None;
                lines.push(format!(
                    "{}\n   {}",
                    figure.name,
                    figure.owner.clone().unwrap_or_default()
                ));
                clear_blank(&mut text, name);
            }
            "dt" | "dd" => {
                in_fact = name == "dd";
                clear_blank(&mut text, name);
            }
            "/dt" => {
                label = plain(&text);
                text.clear();
            }
            "/dd" => {
                in_fact = false;
                lines.push(format!("{label}: {}", plain(&text)));
                text.clear();
            }
            "h3" => {
                element = Some((name, attributes));
                figure = Figure::default();
                clear_blank(&mut text, name);
                tick = None;
            }
            "h1" | "p" | "label" | "button" | "option" | "legend" => {
                if name == "p" {
                    figure = Figure::default();
                }
                element = Some((name, attributes));
                clear_blank(&mut text, name);
                tick = None;
            }
            "small" if attributes.contains("owner") => {
                figure.name = plain(&text);
                text.clear();
            }
            "small" => {
                element = Some((name, attributes));
                clear_blank(&mut text, name);
            }
            "h2" | "li" => {
                item = Some(attributes);
                figure = Figure::default();
                clear_blank(&mut text, name);
            }
            "span" => {
                span = attributes;
                clear_blank(&mut text, name);
            }
            "a" => text.push_str("-> "),
            "/fieldset" => {
                if let Some((legend, choices)) = group.take() {
                    lines.push(format!("{legend}: {}", choices.join("  ")));
                }
                clear_blank(&mut text, name);
            }
            "input" => match attribute(attributes, "type").as_deref() {
                Some("hidden") => {}
                Some("checkbox") => tick = Some(attributes.contains(" checked")),
                Some("password") => lines.push(drawn_box("")),
                _ => lines.push(drawn_box(
                    &attribute(attributes, "value").unwrap_or_default(),
                )),
            },
            "select" => {
                options = 0;
                selected.clear();
                choices.clear();
                select_name = attribute(attributes, "name").unwrap_or_default();
            }
            "/select" if select_name == "currency" => {
                lines.push(format!(
                    "[ {selected} v ]  (a list of {options} currency codes)"
                ));
            }
            "/select" => {
                let shown = if selected.is_empty() {
                    choices.first().cloned().unwrap_or_default()
                } else {
                    selected.clone()
                };
                lines.push(format!("[ {shown} v ]"));
                lines.push(format!("  choices: {}", choices.join(" | ")));
            }
            "/small" if element.is_none() && item.is_some() => {
                figure.owner = Some(plain(&text));
                text.clear();
            }
            "/span" => {
                let words = plain(&text);
                // A span is part of a line: a section's or an account's, the Net worth line's.
                let in_a_line = item.is_some() || heading.is_some() || element.is_some();
                let named_twice =
                    !words.is_empty() && !figure.name.is_empty() && !span.contains("amount");
                assert!(
                    words.is_empty() || (in_a_line && !named_twice),
                    "the page's text would leave a span's words out, {words:?} or those before them"
                );
                if span.contains("amount") {
                    figure.amount = Some(words);
                } else if !words.is_empty() || figure.name.is_empty() {
                    figure.name = words;
                }
                text.clear();
            }
            "/li" => {
                let level = level_of(item.take().unwrap_or_default());
                let line = match &figure.owner {
                    Some(owner) => format!("{} {owner}", figure.name),
                    None => figure.name.clone(),
                };
                let amount = figure.amount.clone().unwrap_or_default();
                lines.push(row(level * 2, &line, &amount));
                clear_blank(&mut text, name);
            }
            "/h2" => {
                item = None;
                let amount = figure.amount.clone().unwrap_or_default();
                let title = if figure.name.is_empty() {
                    let words = plain(&text);
                    text.clear();
                    words
                } else {
                    figure.name.clone()
                };
                lines.push(format!("\n{}", row(0, &format!("## {title}"), &amount)));
                clear_blank(&mut text, name);
            }
            "/h1" | "/h3" | "/p" | "/small" | "/label" | "/button" | "/option" | "/legend" => {
                let words = plain(&text);
                if let Some((open, attributes)) = element.take() {
                    match open {
                        "h1" => lines.push(format!("\n# {words}\n")),
                        "h3" if attributes.contains(r#"id="k-"#) => heading = Some(words),
                        "h3" => lines.push(format!("\n{words}:")),
                        "legend" => group = Some((words, Vec::new())),
                        "button" if group.is_some() => {
                            let chosen = if attributes.contains(r#"aria-pressed="true""#) {
                                " (chosen)"
                            } else {
                                ""
                            };
                            if let Some((_, choices)) = group.as_mut() {
                                choices.push(format!("( {words} ){chosen}"));
                            }
                        }
                        "p" if attributes.contains("notice") => {
                            lines.push(format!(">> {words} <<\n"));
                        }
                        "p" if attributes.contains("net-worth") => {
                            let amount = figure.amount.clone().unwrap_or_default();
                            lines.push(format!("\n{}", "-".repeat(WIDTH)));
                            lines.push(row(0, &figure.name, &amount));
                        }
                        "p" => lines.push(format!("{words}\n")),
                        "small" if attributes.contains("problem") => {
                            lines.push(format!("  ! {words}"));
                        }
                        "small" => lines.push(format!("  {words}")),
                        "label" => match tick {
                            Some(true) => lines.push(format!("\n[x] {words}")),
                            Some(false) => lines.push(format!("\n[ ] {words}")),
                            None => lines.push(format!("\n{words}")),
                        },
                        "button" => lines.push(format!("\n( {words} )\n")),
                        "option" => {
                            options += 1;
                            choices.push(words.clone());
                            if attributes.contains("selected") {
                                selected = words;
                            }
                        }
                        _ => {}
                    }
                    text.clear();
                }
                clear_blank(&mut text, name);
            }
            _ => {}
        }
    }
    text.push_str(rest);
    clear_blank(&mut text, "/main");
    joined(&lines)
}

/// `lines` as one text: no space at a line's end, never two empty lines together, none at the
/// top, and one line break at the end.
fn joined(lines: &[String]) -> String {
    let mut text = lines
        .join("\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim_start_matches('\n').trim_end().to_owned() + "\n"
}

/// The shell around the page `html` as plain text, as `device` shows it, in the HTML's order,
/// `(the page)` where the page itself stands: a link as `-> …`, `(this page)` after the one in
/// view and `(read out as …)` after one whose name for a screen reader is another than its
/// text; Nage's name alone where it is no link; a list of rooms under its name for a screen
/// reader with a colon; a button as `( … )`; any other text as it is. The drawings, the mark and
/// the rooms' signs, are not shown.
fn shell_as_text(html: &str, device: Device) -> String {
    let html = for_device(html, device);
    let (before, _, after) = cut_at_main(&html);
    let (_, before) = before
        .split_once("<body")
        .unwrap_or_else(|| panic!("the page has no body:\n{html}"));
    let (_, before) = before.split_once('>').unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    for (index, part) in [before, after].into_iter().enumerate() {
        if index == 1 {
            lines.push(String::from("\n(the page)\n"));
        }
        let mut rest = part;
        let mut text = String::new();
        let mut link = "";
        let mut indent = "";
        while let Some((start, after, name, attributes)) = next_tag(rest) {
            text.push_str(&rest[..start]);
            rest = &rest[after..];
            // An element inside a link, a button or the brand: its words are part of that line.
            if matches!(name, "span" | "/span" | "svg" | "/svg" | "rect" | "path") {
                continue;
            }
            let words = plain(&text);
            if !words.is_empty() && !matches!(name, "/a" | "/button") {
                lines.push(words.clone());
            }
            match name {
                "a" => link = attributes,
                "/a" => {
                    let mut line = format!("{indent}-> {words}");
                    if let Some(name) = attribute(link, "aria-label").filter(|name| *name != words)
                    {
                        line.push_str(&format!(" (read out as {name})"));
                    }
                    if link.contains(r#"aria-current="page""#) {
                        line.push_str(" (this page)");
                    }
                    lines.push(line);
                }
                "nav" => {
                    let name = attribute(attributes, "aria-label").unwrap_or_default();
                    lines.push(format!("\n{name}:"));
                    indent = "  ";
                }
                "/nav" => {
                    lines.push(String::new());
                    indent = "";
                }
                "/button" => lines.push(format!("( {words} )")),
                _ => {}
            }
            text.clear();
        }
    }
    joined(&lines)
}

/// Renders `page` and writes the shell around it out as `device` shows it.
fn shell_of<T: Template>(page: &T, device: Device) -> String {
    shell_as_text(&html_of(page), device)
}

/// Renders `page` and writes it out as `device` shows it.
fn rendered_as<T: Template>(page: &T, device: Device) -> String {
    let html = html_of(page);
    assert!(
        html.contains("<title>Nage</title>"),
        "the page does not keep the title Nage:\n{html}"
    );
    as_text(&html, device)
}

/// Renders `page` and writes it out as a phone shows it, which is how a computer shows it too:
/// panics when the page differs by device (decision 281), as the page behind the name does,
/// which is written out with [`rendered_as`].
fn rendered<T: Template>(page: &T) -> String {
    assert_alike_for_both_devices("the page", &html_of(page));
    rendered_as(page, Device::Phone)
}

/// Asserts that the page `html`, called `what`, holds no block marked for one device in its
/// main content and gives the same text for a phone and for a computer.
fn assert_alike_for_both_devices(what: &str, html: &str) {
    let mut rest = cut_at_main(html).1;
    while let Some((_, after, name, attributes)) = next_tag(rest) {
        rest = &rest[after..];
        for marker in ["on-phone", "on-computer"] {
            assert!(
                !has_class(attributes, marker),
                "{what} holds a block marked {marker}, <{name} {attributes}>:\n{html}"
            );
        }
    }
    assert_eq!(
        as_text(html, Device::Phone),
        as_text(html, Device::Computer),
        "{what} for a phone and for a computer"
    );
}

/// Renders `page` to its HTML.
fn html_of<T: Template>(page: &T) -> String {
    page.render()
        .unwrap_or_else(|error| panic!("the page does not render: {error}"))
}

/// The layout of a page that Sam is signed in on, with `in_view` marked in the shell and
/// `message` at the top.
fn sams(in_view: Option<InView>, message: Option<Message>) -> Layout {
    Layout {
        shell: Some(Shell {
            display_name: String::from("Sam"),
            colour: 1,
            in_view,
        }),
        message,
        ..Layout::embedded()
    }
}

/// The layout of a page without a signed-in user, with `message` at the top.
fn nobodys(message: Option<Message>) -> Layout {
    Layout {
        message,
        ..Layout::embedded()
    }
}

/// `text` as a one-time message that confirms something.
fn status(text: impl ToString) -> Option<Message> {
    Some(Message {
        text: text.to_string(),
        alert: false,
    })
}

/// `text` as a one-time message that says something was not done.
fn alert(text: impl ToString) -> Option<Message> {
    Some(Message {
        text: text.to_string(),
        alert: true,
    })
}

/// The top of a form refused in `boxes` boxes: `not_done` and the count.
fn counted(not_done: NotDone, boxes: usize) -> Option<Message> {
    alert(Refusal::BoxesNeedAChange { not_done, boxes })
}

/// The set-up form with `message` at the top, `form` in its boxes and `problems` under them.
fn setup(form: SetupView, message: Option<Message>, problems: SetupProblems) -> String {
    rendered(&SetupPage {
        layout: nobodys(message),
        currencies: CURRENCIES,
        form,
        problems,
    })
}

/// The change-password page of Sam with `message` at the top and `problems`.
fn password(message: Option<Message>, problems: PasswordProblems) -> String {
    rendered(&password_page(message, problems))
}

/// The change-password page of Sam, as [`password`] writes it out.
fn password_page(message: Option<Message>, problems: PasswordProblems) -> PasswordPage {
    PasswordPage::new(sams(Some(InView::Person), message), "Sam", problems)
}

/// The set-up page as text: empty with CAD selected and the tick box ticked, a hint under each
/// box that needs one and no paragraph under the heading; refused with a line under every box
/// and the count of six above the heading; refused in one box, everything typed kept except the
/// passwords; and the page of the 404 once Nage is set up, one line and the button Sign in.
///
/// Proves: decision 105 (what the set-up page shows, in each state) in the words of decision
/// 279, decision 73 (the title).
#[test]
fn the_set_up_page_in_each_state() {
    let empty = SetupView {
        book_name: String::new(),
        currency: String::from("CAD"),
        username: String::new(),
        display_name: String::new(),
        starter_chart: true,
    };
    insta::assert_snapshot!(
        "setup_1_form",
        setup(empty.clone(), None, SetupProblems::default())
    );

    let everything = SetupProblems {
        book_name: Some(BookError::Name(NameError::Empty).to_string()),
        currency: Some(Refusal::UnknownCurrency.to_string()),
        username: Some(UserError::Username(NameError::Empty).to_string()),
        display_name: Some(UserError::DisplayName(NameError::Empty).to_string()),
        password: Some(PasswordError::TooShort.to_string()),
        password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
    };
    insta::assert_snapshot!(
        "setup_2_refused_every_box",
        setup(empty, counted(NotDone::SetUp, 6), everything)
    );

    let typed = SetupView {
        book_name: String::from("Household"),
        currency: String::from("EUR"),
        username: String::from("sam"),
        display_name: String::from("Sam"),
        starter_chart: false,
    };
    let one = SetupProblems {
        password: Some(PasswordError::TooShort.to_string()),
        ..SetupProblems::default()
    };
    insta::assert_snapshot!(
        "setup_3_refused_one_box",
        setup(typed, counted(NotDone::SetUp, 1), one)
    );

    insta::assert_snapshot!(
        "setup_4_closed",
        rendered(&SetupClosedPage {
            layout: Layout::embedded(),
            message: Refusal::SetupClosed.to_string(),
        })
    );
}

/// The sign-in page as text: empty; refused with the one message and the typed username
/// kept; refused right after the fifth wrong password in a row, saying how long to wait;
/// reached after a change of one's own password that a reset overtook, saying so once; and
/// reached after signing out, saying that the person is signed out. Every message stands above
/// the heading.
///
/// Proves: decision 106 (what the sign-in page shows), decision 111 (the wait), decision 112
/// (the sign-in page says that a change overtaken by a reset was not made) and decision 117 (the
/// one-time messages of the sign-in page), all in the words of decision 279.
#[test]
fn the_sign_in_page_in_each_state() {
    let page = |username: &str, message: Option<Message>| {
        rendered(&LoginPage {
            layout: nobodys(message),
            username: username.to_owned(),
            next: String::new(),
        })
    };
    insta::assert_snapshot!("login_1_form", page("", None));
    insta::assert_snapshot!("login_2_refused", page("sam", alert(Refusal::SignIn)));
    insta::assert_snapshot!(
        "login_3_paused",
        page("sam", alert(Refusal::SignInPaused { seconds: 60 }))
    );
    insta::assert_snapshot!(
        "login_4_changed_elsewhere",
        page("", alert(Refusal::PasswordChangedElsewhere))
    );
    insta::assert_snapshot!("login_5_signed_out", page("", status(Notice::SignedOut)));
}

/// The change-password page as text: empty; refused with a line under every box and the count
/// at the top; and refused during a pause, at the top alone. In every state it begins with its
/// trail and ends with Save and then Cancel, and it says neither who is signed in nor what
/// happens to other devices: the page behind the name confirms a change.
///
/// Proves: decision 278 (the change-password page in its words, trail and buttons), decision
/// 279 (the count and the lines), decision 111 (the pause), decision 112.
#[test]
fn the_change_password_page_in_each_state() {
    insta::assert_snapshot!(
        "password_1_form",
        password(None, PasswordProblems::default())
    );
    insta::assert_snapshot!(
        "password_3_refused_every_box",
        password(
            counted(NotDone::Saved, 3),
            PasswordProblems {
                current: Some(Refusal::CurrentPasswordWrong.to_string()),
                new: Some(PasswordError::TooShort.to_string()),
                again: Some(Refusal::NewPasswordsDiffer.to_string()),
            }
        )
    );
    insta::assert_snapshot!(
        "password_4_paused",
        password(
            alert(Refusal::PasswordCheckPaused { seconds: 256 }),
            PasswordProblems::default()
        )
    );
}

/// The page behind the name of Sam with `message` at the top.
fn you_page(message: Option<Message>) -> YouPage {
    YouPage {
        layout: sams(Some(InView::Person), message),
        display_name: String::from("Sam"),
        username: String::from("sam"),
    }
}

/// The page behind the name as text: as it opens, for a phone, which ends with Sign out, and
/// for a computer, which shows none on this page; with the confirmation of a password change at
/// its top; and with the line of a change form that arrived twice. Automatic is the appearance in
/// force until another is chosen; with Dark chosen, Dark is the one marked.
///
/// Proves: decision 278 (the display name as the heading, the panel You with the username, the
/// Appearance group and Change password, Sign out on a phone alone, the confirmation of a change
/// and the line of a doubled form), decision 281 (this page's text once for each device),
/// decision 124 (the choice in force marked).
#[test]
fn the_page_behind_the_name_in_each_state() {
    insta::assert_snapshot!(
        "you_1_on_a_phone",
        rendered_as(&you_page(None), Device::Phone)
    );
    insta::assert_snapshot!(
        "you_2_on_a_computer",
        rendered_as(&you_page(None), Device::Computer)
    );
    insta::assert_snapshot!(
        "you_3_password_changed",
        rendered_as(&you_page(status(Notice::PasswordChanged)), Device::Phone)
    );
    insta::assert_snapshot!(
        "you_4_form_arrived_twice",
        rendered_as(
            &you_page(alert(Refusal::PasswordChangedElsewhereSignedIn)),
            Device::Phone
        )
    );
    let mut dark = you_page(None);
    dark.layout.theme = Theme::Dark;
    let text = rendered_as(&dark, Device::Phone);
    assert!(
        has_line(
            &text,
            "Appearance: ( Automatic )  ( Light )  ( Dark ) (chosen)"
        ),
        "the page behind the name does not mark Dark as the choice in force:\n{text}"
    );
}

/// The two pages that only refuse, as text: the Origin check's 403 and the body limit's 413,
/// each a heading, one line and the button Home.
///
/// Proves: decision 110 (the 403 page and the 413 page) in the words of decision 279.
#[test]
fn the_pages_that_only_refuse() {
    insta::assert_snapshot!(
        "refusal_1_cross_site",
        rendered(&RefusalPage {
            layout: Layout::embedded(),
            heading: CROSS_SITE_HEADING,
            message: Refusal::CrossSite.to_string(),
        })
    );
    insta::assert_snapshot!(
        "refusal_2_form_too_large",
        rendered(&RefusalPage {
            layout: Layout::embedded(),
            heading: TOO_LARGE_HEADING,
            message: Refusal::FormTooLarge.to_string(),
        })
    );
}

/// An account's line at `level` with `minor` minor units.
fn line(name: &str, level: u8, minor: i64, owner: Option<&str>) -> Line {
    Line::Account(AccountLine {
        name: name.to_owned(),
        level,
        amount: Money::from_minor(minor),
        owner: owner.map(str::to_owned),
    })
}

/// The Other line at `level` with `minor` minor units: the own amount of the account above it.
fn other(level: u8, minor: i64) -> Line {
    Line::Other(OtherLine {
        level,
        amount: Money::from_minor(minor),
    })
}

/// The home page of Sam over `balances`, as of 2026-11-16 in a book with two minor digits,
/// with the one-time message `message`.
fn home_page(balances: Option<HomeBalances>, message: Option<Message>) -> HomePage {
    HomePage {
        layout: sams(Some(InView::Home), message),
        home: Home {
            as_of: Date::new(2026, 11, 16)
                .unwrap_or_else(|error| panic!("2026-11-16 is no date: {error}")),
            minor_digits: MinorDigits::TWO,
            balances,
            all_archived: false,
        },
    }
}

/// A book right after a set-up with the starter accounts: every account at zero, nobody
/// owning any, so no group has a heading.
fn starter_accounts() -> HomeBalances {
    HomeBalances {
        assets: Section {
            kind: Kind::Asset,
            name: String::from("Assets"),
            total: Money::ZERO,
            groups: vec![Group {
                heading: None,
                lines: vec![
                    line("Cash", 1, 0, None),
                    line("Checking", 1, 0, None),
                    line("Savings", 1, 0, None),
                ],
            }],
        },
        liabilities: Section {
            kind: Kind::Liability,
            name: String::from("Liabilities"),
            total: Money::ZERO,
            groups: vec![Group {
                heading: None,
                lines: vec![line("Credit Card", 1, 0, None)],
            }],
        },
        net_worth: Money::ZERO,
    }
}

/// A household's book in use: joint accounts and the accounts of Alex and of Sam, a joint
/// Savings account that holds a sub-account of Alex's, an account with nothing in it whose
/// long name wraps, a card that is owed on and a card that was overpaid.
fn household() -> HomeBalances {
    HomeBalances {
        assets: Section {
            kind: Kind::Asset,
            name: String::from("Assets"),
            total: Money::from_minor(1_591_233),
            groups: vec![
                Group {
                    heading: Some(GroupHeading::Joint),
                    lines: vec![
                        line("Checking", 1, 248_015, None),
                        line(
                            "Renovation fund for the kitchen and the upstairs bathroom",
                            1,
                            0,
                            None,
                        ),
                        line("Savings", 1, 1_200_000, None),
                        line("Emergency fund", 2, 900_000, None),
                        line("Holiday", 2, 300_000, Some("Alex")),
                    ],
                },
                Group {
                    heading: Some(GroupHeading::Owner(String::from("Alex"))),
                    lines: vec![line("Cash", 1, 8_218, None)],
                },
                Group {
                    heading: Some(GroupHeading::Owner(String::from("Sam"))),
                    lines: vec![line("Brokerage", 1, 135_000, None)],
                },
            ],
        },
        liabilities: Section {
            kind: Kind::Liability,
            name: String::from("Liabilities"),
            total: Money::from_minor(115_480),
            groups: vec![
                Group {
                    heading: Some(GroupHeading::Joint),
                    lines: vec![line("Credit Card", 1, 120_480, None)],
                },
                Group {
                    heading: Some(GroupHeading::Owner(String::from("Sam"))),
                    lines: vec![line("Store card", 1, -5_000, None)],
                },
            ],
        },
        net_worth: Money::from_minor(1_475_753),
    }
}

/// A book whose Savings account holds 1,005.00 of its own beside its sub-account Holiday's
/// 200.00: Savings shows 1,205.00, and under it Holiday and then the Other line with
/// Savings' own 1,005.00.
fn parent_with_entries_of_its_own() -> HomeBalances {
    HomeBalances {
        assets: Section {
            kind: Kind::Asset,
            name: String::from("Assets"),
            total: Money::from_minor(120_500),
            groups: vec![Group {
                heading: None,
                lines: vec![
                    line("Savings", 1, 120_500, None),
                    line("Holiday", 2, 20_000, None),
                    other(2, 100_500),
                ],
            }],
        },
        liabilities: Section {
            kind: Kind::Liability,
            name: String::from("Liabilities"),
            total: Money::ZERO,
            groups: vec![Group {
                heading: None,
                lines: vec![line("Credit Card", 1, 0, None)],
            }],
        },
        net_worth: Money::from_minor(120_500),
    }
}

/// A book whose only listed account is a card that is owed on: Assets has its heading and
/// its total and no line.
fn one_section_empty() -> HomeBalances {
    HomeBalances {
        assets: Section {
            kind: Kind::Asset,
            name: String::from("Assets"),
            total: Money::ZERO,
            groups: Vec::new(),
        },
        liabilities: Section {
            kind: Kind::Liability,
            name: String::from("Liabilities"),
            total: Money::from_minor(120_480),
            groups: vec![Group {
                heading: None,
                lines: vec![line("Credit Card", 1, 120_480, None)],
            }],
        },
        net_worth: Money::from_minor(-120_480),
    }
}

/// The home page as text: right after a set-up with the
/// starter accounts, every account at zero and no group heading; a household's book in use,
/// with the joint accounts first and then each owner's, an account of another owner inside a
/// joint parent named with its owner, an account with nothing in it at 0.00 whose long name
/// the renderer draws wrapped, an overpaid card with a minus and the Net worth line; the
/// empty state, in words and with no figure; the home page reached after a change of one's
/// own password that was sent twice, saying so once at the top; a parent with entries of
/// its own, whose Other line stands last under it; and a book whose only listed account is
/// a card, whose Assets section has its heading and its total and no line. Every amount
/// stands at the right of its line.
///
/// Proves: decision 119 (what the home page shows and says in each state: the day named, the
/// two sections with their totals, the groups, the owner named on a line, zero lines, plain
/// card amounts, the Other line of a parent with entries of its own, a section with nothing
/// to list, the Net worth line, the empty state in words), decision 117 (the overtaken
/// change's message on the home page, in the words for a person still signed in), decision 280
/// (the day of the balances as a page writes a day), SPEC 6.10 (amounts as it displays them in a
/// book with two minor digits, and no symbol).
#[test]
fn the_home_page_in_each_state() {
    insta::assert_snapshot!(
        "home_1_starter_accounts_at_zero",
        rendered(&home_page(Some(starter_accounts()), None))
    );
    insta::assert_snapshot!(
        "home_2_household",
        rendered(&home_page(Some(household()), None))
    );
    insta::assert_snapshot!("home_3_empty", rendered(&home_page(None, None)));
    insta::assert_snapshot!(
        "home_4_password_changed_elsewhere",
        rendered(&home_page(
            Some(starter_accounts()),
            alert(Refusal::PasswordChangedElsewhereSignedIn)
        ))
    );
    insta::assert_snapshot!(
        "home_5_parent_with_entries_of_its_own",
        rendered(&home_page(Some(parent_with_entries_of_its_own()), None))
    );
    insta::assert_snapshot!(
        "home_6_one_section_empty",
        rendered(&home_page(Some(one_section_empty()), None))
    );
    insta::assert_snapshot!(
        "home_8_long_name_large_amount",
        rendered(&home_page(Some(a_long_name_at_the_largest_amount()), None))
    );
}

/// The starter accounts beside an account of a 64-character name at the largest amount a form
/// takes (decision 142): its name wraps on its line, the figure keeps its place at the right.
fn a_long_name_at_the_largest_amount() -> HomeBalances {
    let largest = 99_999_999_999_999;
    HomeBalances {
        assets: Section {
            kind: Kind::Asset,
            name: String::from("Assets"),
            total: Money::from_minor(largest),
            groups: vec![Group {
                heading: None,
                lines: vec![
                    line("Cash", 1, 0, None),
                    line("Checking", 1, 0, None),
                    line(
                        "Holiday fund for the long summer trip to the coast and the lakes",
                        1,
                        largest,
                        None,
                    ),
                    line("Savings", 1, 0, None),
                ],
            }],
        },
        liabilities: Section {
            kind: Kind::Liability,
            name: String::from("Liabilities"),
            total: Money::ZERO,
            groups: vec![Group {
                heading: None,
                lines: vec![line("Credit Card", 1, 0, None)],
            }],
        },
        net_worth: Money::from_minor(largest),
    }
}

/// The page for an unknown address as text: its heading, one line and the button Home. Nothing
/// on the page comes from a request.
///
/// Proves: decision 118 (the page for an unknown address holds no address) in the words of
/// decision 279.
#[test]
fn the_page_for_an_unknown_address() {
    insta::assert_snapshot!(
        "not_found_1",
        rendered(&NotFoundPage {
            layout: sams(None, None),
            message: Refusal::NotFound.to_string(),
        })
    );
}

/// The shell as text, once for a phone and once for a computer, in its four states: a room in
/// view (the home page); the page behind the name in view; nothing in view (the page for an
/// unknown address); and a page without rooms (the sign-in page), Nage's name alone, no link. On
/// a phone Nage and the initial stand before the page and the rooms after it; on a computer the
/// rail stands before the page, with the rooms, the person's name and Sign out.
///
/// Proves: decision 277 (the two rooms, the person and Sign out on each device, and what is
/// marked as in view), decision 281 (the shell's text once for each device in its four states).
#[test]
fn the_shell_on_each_device_in_each_state() {
    let home = home_page(Some(starter_accounts()), None);
    insta::assert_snapshot!(
        "shell_1_a_room_in_view_on_a_phone",
        shell_of(&home, Device::Phone)
    );
    insta::assert_snapshot!(
        "shell_2_a_room_in_view_on_a_computer",
        shell_of(&home, Device::Computer)
    );
    let you = you_page(None);
    insta::assert_snapshot!(
        "shell_3_the_person_in_view_on_a_phone",
        shell_of(&you, Device::Phone)
    );
    insta::assert_snapshot!(
        "shell_4_the_person_in_view_on_a_computer",
        shell_of(&you, Device::Computer)
    );
    let unknown = NotFoundPage {
        layout: sams(None, None),
        message: Refusal::NotFound.to_string(),
    };
    insta::assert_snapshot!(
        "shell_5_nothing_in_view_on_a_phone",
        shell_of(&unknown, Device::Phone)
    );
    insta::assert_snapshot!(
        "shell_6_nothing_in_view_on_a_computer",
        shell_of(&unknown, Device::Computer)
    );
    let sign_in = LoginPage {
        layout: nobodys(None),
        username: String::new(),
        next: String::new(),
    };
    insta::assert_snapshot!(
        "shell_7_without_rooms_on_a_phone",
        shell_of(&sign_in, Device::Phone)
    );
    insta::assert_snapshot!(
        "shell_8_without_rooms_on_a_computer",
        shell_of(&sign_in, Device::Computer)
    );
}

/// The busy page as text: its heading, one line and Home, a link drawn as a button.
///
/// Proves: decision 279 (the busy page's words), decision 53.
#[test]
fn the_busy_page() {
    insta::assert_snapshot!(
        "busy_1",
        rendered(&BusyPage {
            layout: Layout::embedded(),
        })
    );
}

/// The page that refuses an appearance Nage does not offer, as text: the 403's heading, one
/// line and the button Home.
///
/// Proves: decision 124 (the refusal of an appearance Nage does not offer) in the words of
/// decision 279.
#[test]
fn the_page_that_refuses_an_unknown_appearance() {
    insta::assert_snapshot!(
        "refusal_3_unknown_appearance",
        rendered(&RefusalPage {
            layout: Layout::embedded(),
            heading: CROSS_SITE_HEADING,
            message: Refusal::UnknownTheme.to_string(),
        })
    );
}

/// The boxes of the set-up form, by name.
const SETUP_BOXES: [&str; 7] = [
    "book_name",
    "currency",
    "username",
    "display_name",
    "password",
    "password_again",
    "starter_chart",
];

/// The boxes of the change-password form, by name.
const PASSWORD_BOXES: [&str; 3] = ["current_password", "new_password", "new_password_again"];

/// The start tag of the box called `name` in `html` (an `input` or a `select`), which must
/// be there exactly once, with the place where it begins.
fn control<'a>(html: &'a str, name: &str) -> (usize, &'a str) {
    let needle = format!(r#"name="{name}""#);
    let found: Vec<(usize, &str)> = ["<input", "<select"]
        .into_iter()
        .flat_map(|open| html.match_indices(open))
        .map(|(at, _)| {
            let end = html[at..]
                .find('>')
                .map_or(html.len(), |index| at + index + 1);
            (at, &html[at..end])
        })
        .filter(|(_, tag)| tag.contains(&needle))
        .collect();
    assert_eq!(found.len(), 1, "boxes called {name} in:\n{html}");
    found[0]
}

/// The boxes among `boxes` whose start tag in `html` carries `aria-invalid`, in order; each
/// must carry it as `aria-invalid="true"`.
fn marked_invalid<'a>(html: &str, boxes: &[&'a str]) -> Vec<&'a str> {
    boxes
        .iter()
        .copied()
        .filter(|name| {
            let (_, tag) = control(html, name);
            let marked = tag.contains("aria-invalid");
            assert!(
                !marked || tag.contains(r#" aria-invalid="true""#),
                "aria-invalid is not on exactly the boxes with a problem: the box {name} carries another value: {tag}"
            );
            marked
        })
        .collect()
}

/// The set-up form's problems with a problem under the box `name` alone.
fn setup_problem_in(name: &str) -> SetupProblems {
    let problem = Some(String::from("This box has a problem."));
    let mut problems = SetupProblems::default();
    match name {
        "book_name" => problems.book_name = problem,
        "currency" => problems.currency = problem,
        "username" => problems.username = problem,
        "display_name" => problems.display_name = problem,
        "password" => problems.password = problem,
        "password_again" => problems.password_again = problem,
        _ => panic!("the set-up form has no box {name} that can have a problem"),
    }
    problems
}

/// The change-password form's problems with a problem under the box `name` alone.
fn password_problem_in(name: &str) -> PasswordProblems {
    let problem = Some(String::from("This box has a problem."));
    let mut problems = PasswordProblems::default();
    match name {
        "current_password" => problems.current = problem,
        "new_password" => problems.new = problem,
        "new_password_again" => problems.again = problem,
        _ => panic!("the change-password form has no box {name}"),
    }
    problems
}

/// A refused form marks each box whose problem shows with `aria-invalid="true"` and no other
/// box: the set-up form with a problem under every box, under one box (the password, and
/// then each box in turn, so that no box answers to another box's problem) and under none,
/// and the change-password form the same way (its one box being the current password, and
/// then each box in turn). The tick box never has a problem and is never marked.
///
/// Proves: decision 123 and decision 105: on the set-up and change-password forms aria-invalid
/// true stands on each box whose problem shows and on no other box, with a problem in every
/// box, in one box and in none.
#[test]
fn a_refused_form_marks_exactly_the_boxes_with_a_problem() {
    let typed = SetupView {
        book_name: String::from("Household"),
        currency: String::from("EUR"),
        username: String::from("sam"),
        display_name: String::from("Sam"),
        starter_chart: true,
    };
    let every = SetupProblems {
        book_name: Some(BookError::Name(NameError::Empty).to_string()),
        currency: Some(Refusal::UnknownCurrency.to_string()),
        username: Some(UserError::Username(NameError::Empty).to_string()),
        display_name: Some(UserError::DisplayName(NameError::Empty).to_string()),
        password: Some(PasswordError::TooShort.to_string()),
        password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
    };
    let one = SetupProblems {
        password: Some(PasswordError::TooShort.to_string()),
        ..SetupProblems::default()
    };
    let mut cases = vec![
        (
            String::from("a problem under every box"),
            every,
            vec![
                "book_name",
                "currency",
                "username",
                "display_name",
                "password",
                "password_again",
            ],
        ),
        (
            String::from("a problem under one box"),
            one,
            vec!["password"],
        ),
        (
            String::from("no problem"),
            SetupProblems::default(),
            Vec::new(),
        ),
    ];
    for name in SETUP_BOXES
        .into_iter()
        .filter(|name| *name != "starter_chart")
    {
        cases.push((
            format!("a problem under {name} alone"),
            setup_problem_in(name),
            vec![name],
        ));
    }
    for (state, problems, expected) in cases {
        let html = html_of(&SetupPage {
            layout: Layout::embedded(),
            currencies: CURRENCIES,
            form: typed.clone(),
            problems,
        });
        assert_eq!(
            marked_invalid(&html, &SETUP_BOXES),
            expected,
            "aria-invalid is not on exactly the boxes with a problem: the set-up form with {state}"
        );
    }

    let every = PasswordProblems {
        current: Some(Refusal::CurrentPasswordWrong.to_string()),
        new: Some(PasswordError::TooShort.to_string()),
        again: Some(Refusal::NewPasswordsDiffer.to_string()),
    };
    let one = PasswordProblems {
        current: Some(Refusal::CurrentPasswordWrong.to_string()),
        ..PasswordProblems::default()
    };
    let mut cases = vec![
        (
            String::from("a problem under every box"),
            every,
            vec!["current_password", "new_password", "new_password_again"],
        ),
        (
            String::from("a problem under one box"),
            one,
            vec!["current_password"],
        ),
        (
            String::from("no problem"),
            PasswordProblems::default(),
            Vec::new(),
        ),
    ];
    for name in PASSWORD_BOXES {
        cases.push((
            format!("a problem under {name} alone"),
            password_problem_in(name),
            vec![name],
        ));
    }
    for (state, problems, expected) in cases {
        let html = html_of(&password_page(None, problems));
        assert_eq!(
            marked_invalid(&html, &PASSWORD_BOXES),
            expected,
            "aria-invalid is not on exactly the boxes with a problem: the change-password form with {state}"
        );
    }
}

/// Asserts that each box of `boxes`, given as its name and whether a help line and a problem
/// line belong under it, stands in `html` in its own field wrapper `<div class="field">`,
/// which holds the one label for that box, then the box, then its help line if it has one,
/// then its problem line if it has one, and no other box; a tick box stands inside its label.
fn assert_fields(html: &str, page: &str, boxes: &[(&str, bool, bool)]) {
    const WRAPPER: &str = r#"<div class="field">"#;
    const HELP: &str = r#"<small class="help">"#;
    const PROBLEM: &str = r#"<small class="problem">"#;
    for &(name, help, problem) in boxes {
        let (at, tag) = control(html, name);
        let start = html[..at].rfind(WRAPPER);
        let close = html[at..].find("</div>").map(|index| at + index);
        let (Some(start), Some(close)) = (start, close) else {
            panic!("a box does not stand in its field wrapper: {name} on {page}:\n{html}");
        };
        let field = &html[start..close];
        assert!(
            !html[start..at].contains("</div>") && !html[at..close].contains(WRAPPER),
            "a box does not stand in its field wrapper: {name} on {page} stands outside it:\n{field}"
        );
        let boxes_in_field = field.matches("<input").count() + field.matches("<select").count();
        assert_eq!(
            boxes_in_field, 1,
            "a box does not stand in its field wrapper: the wrapper of {name} on {page} holds another box:\n{field}"
        );
        let labels: Vec<usize> = field.match_indices("<label").map(|(at, _)| at).collect();
        let id = attribute(tag, "id");
        let label_for = labels.first().and_then(|&label| {
            let end = field[label..]
                .find('>')
                .map_or(field.len(), |index| label + index);
            attribute(&field[label..end], "for")
        });
        assert!(
            labels.len() == 1 && id.is_some() && label_for == id,
            "a box does not stand in its field wrapper: the wrapper of {name} on {page} does not hold its one label:\n{field}"
        );
        assert_eq!(
            (field.matches(HELP).count(), field.matches(PROBLEM).count()),
            (usize::from(help), usize::from(problem)),
            "a box does not stand in its field wrapper: the help and problem lines of {name} on {page}:\n{field}"
        );
        let mut places = vec![labels[0], at - start];
        places.extend(field.find(HELP));
        places.extend(field.find(PROBLEM));
        assert!(
            places.windows(2).all(|pair| pair[0] < pair[1]),
            "a box does not stand in its field wrapper with its label, the box, its help line and its problem line in that order: {name} on {page}:\n{field}"
        );
        if tag.contains(r#"type="checkbox""#) {
            let label_end = field.find("</label>");
            assert!(
                label_end.is_some_and(|end| at - start < end),
                "a box does not stand in its field wrapper: the tick box {name} on {page} does not stand inside its label:\n{field}"
            );
        }
    }
}

/// Each box of the set-up form, empty and refused with a problem under every box, of the
/// sign-in form and of the change-password form, refused with a problem under every box,
/// stands in its own field wrapper with its label, the box, its help line and its problem
/// line in that order; the tick box stands inside its label, and its help line follows.
///
/// Proves: decision 123: on the set-up, sign-in and change-password forms each box stands in
/// its own field wrapper holding its label, the box, its help line and its problem line in
/// that order.
#[test]
fn every_box_stands_in_its_field_with_its_lines_in_order() {
    let empty = SetupView {
        book_name: String::new(),
        currency: String::from("CAD"),
        username: String::new(),
        display_name: String::new(),
        starter_chart: true,
    };
    let every = SetupProblems {
        book_name: Some(BookError::Name(NameError::Empty).to_string()),
        currency: Some(Refusal::UnknownCurrency.to_string()),
        username: Some(UserError::Username(NameError::Empty).to_string()),
        display_name: Some(UserError::DisplayName(NameError::Empty).to_string()),
        password: Some(PasswordError::TooShort.to_string()),
        password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
    };
    for (state, problems) in [
        ("the empty set-up form", SetupProblems::default()),
        ("the set-up form refused in every box", every),
    ] {
        let refused = problems.book_name.is_some();
        let html = html_of(&SetupPage {
            layout: Layout::embedded(),
            currencies: CURRENCIES,
            form: empty.clone(),
            problems,
        });
        assert_fields(
            &html,
            state,
            &[
                ("book_name", false, refused),
                ("currency", true, refused),
                ("username", true, refused),
                ("display_name", true, refused),
                ("password", true, refused),
                ("password_again", false, refused),
                ("starter_chart", true, false),
            ],
        );
    }

    let html = html_of(&LoginPage {
        layout: nobodys(alert(Refusal::SignIn)),
        username: String::from("sam"),
        next: String::new(),
    });
    assert_fields(
        &html,
        "the refused sign-in form",
        &[("username", false, false), ("password", false, false)],
    );

    let html = html_of(&password_page(
        None,
        PasswordProblems {
            current: Some(Refusal::CurrentPasswordWrong.to_string()),
            new: Some(PasswordError::TooShort.to_string()),
            again: Some(Refusal::NewPasswordsDiffer.to_string()),
        },
    ));
    assert_fields(
        &html,
        "the change-password form refused in every box",
        &[
            ("current_password", false, true),
            ("new_password", true, true),
            ("new_password_again", false, true),
        ],
    );
}

/// The rooms of the list in `html` that begins with `open` and ends with `close`, a phone's bar
/// or a computer's rail: each `li` as its class and what it holds, in order.
fn rooms_in<'a>(html: &'a str, open: &str, close: &str) -> Vec<(Option<String>, &'a str)> {
    let start = html
        .find(open)
        .unwrap_or_else(|| panic!("the page has no {open}:\n{html}"));
    let end = html[start..]
        .find(close)
        .map_or(html.len(), |index| start + index);
    html[start..end]
        .split("<li")
        .skip(1)
        .map(|chunk| {
            let (tag, rest) = chunk.split_once('>').unwrap_or((chunk, ""));
            let inner = rest.split("</li>").next().unwrap_or_default();
            (attribute(tag, "class"), inner)
        })
        .collect()
}

// The account pages (decisions 128 to 138): a made-up household's chart, built as the core's
// models, rendered by the pages' own constructors.

/// The day the account pages' balances are for: 2026-11-16.
fn the_day() -> Date {
    Date::new(2026, 11, 16).unwrap_or_else(|error| panic!("2026-11-16 is no date: {error}"))
}

/// The layout of an account page that Sam is signed in on, with `message` at the top. The shell
/// marks no room: the page's constructor marks Accounts.
fn accounts_layout(message: Option<Message>) -> Layout {
    sams(None, message)
}

/// Alex's tag, the second user's colour.
fn alex() -> OwnerTag {
    OwnerTag {
        display_name: String::from("Alex"),
        colour: 2,
    }
}

/// Sam's tag, the first user's colour.
fn sam() -> OwnerTag {
    OwnerTag {
        display_name: String::from("Sam"),
        colour: 1,
    }
}

/// A row of a list: the account `id` called `name` at `level`, joint, with `balance` minor
/// units when it shows a figure.
fn row_of(id: i64, name: &str, level: u8, balance: Option<i64>) -> Row {
    Row {
        id: AccountId(id),
        name: name.to_owned(),
        level,
        owner: None,
        built_in: false,
        archived: false,
        balance: balance.map(Money::from_minor),
    }
}

/// [`row_of`] as a line of a list.
fn row_line(id: i64, name: &str, level: u8, balance: Option<i64>) -> ChartLine {
    ChartLine::Account(row_of(id, name, level, balance))
}

/// [`row_line`] with the owner `owner`.
fn owned_line(id: i64, name: &str, balance: Option<i64>, owner: OwnerTag) -> ChartLine {
    ChartLine::Account(Row {
        owner: Some(owner),
        ..row_of(id, name, 1, balance)
    })
}

/// [`row_line`] of an archived account.
fn archived_line(id: i64, name: &str, level: u8, balance: Option<i64>) -> ChartLine {
    ChartLine::Account(Row {
        archived: true,
        ..row_of(id, name, level, balance)
    })
}

/// The line of a built-in account directly under its section.
fn built_in_line(id: i64, name: &str) -> ChartLine {
    ChartLine::Account(Row {
        built_in: true,
        ..row_of(id, name, 1, None)
    })
}

/// The Other line at `level` with `minor` minor units.
fn other_line(level: u8, minor: i64) -> ChartLine {
    ChartLine::Other(OtherRow {
        level,
        amount: Money::from_minor(minor),
    })
}

/// The section of `kind` with the id `id`, its `total` and its `rows`.
fn chart_section(
    kind: Kind,
    id: i64,
    total: Option<i64>,
    rows: Vec<ChartLine>,
    all_archived: bool,
) -> ChartSection {
    ChartSection {
        kind,
        id: AccountId(id),
        name: kind.root_name().to_owned(),
        total: total.map(Money::from_minor),
        rows,
        all_archived,
    }
}

/// The two built-in accounts of Equity.
fn equity_section() -> ChartSection {
    chart_section(
        Kind::Equity,
        3,
        None,
        vec![
            built_in_line(6, "Opening Balances"),
            built_in_line(7, "Valuation Changes"),
        ],
        false,
    )
}

/// A list as of [`the_day`] in a book with two minor digits.
fn chart_of(
    balances_shown: bool,
    archived_shown: bool,
    archived: usize,
    sections: [ChartSection; 4],
) -> Chart {
    let [assets, liabilities, income, expenses] = sections;
    Chart {
        as_of: the_day(),
        minor_digits: MinorDigits::TWO,
        balances_shown,
        archived_shown,
        archived,
        assets,
        liabilities,
        income,
        expenses,
        equity: equity_section(),
    }
}

/// The list right after a set-up with the starter accounts: every account at zero.
fn starter_chart() -> Chart {
    let expenses = [
        (31, "Dining"),
        (32, "Entertainment"),
        (33, "Fees"),
        (34, "Gifts"),
        (21, "Groceries"),
        (35, "Health"),
        (36, "Housing"),
        (37, "Other"),
        (38, "Shopping"),
        (39, "Subscriptions"),
        (40, "Transport"),
        (41, "Travel"),
    ];
    let mut expense_rows: Vec<ChartLine> = expenses
        .into_iter()
        .map(|(id, name)| row_line(id, name, 1, None))
        .collect();
    expense_rows.insert(12, built_in_line(8, "Uncategorized"));
    expense_rows.push(row_line(42, "Utilities", 1, None));
    chart_of(
        true,
        false,
        0,
        [
            chart_section(
                Kind::Asset,
                1,
                Some(0),
                vec![
                    row_line(10, "Cash", 1, Some(0)),
                    row_line(11, "Checking", 1, Some(0)),
                    row_line(12, "Savings", 1, Some(0)),
                ],
                false,
            ),
            chart_section(
                Kind::Liability,
                2,
                Some(0),
                vec![row_line(15, "Credit Card", 1, Some(0))],
                false,
            ),
            chart_section(
                Kind::Income,
                4,
                None,
                vec![
                    row_line(30, "Other", 1, None),
                    row_line(26, "Salary", 1, None),
                ],
                false,
            ),
            chart_section(Kind::Expense, 5, None, expense_rows, false),
        ],
    )
}

/// A household's list: owned and joint accounts, Savings holding two accounts and 250.00 of
/// its own, a card that is owed on, categories inside Food, and two archived accounts, which
/// stand in their places when `shown`.
fn household_chart(shown: bool) -> Chart {
    let mut assets = vec![
        owned_line(10, "Cash", Some(4_000), alex()),
        owned_line(11, "Checking", Some(248_015), sam()),
        row_line(12, "Savings", 1, Some(935_000)),
        row_line(13, "Emergency fund", 2, Some(150_000)),
        row_line(14, "Holiday fund", 2, Some(760_000)),
        other_line(2, 25_000),
    ];
    let mut expenses = vec![
        row_line(20, "Food", 1, None),
        row_line(21, "Groceries", 2, None),
        row_line(22, "Restaurants", 2, None),
        row_line(23, "Pet food", 1, None),
        row_line(24, "Rent", 1, None),
        built_in_line(8, "Uncategorized"),
    ];
    if shown {
        assets.insert(2, archived_line(17, "Old savings", 1, Some(0)));
        expenses.insert(3, archived_line(27, "Old gym", 1, None));
    }
    chart_of(
        true,
        shown,
        2,
        [
            chart_section(Kind::Asset, 1, Some(1_187_015), assets, false),
            chart_section(
                Kind::Liability,
                2,
                Some(120_480),
                vec![
                    owned_line(15, "Credit Card", Some(120_480), sam()),
                    row_line(16, "Travel card", 1, Some(0)),
                ],
                false,
            ),
            chart_section(
                Kind::Income,
                4,
                None,
                vec![
                    row_line(25, "Interest", 1, None),
                    row_line(26, "Salary", 1, None),
                ],
                false,
            ),
            chart_section(Kind::Expense, 5, None, expenses, false),
        ],
    )
}

/// The list of a book set up without the starter accounts: nothing under Assets, Liabilities
/// and Income, no figure.
fn declined_chart() -> Chart {
    chart_of(
        false,
        false,
        0,
        [
            chart_section(Kind::Asset, 1, None, Vec::new(), false),
            chart_section(Kind::Liability, 2, None, Vec::new(), false),
            chart_section(Kind::Income, 4, None, Vec::new(), false),
            chart_section(
                Kind::Expense,
                5,
                None,
                vec![built_in_line(8, "Uncategorized")],
                false,
            ),
        ],
    )
}

/// The list of a book whose accounts under Assets and Liabilities are all archived and hidden.
fn all_archived_chart() -> Chart {
    chart_of(
        false,
        false,
        2,
        [
            chart_section(Kind::Asset, 1, None, Vec::new(), true),
            chart_section(Kind::Liability, 2, None, Vec::new(), true),
            chart_section(
                Kind::Income,
                4,
                None,
                vec![row_line(26, "Salary", 1, None)],
                false,
            ),
            chart_section(
                Kind::Expense,
                5,
                None,
                vec![
                    row_line(21, "Groceries", 1, None),
                    built_in_line(8, "Uncategorized"),
                ],
                false,
            ),
        ],
    )
}

/// The list page over `chart`.
fn accounts_page(chart: Chart) -> AccountsPage {
    AccountsPage::new(accounts_layout(None), chart)
}

/// A step of a trail.
fn step(id: i64, name: &str) -> TrailStep {
    TrailStep {
        id: AccountId(id),
        name: name.to_owned(),
    }
}

/// The page of the account `id` called `name` at `place` under the section of `kind`: joint
/// and at zero under Assets and Liabilities, nothing inside it, neither built in nor archived.
fn view(id: i64, name: &str, place: &str, kind: Kind) -> AccountView {
    AccountView {
        as_of: the_day(),
        minor_digits: MinorDigits::TWO,
        id: AccountId(id),
        name: name.to_owned(),
        place: place.to_owned(),
        place_line: place.replace(':', " › "),
        kind,
        word: Word::of(kind),
        trail: Vec::new(),
        built_in: None,
        archived: false,
        owner: kind.allows_owner().then_some(Owner::Joint),
        balance: kind.allows_owner().then_some(Money::ZERO),
        opening_balance: None,
        inside: Vec::new(),
        can_hold: true,
    }
}

/// The fact of an opening balance of `minor` minor units on 2026-09-30.
fn opening_fact(minor: i64) -> Option<OpeningFact> {
    Some(OpeningFact::Entered {
        date: day("2026-09-30"),
        amount: Money::from_minor(minor),
    })
}

/// Savings: joint, 9,350.00 with two accounts inside it and 250.00 of its own, its opening
/// balance 250.00 on 2026-09-30.
fn savings() -> AccountView {
    AccountView {
        balance: Some(Money::from_minor(935_000)),
        opening_balance: opening_fact(25_000),
        inside: vec![
            row_line(13, "Emergency fund", 1, Some(150_000)),
            row_line(14, "Holiday fund", 1, Some(760_000)),
            other_line(1, 25_000),
        ],
        ..view(12, "Savings", "Assets:Savings", Kind::Asset)
    }
}

/// Savings with an archived Jar inside it beside the two others.
fn savings_with_an_archived_jar() -> AccountView {
    AccountView {
        balance: Some(Money::from_minor(935_000)),
        opening_balance: opening_fact(25_000),
        inside: vec![
            row_line(13, "Emergency fund", 1, Some(150_000)),
            row_line(14, "Holiday fund", 1, Some(760_000)),
            archived_line(18, "Jar", 1, Some(0)),
            other_line(1, 25_000),
        ],
        ..view(12, "Savings", "Assets:Savings", Kind::Asset)
    }
}

/// Holiday fund inside the joint Savings, Alex's, at zero: its place line names Alex after it.
fn holiday_fund() -> AccountView {
    AccountView {
        trail: vec![step(12, "Savings")],
        owner: Some(Owner::User(alex())),
        opening_balance: Some(OpeningFact::NoneYet),
        place_line: String::from("Assets › Savings › Holiday fund · Alex"),
        ..view(
            14,
            "Holiday fund",
            "Assets:Savings:Holiday fund",
            Kind::Asset,
        )
    }
}

/// Checking, Sam's, holding 2,480.15, all of it its opening balance on 2026-09-30.
fn checking() -> AccountView {
    AccountView {
        owner: Some(Owner::User(sam())),
        place_line: String::from("Assets › Checking · Sam"),
        balance: Some(Money::from_minor(248_015)),
        opening_balance: opening_fact(248_015),
        ..view(11, "Checking", "Assets:Checking", Kind::Asset)
    }
}

/// The category Groceries inside Food.
fn groceries() -> AccountView {
    AccountView {
        trail: vec![step(20, "Food")],
        ..view(21, "Groceries", "Expenses:Food:Groceries", Kind::Expense)
    }
}

/// Old savings at zero, archived or not.
fn old_savings(archived: bool) -> AccountView {
    AccountView {
        archived,
        can_hold: !archived,
        opening_balance: (!archived).then_some(OpeningFact::NoneYet),
        ..view(17, "Old savings", "Assets:Old savings", Kind::Asset)
    }
}

/// The archived category Old gym.
fn old_gym() -> AccountView {
    AccountView {
        archived: true,
        can_hold: false,
        ..view(27, "Old gym", "Expenses:Old gym", Kind::Expense)
    }
}

/// The built-in account `key`.
fn built_in(key: SystemKey) -> AccountView {
    let (id, place) = match key {
        SystemKey::OpeningBalances => (6, "Equity:Opening Balances"),
        SystemKey::ValuationChanges => (7, "Equity:Valuation Changes"),
        SystemKey::Uncategorized => (8, "Expenses:Uncategorized"),
        other => panic!("{other} is a section, which has no page"),
    };
    AccountView {
        built_in: Some(key),
        can_hold: false,
        ..view(id, key.name(), place, key.kind())
    }
}

/// The built-in Opening Balances.
fn opening_balances() -> AccountView {
    built_in(SystemKey::OpeningBalances)
}

/// The page of `view` with `message` at the top.
fn account_page(view: AccountView, message: Option<Message>) -> AccountPage {
    AccountPage::new(accounts_layout(message), view)
}

/// The confirmation of Archive (`archive`) or Unarchive of `view`, which can be done.
fn confirm_page(view: AccountView, archive: bool) -> AccountConfirmPage {
    AccountConfirmPage::new(accounts_layout(None), view, archive, None)
}

/// A place a pick list offers, every part of it joint or unowned: its line is the full place
/// without the section, an angle between the parts.
fn place(id: i64, full_name: &str) -> Place {
    let line = full_name
        .split_once(':')
        .map_or(full_name, |(_, below)| below)
        .replace(':', " › ");
    place_as(id, full_name, &line)
}

/// A place a pick list offers with `line` as the core writes it, its persons included
/// (`Savings › Holiday fund · Alex`).
fn place_as(id: i64, full_name: &str, line: &str) -> Place {
    Place {
        id: AccountId(id),
        full_name: full_name.to_owned(),
        line: line.to_owned(),
        archived: false,
    }
}

/// Cash, Alex's, as a pick list offers it.
fn cash_place() -> Place {
    place_as(10, "Assets:Cash", "Cash · Alex")
}

/// Checking, Sam's, as a pick list offers it.
fn checking_place() -> Place {
    place_as(11, "Assets:Checking", "Checking · Sam")
}

/// Holiday fund, Alex's, inside the joint Savings, as a pick list offers it.
fn holiday_fund_place() -> Place {
    place_as(
        14,
        "Assets:Savings:Holiday fund",
        "Savings › Holiday fund · Alex",
    )
}

/// The section of `kind` as the first choice of a pick list.
fn section_place(kind: Kind) -> Place {
    let id = match kind {
        Kind::Asset => 1,
        Kind::Liability => 2,
        Kind::Equity => 3,
        Kind::Income => 4,
        Kind::Expense => 5,
    };
    place(id, kind.root_name())
}

/// An owner a pick list offers.
fn owner_choice(id: i64, name: &str, deactivated: bool) -> OwnerChoice {
    OwnerChoice {
        id: UserId(id),
        display_name: name.to_owned(),
        deactivated,
    }
}

/// The owners of the household: Alex and Sam, by name.
fn household_owners() -> Vec<OwnerChoice> {
    vec![
        owner_choice(2, "Alex", false),
        owner_choice(1, "Sam", false),
    ]
}

/// The create form under Assets.
fn assets_form() -> NewForm {
    NewForm {
        kind: Kind::Asset,
        word: Word::Account,
        section: section_place(Kind::Asset),
        places: vec![
            cash_place(),
            checking_place(),
            place(12, "Assets:Savings"),
            place(13, "Assets:Savings:Emergency fund"),
            holiday_fund_place(),
        ],
        owners: Some(household_owners()),
    }
}

/// The create form under Expenses.
fn expenses_form() -> NewForm {
    NewForm {
        kind: Kind::Expense,
        word: Word::Category,
        section: section_place(Kind::Expense),
        places: vec![
            place(20, "Expenses:Food"),
            place(21, "Expenses:Food:Groceries"),
            place(22, "Expenses:Food:Restaurants"),
            place(23, "Expenses:Pet food"),
            place(24, "Expenses:Rent"),
        ],
        owners: None,
    }
}

/// The create form `form` holding `typed`, with `notice` at the top and `problems` under the
/// boxes, opened from the list.
fn new_page(
    form: NewForm,
    typed: AccountTyped,
    notice: Option<Message>,
    problems: AccountProblems,
) -> AccountNewPage {
    AccountNewPage::new(accounts_layout(notice), form, typed, problems, Vec::new())
}

/// The create form under Assets opened from Add sub-account on Savings' page.
fn new_page_inside_savings() -> AccountNewPage {
    AccountNewPage::new(
        accounts_layout(None),
        assets_form(),
        AccountTyped {
            inside: String::from("12"),
            ..AccountTyped::default()
        },
        AccountProblems::default(),
        vec![step(12, "Savings")],
    )
}

/// What a refusal of a new thing of `word` needs of it.
fn created(word: Word) -> Refused {
    Refused {
        word,
        name: None,
        action: Action::Created,
    }
}

/// What a refusal of `action` on the account named `name`, its own name, needs of it.
fn refused_on(name: &str, action: Action) -> Refused {
    Refused {
        word: Word::Account,
        name: Some(name.to_owned()),
        action,
    }
}

/// Why the core refuses the account name `typed`.
fn name_error(typed: &str) -> NameError {
    fold::checked_name(typed)
        .err()
        .unwrap_or_else(|| panic!("the core takes the name {typed:?}"))
}

/// The change form of the account `id` called `name` at `place` under the section of `kind`,
/// directly under the section, joint, offering no other place.
fn edit_form(id: i64, name: &str, place: &str, kind: Kind) -> EditForm {
    let section = section_place(kind);
    EditForm {
        id: AccountId(id),
        name: name.to_owned(),
        place: place.to_owned(),
        place_line: place.replace(':', " › "),
        kind,
        word: Word::of(kind),
        trail: Vec::new(),
        built_in: None,
        archived: false,
        places: Some(Vec::new()),
        owners: kind.allows_owner().then(household_owners),
        saved: AccountBoxes {
            name: name.to_owned(),
            parent: Some(section.id),
            owner: None,
        },
        parent_line: section.line.clone(),
        section,
    }
}

/// What a fresh change form of `form` holds: what is saved.
fn typed_from(form: &EditForm) -> AccountTyped {
    AccountTyped {
        name: form.saved.name.clone(),
        inside: form
            .saved
            .parent
            .map(|parent| parent.to_string())
            .unwrap_or_default(),
        owner: form
            .saved
            .owner
            .map(|owner| owner.to_string())
            .unwrap_or_default(),
    }
}

/// The change form of Savings, which can go directly under Assets, inside Cash or inside
/// Checking.
fn savings_form() -> EditForm {
    EditForm {
        places: Some(vec![cash_place(), checking_place()]),
        ..edit_form(12, "Savings", "Assets:Savings", Kind::Asset)
    }
}

/// The change form of Savings after another save renamed it Savings (joint).
fn savings_form_saved_now() -> EditForm {
    let mut form = EditForm {
        place: String::from("Assets:Savings (joint)"),
        place_line: String::from("Assets › Savings (joint)"),
        name: String::from("Savings (joint)"),
        ..savings_form()
    };
    form.saved.name = String::from("Savings (joint)");
    form
}

/// The change form of the category Groceries inside Food.
fn groceries_form() -> EditForm {
    let mut form = EditForm {
        trail: vec![step(20, "Food")],
        places: Some(vec![
            place(20, "Expenses:Food"),
            place(22, "Expenses:Food:Restaurants"),
            place(23, "Expenses:Pet food"),
            place(24, "Expenses:Rent"),
        ]),
        ..edit_form(21, "Groceries", "Expenses:Food:Groceries", Kind::Expense)
    };
    form.saved.parent = Some(AccountId(20));
    form.parent_line = String::from("Food");
    form
}

/// The change form of the built-in Opening Balances: the name alone.
fn opening_balances_form() -> EditForm {
    EditForm {
        built_in: Some(SystemKey::OpeningBalances),
        places: None,
        owners: None,
        ..edit_form(
            6,
            "Opening Balances",
            "Equity:Opening Balances",
            Kind::Equity,
        )
    }
}

/// The change form of Old savings: the name alone while it is archived.
fn old_savings_form(archived: bool) -> EditForm {
    let form = edit_form(17, "Old savings", "Assets:Old savings", Kind::Asset);
    if archived {
        EditForm {
            archived: true,
            places: None,
            owners: None,
            ..form
        }
    } else {
        form
    }
}

/// The change form `form` holding `typed`, with `notice` at the top and `problems` under the
/// boxes, sending back what is saved as what it showed.
fn edit_page(
    form: EditForm,
    typed: AccountTyped,
    notice: Option<Message>,
    problems: AccountProblems,
) -> AccountEditPage {
    let shown = shown_from_saved(&form.saved);
    AccountEditPage::new(accounts_layout(notice), form, typed, problems, shown)
}

/// The change form of Checking refused in two boxes: a name with a colon, and a place, Old
/// savings, archived meanwhile, which the list keeps marked, as it keeps Robin, deactivated
/// meanwhile, as the owner chosen.
fn edit_page_refused_in_two_boxes() -> AccountEditPage {
    let old_savings = Place {
        archived: true,
        ..place(17, "Assets:Old savings")
    };
    let form = EditForm {
        places: Some(vec![
            cash_place(),
            old_savings,
            place(12, "Assets:Savings"),
            place(13, "Assets:Savings:Emergency fund"),
            holiday_fund_place(),
        ]),
        owners: Some(vec![
            owner_choice(2, "Alex", false),
            owner_choice(3, "Robin", true),
            owner_choice(1, "Sam", false),
        ]),
        ..edit_form(11, "Checking", "Assets:Checking", Kind::Asset)
    };
    let typed = AccountTyped {
        name: String::from("Checking: joint"),
        inside: String::from("17"),
        owner: String::from("3"),
    };
    let problems = AccountProblems {
        name: AccountError::Name {
            refused: refused_on("Checking", Action::Renamed),
            error: name_error(&typed.name),
        }
        .line(),
        inside: AccountError::ParentArchived {
            refused: refused_on("Checking", Action::Moved),
            parent: String::from("Old savings"),
        }
        .line(),
        owner: None,
    };
    edit_page(
        form,
        typed,
        alert(
            Refusal::BoxesNeedAChange {
                not_done: NotDone::Saved,
                boxes: 2,
            }
            .to_string(),
        ),
        problems,
    )
}

/// The clash page of `form` for `clash`, the person having sent `typed`.
fn clash_page(form: EditForm, clash: Clash, typed: AccountTyped) -> AccountClashPage {
    AccountClashPage::new(
        accounts_layout(alert(clash.to_string())),
        form,
        clash,
        typed,
    )
}

/// The clash page of Savings: the person renamed it Savings (house) while another save renamed
/// it Savings (joint).
fn clash_on_the_name() -> AccountClashPage {
    let form = savings_form_saved_now();
    let clash = Clash {
        place: form.place.clone(),
        boxes: vec![BoxName::Name],
        changed: vec![BoxName::Name],
        saved: form.saved.clone(),
    };
    let typed = AccountTyped {
        name: String::from("Savings (house)"),
        inside: String::from("1"),
        owner: String::new(),
    };
    clash_page(form, clash, typed)
}

/// The clash page of Cash: the person moved it inside Checking and gave it to Sam while
/// another save put it inside Savings and gave it to Alex.
fn clash_page_on_place_and_owner() -> AccountClashPage {
    let mut form = EditForm {
        trail: vec![step(12, "Savings")],
        places: Some(vec![
            checking_place(),
            place(12, "Assets:Savings"),
            place(13, "Assets:Savings:Emergency fund"),
            holiday_fund_place(),
        ]),
        place_line: String::from("Assets › Savings › Cash · Alex"),
        ..edit_form(10, "Cash", "Assets:Savings:Cash", Kind::Asset)
    };
    form.saved.parent = Some(AccountId(12));
    form.saved.owner = Some(UserId(2));
    form.parent_line = String::from("Savings");
    let clash = Clash {
        place: form.place.clone(),
        boxes: vec![BoxName::Inside, BoxName::Owner],
        changed: vec![BoxName::Inside, BoxName::Owner],
        saved: form.saved.clone(),
    };
    let typed = AccountTyped {
        name: String::from("Cash"),
        inside: String::from("11"),
        owner: String::from("1"),
    };
    clash_page(form, clash, typed)
}

/// The list as text: right after a set-up with the starter accounts; a household's, with the
/// owners' pills, a figure on every account under Assets and Liabilities, the sections' totals
/// and the Other line of Savings; the same with the archived accounts shown in their places;
/// a book with no accounts under Assets, Liabilities and Income; a book whose accounts there
/// are all archived. Then the home page of such a book, whose link leads to this list. The
/// list marks Accounts in a phone's bar and in a computer's rail, and only Accounts.
///
/// Proves: Decisions 129 to 131 with P8: the list's text with the starter accounts, a household with an Other line, archived shown, no accounts and all archived; decision 277: the shell marks Accounts on both devices.
#[test]
fn the_accounts_list_in_each_state() {
    insta::assert_snapshot!(
        "accounts_1_starter_accounts",
        rendered(&accounts_page(starter_chart()))
    );
    insta::assert_snapshot!(
        "accounts_2_household",
        rendered(&accounts_page(household_chart(false)))
    );
    insta::assert_snapshot!(
        "accounts_3_archived_shown",
        rendered(&accounts_page(household_chart(true)))
    );
    insta::assert_snapshot!(
        "accounts_4_no_accounts",
        rendered(&accounts_page(declined_chart()))
    );
    insta::assert_snapshot!(
        "accounts_5_all_archived",
        rendered(&accounts_page(all_archived_chart()))
    );
    let mut all_archived = home_page(None, None);
    all_archived.home.all_archived = true;
    insta::assert_snapshot!("home_7_all_archived", rendered(&all_archived));

    let html = html_of(&accounts_page(starter_chart()));
    for (copy, open, close) in [
        ("a computer's rail", r#"<nav class="rail""#, "</nav>"),
        ("a phone's bar", r#"<nav class="tabs on-phone""#, "</nav>"),
    ] {
        let marked: Vec<Option<String>> = rooms_in(&html, open, close)
            .into_iter()
            .filter(|(_, inner)| inner.contains(r#"aria-current="page""#))
            .map(|(class, _)| class)
            .collect();
        assert_eq!(
            marked,
            [Some(String::from("accounts"))],
            "the rooms {copy} marks as in view on the list"
        );
    }
}

/// The create pages as text: "What do you want to add?" with its four choices; the form
/// under Assets with Owner and the one under Expenses without it; the form under Expenses
/// refused for a colon in the name, and the one under Assets refused for a name Assets holds
/// already, each keeping what was typed, with the line at the top and the problem under its
/// box; and the form opened from Add sub-account on Savings' page, Savings chosen, its trail
/// through Savings and its way back to Savings. In the HTML, a deactivated person kept in the
/// list under Owner is marked (deactivated).
///
/// Proves: Decision 132 with P10: What do you want to add, the forms under Assets and Expenses, one opened inside Savings with its trail and way back, and the refused forms with their problems under the boxes.
#[test]
fn the_create_pages_in_each_state() {
    insta::assert_snapshot!(
        "account_new_1_what",
        rendered(&NewWhatPage::new(accounts_layout(None)))
    );
    insta::assert_snapshot!(
        "account_new_2_form_assets",
        rendered(&new_page(
            assets_form(),
            AccountTyped::default(),
            None,
            AccountProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "account_new_3_form_expenses",
        rendered(&new_page(
            expenses_form(),
            AccountTyped::default(),
            None,
            AccountProblems::default()
        ))
    );
    let typed = AccountTyped {
        name: String::from("Bills: Hydro"),
        ..AccountTyped::default()
    };
    let problems = AccountProblems {
        name: AccountError::Name {
            refused: created(Word::Category),
            error: name_error(&typed.name),
        }
        .line(),
        ..AccountProblems::default()
    };
    let notice = alert(Refusal::BoxesNeedAChange {
        not_done: NotDone::Created,
        boxes: 1,
    });
    insta::assert_snapshot!(
        "account_new_4_refused",
        rendered(&new_page(expenses_form(), typed, notice, problems))
    );
    let typed = AccountTyped {
        name: String::from("checking"),
        inside: String::new(),
        owner: String::from("1"),
    };
    let problems = AccountProblems {
        name: AccountError::NameTaken {
            refused: created(Word::Account),
            holder: String::from("Assets"),
            name: String::from("Checking · Sam"),
            archived: false,
            capitals: true,
            offers: Offers::NameOrOwner,
        }
        .line(),
        ..AccountProblems::default()
    };
    let notice = alert(Refusal::BoxesNeedAChange {
        not_done: NotDone::Created,
        boxes: 1,
    });
    insta::assert_snapshot!(
        "account_new_5_name_taken",
        rendered(&new_page(assets_form(), typed, notice, problems))
    );
    insta::assert_snapshot!("account_new_6_inside", rendered(&new_page_inside_savings()));
    let with_robin = NewForm {
        owners: Some(vec![
            owner_choice(2, "Alex", false),
            owner_choice(3, "Robin", true),
            owner_choice(1, "Sam", false),
        ]),
        ..assets_form()
    };
    let html = html_of(&new_page(
        with_robin,
        AccountTyped {
            owner: String::from("3"),
            ..AccountTyped::default()
        },
        None,
        AccountProblems::default(),
    ));
    assert!(
        html.contains("Robin (deactivated)") && !html.contains("Alex (deactivated)"),
        "the create form's list under Owner does not mark the deactivated person:\n{html}"
    );
}

/// An account's page as text: Savings with what is inside it and its Other line; Holiday fund,
/// Alex's, right after it was created; the category Groceries, with no owner and no figure;
/// the three built-in accounts, each with its sentence and Change name alone; Old savings
/// archived, with Unarchive and Change name, and the same with the one-time line of its
/// archive, and unarchived again with its own; Savings changed, with its line; Savings with an
/// archived account inside it, marked; and the archived category Old gym. In the HTML, Old
/// savings' Archive and, archived, its Unarchive lead to their confirmations; Savings' Add
/// sub-account opens the create form inside Savings, an account that can hold nothing more offers
/// none, and a category with something inside heads it Sub-categories; every account page has at
/// most one main button, and every one but the list a trail whose first step, Accounts, is a link.
///
/// Proves: Decisions 133, 135 and 137 with P4, P8 and P9: an account's and a category's page, the three built-in ones, archived ones with Change name, an archived one inside, each message.
#[test]
fn an_accounts_page_in_each_state() {
    insta::assert_snapshot!("account_1_page", rendered(&account_page(savings(), None)));
    insta::assert_snapshot!(
        "account_2_created",
        rendered(&account_page(
            holiday_fund(),
            status(Notice::AccountCreated {
                name: String::from("Holiday fund")
            })
        ))
    );
    insta::assert_snapshot!(
        "account_3_category",
        rendered(&account_page(groceries(), None))
    );
    insta::assert_snapshot!(
        "account_4_built_in",
        rendered(&account_page(opening_balances(), None))
    );
    insta::assert_snapshot!(
        "account_5_archived",
        rendered(&account_page(old_savings(true), None))
    );
    insta::assert_snapshot!(
        "account_9_changed",
        rendered(&account_page(
            savings(),
            status(Notice::AccountChanged {
                name: String::from("Savings")
            })
        ))
    );
    insta::assert_snapshot!(
        "account_10_archived_now",
        rendered(&account_page(
            old_savings(true),
            status(Notice::AccountArchived {
                name: String::from("Old savings")
            })
        ))
    );
    insta::assert_snapshot!(
        "account_11_unarchived_now",
        rendered(&account_page(
            old_savings(false),
            status(Notice::AccountUnarchived {
                name: String::from("Old savings")
            })
        ))
    );
    insta::assert_snapshot!(
        "account_12_inside_archived",
        rendered(&account_page(savings_with_an_archived_jar(), None))
    );
    insta::assert_snapshot!(
        "account_13_valuation_changes",
        rendered(&account_page(built_in(SystemKey::ValuationChanges), None))
    );
    insta::assert_snapshot!(
        "account_14_uncategorized",
        rendered(&account_page(built_in(SystemKey::Uncategorized), None))
    );
    insta::assert_snapshot!(
        "account_15_archived_category",
        rendered(&account_page(old_gym(), None))
    );

    for (archived, expected) in [
        (
            false,
            r#"<a class="button outline" href="/accounts/{id}/archive">Archive</a>"#,
        ),
        (
            true,
            r#"<a class="button" href="/accounts/{id}/unarchive">Unarchive</a>"#,
        ),
    ] {
        let view = old_savings(archived);
        let expected = expected.replace("{id}", &view.id.to_string());
        let html = html_of(&account_page(view, None));
        assert!(
            html.contains(&expected),
            "the account's page does not lead to its confirmation, archived {archived}:\n{html}"
        );
    }

    let html = html_of(&account_page(savings(), None));
    assert!(
        html.contains(r#"href="/accounts/new?under=assets&amp;inside=12">Add sub-account</a>"#),
        "Add sub-account on Savings' page does not open the create form inside Savings:\n{html}"
    );
    let deepest = AccountView {
        can_hold: false,
        ..savings()
    };
    let html = html_of(&account_page(deepest, None));
    assert!(
        !html.contains("Add sub-account") && html.contains(">Archive</a>"),
        "an account that can hold nothing more still offers Add sub-account:\n{html}"
    );
    let food = AccountView {
        inside: vec![row_line(21, "Groceries", 1, None)],
        ..view(20, "Food", "Expenses:Food", Kind::Expense)
    };
    let text = rendered(&account_page(food, None));
    assert!(
        text.contains("Sub-categories") && !text.contains("Sub-accounts"),
        "a category's page does not head what is inside it Sub-categories:\n{text}"
    );

    for (page, html) in every_account_page() {
        assert!(
            main_buttons(&html) <= 1,
            "{page} has more than one main button:\n{html}"
        );
        if !page.starts_with("the list") {
            assert!(
                html.contains(r#"<nav class="trail" aria-label="Trail"><ol><li><a href="/accounts">Accounts</a></li>"#),
                "the trail of {page} does not begin with a link to Accounts:\n{html}"
            );
        }
    }
}

/// How many main (yellow) buttons the page's main content holds: a link styled as a button
/// without `outline`, and a button without `outline`.
fn main_buttons(html: &str) -> usize {
    let main = html.find("<main").map_or(html, |at| &html[at..]);
    main.split('<')
        .skip(1)
        .filter(|chunk| {
            let tag = chunk.split('>').next().unwrap_or_default();
            (tag.starts_with("a ") && tag.contains(r#"class="button""#))
                || (tag.starts_with("button") && !tag.contains("outline"))
        })
        .count()
}

/// The change form as text: Savings with Name, Inside and Owner and the help line under
/// Inside; the category Groceries with Name and Inside; the built-in Opening Balances and the
/// archived Old savings, each headed Change name with the name alone; Savings refused for a
/// name too long, what was typed kept; Checking refused in two boxes at once, the place and the
/// owner the lists no longer offer kept and marked; and the clash page on the name alone and
/// on the place and the owner, with what is saved in the clashing boxes only and the person's
/// own boxes as typed. The hint under Inside on a change form of each section, Equity's the first
/// sentence alone; the clash page's Cancel leading to the account's page; the clash page of an
/// account archived while its full form was open headed Change account.
///
/// Proves: Decision 134 with P2 to P5: the change form of an account, a category, a built-in and an archived account, refused in one and in two boxes with kept choices marked, and the clash page on one and two boxes.
#[test]
fn the_change_form_in_each_state() {
    insta::assert_snapshot!(
        "account_edit_1_form",
        rendered(&edit_page(
            savings_form(),
            typed_from(&savings_form()),
            None,
            AccountProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "account_edit_2_category",
        rendered(&edit_page(
            groceries_form(),
            typed_from(&groceries_form()),
            None,
            AccountProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "account_edit_3_built_in",
        rendered(&edit_page(
            opening_balances_form(),
            typed_from(&opening_balances_form()),
            None,
            AccountProblems::default()
        ))
    );
    let typed = AccountTyped {
        name: String::from(
            "Savings for the roof, the car, the garden and the summer holidays, 2027",
        ),
        ..typed_from(&savings_form())
    };
    let problems = AccountProblems {
        name: AccountError::Name {
            refused: refused_on("Savings", Action::Renamed),
            error: name_error(&typed.name),
        }
        .line(),
        ..AccountProblems::default()
    };
    let notice = alert(Refusal::BoxesNeedAChange {
        not_done: NotDone::Saved,
        boxes: 1,
    });
    insta::assert_snapshot!(
        "account_edit_4_refused",
        rendered(&edit_page(savings_form(), typed, notice, problems))
    );
    insta::assert_snapshot!("account_edit_5_clash", rendered(&clash_on_the_name()));
    insta::assert_snapshot!(
        "account_edit_6_refused_two_boxes",
        rendered(&edit_page_refused_in_two_boxes())
    );
    insta::assert_snapshot!(
        "account_edit_7_clash_two_boxes",
        rendered(&clash_page_on_place_and_owner())
    );
    insta::assert_snapshot!(
        "account_edit_8_archived",
        rendered(&edit_page(
            old_savings_form(true),
            typed_from(&old_savings_form(true)),
            None,
            AccountProblems::default()
        ))
    );
    for (form, hint) in [
        (
            edit_form(12, "Savings", "Assets:Savings", Kind::Asset),
            "It stays under Assets. To have it under Liabilities, make a new one there and archive this one.",
        ),
        (
            edit_form(30, "Loan", "Liabilities:Loan", Kind::Liability),
            "It stays under Liabilities. To have it under Assets, make a new one there and archive this one.",
        ),
        (
            edit_form(31, "Reserve", "Equity:Reserve", Kind::Equity),
            "It stays under Equity.",
        ),
        (
            edit_form(32, "Tips", "Income:Tips", Kind::Income),
            "It stays under Income. To have it under Expenses, make a new one there and archive this one.",
        ),
        (
            edit_form(33, "Rent", "Expenses:Rent", Kind::Expense),
            "It stays under Expenses. To have it under Income, make a new one there and archive this one.",
        ),
    ] {
        let kind = form.kind;
        let typed = typed_from(&form);
        let text = rendered(&edit_page(form, typed, None, AccountProblems::default()));
        let hints: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("It stays under"))
            .collect();
        assert!(
            hints.len() == 1 && hints.iter().all(|line| line.trim_end().ends_with(hint)),
            "the one hint under Inside on a change form under {kind:?} is not {hint:?}:\n{text}"
        );
    }
    let html = html_of(&clash_on_the_name());
    assert!(
        html.contains(r#"<a class="button outline" href="/accounts/12">Cancel</a>"#),
        "Cancel on the clash page does not lead to the account's page:\n{html}"
    );
    let archived_meanwhile = clash_page(
        EditForm {
            archived: true,
            ..savings_form()
        },
        Clash {
            place: String::from("Assets:Savings"),
            boxes: vec![BoxName::Name],
            changed: vec![BoxName::Name],
            saved: savings_form().saved,
        },
        AccountTyped {
            name: String::from("Savings (house)"),
            ..typed_from(&savings_form())
        },
    );
    let text = rendered(&archived_meanwhile);
    assert!(
        text.contains("Change account") && !text.contains("Change name"),
        "the clash page of an account archived while its full form was open is not headed Change account:\n{text}"
    );
}

/// The confirmations as text: Archive of Old savings and Unarchive of the archived Old
/// savings, each with its trail ending in Archive or Unarchive, its question, its place, its
/// sentence and its two buttons; in the HTML the main button comes first, before Cancel.
///
/// Proves: Decision 135 with P10: the confirmation pages of Archive and Unarchive with their trail, sentence and two buttons, the main button first in the HTML.
#[test]
fn the_confirmations_of_archive_and_unarchive() {
    insta::assert_snapshot!(
        "account_archive_1_confirm",
        rendered(&confirm_page(old_savings(false), true))
    );
    insta::assert_snapshot!(
        "account_unarchive_1_confirm",
        rendered(&confirm_page(old_savings(true), false))
    );
    for (page, html, main, back) in [
        (
            "the confirmation of Archive",
            html_of(&confirm_page(old_savings(false), true)),
            r#"<button type="submit">Archive</button>"#,
            ">Cancel</a>",
        ),
        (
            "the confirmation of Unarchive",
            html_of(&confirm_page(old_savings(true), false)),
            r#"<button type="submit">Unarchive</button>"#,
            ">Cancel</a>",
        ),
    ] {
        let main_at = html.find(main);
        let back_at = html.find(back);
        assert!(
            main_at.is_some() && back_at.is_some() && main_at < back_at,
            "the main button does not come first on {page}:\n{html}"
        );
        assert_eq!(
            html.matches(r#"<form class="bare" method="post""#).count(),
            1,
            "the forms that act on {page}"
        );
    }
}

/// The boxes of the account forms, by name.
const ACCOUNT_BOXES: [&str; 3] = ["name", "inside", "owner"];

/// The create form under Assets and the change form of Savings, with a problem under no box,
/// under each box alone, under Name and Inside at once and under every box: `aria-invalid`
/// marks exactly the boxes with a problem, and each box stands in its field wrapper with its
/// label, the box, the help line under Inside on the change form and its problem line. The
/// name-only form of a built-in account marks its one box; the clash page marks none and shows
/// no help line under Inside (words.md section 6).
///
/// Proves: Decisions 123 and 132 with P3: on the account forms each box stands in its field wrapper and aria-invalid marks exactly the boxes with a problem, two at once included.
#[test]
fn the_account_forms_mark_exactly_the_boxes_with_a_problem() {
    let problem = || Some(String::from("This box has a problem."));
    let cases = [
        ("no problem", AccountProblems::default(), Vec::new()),
        (
            "a problem under the name alone",
            AccountProblems {
                name: problem(),
                ..AccountProblems::default()
            },
            vec!["name"],
        ),
        (
            "a problem under Inside alone",
            AccountProblems {
                inside: problem(),
                ..AccountProblems::default()
            },
            vec!["inside"],
        ),
        (
            "a problem under Owner alone",
            AccountProblems {
                owner: problem(),
                ..AccountProblems::default()
            },
            vec!["owner"],
        ),
        (
            "problems under the name and Inside",
            AccountProblems {
                name: problem(),
                inside: problem(),
                owner: None,
            },
            vec!["name", "inside"],
        ),
        (
            "a problem under every box",
            AccountProblems {
                name: problem(),
                inside: problem(),
                owner: problem(),
            },
            ACCOUNT_BOXES.to_vec(),
        ),
    ];
    for (state, problems, expected) in cases {
        let html = html_of(&new_page(
            assets_form(),
            AccountTyped::default(),
            alert(Refusal::BoxesNeedAChange {
                not_done: NotDone::Created,
                boxes: 1,
            }),
            problems.clone(),
        ));
        assert_eq!(
            marked_invalid(&html, &ACCOUNT_BOXES),
            expected,
            "aria-invalid is not on exactly the boxes with a problem: the create form with {state}"
        );
        assert_fields(
            &html,
            &format!("the create form with {state}"),
            &[
                ("name", false, problems.name.is_some()),
                ("inside", false, problems.inside.is_some()),
                ("owner", false, problems.owner.is_some()),
            ],
        );
        let html = html_of(&edit_page(
            savings_form(),
            typed_from(&savings_form()),
            alert(Refusal::BoxesNeedAChange {
                not_done: NotDone::Saved,
                boxes: 1,
            }),
            problems.clone(),
        ));
        assert_eq!(
            marked_invalid(&html, &ACCOUNT_BOXES),
            expected,
            "aria-invalid is not on exactly the boxes with a problem: the change form with {state}"
        );
        assert_fields(
            &html,
            &format!("the change form with {state}"),
            &[
                ("name", false, problems.name.is_some()),
                ("inside", true, problems.inside.is_some()),
                ("owner", false, problems.owner.is_some()),
            ],
        );
    }
    let html = html_of(&edit_page(
        opening_balances_form(),
        typed_from(&opening_balances_form()),
        None,
        AccountProblems {
            name: problem(),
            ..AccountProblems::default()
        },
    ));
    assert_eq!(
        marked_invalid(&html, &["name"]),
        ["name"],
        "aria-invalid is not on exactly the boxes with a problem: the name-only form"
    );
    assert!(
        !html.contains(r#"name="inside""#) && !html.contains(r#"name="owner""#),
        "the name-only form holds another box:\n{html}"
    );
    assert_fields(&html, "the name-only form", &[("name", false, true)]);
    let html = html_of(&clash_page_on_place_and_owner());
    assert_eq!(
        marked_invalid(&html, &ACCOUNT_BOXES),
        Vec::<&str>::new(),
        "aria-invalid is not on exactly the boxes with a problem: the clash page"
    );
    assert_fields(
        &html,
        "the clash page",
        &[
            ("name", false, false),
            ("inside", false, false),
            ("owner", false, false),
        ],
    );
}

/// Every account page in its states, by name, as HTML.
fn every_account_page() -> Vec<(&'static str, String)> {
    vec![
        ("the list", html_of(&accounts_page(household_chart(true)))),
        (
            "the list with no accounts",
            html_of(&accounts_page(declined_chart())),
        ),
        (
            "the page What do you want to add?",
            html_of(&NewWhatPage::new(accounts_layout(None))),
        ),
        (
            "the create form",
            html_of(&new_page(
                assets_form(),
                AccountTyped::default(),
                None,
                AccountProblems::default(),
            )),
        ),
        (
            "the create form opened inside Savings",
            html_of(&new_page_inside_savings()),
        ),
        (
            "an account's page",
            html_of(&account_page(
                savings(),
                status(Notice::AccountChanged {
                    name: String::from("Savings"),
                }),
            )),
        ),
        (
            "a category's page",
            html_of(&account_page(groceries(), None)),
        ),
        (
            "a built-in account's page",
            html_of(&account_page(opening_balances(), None)),
        ),
        (
            "an archived account's page",
            html_of(&account_page(old_savings(true), None)),
        ),
        (
            "the change form",
            html_of(&edit_page(
                savings_form(),
                typed_from(&savings_form()),
                None,
                AccountProblems::default(),
            )),
        ),
        (
            "the change form refused in two boxes",
            html_of(&edit_page_refused_in_two_boxes()),
        ),
        (
            "the name-only form",
            html_of(&edit_page(
                old_savings_form(true),
                typed_from(&old_savings_form(true)),
                None,
                AccountProblems::default(),
            )),
        ),
        ("the clash page", html_of(&clash_page_on_place_and_owner())),
        (
            "the confirmation of Archive",
            html_of(&confirm_page(old_savings(false), true)),
        ),
        (
            "the confirmation of Unarchive",
            html_of(&confirm_page(old_savings(true), false)),
        ),
        (
            "the confirmation of Archive of a category",
            html_of(&confirm_page(groceries(), true)),
        ),
        (
            "the archive page of an account that holds something",
            html_of(&not_yet_page(
                checking(),
                true,
                &balance_not_zero(Kind::Asset, 248_015),
            )),
        ),
        (
            "the archive page of an account with a sub-account not archived",
            html_of(&not_yet_page(
                savings(),
                true,
                &emergency_fund_not_archived(),
            )),
        ),
        (
            "the unarchive page of an account inside an archived one",
            html_of(&not_yet_page(jar(), false, &old_savings_archived())),
        ),
        (
            "the create form refused in three boxes",
            html_of(&new_page_refused_in_three_boxes()),
        ),
        (
            "the create form refused for a name an archived account has",
            html_of(&new_page_name_taken_archived()),
        ),
        (
            "the change form refused for a name the new place has",
            html_of(&edit_page_name_taken_moved()),
        ),
        (
            "the create form whose pick list names persons",
            html_of(&new_page_with_persons()),
        ),
        (
            "the list with one name for three owners",
            html_of(&accounts_page(one_name_for_three_owners_chart())),
        ),
        (
            "the change form refused under Owner for a name in use",
            html_of(&edit_page_name_taken_owner()),
        ),
        (
            "the create form with two people of one display name",
            html_of(&new_page_two_people_of_one_name()),
        ),
        ("the clash page on the name", html_of(&clash_on_the_name())),
    ]
}

/// Jar inside the archived Old savings, archived itself.
fn jar() -> AccountView {
    AccountView {
        trail: vec![step(17, "Old savings")],
        archived: true,
        can_hold: false,
        ..view(18, "Jar", "Assets:Old savings:Jar", Kind::Asset)
    }
}

/// The Travel card in credit by 30.00.
fn travel_card_in_credit() -> AccountView {
    AccountView {
        balance: Some(Money::from_minor(-3_000)),
        opening_balance: opening_fact(-3_000),
        ..travel_card()
    }
}

/// The core's refusal of an archive under `kind` for own entries that sum to `minor` minor
/// units in natural sign, in a book with two minor digits.
fn balance_not_zero(kind: Kind, minor: i64) -> AccountError {
    AccountError::BalanceNotZero {
        kind,
        balance: Money::from_minor(minor),
        digits: MinorDigits::TWO,
    }
}

/// The core's refusal of an archive of Savings while Sam's Emergency fund inside it is not
/// archived, named with its person.
fn emergency_fund_not_archived() -> AccountError {
    AccountError::ChildrenNotArchived {
        child: String::from("Emergency fund · Sam"),
    }
}

/// The core's refusal of an unarchive of Jar while Old savings, which holds it, is archived.
fn old_savings_archived() -> AccountError {
    AccountError::ParentArchivedUnarchiveFirst {
        parent: String::from("Old savings"),
    }
}

/// The archive (`archive`) or unarchive page of `view` that looks first and finds `refusal`:
/// Not yet. and the refusal's line, with the one button Back.
fn not_yet_page(view: AccountView, archive: bool, refusal: &AccountError) -> AccountConfirmPage {
    AccountConfirmPage::new(accounts_layout(None), view, archive, refusal.line())
}

/// The create form under Assets refused in its three boxes at once: no name, the archived Old
/// savings picked under Inside (the list keeps it, marked), and an owner the list does not
/// offer.
fn new_page_refused_in_three_boxes() -> AccountNewPage {
    let old_savings = Place {
        archived: true,
        ..place(17, "Assets:Old savings")
    };
    let form = NewForm {
        places: vec![
            cash_place(),
            checking_place(),
            old_savings,
            place(12, "Assets:Savings"),
            place(13, "Assets:Savings:Emergency fund"),
            holiday_fund_place(),
        ],
        ..assets_form()
    };
    let typed = AccountTyped {
        name: String::new(),
        inside: String::from("17"),
        owner: String::from("9"),
    };
    let problems = AccountProblems {
        name: AccountError::Name {
            refused: created(Word::Account),
            error: name_error(&typed.name),
        }
        .line(),
        inside: AccountError::ParentArchived {
            refused: created(Word::Account),
            parent: String::from("Old savings"),
        }
        .line(),
        owner: AccountError::OwnerNotListed {
            refused: created(Word::Account),
        }
        .line(),
    };
    new_page(
        form,
        typed,
        alert(Refusal::BoxesNeedAChange {
            not_done: NotDone::Created,
            boxes: 3,
        }),
        problems,
    )
}

/// The create form under Assets refused for the name Old savings, which an archived account
/// directly under Assets has.
fn new_page_name_taken_archived() -> AccountNewPage {
    let typed = AccountTyped {
        name: String::from("Old savings"),
        inside: String::from("1"),
        owner: String::new(),
    };
    let problems = AccountProblems {
        name: AccountError::NameTaken {
            refused: created(Word::Account),
            holder: String::from("Assets"),
            name: String::from("Old savings"),
            archived: true,
            capitals: false,
            offers: Offers::NameOrOwner,
        }
        .line(),
        ..AccountProblems::default()
    };
    new_page(
        assets_form(),
        typed,
        alert(Refusal::BoxesNeedAChange {
            not_done: NotDone::Created,
            boxes: 1,
        }),
        problems,
    )
}

/// The change form of a Holiday fund of Alex's directly under Assets, refused when it is moved
/// inside Savings, where Alex has a Holiday fund already.
fn edit_page_name_taken_moved() -> AccountEditPage {
    let mut form = EditForm {
        place_line: String::from("Assets › Holiday fund · Alex"),
        places: Some(vec![
            cash_place(),
            checking_place(),
            place(12, "Assets:Savings"),
            place(13, "Assets:Savings:Emergency fund"),
            holiday_fund_place(),
        ]),
        ..edit_form(19, "Holiday fund", "Assets:Holiday fund", Kind::Asset)
    };
    form.saved.owner = Some(UserId(2));
    let typed = AccountTyped {
        inside: String::from("12"),
        ..typed_from(&form)
    };
    let problems = AccountProblems {
        name: AccountError::NameTaken {
            refused: refused_on("Holiday fund", Action::Moved),
            holder: String::from("Savings"),
            name: String::from("Holiday fund · Alex"),
            archived: false,
            capitals: false,
            offers: Offers::NamePlaceOrOwner,
        }
        .line(),
        ..AccountProblems::default()
    };
    edit_page(
        form,
        typed,
        alert(Refusal::BoxesNeedAChange {
            not_done: NotDone::Saved,
            boxes: 1,
        }),
        problems,
    )
}

/// A list with three accounts named Chequing directly under Assets, in the order the core hands
/// them: the household's, Alex's and Sam's.
fn one_name_for_three_owners_chart() -> Chart {
    chart_of(
        true,
        false,
        0,
        [
            chart_section(
                Kind::Asset,
                1,
                Some(1_347_015),
                vec![
                    row_line(11, "Chequing", 1, Some(248_015)),
                    owned_line(61, "Chequing", Some(64_000), alex()),
                    owned_line(60, "Chequing", Some(135_000), sam()),
                    row_line(12, "Savings", 1, Some(900_000)),
                ],
                false,
            ),
            chart_section(
                Kind::Liability,
                2,
                Some(120_480),
                vec![owned_line(15, "Credit Card", Some(120_480), sam())],
                false,
            ),
            chart_section(
                Kind::Income,
                4,
                None,
                vec![row_line(26, "Salary", 1, None)],
                false,
            ),
            chart_section(
                Kind::Expense,
                5,
                None,
                vec![
                    row_line(21, "Groceries", 1, None),
                    built_in_line(8, "Uncategorized"),
                ],
                false,
            ),
        ],
    )
}

/// The change form of the household's Chequing, refused when it is given to Sam, who has a
/// Chequing directly under Assets already: the owner is the one box the save changes.
fn edit_page_name_taken_owner() -> AccountEditPage {
    let form = EditForm {
        places: Some(vec![
            place_as(61, "Assets:Chequing · alex", "Chequing · Alex"),
            place_as(60, "Assets:Chequing · sam", "Chequing · Sam"),
            place(12, "Assets:Savings"),
        ]),
        ..edit_form(11, "Chequing", "Assets:Chequing", Kind::Asset)
    };
    let typed = AccountTyped {
        owner: String::from("1"),
        ..typed_from(&form)
    };
    let problems = AccountProblems {
        owner: AccountError::NameTaken {
            refused: refused_on("Chequing", Action::Changed),
            holder: String::from("Assets"),
            name: String::from("Chequing · Sam"),
            archived: false,
            capitals: false,
            offers: Offers::OwnerOrName,
        }
        .line(),
        ..AccountProblems::default()
    };
    edit_page(form, typed, counted(NotDone::Saved, 1), problems)
}

/// The create form under Assets in a book with two people displayed as Sam, sam and samuel, each
/// with a Chequing there, and Alex, whose display name nobody shares.
fn new_page_two_people_of_one_name() -> AccountNewPage {
    let form = NewForm {
        places: vec![
            place_as(60, "Assets:Chequing · sam", "Chequing · Sam (sam)"),
            place_as(62, "Assets:Chequing · samuel", "Chequing · Sam (samuel)"),
            place(12, "Assets:Savings"),
        ],
        owners: Some(vec![
            owner_choice(2, "Alex", false),
            owner_choice(1, "Sam (sam)", false),
            owner_choice(3, "Sam (samuel)", false),
        ]),
        ..assets_form()
    };
    new_page(
        form,
        AccountTyped::default(),
        None,
        AccountProblems::default(),
    )
}

/// The create form under Assets in the made-up household of words.md: the joint Chequing and
/// Savings, Sam's Emergency fund and the joint Holiday fund inside Savings, Alex's Wallet with
/// Alex's Coins and the joint Trip kitty inside it, each line as the core writes it.
fn new_page_with_persons() -> AccountNewPage {
    let form = NewForm {
        places: vec![
            place(11, "Assets:Chequing"),
            place(12, "Assets:Savings"),
            place_as(
                13,
                "Assets:Savings:Emergency fund",
                "Savings › Emergency fund · Sam",
            ),
            place(14, "Assets:Savings:Holiday fund"),
            place_as(50, "Assets:Wallet", "Wallet · Alex"),
            place_as(51, "Assets:Wallet:Coins", "Wallet · Alex › Coins"),
            place_as(
                52,
                "Assets:Wallet:Trip kitty",
                "Wallet · Alex › Trip kitty · Joint",
            ),
        ],
        ..assets_form()
    };
    new_page(
        form,
        AccountTyped::default(),
        None,
        AccountProblems::default(),
    )
}

/// The opening-balance form of `account` refused in both boxes: a day after today and a minus
/// typed with the tick set.
fn opening_page_refused_in_both_boxes(account: OpeningAccount) -> OpeningBalancePage {
    opening_page(
        account,
        alert(Refusal::BoxesNeedAChange {
            not_done: NotDone::Saved,
            boxes: 2,
        }),
        None,
        opening_typed("2026-11-17", "-1,204.80", true),
        OpeningProblems {
            date: problem(OpeningBoxRefusal::DateAfterToday {
                today: opening_today(),
            }),
            amount: problem(OpeningBoxRefusal::TwoSigns),
        },
    )
}

/// The lines of a page text that stand under a box, as the text writes them (`  ! ...`).
fn box_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| line.starts_with("  ! "))
        .collect()
}

/// The texts of the yellow (main) buttons in the page's main content, in order: a link styled
/// as a button without `outline`, and a button without `outline`.
fn yellow_buttons(html: &str) -> Vec<String> {
    let main = html.find("<main").map_or(html, |at| &html[at..]);
    main.split('<')
        .skip(1)
        .filter_map(|chunk| {
            let (tag, rest) = chunk.split_once('>')?;
            let yellow = (tag.starts_with("a ") && tag.contains(r#"class="button""#))
                || (tag.starts_with("button") && !tag.contains("outline"));
            yellow.then(|| plain(rest))
        })
        .collect()
}

/// The texts of the outlined links styled as buttons in the page's main content, in order.
fn outlined_buttons(html: &str) -> Vec<String> {
    let main = html.find("<main").map_or(html, |at| &html[at..]);
    main.split('<')
        .skip(1)
        .filter_map(|chunk| {
            let (tag, rest) = chunk.split_once('>')?;
            let outlined =
                tag.starts_with("a ") && has_class(tag, "button") && has_class(tag, "outline");
            outlined.then(|| plain(rest))
        })
        .collect()
}

/// Every account page in every state above carries no htmx attribute, no inline script, no
/// inline style and no event handler: every script is an empty element with a source, and no
/// start tag has an attribute that begins `hx-`, `style` or `on`.
///
/// Proves: Decision 116 and web rule 3 with P12: no account page in any state carries an htmx attribute, an inline script or an inline style.
#[test]
fn the_account_pages_carry_no_htmx_attribute_and_no_inline_code() {
    for (page, html) in every_account_page() {
        assert!(
            !html.contains("<style"),
            "{page} carries a style element:\n{html}"
        );
        for (at, _) in html.match_indices("<script") {
            let rest = &html[at..];
            let tag_end = rest.find('>').map_or(rest.len(), |index| index + 1);
            assert!(
                rest[..tag_end].contains(" src=") && rest[tag_end..].starts_with("</script>"),
                "{page} carries an inline script:\n{html}"
            );
        }
        for chunk in html.split('<').skip(1) {
            if chunk.starts_with('/') || chunk.starts_with('!') {
                continue;
            }
            let tag = chunk.split('>').next().unwrap_or_default();
            assert!(
                !tag.contains(" hx-") && !tag.contains(" data-hx-"),
                "{page} carries an htmx attribute: <{tag}>"
            );
            assert!(
                !tag.contains(" style="),
                "{page} carries an inline style: <{tag}>"
            );
            for (at, _) in tag.match_indices(" on") {
                let rest = &tag[at + 3..];
                let letters = rest.chars().take_while(char::is_ascii_alphabetic).count();
                assert!(
                    letters == 0 || !rest[letters..].starts_with('='),
                    "{page} carries an event handler: <{tag}>"
                );
            }
        }
    }
}

/// A name that holds markup and quotes is written as text on the account pages: in the heading,
/// the trail and the place line of an account's page, in the trail, the Inside list and the hidden shown name
/// of a change form, in the question of the confirmation of Archive, and in a line of the list;
/// the page as text shows the name as it was typed.
///
/// Proves: Web rule 5 with P12: a name holding markup and quotes is escaped in the heading, the trail, the Inside list, the hidden shown name and Archive name.
#[test]
fn a_name_with_markup_is_written_as_text_on_the_account_pages() {
    let name = r#"<b>"Tom's" & co</b>"#;
    let escaped = "&#60;b&#62;&#34;Tom&#39;s&#34; &#38; co&#60;/b&#62;";
    let marked = AccountView {
        name: name.to_owned(),
        place: format!("Assets:{name}:{name}"),
        place_line: format!("Assets › {name} › {name}"),
        trail: vec![step(12, name)],
        ..view(13, "x", "x", Kind::Asset)
    };
    let page = account_page(marked.clone(), None);
    let html = html_of(&page);
    for (what, expected) in [
        ("the heading", format!("<h1>{escaped}</h1>")),
        (
            "the trail's link",
            format!(r#"<a href="/accounts/12">{escaped}</a>"#),
        ),
        (
            "the trail's last step",
            format!(r#"<span aria-current="page">{escaped}</span>"#),
        ),
        (
            "the place line",
            format!("<span>Assets › {escaped} › {escaped}</span>"),
        ),
    ] {
        assert!(
            html.contains(&expected),
            "{what} of an account's page does not write the name as text:\n{html}"
        );
    }
    let text = rendered(&page);
    assert!(
        text.contains(&format!("Trail: Accounts > {name} > {name}"))
            && text.contains(&format!("# {name}")),
        "the account's page as text does not show the name as typed:\n{text}"
    );

    let mut form = EditForm {
        trail: vec![step(12, name)],
        places: Some(vec![place(12, &format!("Assets:{name}"))]),
        ..edit_form(13, name, &format!("Assets:{name}:{name}"), Kind::Asset)
    };
    form.saved.parent = Some(AccountId(12));
    let page = edit_page(
        form.clone(),
        typed_from(&form),
        None,
        AccountProblems::default(),
    );
    let html = html_of(&page);
    for (what, expected) in [
        (
            "the trail's link",
            format!(r#"<a href="/accounts/13">{escaped}</a>"#),
        ),
        (
            "the Inside list",
            format!(r#"<option value="12" selected>{escaped}</option>"#),
        ),
        (
            "the hidden shown name",
            format!(r#"<input type="hidden" name="shown_name" value="{escaped}">"#),
        ),
        ("the name box", format!(r#"name="name" value="{escaped}""#)),
    ] {
        assert!(
            html.contains(&expected),
            "{what} of the change form does not write the name as text:\n{html}"
        );
    }
    let text = rendered(&page);
    assert!(
        text.contains(&format!("[ {name} v ]")),
        "the change form as text does not show the name as typed:\n{text}"
    );

    let html = html_of(&confirm_page(marked, true));
    assert!(
        html.contains(&format!("Archive {escaped}?</h1>")),
        "the question of the confirmation does not write the name as text:\n{html}"
    );

    let mut chart = household_chart(false);
    if let Some(ChartLine::Account(row)) = chart.assets.rows.first_mut() {
        row.name = name.to_owned();
    }
    let html = html_of(&accounts_page(chart));
    assert!(
        html.contains(&format!(r#"<span class="name">{escaped}</span>"#))
            && !html.contains("<b>")
            && !html.contains("</b>"),
        "a line of the list does not write the name as text:\n{html}"
    );
    for (page, html) in [
        (
            "an account's page",
            html_of(&account_page(
                AccountView {
                    name: name.to_owned(),
                    ..view(13, "x", "x", Kind::Asset)
                },
                None,
            )),
        ),
        ("the change form", html_of(&page)),
    ] {
        assert!(
            !html.contains("<b>") && !html.contains("</b>"),
            "{page} holds the name's markup as markup:\n{html}"
        );
    }
}

/// The date `text`, written as Nage writes dates.
fn day(text: &str) -> Date {
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} is no date: {error}"))
}

/// Today on the opening-balance pages: 2026-11-16.
fn opening_today() -> Date {
    day("2026-11-16")
}

/// The account `id` called `name` at `place` under the section of `kind`, as the
/// opening-balance pages read it, directly under its section, in a book with two minor digits.
fn opening_account(id: i64, name: &str, place: &str, kind: Kind) -> OpeningAccount {
    OpeningAccount {
        id: AccountId(id),
        name: name.to_owned(),
        place_line: place.replace(':', " › "),
        kind,
        trail: Vec::new(),
        minor_digits: MinorDigits::TWO,
    }
}

/// Checking under Assets, Sam's: its place line names Sam after it.
fn checking_account() -> OpeningAccount {
    OpeningAccount {
        place_line: String::from("Assets › Checking · Sam"),
        ..opening_account(11, "Checking", "Assets:Checking", Kind::Asset)
    }
}

/// Savings under Assets.
fn savings_account() -> OpeningAccount {
    opening_account(12, "Savings", "Assets:Savings", Kind::Asset)
}

/// Cash under Assets.
fn cash_account() -> OpeningAccount {
    opening_account(10, "Cash", "Assets:Cash", Kind::Asset)
}

/// The Travel card under Liabilities.
fn card_account() -> OpeningAccount {
    opening_account(
        31,
        "Travel card",
        "Liabilities:Travel card",
        Kind::Liability,
    )
}

/// The Travel card under Liabilities, as the empty form names it.
fn travel_card_account() -> OpeningAccount {
    card_account()
}

/// The opening balance `id` of the account `account`: `minor` minor units in natural sign on
/// `on`, at `version`.
fn opening_entry(id: i64, account: i64, on: &str, minor: i64, version: i64) -> OpeningBalance {
    OpeningBalance {
        id: TransactionId(id),
        account: AccountId(account),
        date: day(on),
        amount: Money::from_minor(minor),
        version,
    }
}

/// Checking's opening balance: 2,480.15 on 2026-09-30.
fn checking_opening_balance() -> OpeningBalance {
    opening_entry(40, 11, "2026-09-30", 248_015, 1)
}

/// Cash's opening balance: 40.00 on 2026-09-30.
fn cash_opening_balance() -> OpeningBalance {
    opening_entry(41, 10, "2026-09-30", 4_000, 1)
}

/// The Travel card's opening balance: 1,204.80 owed on 2026-09-30.
fn card_opening_balance() -> OpeningBalance {
    opening_entry(42, 31, "2026-09-30", 120_480, 1)
}

/// The entry and version the change form of Checking names.
fn checking_entry() -> (TransactionId, i64) {
    (TransactionId(40), 1)
}

/// The entry and version the change form of an overdrawn Checking names.
fn overdrawn_entry() -> (TransactionId, i64) {
    (TransactionId(43), 2)
}

/// The boxes holding `date` and `amount`, the tick box ticked when `below_zero`.
fn opening_typed(date: &str, amount: &str, below_zero: bool) -> OpeningTyped {
    OpeningTyped {
        date: date.to_owned(),
        amount: amount.to_owned(),
        below_zero,
    }
}

/// The opening-balance form of `account` naming `entry`, holding `typed` with `problems` under
/// its boxes and `message` at the top, today 2026-11-16.
fn opening_page(
    account: OpeningAccount,
    message: Option<Message>,
    entry: Option<(TransactionId, i64)>,
    typed: OpeningTyped,
    problems: OpeningProblems,
) -> OpeningBalancePage {
    OpeningBalancePage::new(
        accounts_layout(message),
        account,
        entry,
        typed,
        problems,
        opening_today(),
    )
}

/// The clash page of `account` for `clash`, holding `typed`, its sentence at the top.
fn opening_clash_page(
    account: OpeningAccount,
    clash: OpeningClash,
    typed: OpeningTyped,
) -> OpeningBalanceClashPage {
    OpeningBalanceClashPage::new(
        accounts_layout(alert(&clash)),
        account,
        clash,
        typed,
        opening_today(),
    )
}

/// The Remove confirmation of `account` for `saved`, after a typed zero when `typed_zero`,
/// with `message` at the top.
fn remove_page(
    account: OpeningAccount,
    saved: OpeningBalance,
    typed_zero: bool,
    message: Option<Message>,
) -> OpeningBalanceRemovePage {
    OpeningBalanceRemovePage::new(
        accounts_layout(message),
        account,
        saved,
        typed_zero,
        opening_today(),
    )
}

/// The problem `refusal` under its box: the core's line, without what was not done.
fn problem(refusal: OpeningBoxRefusal) -> Option<String> {
    Some(refusal.line())
}

/// The opening-balance form as text in each state: empty under Assets and under Liabilities;
/// refused in both boxes, after today, over the limit and for two signs, what was typed and the
/// tick kept; the change form with Remove, which leads to the Remove confirmation; and the change
/// form of an account saved below zero, its amount without the minus and its box ticked.
///
/// Proves: Decisions 140, 141 and 145 with the pause's P9: the form under Assets and under Liabilities, refused in both boxes, after today, over the limit and for two signs with the tick kept, the change form with Remove, and the change form of an account saved below zero, ticked and without its minus, as page-text snapshots.
#[test]
fn the_opening_balance_form_in_each_state() {
    let refused_in = |boxes: usize| {
        alert(Refusal::BoxesNeedAChange {
            not_done: NotDone::Saved,
            boxes,
        })
    };
    let refused = || refused_in(1);
    insta::assert_snapshot!(
        "opening_balance_1_form_assets",
        rendered(&opening_page(
            checking_account(),
            None,
            None,
            OpeningTyped::default(),
            OpeningProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_2_form_liabilities",
        rendered(&opening_page(
            travel_card_account(),
            None,
            None,
            OpeningTyped::default(),
            OpeningProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_3_refused_every_box",
        rendered(&opening_page(
            checking_account(),
            refused_in(2),
            None,
            opening_typed("", "1.234,56", false),
            OpeningProblems {
                date: problem(OpeningBoxRefusal::Date(DateError::Empty)),
                amount: problem(OpeningBoxRefusal::Amount {
                    error: ParseMoneyError::MisplacedComma,
                    digits: MinorDigits::TWO,
                }),
            }
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_4_refused_after_today",
        rendered(&opening_page(
            checking_account(),
            refused(),
            None,
            opening_typed("2026-11-17", "2,480.15", false),
            OpeningProblems {
                date: problem(OpeningBoxRefusal::DateAfterToday {
                    today: opening_today()
                }),
                amount: None,
            }
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_5_refused_too_large",
        rendered(&opening_page(
            savings_account(),
            refused(),
            None,
            opening_typed("2026-09-30", "50,000,000,000,000,000.00", false),
            OpeningProblems {
                date: None,
                amount: problem(OpeningBoxRefusal::TooLarge {
                    digits: MinorDigits::TWO
                }),
            }
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_7_change",
        rendered(&opening_page(
            checking_account(),
            None,
            Some(checking_entry()),
            opening_typed("2026-09-30", "2,480.15", false),
            OpeningProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_11_change_overdrawn",
        rendered(&opening_page(
            checking_account(),
            None,
            Some(overdrawn_entry()),
            opening_typed("2026-09-30", "35.20", true),
            OpeningProblems::default()
        ))
    );
    insta::assert_snapshot!(
        "opening_balance_12_refused_two_signs",
        rendered(&opening_page(
            checking_account(),
            refused(),
            None,
            opening_typed("2026-09-30", "-35.20", true),
            OpeningProblems {
                date: None,
                amount: problem(OpeningBoxRefusal::TwoSigns),
            }
        ))
    );
    let html = html_of(&opening_page(
        checking_account(),
        None,
        Some(checking_entry()),
        opening_typed("2026-09-30", "2,480.15", false),
        OpeningProblems::default(),
    ));
    assert!(
        html.contains(r#"href="/accounts/11/opening-balance/remove">Remove</a>"#),
        "Remove on the change form does not lead to the Remove confirmation:\n{html}"
    );
}

/// The three clash pages of an opening balance as text, each headed Opening balance: changed
/// meanwhile, removed meanwhile and entered meanwhile, and a card's changed-meanwhile page with
/// Amount owed; each with its sentence at the top, Saved now, Your change as sent and its two
/// buttons, Save mine and Cancel. Save mine names the entry and the version saved now; after a
/// removal the form names none. On all three, Cancel leads to the account's page.
///
/// Proves: Decision 144 with the pause's P9, as milestone 3 slice 0 words it: the three clash pages, changed, removed and entered meanwhile, each headed Opening balance, and a card's changed-meanwhile page with Amount owed, with the sentence, Saved now, Your change and Save mine with Cancel, as page-text snapshots.
#[test]
fn the_clash_pages_of_an_opening_balance() {
    let changed = OpeningClash::Changed {
        account: String::from("Assets:Checking"),
        saved: opening_entry(40, 11, "2026-09-30", 250_000, 2),
        digits: MinorDigits::TWO,
    };
    let page = opening_clash_page(
        checking_account(),
        changed,
        opening_typed("2026-09-29", "2,480.15", false),
    );
    let html = html_of(&page);
    assert!(
        html.contains(r#"<input type="hidden" name="entry" value="40"><input type="hidden" name="version" value="2">"#),
        "Save mine does not name the entry and the version saved now:\n{html}"
    );
    insta::assert_snapshot!("opening_balance_8_clash", rendered(&page));

    let removed = OpeningClash::Removed {
        account: String::from("Assets:Checking"),
    };
    let page = opening_clash_page(
        checking_account(),
        removed,
        opening_typed("2026-09-30", "2,500.00", false),
    );
    let html = html_of(&page);
    assert!(
        !html.contains(r#"name="entry""#) && !html.contains(r#"name="version""#),
        "Save mine after a removal names an entry:\n{html}"
    );
    insta::assert_snapshot!("opening_balance_9_removed_meanwhile", rendered(&page));

    let entered = OpeningClash::Entered {
        account: String::from("Assets:Checking"),
        saved: checking_opening_balance(),
        digits: MinorDigits::TWO,
    };
    insta::assert_snapshot!(
        "opening_balance_10_created_meanwhile",
        rendered(&opening_clash_page(
            checking_account(),
            entered,
            opening_typed("2026-09-30", "2,450.00", false)
        ))
    );

    let card = OpeningClash::Changed {
        account: String::from("Liabilities:Travel card"),
        saved: opening_entry(42, 31, "2026-09-30", 125_000, 2),
        digits: MinorDigits::TWO,
    };
    insta::assert_snapshot!(
        "opening_balance_13_clash_card",
        rendered(&opening_clash_page(
            card_account(),
            card,
            opening_typed("2026-09-30", "1,204.80", false)
        ))
    );

    for (what, clash) in [
        (
            "changed meanwhile",
            OpeningClash::Changed {
                account: String::from("Assets:Checking"),
                saved: opening_entry(40, 11, "2026-09-30", 250_000, 2),
                digits: MinorDigits::TWO,
            },
        ),
        (
            "removed meanwhile",
            OpeningClash::Removed {
                account: String::from("Assets:Checking"),
            },
        ),
        (
            "entered meanwhile",
            OpeningClash::Entered {
                account: String::from("Assets:Checking"),
                saved: checking_opening_balance(),
                digits: MinorDigits::TWO,
            },
        ),
    ] {
        let html = html_of(&opening_clash_page(
            checking_account(),
            clash,
            opening_typed("2026-09-30", "2,500.00", false),
        ));
        assert!(
            html.contains(r#"<a class="button outline" href="/accounts/11">Cancel</a>"#),
            "Cancel on the clash page {what} does not lead to the account's page:\n{html}"
        );
    }
}

/// The Remove confirmation as text: from Remove; after a typed zero, with its line; after a
/// removal that met a change, with the figure as it is now and the sentence at the top; and a
/// card's. Its Remove names the entry and the version shown, and stands before Cancel in the
/// HTML, the computer's order.
///
/// Proves: Decision 143 with the pause's P9: the confirmation from Remove, the one a typed zero leads to with its line, the one after a change met with the figure as it is now, and a card's, the main button first in the HTML.
#[test]
fn the_remove_confirmation_in_each_state() {
    let page = remove_page(checking_account(), checking_opening_balance(), false, None);
    let html = html_of(&page);
    let remove = html.find(r#"<button type="submit">Remove</button>"#);
    let cancel = html.find(">Cancel</a>");
    assert!(
        remove.is_some() && cancel.is_some() && remove < cancel,
        "Remove does not stand before Cancel:\n{html}"
    );
    assert!(
        html.contains(r#"<input type="hidden" name="entry" value="40">"#)
            && html.contains(r#"<input type="hidden" name="version" value="1">"#),
        "Remove does not name the entry and the version shown:\n{html}"
    );
    insta::assert_snapshot!("opening_balance_remove_1_confirm", rendered(&page));
    insta::assert_snapshot!(
        "opening_balance_6_zero",
        rendered(&remove_page(
            cash_account(),
            cash_opening_balance(),
            true,
            None
        ))
    );
    let changed = opening_entry(40, 11, "2026-09-30", 250_000, 2);
    let clash = OpeningClash::RemoveChanged {
        account: String::from("Assets:Checking"),
        saved: changed,
        digits: MinorDigits::TWO,
    };
    let page = remove_page(checking_account(), changed, false, alert(clash));
    assert!(
        html_of(&page).contains(r#"<input type="hidden" name="version" value="2">"#),
        "Remove after a change met does not name the version saved now"
    );
    insta::assert_snapshot!("opening_balance_remove_2_clash", rendered(&page));
    insta::assert_snapshot!(
        "opening_balance_remove_3_card",
        rendered(&remove_page(
            card_account(),
            card_opening_balance(),
            false,
            None
        ))
    );
}

/// Checking with no opening balance any more, at zero.
fn checking_without_opening_balance() -> AccountView {
    AccountView {
        balance: Some(Money::ZERO),
        opening_balance: Some(OpeningFact::NoneYet),
        ..checking()
    }
}

/// The Travel card, joint, owing 1,204.80, all of it its opening balance.
fn travel_card() -> AccountView {
    AccountView {
        balance: Some(Money::from_minor(120_480)),
        opening_balance: opening_fact(120_480),
        ..view(
            31,
            "Travel card",
            "Liabilities:Travel card",
            Kind::Liability,
        )
    }
}

/// Checking overdrawn by 35.20 from its opening balance.
fn overdrawn_checking() -> AccountView {
    AccountView {
        balance: Some(Money::from_minor(-3_520)),
        opening_balance: opening_fact(-3_520),
        ..checking()
    }
}

/// Checking archived at zero: no fact and no action of the opening balance.
fn archived_checking() -> AccountView {
    AccountView {
        balance: Some(Money::ZERO),
        archived: true,
        can_hold: false,
        opening_balance: None,
        ..checking()
    }
}

/// An account's page with its opening balance as text: after a save and after a removal with
/// their lines; a card's with what was owed; an overdrawn account's fact with its minus; and an
/// archived account's page with the archived-meanwhile sentence at its top and neither the fact
/// nor its action. Opening balance is the yellow button, first among the actions, only while
/// there is none; once there is one it stands outlined.
///
/// Proves: Decisions 140, 141 and 146 with the pause's P9: an account's page after a save and after a removal with their lines, a card's page with what was owed, an overdrawn account's fact with its minus, and an archived account's page with the archived-meanwhile sentence at its top; the fact, and the yellow Opening balance first only while there is none.
#[test]
fn an_accounts_page_with_its_opening_balance() {
    let saved = account_page(checking(), status(Notice::OpeningBalanceSaved));
    let html = html_of(&saved);
    assert!(
        html.contains(
            r#"<a class="button outline" href="/accounts/11/opening-balance">Opening balance</a>"#
        ) && !html.contains(r#"<a class="button" href="/accounts/11/opening-balance">"#),
        "the page with an opening balance does not offer Opening balance outlined:\n{html}"
    );
    insta::assert_snapshot!("account_16_opening_balance_saved", rendered(&saved));

    let removed = account_page(
        checking_without_opening_balance(),
        status(Notice::OpeningBalanceRemoved),
    );
    let html = html_of(&removed);
    let actions = html
        .split(r#"<div class="actions">"#)
        .nth(1)
        .unwrap_or_default();
    assert!(
        actions.trim_start().starts_with(
            r#"<a class="button" href="/accounts/11/opening-balance">Opening balance</a>"#
        ) && !html.contains(r#"<a class="button outline" href="/accounts/11/opening-balance">"#),
        "Opening balance is not the yellow button first among the actions:\n{html}"
    );
    insta::assert_snapshot!("account_17_opening_balance_removed", rendered(&removed));
    insta::assert_snapshot!(
        "account_18_card_with_opening_balance",
        rendered(&account_page(travel_card(), None))
    );
    insta::assert_snapshot!(
        "account_19_overdrawn",
        rendered(&account_page(overdrawn_checking(), None))
    );
    let archived_meanwhile = OpeningBalanceError::ArchivedMeanwhile {
        account: String::from("Assets:Checking"),
        not_done: nage_core::words::NotDone::Saved,
    };
    let archived = account_page(archived_checking(), alert(archived_meanwhile));
    let html = html_of(&archived);
    assert!(
        !html.contains("opening-balance") && !html.contains("<dt>Opening balance</dt>"),
        "an archived account's page shows the opening balance or its action:\n{html}"
    );
    insta::assert_snapshot!("account_20_archived_meanwhile", rendered(&archived));
}

/// Every opening-balance page in every state, as `(what, HTML)`, for an account called `name`.
fn every_opening_balance_page(name: &str) -> Vec<(String, String)> {
    let account = || OpeningAccount {
        name: name.to_owned(),
        place_line: format!("Assets › {name}"),
        ..checking_account()
    };
    let saved = || opening_entry(40, 11, "2026-09-30", 248_015, 1);
    let typed = || opening_typed("2026-09-30", "2,480.15", false);
    let both = OpeningProblems {
        date: problem(OpeningBoxRefusal::Date(DateError::Empty)),
        amount: problem(OpeningBoxRefusal::Zero),
    };
    let place = format!("Assets:{name}");
    vec![
        (
            String::from("the enter form"),
            html_of(&opening_page(
                account(),
                None,
                None,
                OpeningTyped::default(),
                OpeningProblems::default(),
            )),
        ),
        (
            String::from("the refused form"),
            html_of(&opening_page(
                account(),
                alert(Refusal::BoxesNeedAChange {
                    not_done: NotDone::Saved,
                    boxes: 2,
                }),
                None,
                opening_typed(name, name, true),
                both,
            )),
        ),
        (
            String::from("the change form"),
            html_of(&opening_page(
                account(),
                None,
                Some(checking_entry()),
                typed(),
                OpeningProblems::default(),
            )),
        ),
        (
            String::from("the changed-meanwhile page"),
            html_of(&opening_clash_page(
                account(),
                OpeningClash::Changed {
                    account: place.clone(),
                    saved: saved(),
                    digits: MinorDigits::TWO,
                },
                typed(),
            )),
        ),
        (
            String::from("the removed-meanwhile page"),
            html_of(&opening_clash_page(
                account(),
                OpeningClash::Removed {
                    account: place.clone(),
                },
                typed(),
            )),
        ),
        (
            String::from("the entered-meanwhile page"),
            html_of(&opening_clash_page(
                account(),
                OpeningClash::Entered {
                    account: place.clone(),
                    saved: saved(),
                    digits: MinorDigits::TWO,
                },
                typed(),
            )),
        ),
        (
            String::from("the confirmation"),
            html_of(&remove_page(account(), saved(), false, None)),
        ),
        (
            String::from("the confirmation after a typed zero"),
            html_of(&remove_page(account(), saved(), true, None)),
        ),
        (
            String::from("the confirmation after a change met"),
            html_of(&remove_page(
                account(),
                saved(),
                false,
                alert(OpeningClash::RemoveChanged {
                    account: place,
                    saved: saved(),
                    digits: MinorDigits::TWO,
                }),
            )),
        ),
    ]
}

/// The start tag of the box called `name` in `html`.
fn box_tag<'a>(html: &'a str, name: &str) -> &'a str {
    let needle = format!(r#"name="{name}""#);
    let at = html
        .find(&needle)
        .unwrap_or_else(|| panic!("no box called {name}:\n{html}"));
    let start = html[..at]
        .rfind('<')
        .unwrap_or_else(|| panic!("the box {name} has no start tag:\n{html}"));
    let end = html[at..].find('>').map_or(html.len(), |index| index + at);
    &html[start..=end]
}

/// The form that enters or changes an opening balance and the three clash pages carry
/// `novalidate`, so that no browser refuses a date itself, while the date box keeps 1900-01-01
/// and today as hints for its picker.
///
/// Proves: A8 with the pause's P4: the form that enters or changes one and the three clash pages carry novalidate, so no browser refuses a date itself, the date box keeping 1900-01-01 and today as hints.
#[test]
fn the_opening_balance_forms_carry_novalidate() {
    for (what, html) in every_opening_balance_page("Checking") {
        if what.starts_with("the confirmation") {
            continue;
        }
        let form = html
            .find(r#"action="/accounts/11/opening-balance""#)
            .and_then(|at| {
                let start = html[..at].rfind('<')?;
                let end = html[at..].find('>')? + at;
                Some(&html[start..=end])
            })
            .unwrap_or_default();
        assert!(
            form.starts_with("<form") && form.contains(" novalidate"),
            "{what} does not carry novalidate: {form}"
        );
        let date = box_tag(&html, "date");
        assert!(
            date.contains(r#"type="date""#)
                && date.contains(r#"min="1900-01-01""#)
                && date.contains(r#"max="2026-11-16""#),
            "the date box of {what} does not keep its hints: {date}"
        );
    }
}

/// Each box of the form stands in its field wrapper, `aria-invalid` marks exactly the boxes
/// with a problem, one or both, the tick box is ticked as sent, and the date box keeps its
/// hints.
///
/// Proves: Decisions 123 and 145: each box in its field wrapper, aria-invalid on exactly the boxes with a problem, one or both, the tick box ticked as sent, the date box's hints 1900-01-01 and today.
#[test]
fn the_opening_balance_form_marks_exactly_the_boxes_with_a_problem() {
    let date_problem = || problem(OpeningBoxRefusal::Date(DateError::Empty));
    let amount_problem = || problem(OpeningBoxRefusal::TwoSigns);
    for (date, amount, below_zero) in [
        (None, None, false),
        (date_problem(), None, true),
        (None, amount_problem(), false),
        (date_problem(), amount_problem(), true),
    ] {
        let marked = (date.is_some(), amount.is_some());
        let html = html_of(&opening_page(
            checking_account(),
            None,
            None,
            opening_typed("", "-1", below_zero),
            OpeningProblems { date, amount },
        ));
        assert!(
            html.contains("<div class=\"field\">\n<label for=\"date\">Day</label>\n<input type=\"date\" id=\"date\" name=\"date\"")
                && html.contains("<div class=\"field\">\n<label for=\"amount\">Balance</label>\n<input type=\"text\" id=\"amount\" name=\"amount\""),
            "a box of the form stands outside its field wrapper:\n{html}"
        );
        let date_box = box_tag(&html, "date");
        let amount_box = box_tag(&html, "amount");
        assert_eq!(
            (
                date_box.contains(r#"aria-invalid="true""#),
                amount_box.contains(r#"aria-invalid="true""#)
            ),
            marked,
            "the boxes marked with a problem: {date_box} {amount_box}"
        );
        assert!(
            date_box.contains(r#"min="1900-01-01""#) && date_box.contains(r#"max="2026-11-16""#),
            "the date box's hints: {date_box}"
        );
        let tick = box_tag(&html, "below_zero");
        assert_eq!(
            tick.contains(" checked"),
            below_zero,
            "the tick box as sent: {tick}"
        );
        assert!(
            amount_box.contains(r#"inputmode="decimal""#),
            "the amount box does not ask for the number keypad: {amount_box}"
        );
    }
}

/// No opening-balance page in any state carries an htmx attribute, an inline script or an
/// inline style, and an account name holding markup and quotes is written as text everywhere.
///
/// Proves: Decision 116 with A2: no opening-balance page in any state carries an htmx attribute, an inline script or an inline style, and an account name holding markup and quotes is written as text.
#[test]
fn the_opening_balance_pages_carry_no_htmx_attribute_and_no_inline_code() {
    let name = r#"<b>Joint</b> "main" & 'old'"#;
    let escaped = "&#60;b&#62;Joint&#60;/b&#62; &#34;main&#34; &#38; &#39;old&#39;";
    for (what, html) in every_opening_balance_page(name) {
        assert!(
            !html.contains(" hx-") && !html.contains(" data-hx-"),
            "{what} carries an htmx attribute:\n{html}"
        );
        for script in html.match_indices("<script").map(|(at, _)| {
            let end = html[at..].find('>').map_or(html.len(), |index| index + at);
            &html[at..=end.min(html.len() - 1)]
        }) {
            assert!(
                script.contains(" src="),
                "{what} carries an inline script: {script}"
            );
        }
        assert!(
            !html.contains("<style") && !html.contains(" style="),
            "{what} carries an inline style:\n{html}"
        );
        assert!(
            !html.contains("<b>") && html.contains(escaped),
            "{what} does not write the account's name as text:\n{html}"
        );
    }
    let page = account_page(
        AccountView {
            name: name.to_owned(),
            place: format!("Assets:{name}"),
            ..checking()
        },
        None,
    );
    let html = html_of(&page);
    assert!(
        !html.contains("<b>") && html.contains(escaped) && !html.contains(" hx-"),
        "the account's page with its opening balance does not write the name as text:\n{html}"
    );
}

/// The sentence of the archive page of an account (words.md section 8).
const ARCHIVE_AN_ACCOUNT: &str =
    "It leaves the lists and takes no new entries. Nothing is deleted; you can bring it back.";

/// The sentence of the archive page of a category (words.md section 8).
const ARCHIVE_A_CATEGORY: &str = "It leaves the lists and takes no new entries. Its entries stay in every report. Nothing is deleted; you can bring it back.";

/// The sentence of the unarchive page (words.md section 8).
const UNARCHIVE: &str = "It returns to the lists and takes new entries again.";

/// Whether `text` has a line that reads `line` exactly.
fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|candidate| candidate == line)
}

/// The archive page that can be archived, as text: Old savings, an account, with the account's
/// sentence, and the category Groceries inside Food with the category's, which says one thing
/// more; each with its question, its place line, Archive and Cancel, Archive the one yellow
/// button and Cancel outlined beside it, leading to the account's page, and neither with the
/// other's sentence.
///
/// Proves: Milestone 3 slice 0 item 6 with D5, words.md section 8: the archive page that can be archived, an account's with its sentence and a category's with Its entries stay in every report, the place line, Archive and Cancel, as page-text snapshots
#[test]
fn the_archive_page_says_what_happens_for_an_account_and_for_a_category() {
    let account = confirm_page(old_savings(false), true);
    let category = confirm_page(groceries(), true);
    for (page, html, id) in [
        ("the archive page of an account", html_of(&account), 17),
        ("the archive page of a category", html_of(&category), 21),
    ] {
        let cancel = format!(r#"<a class="button outline" href="/accounts/{id}">Cancel</a>"#);
        assert!(
            html.contains(&cancel),
            "Cancel on {page} does not lead to the account's page:\n{html}"
        );
    }
    for (page, html, text, heading, place, trail, sentence, other) in [
        (
            "the archive page of an account",
            html_of(&account),
            rendered(&account),
            "# Archive Old savings?",
            "Assets › Old savings",
            "Trail: Accounts > Old savings > Archive",
            ARCHIVE_AN_ACCOUNT,
            ARCHIVE_A_CATEGORY,
        ),
        (
            "the archive page of a category",
            html_of(&category),
            rendered(&category),
            "# Archive Groceries?",
            "Expenses › Food › Groceries",
            "Trail: Accounts > Food > Groceries > Archive",
            ARCHIVE_A_CATEGORY,
            ARCHIVE_AN_ACCOUNT,
        ),
    ] {
        for line in [heading, place, trail, sentence] {
            assert!(
                has_line(&text, line),
                "{page} does not say {line:?}:\n{text}"
            );
        }
        assert!(
            !has_line(&text, other) && !text.contains("Not yet."),
            "{page} says what another page says:\n{text}"
        );
        assert!(
            text.ends_with(&format!("{sentence}\n\n( Archive )\n\n( Cancel )\n")),
            "{page} does not end with its sentence, Archive and Cancel:\n{text}"
        );
        assert_eq!(
            yellow_buttons(&html),
            ["Archive"],
            "the yellow buttons of {page}"
        );
        assert_eq!(
            outlined_buttons(&html),
            ["Cancel"],
            "the outlined buttons of {page}"
        );
    }
    insta::assert_snapshot!("account_archive_2_category", rendered(&category));
}

/// The archive page that looks first and finds the archive refused, as text, for each reason:
/// Checking holds 2,480.15; Checking is overdrawn by 35.20; 1,204.80 is owed on the Travel card;
/// the Travel card is in credit by 30.00; Savings holds Sam's Emergency fund, not archived. Each
/// says Not yet. and its line in place of the sentence, every figure without a minus, and offers
/// the one outlined button Back to the account's page: no Archive button, no Cancel and no form.
///
/// Proves: Milestone 3 slice 0 item 6, words.md section 8: the archive page that cannot be archived yet says Not yet. and its line for an account that holds something, is overdrawn, has something owed on it, is in credit, and holds a sub-account that is not archived named with its person, each figure without a minus, with the one button Back and no Archive button, as page-text snapshots
#[test]
fn the_archive_page_says_not_yet_for_each_reason() {
    let cases = [
        (
            "account_archive_3_not_yet_holds",
            checking(),
            balance_not_zero(Kind::Asset, 248_015),
            "# Archive Checking?",
            "Not yet. It holds 2,480.15, and only an account at zero can be archived.",
        ),
        (
            "account_archive_4_not_yet_overdrawn",
            overdrawn_checking(),
            balance_not_zero(Kind::Asset, -3_520),
            "# Archive Checking?",
            "Not yet. It is overdrawn by 35.20, and only an account at zero can be archived.",
        ),
        (
            "account_archive_5_not_yet_owed",
            travel_card(),
            balance_not_zero(Kind::Liability, 120_480),
            "# Archive Travel card?",
            "Not yet. 1,204.80 is owed on it, and only an account at zero can be archived.",
        ),
        (
            "account_archive_6_not_yet_in_credit",
            travel_card_in_credit(),
            balance_not_zero(Kind::Liability, -3_000),
            "# Archive Travel card?",
            "Not yet. It is in credit by 30.00, and only an account at zero can be archived.",
        ),
        (
            "account_archive_7_not_yet_inside",
            savings(),
            emergency_fund_not_archived(),
            "# Archive Savings?",
            "Not yet. Emergency fund · Sam inside it is not archived. Archive that one first.",
        ),
    ];
    for (state, view, refusal, heading, line) in cases {
        let id = view.id;
        let place = view.place_line.clone();
        let page = not_yet_page(view, true, &refusal);
        let html = html_of(&page);
        let text = rendered(&page);
        for wanted in [heading, place.as_str(), line] {
            assert!(
                has_line(&text, wanted),
                "{state} does not say {wanted:?}:\n{text}"
            );
        }
        assert!(
            text.ends_with(&format!("{line}\n\n( Back )\n")),
            "{state} does not end with its line and Back:\n{text}"
        );
        assert!(
            !line.contains('-') && !text.contains("( Archive )") && !text.contains("( Cancel )"),
            "{state} carries a minus, Archive or Cancel:\n{text}"
        );
        assert!(
            !has_line(&text, ARCHIVE_AN_ACCOUNT) && !has_line(&text, ARCHIVE_A_CATEGORY),
            "{state} says what the archive would do:\n{text}"
        );
        assert!(
            yellow_buttons(&html).is_empty() && !html.contains("<form class=\"bare\""),
            "{state} offers a button or a form that archives:\n{html}"
        );
        assert_eq!(
            outlined_buttons(&html),
            ["Back"],
            "the outlined buttons of {state}"
        );
        assert!(
            html.contains(&format!(
                r#"<a class="button outline" href="/accounts/{id}">Back</a>"#
            )),
            "Back on {state} does not lead to the account's page:\n{html}"
        );
        insta::assert_snapshot!(state, text);
    }
}

/// The unarchive page that looks first, as text: Jar inside the archived Old savings says Not
/// yet. and that Old savings, which holds it, is archived, with the one outlined button Back and
/// no Unarchive button; the archived Old savings, directly under Assets, can be unarchived and
/// says what will happen, with Unarchive and Cancel.
///
/// Proves: Milestone 3 slice 0 item 6 and assumption 6, words.md section 8: the unarchive page of Jar inside the archived Old savings says Not yet. Old savings, which holds it, is archived. Unarchive that one first. with the one button Back and no Unarchive button, as a page-text snapshot
#[test]
fn the_unarchive_page_says_not_yet_while_the_one_that_holds_it_is_archived() {
    let page = not_yet_page(jar(), false, &old_savings_archived());
    let html = html_of(&page);
    let text = rendered(&page);
    for line in [
        "Trail: Accounts > Old savings > Jar > Unarchive",
        "# Unarchive Jar?",
        "Assets › Old savings › Jar",
        "Not yet. Old savings, which holds it, is archived. Unarchive that one first.",
    ] {
        assert!(
            has_line(&text, line),
            "the unarchive page of Jar does not say {line:?}:\n{text}"
        );
    }
    assert!(
        text.ends_with("Unarchive that one first.\n\n( Back )\n")
            && !text.contains("( Unarchive )")
            && !text.contains("( Cancel )")
            && !has_line(&text, UNARCHIVE),
        "the unarchive page of Jar does not offer Back alone:\n{text}"
    );
    assert!(
        yellow_buttons(&html).is_empty() && !html.contains("<form class=\"bare\""),
        "the unarchive page of Jar offers a button or a form that unarchives:\n{html}"
    );
    assert_eq!(
        outlined_buttons(&html),
        ["Back"],
        "the outlined buttons of the unarchive page of Jar"
    );
    insta::assert_snapshot!("account_unarchive_2_not_yet", text);

    let page = confirm_page(old_savings(true), false);
    let html = html_of(&page);
    let text = rendered(&page);
    assert!(
        text.ends_with(&format!("{UNARCHIVE}\n\n( Unarchive )\n\n( Cancel )\n"))
            && !text.contains("Not yet."),
        "the unarchive page of Old savings does not say what will happen:\n{text}"
    );
    assert_eq!(
        (yellow_buttons(&html), outlined_buttons(&html)),
        (
            vec![String::from("Unarchive")],
            vec![String::from("Cancel")]
        ),
        "the buttons of the unarchive page of Old savings"
    );
}

/// The top of a refused account form says what was not done and how many boxes need a change,
/// the count as a word: Not created. on the create form and Not saved. on the change form, with
/// One box, Two boxes and Three boxes. The create form refused in its three boxes at once shows
/// that count at the top and each box's own line under it, and the change form refused in two
/// boxes its own count.
///
/// Proves: SPEC decision 248 as milestone 3 slice 0 builds it, words.md section 1 item 5: the create form says Not created. and the change form Not saved. with One box, Two boxes and Three boxes need a change, the count as a word, and the create form refused in three boxes as a page-text snapshot
#[test]
fn the_account_forms_count_the_refused_boxes_at_the_top() {
    for (not_done, boxes, expected) in [
        (NotDone::Created, 1, "Not created. One box needs a change."),
        (NotDone::Created, 2, "Not created. Two boxes need a change."),
        (
            NotDone::Created,
            3,
            "Not created. Three boxes need a change.",
        ),
        (NotDone::Saved, 1, "Not saved. One box needs a change."),
        (NotDone::Saved, 2, "Not saved. Two boxes need a change."),
        (NotDone::Saved, 3, "Not saved. Three boxes need a change."),
    ] {
        assert_eq!(
            Refusal::BoxesNeedAChange { not_done, boxes }.to_string(),
            expected,
            "the top of a form refused in {boxes} box(es)"
        );
    }

    let html = html_of(&new_page_refused_in_three_boxes());
    assert!(
        html.contains(
            r#"<p class="notice" role="alert">Not created. Three boxes need a change.</p>"#
        ),
        "the count at the top of the create form refused in three boxes is no alert:\n{html}"
    );
    let text = rendered(&new_page_refused_in_three_boxes());
    assert!(
        has_line(&text, ">> Not created. Three boxes need a change. <<"),
        "the create form refused in three boxes does not count them at the top:\n{text}"
    );
    assert_eq!(
        box_lines(&text),
        [
            "  ! Type a name.",
            "  ! Old savings is archived. Pick another place, or unarchive that one first.",
            "  ! Pick Joint or a name from the list.",
        ],
        "the lines under the boxes of the create form refused in three boxes"
    );
    assert_eq!(
        text.matches("need a change").count(),
        1,
        "the count stands elsewhere than at the top:\n{text}"
    );
    insta::assert_snapshot!("account_new_7_refused_three_boxes", text);

    let text = rendered(&edit_page_refused_in_two_boxes());
    assert!(
        has_line(&text, ">> Not saved. Two boxes need a change. <<"),
        "the change form refused in two boxes does not count them at the top:\n{text}"
    );
    assert_eq!(
        box_lines(&text).len(),
        2,
        "the lines under the boxes of the change form refused in two boxes:\n{text}"
    );
}

/// The opening-balance form refused in one box says Not saved. One box needs a change. at the
/// top and in two boxes Not saved. Two boxes need a change.; each box shows its line alone, the
/// core's line without what was not done in front.
///
/// Proves: SPEC decision 248 as milestone 3 slice 0 builds it, words.md section 9: the opening balance form refused in one box says Not saved. One box needs a change. and in two boxes Not saved. Two boxes need a change., each box showing its line alone
#[test]
fn the_opening_balance_form_counts_the_refused_boxes_at_the_top() {
    let day = OpeningBoxRefusal::Date(DateError::Empty);
    let amount = OpeningBoxRefusal::Amount {
        error: ParseMoneyError::Empty,
        digits: MinorDigits::TWO,
    };
    assert_eq!(day.line(), "Pick the day.", "the line under Day");
    assert_eq!(
        amount.line(),
        "Type the amount, as 1,234.56.",
        "the line under Balance"
    );
    for (boxes, problems, top, lines) in [
        (
            1,
            OpeningProblems {
                date: problem(day.clone()),
                amount: None,
            },
            ">> Not saved. One box needs a change. <<",
            vec!["  ! Pick the day."],
        ),
        (
            2,
            OpeningProblems {
                date: problem(day.clone()),
                amount: problem(amount.clone()),
            },
            ">> Not saved. Two boxes need a change. <<",
            vec!["  ! Pick the day.", "  ! Type the amount, as 1,234.56."],
        ),
    ] {
        let page = opening_page(
            checking_account(),
            alert(Refusal::BoxesNeedAChange {
                not_done: NotDone::Saved,
                boxes,
            }),
            None,
            opening_typed("", "", false),
            problems,
        );
        let html = html_of(&page);
        let text = rendered(&page);
        let notice = top.trim_start_matches(">> ").trim_end_matches(" <<");
        assert!(
            html.contains(&format!(r#"<p class="notice" role="alert">{notice}</p>"#)),
            "the count at the top of the form refused in {boxes} box(es) is no alert:\n{html}"
        );
        assert!(
            has_line(&text, top),
            "the form refused in {boxes} box(es) does not count them at the top:\n{text}"
        );
        assert_eq!(
            box_lines(&text),
            lines,
            "the lines under the boxes of the form refused in {boxes} box(es)"
        );
        assert_eq!(
            text.matches("Not saved.").count(),
            1,
            "what was not done stands elsewhere than at the top:\n{text}"
        );
    }
}

/// Under Name, the line for a name in use, which says whose the other account is: on the create
/// form, Assets already has Checking · Sam with the capitals sentence where only capitals differ,
/// and Assets already has Old savings, which is archived, with or unarchive that one, each ending
/// with or owner; on the change form that moves Alex's Holiday fund inside Savings, Savings already
/// has Holiday fund · Alex with Pick another name, place or owner. The line's other endings, a
/// category's and the one under Owner among them, read as the core writes them.
///
/// Proves: SPEC decisions 276 and 288: under Name, the line for a name in use with the other account's person and the capitals sentence, its archived form with or unarchive that one, the change form's moved form with place or owner, as page-text snapshots, and every ending of the line
#[test]
fn the_name_in_use_line_in_each_form() {
    let taken = |holder: &str, name: &str, archived: bool, capitals: bool, offers: Offers| {
        AccountError::NameTaken {
            refused: created(Word::Account),
            holder: holder.to_owned(),
            name: name.to_owned(),
            archived,
            capitals,
            offers,
        }
        .line()
    };
    for (line, expected) in [
        (
            taken(
                "Assets",
                "Chequing · Sam",
                false,
                false,
                Offers::NameOrOwner,
            ),
            "Assets already has Chequing · Sam. Pick another name or owner.",
        ),
        (
            taken("Assets", "Chequing", false, false, Offers::NameOrOwner),
            "Assets already has Chequing. Pick another name or owner.",
        ),
        (
            taken("Assets", "Checking · Sam", false, true, Offers::NameOrOwner),
            "Assets already has Checking · Sam. Capitals and extra spaces do not count. Pick another name or owner.",
        ),
        (
            taken("Assets", "Old savings", true, false, Offers::NameOrOwner),
            "Assets already has Old savings, which is archived. Pick another name or owner, or unarchive that one.",
        ),
        (
            taken("Wallet · Alex", "Coins", false, false, Offers::NameOrOwner),
            "Wallet · Alex already has Coins. Pick another name or owner.",
        ),
        (
            taken(
                "Wallet · Alex",
                "Coins · Joint",
                false,
                false,
                Offers::NameOrOwner,
            ),
            "Wallet · Alex already has Coins · Joint. Pick another name or owner.",
        ),
        (
            taken(
                "Savings",
                "Holiday fund · Alex",
                false,
                false,
                Offers::NamePlaceOrOwner,
            ),
            "Savings already has Holiday fund · Alex. Pick another name, place or owner.",
        ),
        (
            taken(
                "Savings",
                "Holiday fund",
                true,
                false,
                Offers::NamePlaceOrOwner,
            ),
            "Savings already has Holiday fund, which is archived. Pick another name, place or owner, or unarchive that one.",
        ),
        (
            taken("Expenses", "Groceries", false, false, Offers::Name),
            "Expenses already has Groceries. Pick another name.",
        ),
        (
            taken("Expenses", "Old gym", true, false, Offers::Name),
            "Expenses already has Old gym, which is archived. Pick another name, or unarchive that one.",
        ),
        (
            taken("Food", "Groceries", false, false, Offers::NameOrPlace),
            "Food already has Groceries. Pick another name or another place.",
        ),
        (
            taken("Food", "Groceries", true, false, Offers::NameOrPlace),
            "Food already has Groceries, which is archived. Pick another name or another place, or unarchive that one.",
        ),
        (
            taken(
                "Assets",
                "Chequing · Sam",
                false,
                false,
                Offers::OwnerOrName,
            ),
            "Assets already has Chequing · Sam. Pick another owner or name.",
        ),
        (
            taken("Assets", "chequing · Sam", true, true, Offers::OwnerOrName),
            "Assets already has chequing · Sam, which is archived. Capitals and extra spaces do not count. Pick another owner or name, or unarchive that one.",
        ),
    ] {
        assert_eq!(line.as_deref(), Some(expected), "a name-in-use line");
    }

    let typed = AccountTyped {
        name: String::from("checking"),
        inside: String::new(),
        owner: String::from("1"),
    };
    let problems = AccountProblems {
        name: taken("Assets", "Checking · Sam", false, true, Offers::NameOrOwner),
        ..AccountProblems::default()
    };
    let text = rendered(&new_page(
        assets_form(),
        typed,
        alert(Refusal::BoxesNeedAChange {
            not_done: NotDone::Created,
            boxes: 1,
        }),
        problems,
    ));
    assert_eq!(
        box_lines(&text),
        [
            "  ! Assets already has Checking · Sam. Capitals and extra spaces do not count. Pick another name or owner."
        ],
        "the create form refused for a name in use but for its capitals"
    );

    let text = rendered(&new_page_name_taken_archived());
    assert_eq!(
        box_lines(&text),
        [
            "  ! Assets already has Old savings, which is archived. Pick another name or owner, or unarchive that one."
        ],
        "the create form refused for an archived account's name"
    );
    insta::assert_snapshot!("account_new_8_name_taken_archived", text);

    let text = rendered(&edit_page_name_taken_moved());
    assert_eq!(
        box_lines(&text),
        ["  ! Savings already has Holiday fund · Alex. Pick another name, place or owner."],
        "the change form refused for the new place's name"
    );
    assert!(
        has_line(&text, "[ Savings v ]")
            && has_line(&text, ">> Not saved. One box needs a change. <<"),
        "the change form refused for the new place's name does not keep Savings picked:\n{text}"
    );
    insta::assert_snapshot!("account_edit_9_name_taken_moved", text);
}

/// A create form handed the lines of the made-up household prints its pick list as the core
/// hands them, after the section's own name: Chequing, Savings, Savings › Emergency fund · Sam,
/// Savings › Holiday fund, Wallet · Alex, Wallet · Alex › Coins and Wallet · Alex › Trip kitty ·
/// Joint.
///
/// Proves: Words.md section 2 as the template prints it: a create form handed the lines Wallet · Alex, Wallet · Alex › Coins and Wallet · Alex › Trip kitty · Joint prints each line of its pick list as the core hands it, after the section's own name, as a page-text snapshot; the rule that writes the lines is proven by the core's tests
#[test]
fn a_pick_list_names_a_person_only_where_it_changes() {
    let page = new_page_with_persons();
    let text = rendered(&page);
    assert!(
        has_line(
            &text,
            "  choices: Assets | Chequing | Savings | Savings › Emergency fund · Sam | Savings › Holiday fund | Wallet · Alex | Wallet · Alex › Coins | Wallet · Alex › Trip kitty · Joint"
        ),
        "the pick list under Inside does not print the lines as the core hands them:\n{text}"
    );
    let html = html_of(&page);
    for (id, line) in [
        (1, "Assets"),
        (50, "Wallet · Alex"),
        (51, "Wallet · Alex › Coins"),
        (52, "Wallet · Alex › Trip kitty · Joint"),
    ] {
        assert!(
            html.contains(&format!(r#"<option value="{id}">{line}</option>"#))
                || html.contains(&format!(r#"<option value="{id}" selected>{line}</option>"#)),
            "the pick list does not offer {line:?} for the number {id}:\n{html}"
        );
    }
    insta::assert_snapshot!("account_new_9_places_with_persons", text);
}

/// The accounts list with three accounts named Chequing directly under Assets: the household's
/// stands bare, Alex's and Sam's each with the owner's pill, in the order the core hands them, and
/// each line leads to its own account.
///
/// Proves: SPEC decision 288: the accounts list with the household's, Alex's and Sam's Chequing under Assets reads as the page text accounts_6_one_name_three_owners, told apart by their pills
#[test]
fn the_list_with_one_name_for_three_owners() {
    let page = accounts_page(one_name_for_three_owners_chart());
    let html = html_of(&page);
    for (id, after_the_name) in [
        (11, "</span>"),
        (61, r#"<small class="tag owner owner-2">Alex</small>"#),
        (60, r#"<small class="tag owner owner-1">Sam</small>"#),
    ] {
        let line = format!(
            r#"<a href="/accounts/{id}"><span class="what"><span class="name">Chequing</span>{after_the_name}"#
        );
        assert_eq!(
            html.matches(&line).count(),
            1,
            "the line {line} of the list:\n{html}"
        );
    }
    insta::assert_snapshot!("accounts_6_one_name_three_owners", rendered(&page));
}

/// The change form of the household's Chequing, given to Sam, who has one there: the line for the
/// name in use stands under Owner, which alone is marked, Sam stays picked, nothing stands under
/// Name, and the top counts one box.
///
/// Proves: SPEC decision 288: the change form refused for the owner alone reads as the page text account_edit_10_name_taken_owner, the core's line under Owner, nothing under Name and one box counted at the top
#[test]
fn the_change_form_refused_under_owner() {
    let page = edit_page_name_taken_owner();
    let html = html_of(&page);
    assert_eq!(
        marked_invalid(&html, &ACCOUNT_BOXES),
        ["owner"],
        "the boxes marked on the change form refused for the owner alone"
    );
    assert_fields(
        &html,
        "the change form refused for the owner alone",
        &[
            ("name", false, false),
            ("inside", true, false),
            ("owner", false, true),
        ],
    );
    insta::assert_snapshot!("account_edit_10_name_taken_owner", rendered(&page));
}

/// The create form in a book with two people displayed as Sam: each is written with the username in
/// brackets, in the lines under Inside and in the choices under Owner, and Alex as before.
///
/// Proves: SPEC decision 290: the create form in a book with two people displayed as Sam reads as the page text account_new_10_two_people_of_one_name, each with the username in brackets under Inside and Owner, Alex as before
#[test]
fn the_create_form_with_two_people_of_one_display_name() {
    insta::assert_snapshot!(
        "account_new_10_two_people_of_one_name",
        rendered(&new_page_two_people_of_one_name())
    );
}

/// The opening-balance form under Liabilities, Amount owed and It was in credit, refused in
/// both boxes (a day after today, and a minus with the tick set) shows the count at the top and
/// under each box the same line as the form under Assets refused the same way.
///
/// Proves: Words.md section 9: the form under Liabilities, Amount owed and It was in credit, refused in both boxes, shows the same lines under each box as under Assets and the count at the top, as a page-text snapshot
#[test]
fn the_opening_balance_form_under_liabilities_refused_in_both_boxes() {
    let card = rendered(&opening_page_refused_in_both_boxes(card_account()));
    let checking = rendered(&opening_page_refused_in_both_boxes(checking_account()));
    let lines = [
        "  ! That is after today, 16 Nov. Pick today or an earlier day.",
        "  ! A minus and the tick say the same thing. Use one of them.",
    ];
    assert_eq!(box_lines(&card), lines, "the lines under the card's boxes");
    assert_eq!(
        box_lines(&checking),
        lines,
        "the lines under the boxes under Assets"
    );
    for line in [
        ">> Not saved. Two boxes need a change. <<",
        "Amount owed",
        "[x] It was in credit",
        "Liabilities › Travel card",
    ] {
        assert!(
            has_line(&card, line),
            "the card's refused form does not say {line:?}:\n{card}"
        );
    }
    assert!(
        !card.contains("Balance") && !card.contains("overdrawn"),
        "the card's refused form words its boxes as under Assets:\n{card}"
    );
    assert!(
        has_line(&checking, "Balance") && has_line(&checking, "[x] It was overdrawn"),
        "the refused form under Assets does not word its boxes as under Assets:\n{checking}"
    );
    insta::assert_snapshot!("opening_balance_14_refused_liabilities", card);
}

/// Every account and opening-balance page in every state, as HTML, by name.
fn every_account_and_opening_balance_page() -> Vec<(String, String)> {
    let mut pages: Vec<(String, String)> = every_account_page()
        .into_iter()
        .map(|(page, html)| (page.to_owned(), html))
        .chain(every_opening_balance_page("Checking"))
        .collect();
    let archived_meanwhile = OpeningBalanceError::ArchivedMeanwhile {
        account: String::from("Assets:Checking"),
        not_done: NotDone::Saved,
    };
    let more: Vec<(&str, String)> = vec![
        (
            "the list with the starter accounts",
            html_of(&accounts_page(starter_chart())),
        ),
        (
            "the list with the archived accounts hidden",
            html_of(&accounts_page(household_chart(false))),
        ),
        (
            "the list with every account archived",
            html_of(&accounts_page(all_archived_chart())),
        ),
        ("Savings' page", html_of(&account_page(savings(), None))),
        (
            "Holiday fund's page just created",
            html_of(&account_page(
                holiday_fund(),
                status(Notice::AccountCreated {
                    name: String::from("Holiday fund"),
                }),
            )),
        ),
        (
            "Old savings' page just archived",
            html_of(&account_page(
                old_savings(true),
                status(Notice::AccountArchived {
                    name: String::from("Old savings"),
                }),
            )),
        ),
        (
            "Old savings' page just unarchived",
            html_of(&account_page(
                old_savings(false),
                status(Notice::AccountUnarchived {
                    name: String::from("Old savings"),
                }),
            )),
        ),
        (
            "Opening Balances' page",
            html_of(&account_page(opening_balances(), None)),
        ),
        (
            "Valuation Changes' page",
            html_of(&account_page(built_in(SystemKey::ValuationChanges), None)),
        ),
        (
            "Uncategorized's page",
            html_of(&account_page(built_in(SystemKey::Uncategorized), None)),
        ),
        ("Old gym's page", html_of(&account_page(old_gym(), None))),
        (
            "Savings' page with Jar archived inside",
            html_of(&account_page(savings_with_an_archived_jar(), None)),
        ),
        (
            "Checking's page after its opening balance was saved",
            html_of(&account_page(
                checking(),
                status(Notice::OpeningBalanceSaved),
            )),
        ),
        (
            "Checking's page after its opening balance was removed",
            html_of(&account_page(
                checking_without_opening_balance(),
                status(Notice::OpeningBalanceRemoved),
            )),
        ),
        (
            "the Travel card's page",
            html_of(&account_page(travel_card(), None)),
        ),
        (
            "Checking's page overdrawn",
            html_of(&account_page(overdrawn_checking(), None)),
        ),
        (
            "Checking's page archived meanwhile",
            html_of(&account_page(
                archived_checking(),
                alert(archived_meanwhile),
            )),
        ),
        (
            "the create form under Expenses",
            html_of(&new_page(
                expenses_form(),
                AccountTyped::default(),
                None,
                AccountProblems::default(),
            )),
        ),
        (
            "the change form of Groceries",
            html_of(&edit_page(
                groceries_form(),
                typed_from(&groceries_form()),
                None,
                AccountProblems::default(),
            )),
        ),
        (
            "the change form of Opening Balances",
            html_of(&edit_page(
                opening_balances_form(),
                typed_from(&opening_balances_form()),
                None,
                AccountProblems::default(),
            )),
        ),
        (
            "the archive page of an overdrawn account",
            html_of(&not_yet_page(
                overdrawn_checking(),
                true,
                &balance_not_zero(Kind::Asset, -3_520),
            )),
        ),
        (
            "the archive page of a card owed on",
            html_of(&not_yet_page(
                travel_card(),
                true,
                &balance_not_zero(Kind::Liability, 120_480),
            )),
        ),
        (
            "the archive page of a card in credit",
            html_of(&not_yet_page(
                travel_card_in_credit(),
                true,
                &balance_not_zero(Kind::Liability, -3_000),
            )),
        ),
        (
            "the opening-balance form under Liabilities",
            html_of(&opening_page(
                travel_card_account(),
                None,
                None,
                OpeningTyped::default(),
                OpeningProblems::default(),
            )),
        ),
        (
            "the opening-balance form under Liabilities refused in both boxes",
            html_of(&opening_page_refused_in_both_boxes(card_account())),
        ),
        (
            "the card's Remove page",
            html_of(&remove_page(
                card_account(),
                card_opening_balance(),
                false,
                None,
            )),
        ),
    ];
    pages.extend(more.into_iter().map(|(page, html)| (page.to_owned(), html)));
    pages
}

/// Whether `text` writes a place with a colon: a colon directly between two names, with no
/// space before it and none after it, such as `Assets:Checking`. A label's colon, followed by a
/// space or ending its line (`Inside: Savings`, `Trail:`), is none, and so is the colon a line
/// names as a sign in brackets, `(:)`.
fn writes_a_place_with_a_colon(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars.windows(3).any(|three| {
        three[1] == ':'
            && !three[0].is_whitespace()
            && !three[2].is_whitespace()
            && (three[0], three[2]) != ('(', ')')
    })
}

/// No page text of the account and opening-balance pages in any state writes a place with a
/// colon: every place stands with the angle, and a colon stands only after a label.
///
/// Proves: Milestone 3 slice 0 item 3 and assumption 5, words.md section 2 item 1: no page text of the account and opening balance pages in any state holds a full place written with a colon, such as Assets:Checking; a place's colon is a colon directly between two names with no space after it, so a label's colon in a page text (Inside: Savings, Trail:) is none
#[test]
fn no_page_text_writes_a_place_with_a_colon() {
    assert!(
        writes_a_place_with_a_colon("Inside: Assets:Checking\n")
            && !writes_a_place_with_a_colon(
                "Trail: Accounts\nInside: Savings\nDay:\nA name cannot hold a colon (:).\n"
            ),
        "the colon's rule does not tell a place from a label"
    );
    let pages = every_account_and_opening_balance_page();
    assert!(pages.len() > 40, "too few page states: {}", pages.len());
    for (page, html) in pages {
        let text = as_text(&html, Device::Phone);
        assert!(
            !writes_a_place_with_a_colon(&text),
            "{page} writes a place with a colon:\n{text}"
        );
    }
}

/// On every form and confirmation of the account and opening-balance pages in every state the
/// yellow button is one word, Create, Save, Archive, Unarchive or Remove, the clash pages' Save
/// mine aside, and the outlined Cancel stands beside it, after it in the HTML and in the same
/// row of buttons.
///
/// Proves: SPEC decision 248 and milestone 3 slice 0 item 7: on every form and confirmation of the account and opening balance pages in every state the yellow button is one word (Create, Save, Archive, Unarchive, Remove), Save mine on a clash page aside, with the outlined Cancel beside it
#[test]
fn every_yellow_button_of_the_account_pages_is_one_word() {
    let mut pages: Vec<(String, String, &str)> = vec![
        (
            String::from("the create form"),
            html_of(&new_page(
                assets_form(),
                AccountTyped::default(),
                None,
                AccountProblems::default(),
            )),
            "Create",
        ),
        (
            String::from("the create form under Expenses"),
            html_of(&new_page(
                expenses_form(),
                AccountTyped::default(),
                None,
                AccountProblems::default(),
            )),
            "Create",
        ),
        (
            String::from("the create form opened inside Savings"),
            html_of(&new_page_inside_savings()),
            "Create",
        ),
        (
            String::from("the create form refused in three boxes"),
            html_of(&new_page_refused_in_three_boxes()),
            "Create",
        ),
        (
            String::from("the create form refused for an archived account's name"),
            html_of(&new_page_name_taken_archived()),
            "Create",
        ),
        (
            String::from("the change form"),
            html_of(&edit_page(
                savings_form(),
                typed_from(&savings_form()),
                None,
                AccountProblems::default(),
            )),
            "Save",
        ),
        (
            String::from("the change form of a category"),
            html_of(&edit_page(
                groceries_form(),
                typed_from(&groceries_form()),
                None,
                AccountProblems::default(),
            )),
            "Save",
        ),
        (
            String::from("the name-only form of a built-in account"),
            html_of(&edit_page(
                opening_balances_form(),
                typed_from(&opening_balances_form()),
                None,
                AccountProblems::default(),
            )),
            "Save",
        ),
        (
            String::from("the name-only form of an archived account"),
            html_of(&edit_page(
                old_savings_form(true),
                typed_from(&old_savings_form(true)),
                None,
                AccountProblems::default(),
            )),
            "Save",
        ),
        (
            String::from("the change form refused in two boxes"),
            html_of(&edit_page_refused_in_two_boxes()),
            "Save",
        ),
        (
            String::from("the change form refused for the new place's name"),
            html_of(&edit_page_name_taken_moved()),
            "Save",
        ),
        (
            String::from("the clash page on the name"),
            html_of(&clash_on_the_name()),
            "Save mine",
        ),
        (
            String::from("the clash page on the place and the owner"),
            html_of(&clash_page_on_place_and_owner()),
            "Save mine",
        ),
        (
            String::from("the archive page of an account"),
            html_of(&confirm_page(old_savings(false), true)),
            "Archive",
        ),
        (
            String::from("the archive page of a category"),
            html_of(&confirm_page(groceries(), true)),
            "Archive",
        ),
        (
            String::from("the unarchive page"),
            html_of(&confirm_page(old_savings(true), false)),
            "Unarchive",
        ),
        (
            String::from("the opening-balance form under Liabilities refused in both boxes"),
            html_of(&opening_page_refused_in_both_boxes(card_account())),
            "Save",
        ),
    ];
    for (what, html) in every_opening_balance_page("Checking") {
        let expected = if what.contains("meanwhile") {
            "Save mine"
        } else if what.starts_with("the confirmation") {
            "Remove"
        } else {
            "Save"
        };
        pages.push((what, html, expected));
    }
    let one_word = ["Create", "Save", "Archive", "Unarchive", "Remove"];
    for (page, html, expected) in pages {
        assert!(
            expected == "Save mine" || one_word.contains(&expected),
            "the expected yellow button of {page} is not one word: {expected}"
        );
        assert_eq!(
            yellow_buttons(&html),
            [expected],
            "the yellow buttons of {page}"
        );
        assert!(
            expected == "Save mine" || !(page.contains("clash") || page.contains("meanwhile")),
            "the clash page {page} does not offer Save mine"
        );
        let yellow = html
            .find(&format!(">{expected}</button>"))
            .unwrap_or_else(|| panic!("the yellow button of {page} is no button:\n{html}"));
        let cancel = html[yellow..]
            .find(">Cancel</a>")
            .map(|at| yellow + at)
            .unwrap_or_else(|| panic!("no Cancel after the yellow button of {page}:\n{html}"));
        let between = &html[yellow..cancel];
        assert!(
            !between.contains("</div>") && between.contains(r#"<a class="button outline" href=""#),
            "Cancel does not stand outlined beside the yellow button of {page}:\n{html}"
        );
    }
}

/// A made-up page whose shell has a block for each device and whose content has blocks for one
/// device: a phone's `div` with another `div` and a computer's block inside it, and a computer's
/// `section` with another `section` and a phone's block inside it. Each device's text keeps its
/// own blocks and what stands before, between and after them, and leaves out the other's with
/// everything in it; a class that only begins like a marker marks nothing. Nothing of the shell
/// shows: the text begins with the heading. So does the text of Nage's own pages, whoever is
/// signed in: with the trail, with the message at the top, or with the heading, and with no name,
/// room or person of the shell anywhere, though the page around it holds them.
///
/// Proves: SPEC decision 281: the plain-text rendering leaves out every block marked for the other device with everything in it, an element of the same name and another block nested inside it included, keeps what stands after it and keeps an unmarked block, and prints nothing of the shell: no browser tab, no mark, no room and no person, the text beginning with the trail, the message or the heading
#[test]
fn a_page_text_leaves_out_the_other_devices_blocks_and_the_shell() {
    let html = r#"<!doctype html>
<html lang="en"><head><title>Nage</title></head><body><div class="shell">
<header class="bar on-phone"><a class="brand" href="/">Nage</a><a class="me owner-1" href="/account">S</a></header>
<header class="bar on-computer"><a class="brand" href="/">Nage</a><nav class="rail"><ul><li><a href="/">Home</a></li></ul></nav><a class="who" href="/account"><span>Sam</span></a><button type="submit">Sign out</button></header>
<main class="content">
<h1>Jars</h1>
<p>Before the blocks.</p>
<div class="wide on-phone"><div><p>First on a phone.</p></div><div class="on-computer"><p>On neither.</p></div><p>Last on a phone.</p></div>
<p>Between the blocks.</p>
<section class="on-computer"><section><p>First on a computer.</p></section><section class="on-phone"><p>On neither as well.</p></section><p>Last on a computer.</p></section>
<div class="on-phones"><p>After the blocks.</p></div>
</main>
<nav class="tabs on-phone"><ul><li><a href="/">Home</a></li></ul></nav>
</div></body></html>
"#;
    for (device, expected) in [
        (
            Device::Phone,
            "# Jars\n\nBefore the blocks.\n\nFirst on a phone.\n\nLast on a phone.\n\nBetween the blocks.\n\nAfter the blocks.\n",
        ),
        (
            Device::Computer,
            "# Jars\n\nBefore the blocks.\n\nBetween the blocks.\n\nFirst on a computer.\n\nLast on a computer.\n\nAfter the blocks.\n",
        ),
    ] {
        assert_eq!(as_text(html, device), expected, "the text for {device:?}");
    }

    let layout = |message: Option<Message>| Layout {
        shell: Some(Shell {
            display_name: String::from("Zoe Quill"),
            colour: 4,
            in_view: None,
        }),
        message,
        ..Layout::embedded()
    };
    let home = |message: Option<Message>| HomePage {
        layout: layout(message),
        ..home_page(Some(starter_accounts()), None)
    };
    for (what, html, begins) in [
        (
            "a page with a trail",
            html_of(&PasswordPage::new(
                layout(alert(Refusal::PasswordCheckPaused { seconds: 60 })),
                "Sam",
                PasswordProblems::default(),
            )),
            "Trail: Sam > Change password\n\n>> Not saved.",
        ),
        (
            "a page with a message and no trail",
            html_of(&home(alert(Refusal::PasswordChangedElsewhereSignedIn))),
            ">> Your password was changed once.",
        ),
        (
            "a page with neither",
            html_of(&home(None)),
            "# Home\n\nBalances at the end of",
        ),
    ] {
        for device in [Device::Phone, Device::Computer] {
            let text = as_text(&html, device);
            assert!(
                text.starts_with(begins),
                "the text of {what} for {device:?} does not begin with {begins:?}:\n{text}"
            );
            for absent in ["Nage", "Rooms", "Accounts", "Zoe Quill", "Sign out", "-> "] {
                assert!(
                    !text.contains(absent),
                    "the text of {what} for {device:?} holds {absent:?} of the shell:\n{text}"
                );
            }
            let shell = shell_as_text(&html, device);
            for present in ["Nage", "Rooms", "Accounts", "Zoe Quill"] {
                assert!(
                    shell.contains(present),
                    "the shell around {what} for {device:?} does not hold {present:?}:\n{shell}"
                );
            }
        }
    }
}

/// A page whose content holds words in no element the rendering writes out: in a `div` between two
/// lines, in a `span` beside a button, after a line's own words, in a list of plain lines and bare
/// at the page's end. Each fails the rendering, beside the same page without them.
///
/// Proves: SPEC decisions 279 and 281: the plain-text rendering of a page leaves no word of the
/// page out unseen, so a text word for word is all the page says.
#[test]
fn a_page_text_fails_on_words_it_would_leave_out() {
    let page = |content: &str| {
        format!(r#"<body><main class="content"><h1>Jars</h1>{content}</main></body>"#)
    };
    assert_eq!(
        as_text(&page("<p>One.</p>"), Device::Phone),
        "# Jars\n\nOne.\n",
        "the page without stray words"
    );
    for stray in [
        "<p>One.</p><div>Stray.</div>",
        "<p>One.</p><div>Stray.</div><p>Two.</p>",
        r#"<div class="actions"><button type="submit">Save</button><span>Stray.</span></div>"#,
        r#"<ul class="rows"><li><a href="/"><span class="name">Tin</span><span class="amount">1.00</span></a>Stray.</li></ul>"#,
        "<ul><li>Stray.</li></ul>",
        "<p>One.</p>Stray.",
    ] {
        let html = page(stray);
        let text = std::panic::catch_unwind(|| as_text(&html, Device::Phone));
        assert!(
            text.is_err(),
            "the text of {stray} leaves words out unseen: {text:?}"
        );
    }
}

/// What a person typed, with a quote sign, tags and an ampersand, comes back in its box as text on
/// every form that keeps it: the sign-in page's username and the address it leads on to, the
/// set-up form's book name, username and display name, the create form's name, and the amount of an
/// opening balance on its form and on its clash page. Each box holds what was typed, and the page
/// has the elements it has for a plain text.
///
/// Proves: SPEC 5.3 with decisions 105, 106 and 109: what a refused form keeps, and the address a
/// sign-in leads to, are written as text, and no element comes from them.
#[test]
fn what_was_typed_comes_back_as_text_in_its_box() {
    /// The name of every start tag of `html`, in order.
    fn elements(html: &str) -> Vec<&str> {
        let mut rest = html;
        let mut found = Vec::new();
        while let Some((_, after, name, _)) = next_tag(rest) {
            rest = &rest[after..];
            if !name.starts_with('/') {
                found.push(name);
            }
        }
        found
    }

    let sign_in = |username: &str, next: &str| {
        html_of(&LoginPage {
            layout: nobodys(alert(Refusal::SignIn)),
            username: username.to_owned(),
            next: next.to_owned(),
        })
    };
    let set_up = |typed: &str| {
        html_of(&SetupPage {
            layout: nobodys(counted(NotDone::SetUp, 1)),
            currencies: CURRENCIES,
            form: SetupView {
                book_name: typed.to_owned(),
                currency: String::from("CAD"),
                username: typed.to_owned(),
                display_name: typed.to_owned(),
                starter_chart: true,
            },
            problems: SetupProblems::default(),
        })
    };
    let create = |typed: &str| {
        let mut page = new_page_refused_in_three_boxes();
        page.typed.name = typed.to_owned();
        html_of(&page)
    };
    let opening = |typed: &str| {
        html_of(&opening_page(
            checking_account(),
            None,
            Some(checking_entry()),
            opening_typed("2026-09-30", typed, false),
            OpeningProblems::default(),
        ))
    };
    let clash = |typed: &str| {
        html_of(&opening_clash_page(
            checking_account(),
            OpeningClash::Changed {
                account: String::from("Assets:Checking"),
                saved: checking_opened("2026-09-30"),
                digits: MinorDigits::TWO,
            },
            opening_typed("2026-09-30", typed, false),
        ))
    };
    let typed = r#"/a"><b>x</b>&'"#;
    for (what, html, plainly, boxes) in [
        (
            "the sign-in page",
            sign_in(typed, typed),
            sign_in("/a", "/a"),
            &["username", "next"][..],
        ),
        (
            "the set-up form",
            set_up(typed),
            set_up("/a"),
            &["book_name", "username", "display_name"][..],
        ),
        (
            "the create form",
            create(typed),
            create("/a"),
            &["name"][..],
        ),
        (
            "the opening balance form",
            opening(typed),
            opening("/a"),
            &["amount"][..],
        ),
        (
            "the opening balance's clash page",
            clash(typed),
            clash("/a"),
            &["amount"][..],
        ),
    ] {
        for name in boxes {
            let (_, attributes) = control(&html, name);
            assert_eq!(
                attribute(attributes, "value").as_deref(),
                Some(typed),
                "what the box {name} of {what} holds: {attributes}"
            );
        }
        assert_eq!(
            elements(&html),
            elements(&plainly),
            "the elements of {what}, beside those for a plain text"
        );
    }
}

/// A page that only says something: what it is, its HTML, and as decision 279 words them its
/// heading, its one line, the words of its one control and the address that control leads to.
struct OnlySays {
    what: &'static str,
    html: String,
    heading: &'static str,
    line: &'static str,
    control: (&'static str, &'static str),
}

/// Every page that only says something.
fn every_page_that_only_says_something() -> Vec<OnlySays> {
    let refusal = |heading: &'static str, message: Refusal| {
        html_of(&RefusalPage {
            layout: Layout::embedded(),
            heading,
            message: message.to_string(),
        })
    };
    vec![
        OnlySays {
            what: "the 403 page",
            html: refusal(CROSS_SITE_HEADING, Refusal::CrossSite),
            heading: "Form not accepted",
            line: "Nage could not tell that this form came from one of its own pages. Open the page again and send it from there.",
            control: ("Home", "/"),
        },
        OnlySays {
            what: "the 413 page",
            html: refusal(TOO_LARGE_HEADING, Refusal::FormTooLarge),
            heading: "Form too large",
            line: "A form can hold about 65,000 letters at most. Shorten what you typed and send it again.",
            control: ("Home", "/"),
        },
        OnlySays {
            what: "the 422 page of an unknown appearance",
            html: refusal(CROSS_SITE_HEADING, Refusal::UnknownTheme),
            heading: "Form not accepted",
            line: "Nage has no such appearance. Pick Automatic, Light or Dark.",
            control: ("Home", "/"),
        },
        OnlySays {
            what: "the busy page",
            html: html_of(&BusyPage {
                layout: Layout::embedded(),
            }),
            heading: "Nage is busy",
            line: "Try again in a few seconds.",
            control: ("Home", "/"),
        },
        OnlySays {
            what: "the page for an unknown address",
            html: html_of(&NotFoundPage {
                layout: sams(None, None),
                message: Refusal::NotFound.to_string(),
            }),
            heading: "Page not found",
            line: "Nage has no page at this address. The link may be old, or the address mistyped.",
            control: ("Home", "/"),
        },
        OnlySays {
            what: "the closed set-up page",
            html: html_of(&SetupClosedPage {
                layout: Layout::embedded(),
                message: Refusal::SetupClosed.to_string(),
            }),
            heading: "Nage is already set up",
            line: "Sign in to use it. If another user set it up, ask them to add you.",
            control: ("Sign in", "/login"),
        },
    ]
}

/// The set-up form in three states, by name, as HTML: empty; refused in every box, with the
/// count at the top; and refused under the password alone.
fn every_set_up_form() -> Vec<(&'static str, String)> {
    let page = |message: Option<Message>, problems: SetupProblems| {
        html_of(&SetupPage {
            layout: nobodys(message),
            currencies: CURRENCIES,
            form: SetupView {
                book_name: String::new(),
                currency: String::from("CAD"),
                username: String::new(),
                display_name: String::new(),
                starter_chart: true,
            },
            problems,
        })
    };
    let every = SetupProblems {
        book_name: Some(BookError::Name(NameError::Empty).to_string()),
        currency: Some(Refusal::UnknownCurrency.to_string()),
        username: Some(UserError::Username(NameError::Empty).to_string()),
        display_name: Some(UserError::DisplayName(NameError::Empty).to_string()),
        password: Some(PasswordError::TooShort.to_string()),
        password_again: Some(Refusal::SetupPasswordsDiffer.to_string()),
    };
    vec![
        (
            "the empty set-up form",
            page(None, SetupProblems::default()),
        ),
        (
            "the set-up form refused in every box",
            page(counted(NotDone::SetUp, 6), every),
        ),
        (
            "the set-up form refused in one box",
            page(
                counted(NotDone::SetUp, 1),
                SetupProblems {
                    password: Some(PasswordError::TooLong.to_string()),
                    ..SetupProblems::default()
                },
            ),
        ),
    ]
}

/// The change-password form of the person called `display_name` in its three states, by name: as
/// it opens, refused in every box, and refused during a pause.
fn every_password_form(display_name: &str) -> Vec<(&'static str, PasswordPage)> {
    let page = |message: Option<Message>, problems: PasswordProblems| {
        PasswordPage::new(sams(Some(InView::Person), message), display_name, problems)
    };
    vec![
        (
            "the change-password form",
            page(None, PasswordProblems::default()),
        ),
        (
            "the change-password form refused in every box",
            page(
                counted(NotDone::Saved, 3),
                PasswordProblems {
                    current: Some(Refusal::CurrentPasswordWrong.to_string()),
                    new: Some(PasswordError::TooShort.to_string()),
                    again: Some(Refusal::NewPasswordsDiffer.to_string()),
                },
            ),
        ),
        (
            "the change-password form refused during a pause",
            page(
                alert(Refusal::PasswordCheckPaused { seconds: 256 }),
                PasswordProblems::default(),
            ),
        ),
    ]
}

/// The sign-in page with `message` at the top and sam typed.
fn sign_in_page(message: Option<Message>) -> LoginPage {
    LoginPage {
        layout: nobodys(message),
        username: String::from("sam"),
        next: String::new(),
    }
}

/// Every built page in every state but the page behind the name, by name, as HTML.
fn every_page_but_the_one_behind_the_name() -> Vec<(String, String)> {
    let mut all_archived = home_page(None, None);
    all_archived.home.all_archived = true;
    let mut pages: Vec<(&str, String)> = every_set_up_form();
    pages.extend(
        every_password_form("Sam")
            .iter()
            .map(|(what, page)| (*what, html_of(page))),
    );
    pages.extend(
        every_page_that_only_says_something()
            .into_iter()
            .map(|page| (page.what, page.html)),
    );
    pages.extend([
        ("the sign-in page", html_of(&sign_in_page(None))),
        (
            "the refused sign-in page",
            html_of(&sign_in_page(alert(Refusal::SignIn))),
        ),
        (
            "the sign-in page during a pause",
            html_of(&sign_in_page(alert(Refusal::SignInPaused { seconds: 60 }))),
        ),
        (
            "the sign-in page after an overtaken change",
            html_of(&sign_in_page(alert(Refusal::PasswordChangedElsewhere))),
        ),
        (
            "the sign-in page after a sign-out",
            html_of(&sign_in_page(status(Notice::SignedOut))),
        ),
        (
            "the home page with the starter accounts",
            html_of(&home_page(Some(starter_accounts()), None)),
        ),
        (
            "the home page of a household",
            html_of(&home_page(Some(household()), None)),
        ),
        ("the empty home page", html_of(&home_page(None, None))),
        (
            "the home page with a message",
            html_of(&home_page(
                Some(starter_accounts()),
                alert(Refusal::PasswordChangedElsewhereSignedIn),
            )),
        ),
        (
            "the home page with an Other line",
            html_of(&home_page(Some(parent_with_entries_of_its_own()), None)),
        ),
        (
            "the home page with an empty section",
            html_of(&home_page(Some(one_section_empty()), None)),
        ),
        (
            "the home page with a long name and a large amount",
            html_of(&home_page(Some(a_long_name_at_the_largest_amount()), None)),
        ),
        (
            "the home page with every account archived",
            html_of(&all_archived),
        ),
    ]);
    pages
        .into_iter()
        .map(|(page, html)| (page.to_owned(), html))
        .chain(every_account_and_opening_balance_page())
        .collect()
}

/// Every built page in every state, the pages without rooms among them, but not the page behind
/// the name: none holds a block marked for one device in its main content, and each gives one text
/// for a phone and for a computer. The page behind the name is left out, since its Sign out is a
/// phone's block; its two texts are written out by the test of its states.
///
/// Proves: SPEC decision 281: every built page in every state but the page behind the name, the pages without rooms included, gives the same text for a phone and for a computer and holds no block marked for one device in its main content
#[test]
fn every_built_page_but_the_one_behind_the_name_reads_alike_for_both_devices() {
    let pages = every_page_but_the_one_behind_the_name();
    assert!(pages.len() > 80, "too few page states: {}", pages.len());
    for (what, html) in &pages {
        assert_alike_for_both_devices(what, html);
        assert!(
            as_text(html, Device::Phone).contains("# "),
            "{what} writes no heading:\n{html}"
        );
    }
}

/// The page behind the name as it opens, with each message it can show and with each appearance
/// chosen: a phone's text is the computer's with one line after it, the button Sign out, which
/// the computer's does not hold.
///
/// Proves: SPEC decisions 278 and 281: in each of its states the page behind the name reads on a phone as on a computer but for its last line, the button Sign out, which a computer's text does not hold
#[test]
fn the_page_behind_the_name_differs_by_sign_out_alone() {
    let wearing = |theme: Theme| {
        let mut page = you_page(None);
        page.layout.theme = theme;
        page
    };
    for (state, page) in [
        ("as it opens", you_page(None)),
        (
            "after a change of password",
            you_page(status(Notice::PasswordChanged)),
        ),
        (
            "after a form that arrived twice",
            you_page(alert(Refusal::PasswordChangedElsewhereSignedIn)),
        ),
        ("with Light chosen", wearing(Theme::Light)),
        ("with Dark chosen", wearing(Theme::Dark)),
    ] {
        let phone = rendered_as(&page, Device::Phone);
        let computer = rendered_as(&page, Device::Computer);
        assert!(
            computer.contains("# Sam\n")
                && computer.ends_with("-> Change password\n")
                && !computer.contains("Sign out"),
            "the page {state} on a computer does not end with Change password, or offers Sign out:\n{computer}"
        );
        assert_eq!(
            phone,
            format!("{computer}\n( Sign out )\n"),
            "the page {state} on a phone, beside a computer's"
        );
    }
}

/// Every account and opening-balance page in every state, built over a layout that marks no
/// room: the room Accounts is the one thing marked as in view, in a phone's bar and in a
/// computer's rail, and neither Home nor the person is.
///
/// Proves: SPEC decision 277: every account and opening balance page in every state, the refused forms, the clash pages, the choice of what to add and the confirmations included, marks the room Accounts in a phone's bar and in a computer's rail, and neither Home nor the person
#[test]
fn every_account_and_opening_balance_page_marks_accounts_on_both_devices() {
    for (page, html) in every_account_and_opening_balance_page() {
        for device in [Device::Phone, Device::Computer] {
            let shell = shell_as_text(&html, device);
            let marked: Vec<&str> = shell
                .lines()
                .filter(|line| line.contains("(this page)"))
                .collect();
            assert_eq!(
                marked,
                ["  -> Accounts (this page)"],
                "what {page} marks as in view for {device:?}:\n{shell}"
            );
        }
    }
}

/// A page that shows a message at its top: its HTML, its trail as the text writes it when it has
/// one, whether the message says that something was not done, the message and the heading.
struct Tells {
    html: String,
    trail: Option<&'static str>,
    alert: bool,
    message: &'static str,
    heading: &'static str,
}

/// The message of set-up and of sign-in is the first line of the page, above its heading, and so
/// is that of a page with rooms and no trail; on a page with a trail it stands between the trail
/// and the heading: a refusal and a confirmation alike, once, an alert for what was not done and a
/// status for what was.
///
/// Proves: SPEC decision 279: a message is the first line of a page without rooms, above its heading, on set-up and on sign-in, and stands between the trail and the heading on a page that has a trail, an alert for what was not done and a status for what was
#[test]
fn a_message_stands_after_the_trail_and_above_the_heading() {
    let refused_setup = every_set_up_form().remove(1).1;
    let refused_password = html_of(&every_password_form("Sam").remove(1).1);
    let pages = [
        Tells {
            html: refused_setup,
            trail: None,
            alert: true,
            message: "Not set up. Six boxes need a change.",
            heading: "Set up Nage",
        },
        Tells {
            html: html_of(&sign_in_page(alert(Refusal::SignIn))),
            trail: None,
            alert: true,
            message: "Not signed in. The username or the password is wrong.",
            heading: "Sign in",
        },
        Tells {
            html: html_of(&sign_in_page(status(Notice::SignedOut))),
            trail: None,
            alert: false,
            message: "Signed out.",
            heading: "Sign in",
        },
        Tells {
            html: html_of(&you_page(status(Notice::PasswordChanged))),
            trail: None,
            alert: false,
            message: "Password changed. Other devices are signed out.",
            heading: "Sam",
        },
        Tells {
            html: html_of(&home_page(
                None,
                alert(Refusal::PasswordChangedElsewhereSignedIn),
            )),
            trail: None,
            alert: true,
            message: "Your password was changed once. The form arrived twice, and the second did nothing.",
            heading: "Home",
        },
        Tells {
            html: refused_password,
            trail: Some("Sam > Change password"),
            alert: true,
            message: "Not saved. Three boxes need a change.",
            heading: "Change password",
        },
        Tells {
            html: html_of(&account_page(
                holiday_fund(),
                status(Notice::AccountCreated {
                    name: String::from("Holiday fund"),
                }),
            )),
            trail: Some("Accounts > Savings > Holiday fund"),
            alert: false,
            message: "Holiday fund created.",
            heading: "Holiday fund",
        },
        Tells {
            html: html_of(&new_page_refused_in_three_boxes()),
            trail: Some("Accounts > New account"),
            alert: true,
            message: "Not created. Three boxes need a change.",
            heading: "New account under Assets",
        },
        Tells {
            html: html_of(&opening_page_refused_in_both_boxes(checking_account())),
            trail: Some("Accounts > Checking > Opening balance"),
            alert: true,
            message: "Not saved. Two boxes need a change.",
            heading: "Opening balance",
        },
    ];
    for page in pages {
        let Tells {
            html,
            trail,
            alert,
            message,
            heading,
        } = page;
        let text = as_text(&html, Device::Computer);
        let trail = trail.map_or_else(String::new, |trail| format!("Trail: {trail}\n\n"));
        let begins = format!("{trail}>> {message} <<\n\n# {heading}\n");
        assert!(
            text.starts_with(&begins),
            "the page does not begin with {begins:?}:\n{text}"
        );
        let role = if alert { "alert" } else { "status" };
        assert!(
            html.matches(r#"class="notice""#).count() == 1
                && html.contains(&format!(r#"<p class="notice" role="{role}">{message}</p>"#)),
            "the message {message:?} is not shown once as the role {role}:\n{html}"
        );
    }
}

/// What the main content of the page `html` offers to use, in order: a link with its words and
/// the address it leads to, a button with its words and the address its form goes to, and a box
/// with its name and no address. Hidden fields are left out.
fn controls(html: &str) -> Vec<(String, String)> {
    let mut rest = cut_at_main(html).1;
    let mut action = String::new();
    let mut found = Vec::new();
    while let Some((_, after, name, attributes)) = next_tag(rest) {
        rest = &rest[after..];
        let value = |name: &str| attribute(attributes, name).unwrap_or_default();
        let words = plain(rest.split('<').next().unwrap_or_default());
        match name {
            "form" => action = value("action"),
            "a" => found.push((words, value("href"))),
            "button" => found.push((words, action.clone())),
            "input" | "select" if value("type") != "hidden" => {
                found.push((value("name"), String::new()));
            }
            _ => {}
        }
    }
    found
}

/// The set-up form, empty, refused in every box and refused in one: its first box follows its
/// heading at once; of its seven boxes five have one hint each, word for word, and Book name and
/// Password again none; and its one button is the yellow Set up, which sends the form.
///
/// Proves: SPEC decisions 105 and 279: set-up has no paragraph between its heading and its first box; Currency, Username, Display name, Password and the tick box each have their one hint and Book name and Password again have none; and the one button reads Set up
#[test]
fn the_set_up_page_gives_a_hint_only_where_a_box_needs_one() {
    let expected = [
        ("book_name", None),
        ("currency", Some("It cannot be changed later.")),
        ("username", Some("For signing in. Capitals do not matter.")),
        ("display_name", Some("The name Nage shows.")),
        ("password", Some("At least 10 characters.")),
        ("password_again", None),
        (
            "starter_chart",
            Some(
                "Checking, Savings, Cash, a credit card, a salary and everyday expenses such as Groceries. They cannot be added later.",
            ),
        ),
    ];
    for (state, html) in every_set_up_form() {
        let main = cut_at_main(&html).1;
        let (_, after_heading) = main
            .split_once("<h1>Set up Nage</h1>")
            .unwrap_or_else(|| panic!("{state} is not headed Set up Nage:\n{main}"));
        let before_boxes = after_heading
            .split(r#"<div class="field">"#)
            .next()
            .unwrap_or_default();
        assert_eq!(
            before_boxes.trim(),
            r#"<form method="post" action="/setup">"#,
            "what stands between the heading and the first box of {state}"
        );
        let hints: Vec<(String, Vec<String>)> = main
            .split(r#"<div class="field">"#)
            .skip(1)
            .map(|field| {
                let name = field
                    .split('<')
                    .find(|tag| tag.starts_with("input ") || tag.starts_with("select "))
                    .and_then(|tag| attribute(tag, "name"))
                    .unwrap_or_default();
                let hints = field
                    .split(r#"<small class="help">"#)
                    .skip(1)
                    .map(|rest| plain(rest.split("</small>").next().unwrap_or_default()))
                    .collect();
                (name, hints)
            })
            .collect();
        let expected: Vec<(String, Vec<String>)> = expected
            .iter()
            .map(|(name, hint)| {
                (
                    (*name).to_owned(),
                    hint.iter().map(|hint| (*hint).to_owned()).collect(),
                )
            })
            .collect();
        assert_eq!(hints, expected, "the hints under the boxes of {state}");
        let buttons: Vec<(String, String)> = controls(&html)
            .into_iter()
            .filter(|(_, address)| !address.is_empty())
            .collect();
        assert_eq!(
            buttons,
            [(String::from("Set up"), String::from("/setup"))],
            "the buttons of {state}"
        );
        assert_eq!(
            yellow_buttons(&html),
            ["Set up"],
            "the yellow buttons of {state}"
        );
    }
}

/// The change-password form in each of its states, for Sam and for a person whose display name
/// holds markup and quotes: the trail is the display name, a link to the page behind the name
/// written as text, and Change password; then the three boxes, the yellow Save and the outlined
/// Cancel, which leads to the page behind the name. From its heading on the form says neither who
/// is signed in nor anything of other devices.
///
/// Proves: SPEC decision 278: in every state the trail's first step is the display name and leads to /account, written as text when it holds markup, Save stands before the outlined Cancel, which leads to /account, and the form's own words, in each of its states, say neither who is signed in nor anything of other devices (a message that waits is the layout's, not the form's)
#[test]
fn the_change_password_page_leads_back_to_the_page_behind_the_name() {
    for (display_name, escaped) in [
        ("Sam", "Sam"),
        (
            r#"<b>"Tom's" & co</b>"#,
            "&#60;b&#62;&#34;Tom&#39;s&#34; &#38; co&#60;/b&#62;",
        ),
    ] {
        for (state, page) in every_password_form(display_name) {
            let html = html_of(&page);
            let trail = format!(
                r#"<nav class="trail" aria-label="Trail"><ol><li><a href="/account">{escaped}</a></li><li><span aria-current="page">Change password</span></li></ol></nav>"#
            );
            assert!(
                html.contains(&trail) && !html.contains("<b>") && !html.contains("</b>"),
                "the trail of {state} of {display_name} is not {trail}:\n{html}"
            );
            let control = |words: &str, address: &str| (words.to_owned(), address.to_owned());
            assert_eq!(
                controls(&html),
                [
                    control(display_name, "/account"),
                    control("current_password", ""),
                    control("new_password", ""),
                    control("new_password_again", ""),
                    control("Save", "/account/password"),
                    control("Cancel", "/account"),
                ],
                "the boxes, the buttons and the links of {state} of {display_name}"
            );
            assert_eq!(
                (yellow_buttons(&html), outlined_buttons(&html)),
                (vec![String::from("Save")], vec![String::from("Cancel")]),
                "the yellow and the outlined buttons of {state} of {display_name}"
            );
            let text = rendered(&page);
            let form = text
                .split_once("# Change password\n")
                .map(|(_, form)| form.to_lowercase())
                .unwrap_or_else(|| panic!("{state} is not headed Change password:\n{text}"));
            for absent in ["sam", "tom's", "signed", "sign out", "device", "session"] {
                assert!(
                    !form.contains(absent),
                    "{state} says {absent:?} under its heading:\n{text}"
                );
            }
        }
    }
}

/// The 403, 413 and 422 pages, the busy page, the page for an unknown address and the closed
/// set-up page: each text is its heading, its one line and its one button, word for word and
/// nothing else; the button is the yellow one and leads to the home page, the closed set-up page's
/// to the sign-in page; and nothing on them posts.
///
/// Proves: SPEC decision 279: the 403, 413 and 422 pages, the busy page and the page for an unknown address are each a heading, one line and the one control Home, which leads to the home page, and the closed set-up page is a heading, one line and the one button Sign in, which leads to the sign-in page
#[test]
fn a_page_that_only_says_something_is_a_heading_one_line_and_one_button() {
    for page in every_page_that_only_says_something() {
        let OnlySays {
            what,
            html,
            heading,
            line,
            control: (words, address),
        } = page;
        assert_eq!(
            as_text(&html, Device::Phone),
            format!("# {heading}\n\n{line}\n\n( {words} )\n"),
            "the text of {what}"
        );
        assert_eq!(
            controls(&html),
            [(words.to_owned(), address.to_owned())],
            "the one control of {what} and where it leads"
        );
        assert_eq!(
            yellow_buttons(&html),
            [words],
            "the yellow buttons of {what}"
        );
        assert!(
            !cut_at_main(&html).1.contains(r#"method="post""#),
            "{what} posts a form:\n{html}"
        );
    }
}

/// Checking's opening balance of 2,480.15 on `on`.
fn checking_opened(on: &str) -> OpeningBalance {
    opening_entry(40, 11, on, 248_015, 1)
}

/// Every place where a page writes a day, each with the 30th of September in the year of today:
/// Home's and the list's line, the opening balance's fact, the Remove page, Saved now after a
/// change and after an entry met, and the line under Day; and the three that write a saved day,
/// with a day saved the year before and, on an account's page, one saved in a year that has since
/// ended: only those carry their year. No line of these pages but a box's holds a day as a box has
/// it, while the Day box holds and sends 2026-09-30 and bounds it by 1900-01-01 and today.
///
/// Proves: SPEC decision 280: Home's and the list's line, the opening balance's fact, the Remove page, Saved now on a clash page and the line under Day each write the day as 30 Sep in the year of today, and the days saved in another year as 30 Sep 2025, while the Day box's value and its first and last day stay as 2026-09-30
#[test]
fn a_page_writes_every_day_without_this_years_year_and_a_box_keeps_its_form() {
    let last_september = day("2026-09-30");
    let mut home = home_page(Some(starter_accounts()), None);
    home.home.as_of = last_september;
    let mut list = household_chart(false);
    list.as_of = last_september;
    let account = |as_of: &str, on: &str| {
        rendered(&account_page(
            AccountView {
                as_of: day(as_of),
                opening_balance: Some(OpeningFact::Entered {
                    date: day(on),
                    amount: Money::from_minor(25_000),
                }),
                ..savings()
            },
            None,
        ))
    };
    let remove = |on: &str| {
        rendered(&remove_page(
            checking_account(),
            checking_opened(on),
            false,
            None,
        ))
    };
    let changed = |on: &str| OpeningClash::Changed {
        account: String::from("Assets:Checking"),
        saved: checking_opened(on),
        digits: MinorDigits::TWO,
    };
    let entered = |on: &str| OpeningClash::Entered {
        account: String::from("Assets:Checking"),
        saved: checking_opened(on),
        digits: MinorDigits::TWO,
    };
    let clash = |clash: OpeningClash| {
        opening_clash_page(
            checking_account(),
            clash,
            opening_typed("2026-09-30", "2,500.00", false),
        )
    };
    let after_today = OpeningBalancePage::new(
        accounts_layout(None),
        checking_account(),
        None,
        opening_typed("2026-10-01", "2,480.15", false),
        OpeningProblems {
            date: problem(OpeningBoxRefusal::DateAfterToday {
                today: last_september,
            }),
            amount: None,
        },
        last_september,
    );
    for (what, text, line) in [
        ("Home", rendered(&home), "Balances at the end of 30 Sep."),
        (
            "the accounts list",
            rendered(&accounts_page(list)),
            "Balances at the end of 30 Sep.",
        ),
        (
            "an account's page",
            account("2026-11-16", "2026-09-30"),
            "Opening balance: 250.00 on 30 Sep",
        ),
        (
            "an account's page with a day of the year before",
            account("2026-11-16", "2025-09-30"),
            "Opening balance: 250.00 on 30 Sep 2025",
        ),
        (
            "an account's page once the day's year has ended",
            account("2027-01-01", "2026-09-30"),
            "Opening balance: 250.00 on 30 Sep 2026",
        ),
        (
            "the Remove page",
            remove("2026-09-30"),
            "2,480.15 on 30 Sep",
        ),
        (
            "the Remove page with a day of the year before",
            remove("2025-09-30"),
            "2,480.15 on 30 Sep 2025",
        ),
        (
            "Saved now after a change",
            rendered(&clash(changed("2026-09-30"))),
            "Day: 30 Sep",
        ),
        (
            "Saved now after a change with a day of the year before",
            rendered(&clash(changed("2025-09-30"))),
            "Day: 30 Sep 2025",
        ),
        (
            "Saved now after an entry",
            rendered(&clash(entered("2026-09-30"))),
            "Day: 30 Sep",
        ),
        (
            "Saved now after an entry with a day of the year before",
            rendered(&clash(entered("2025-09-30"))),
            "Day: 30 Sep 2025",
        ),
        (
            "the line under Day",
            rendered(&after_today),
            "  ! That is after today, 30 Sep. Pick today or an earlier day.",
        ),
    ] {
        assert!(
            has_line(&text, line),
            "{what} does not say {line:?}:\n{text}"
        );
        for written in text.lines().filter(|line| !line.starts_with("[ ")) {
            assert!(
                !["2025-", "2026-", "2027-"]
                    .iter()
                    .any(|year| written.contains(year)),
                "{what} writes a day as a box holds it, {written:?}:\n{text}"
            );
        }
    }

    let form = opening_page(
        checking_account(),
        None,
        Some(checking_entry()),
        opening_typed("2026-09-30", "2,480.15", false),
        OpeningProblems::default(),
    );
    for (what, html) in [
        ("the change form", html_of(&form)),
        ("a clash page", html_of(&clash(changed("2026-09-30")))),
    ] {
        let (_, date) = control(&html, "date");
        assert_eq!(
            ["value", "min", "max"].map(|name| attribute(date, name)),
            ["2026-09-30", "1900-01-01", "2026-11-16"].map(|day| Some(day.to_owned())),
            "the Day box's value and its first and last day on {what}: {date}"
        );
    }
}

/// An archived account whose name holds markup and quotes: the heading of the page that brings
/// it back writes the name as text, when it can be done and when it says Not yet., the page's text
/// shows it as it was typed, and the page has exactly the elements it has for a plain name.
///
/// Proves: SPEC 5.3 with decision 282: a name that holds markup and quotes is written as text in the heading of the page that brings an account back, both when it can be done and when it says Not yet., and no element comes from it
#[test]
fn a_name_with_markup_is_text_in_the_heading_that_brings_an_account_back() {
    /// The name of every start tag of `html`, in order.
    fn elements(html: &str) -> Vec<&str> {
        html.split('<')
            .skip(1)
            .filter(|rest| rest.starts_with(|first: char| first.is_ascii_alphabetic()))
            .map(|rest| rest.split([' ', '>']).next().unwrap_or_default())
            .collect()
    }

    let name = r#"<b>"Tom's" & co</b>"#;
    let escaped = "&#60;b&#62;&#34;Tom&#39;s&#34; &#38; co&#60;/b&#62;";
    let archived = |name: &str| AccountView {
        archived: true,
        can_hold: false,
        ..view(18, name, &format!("Assets:{name}"), Kind::Asset)
    };
    for (state, page, plainly) in [
        (
            "when it can be done",
            confirm_page(archived(name), false),
            confirm_page(archived("Jar"), false),
        ),
        (
            "when it says Not yet.",
            not_yet_page(archived(name), false, &old_savings_archived()),
            not_yet_page(archived("Jar"), false, &old_savings_archived()),
        ),
    ] {
        let html = html_of(&page);
        assert_eq!(
            html.matches(&format!(r#"<h1 id="confirm-h">Unarchive {escaped}?</h1>"#))
                .count(),
            1,
            "the heading {state} does not write the name as text:\n{html}"
        );
        assert_eq!(
            elements(&html),
            elements(&html_of(&plainly)),
            "the elements of the page {state}, beside those of a plain name's"
        );
        let text = rendered(&page);
        assert!(
            has_line(&text, &format!("# Unarchive {name}?")),
            "the page {state} as text does not show the name as typed:\n{text}"
        );
        assert_eq!(
            text.contains("Not yet."),
            state.contains("Not yet."),
            "whether the page {state} says Not yet.:\n{text}"
        );
    }
}
